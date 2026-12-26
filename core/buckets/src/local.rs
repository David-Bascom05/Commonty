//! The S3 address on the member's own computer (docs/design/buckets.md): the
//! buckets it serves, the keys made for them, when each was last used, and a
//! server on loopback. The app gives it the store and somewhere sealed to keep
//! its state; this computer is both the keys' maker and their checker, so
//! nothing of them leaves it.

use crate::asking::Waiting;
use crate::s3::Server;
use crate::store::{Bucket, Store};
use commonty_accounts_limited::level::Level;
use commonty_accounts_limited::list::{Auth, Change, Entry, Head, KeyList};
use commonty_accounts_limited::rules::{Grant, Reach};
use commonty_accounts_limited::services::{Actions, Bucket as Action, Place};
use commonty_accounts_limited::token;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// Where the state is kept. It holds the keys' secrets: whoever implements
/// this seals it to the device.
pub trait Keep: Send + Sync {
    /// None: nothing was ever saved.
    fn load(&self) -> Result<Option<Vec<u8>>, String>;
    fn save(&self, state: &[u8]) -> Result<(), String>;
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    buckets: BTreeMap<String, Bucket>,
    keys: KeyList,
    secrets: BTreeMap<String, String>,
    used: BTreeMap<String, u64>,
}

/// What a new key may do, as the person chooses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum May {
    Read,
    /// Read, and add new objects.
    Add,
    /// All but delete.
    Change,
    Everything,
}

impl May {
    fn actions(self) -> &'static [Action] {
        let n = match self {
            May::Read => 3,
            May::Add => 4,
            May::Change => 5,
            May::Everything => 6,
        };
        &Action::EACH[..n]
    }
}

/// A key as the lists show it: never its secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Shown {
    pub id: String,
    pub name: String,
    pub bucket: Option<String>,
    pub actions: Vec<String>,
    pub ends: u64,
    pub last_used: Option<u64>,
    /// Replacing and deleting wait for a yes.
    pub asks: bool,
}

/// A key just made: the one time its secret is given.
#[derive(Debug, Serialize)]
pub struct Made {
    pub id: String,
    pub secret: String,
}

pub struct Local {
    pub server: Arc<Server>,
    keep: Box<dyn Keep>,
    state: Mutex<State>,
    head: Arc<Mutex<Option<Head>>>,
}

/// A bucket's name: 3 to 63 of `a-z 0-9 -`, with no `--`.
pub fn bucket_name_ok(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.contains("--")
        && !name.starts_with('-')
        && !name.ends_with('-')
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Local {
    pub fn open(store: Arc<dyn Store>, keep: Box<dyn Keep>) -> Result<Local, String> {
        Local::open_at(Place::Device, store, keep)
    }

    /// The same where the keys are checked at `place`: a box that keeps its
    /// own keys for a bucket it keeps (bin/commonty-s3-box).
    pub fn open_at(place: Place, store: Arc<dyn Store>, keep: Box<dyn Keep>) -> Result<Local, String> {
        // state that cannot be read is not replaced with none
        let state: State = match keep.load()? {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("the buckets' state: {e}"))?,
            None => State::default(),
        };
        let head = Arc::new(Mutex::new(Some(state.keys.head())));
        let asked = head.clone();
        let server = Server::new(store, state.buckets.clone(), place, move || *lock(&asked));
        {
            let mut keys = server.keys.write().unwrap_or_else(|p| p.into_inner());
            keys.list = state.keys.clone();
            keys.secrets = state.secrets.clone().into_iter().collect();
        }
        *lock(&server.used) = state.used.clone();
        Ok(Local { server: Arc::new(server), keep, state: Mutex::new(state), head })
    }

    /// Saves `next`, then makes the server go by it. Nothing changes if it
    /// cannot be saved.
    fn put(&self, state: &mut State, next: State) -> Result<(), String> {
        let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        self.keep.save(&bytes)?;
        {
            // held together, so no request sees one without the other
            let mut keys = self.server.keys.write().unwrap_or_else(|p| p.into_inner());
            *lock(&self.head) = Some(next.keys.head());
            keys.list = next.keys.clone();
            keys.secrets = next.secrets.clone().into_iter().collect();
            // the head is asked for again at the next request
            keys.seen = Default::default();
        }
        *self.server.buckets.write().unwrap_or_else(|p| p.into_inner()) = next.buckets.clone();
        // a stopped key's questions go with it
        lock(&self.server.asks).keep_only(|id| next.keys.keys.contains_key(id));
        *state = next;
        Ok(())
    }

    fn now_state(&self, state: &State) -> State {
        let mut next = state.clone();
        next.used = lock(&self.server.used).clone();
        next
    }

    pub fn add_bucket(&self, name: &str, thing: Bucket) -> Result<(), String> {
        if !bucket_name_ok(name) {
            return Err("a bucket's name is 3 to 63 small letters, digits and single hyphens".into());
        }
        let mut state = lock(&self.state);
        if state.buckets.contains_key(name) || state.buckets.values().any(|t| *t == thing) {
            return Err("that bucket is here already".into());
        }
        let mut next = self.now_state(&state);
        next.buckets.insert(name.into(), thing);
        self.put(&mut state, next)
    }

    /// Stops serving a bucket, and every key for it. Its files stay.
    pub fn remove_bucket(&self, name: &str, now: u64) -> Result<(), String> {
        let mut state = lock(&self.state);
        let mut next = self.now_state(&state);
        let thing = next.buckets.remove(name).ok_or("no such bucket")?;
        let gone: Vec<String> = next
            .keys
            .keys
            .iter()
            .filter(|(_, e)| e.grant.reach.iter().any(|r| r.thing == thing))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            next.keys.apply(&Change::Cancel { id: id.clone() }, now).map_err(|e| format!("{e:?}"))?;
            next.secrets.remove(&id);
            next.used.remove(&id);
        }
        self.put(&mut state, next)
    }

    pub fn buckets(&self) -> Vec<(String, Bucket)> {
        lock(&self.state).buckets.clone().into_iter().collect()
    }

    /// A key for one bucket, or the names under `under` in it (empty: all).
    #[allow(clippy::too_many_arguments)]
    pub fn make_key(&self, name: &str, bucket: &str, under: &str, may: May, life: u64, max_bytes: u64, now: u64) -> Result<Made, String> {
        // nobody is at an S3 program to be asked: what was chosen is done
        self.new_key(name, bucket, under, may, Level::All, life, max_bytes, now)
    }

    /// The same, but replacing and deleting wait for the person's yes
    /// ([`crate::asking`]).
    #[allow(clippy::too_many_arguments)]
    pub fn make_asking_key(&self, name: &str, bucket: &str, under: &str, may: May, life: u64, max_bytes: u64, now: u64) -> Result<Made, String> {
        self.new_key(name, bucket, under, may, Level::Default, life, max_bytes, now)
    }

    pub fn waiting(&self, now: u64) -> Vec<Waiting> {
        lock(&self.server.asks).waiting(now)
    }

    pub fn answer(&self, id: u64, yes: bool, now: u64) -> bool {
        lock(&self.server.asks).answer(id, yes, now)
    }

    #[allow(clippy::too_many_arguments)]
    fn new_key(&self, name: &str, bucket: &str, under: &str, may: May, level: Level, life: u64, max_bytes: u64, now: u64) -> Result<Made, String> {
        let mut state = lock(&self.state);
        let thing = *state.buckets.get(bucket).ok_or("no such bucket")?;
        let mut actions: Vec<String> = may.actions().iter().map(|a| a.def().id.to_string()).collect();
        actions.sort();
        let grant = Grant {
            name: name.into(),
            reach: vec![Reach { service: "bucket".into(), thing, parts: vec![format!("{under}*")] }],
            actions,
            level,
            no_asking: false,
            made: now,
            ends: now.saturating_add(life),
            from: Vec::new(),
            max_bytes,
        };
        let id = token::new_id().map_err(|e| e.to_string())?;
        let secret = token::new_secret().map_err(|e| e.to_string())?;
        let mut next = self.now_state(&state);
        let entry = Entry { grant, auth: Auth::Secret { sealed: BTreeMap::new() } };
        next.keys.apply(&Change::Make { id: id.clone(), entry }, now).map_err(|e| format!("{e:?}"))?;
        next.secrets.insert(id.clone(), secret.clone());
        self.forget_ended(&mut next);
        self.put(&mut state, next)?;
        Ok(Made { id, secret })
    }

    /// One press: the old key stops, and a new one has the same powers.
    pub fn replace_key(&self, old: &str, now: u64) -> Result<Made, String> {
        let mut state = lock(&self.state);
        let id = token::new_id().map_err(|e| e.to_string())?;
        let secret = token::new_secret().map_err(|e| e.to_string())?;
        let mut next = self.now_state(&state);
        let change = Change::Replace { old: old.into(), id: id.clone(), auth: Auth::Secret { sealed: BTreeMap::new() } };
        next.keys.apply(&change, now).map_err(|e| format!("{e:?}"))?;
        next.secrets.insert(id.clone(), secret.clone());
        self.forget_ended(&mut next);
        self.put(&mut state, next)?;
        Ok(Made { id, secret })
    }

    pub fn stop_key(&self, id: &str, now: u64) -> Result<(), String> {
        let mut state = lock(&self.state);
        let mut next = self.now_state(&state);
        next.keys.apply(&Change::Cancel { id: id.into() }, now).map_err(|e| format!("{e:?}"))?;
        self.forget_ended(&mut next);
        self.put(&mut state, next)
    }

    fn forget_ended(&self, state: &mut State) {
        let State { keys, secrets, used, .. } = state;
        secrets.retain(|id, _| keys.keys.contains_key(id));
        used.retain(|id, _| keys.keys.contains_key(id));
    }

    pub fn keys(&self) -> Vec<Shown> {
        let state = lock(&self.state);
        let used = lock(&self.server.used);
        state
            .keys
            .keys
            .iter()
            .map(|(id, e)| Shown {
                id: id.clone(),
                name: e.grant.name.clone(),
                bucket: state.buckets.iter().find(|(_, t)| e.grant.reach.iter().any(|r| r.thing == **t)).map(|(n, _)| n.clone()),
                actions: e.grant.actions.clone(),
                ends: e.grant.ends,
                last_used: used.get(id).copied(),
                asks: e.grant.level == Level::Default,
            })
            .collect()
    }

    /// Writes when keys were last used, if that changed: call now and then.
    pub fn keep_used(&self) -> Result<(), String> {
        let mut state = lock(&self.state);
        let next = self.now_state(&state);
        if next.used == state.used {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        self.keep.save(&bytes)?;
        *state = next;
        Ok(())
    }

    /// Serves on this computer's loopback only, at `port` (0: any free one),
    /// until what is returned is dropped. It may be called, and that dropped,
    /// inside a runtime.
    pub fn serve(&self, port: u16) -> Result<Running, String> {
        let said = |e: std::io::Error| format!("the buckets' address: {e}");
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).map_err(said)?;
        listener.set_nonblocking(true).map_err(said)?;
        let address = listener.local_addr().map_err(said)?;
        let app = crate::http::router(self.server.clone());
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_io().build().map_err(said)?;
        runtime.spawn(async move {
            if let Ok(listener) = tokio::net::TcpListener::from_std(listener) {
                let _ = axum::serve(listener, app).await;
            }
        });
        Ok(Running { address, runtime: Some(runtime) })
    }
}

/// The address being served; dropping it stops.
pub struct Running {
    pub address: std::net::SocketAddr,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for Running {
    fn drop(&mut self) {
        // never waits: a lock must not hang on a request under way
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}
