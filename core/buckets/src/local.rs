//! The S3 address on the member's own computer (docs/design/buckets.md): the
//! buckets it serves, the keys made for them, when each was last used, and a
//! server on loopback. The app gives it the store and somewhere sealed to keep
//! its state; this computer is both the keys' maker and their checker, so
//! nothing of them leaves it.

use crate::asking::Waiting;
use crate::s3::Server;
use crate::store::{Bucket, Store};
use commonty_accounts_limited::level::Level;
use commonty_accounts_limited::rules::{Grant, Part, Reach};
use commonty_accounts_limited::services::{Actions, Bucket as Action, Place};
pub use commonty_accounts_limited::store::{Keep, Made};
use commonty_accounts_limited::store::Store as KeyStore;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    buckets: BTreeMap<String, Bucket>,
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

/// The most a key's files may hold at once.
pub const MOST_BYTES: u64 = 10 << 30;

/// What a new key gets of these buckets: the names under `under` (empty: all).
/// `asks`: replacing and deleting wait for the person's yes ([`crate::asking`]);
/// else what was chosen is done, as nobody is at an S3 program to be asked.
pub fn part(buckets: &[Bucket], under: &str, may: May, asks: bool, max_bytes: u64) -> Part {
    Part {
        reach: buckets.iter().map(|b| Reach { service: Action::SERVICE.id.into(), thing: *b, parts: vec![format!("{under}*")], level: None }).collect(),
        actions: may.actions().iter().map(|a| a.def().id.to_string()).collect(),
        level: if asks { Level::Default } else { Level::All },
        max_bytes,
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

pub struct Local {
    pub server: Arc<Server>,
    keep: Box<dyn Keep>,
    state: Mutex<State>,
    keys: Arc<KeyStore>,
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
    /// `keep` holds which buckets are served; `keys` is this computer's one
    /// key store, which other services share.
    pub fn open(store: Arc<dyn Store>, keep: Box<dyn Keep>, keys: Arc<KeyStore>) -> Result<Local, String> {
        // state that cannot be read is not replaced with none
        let state: State = match keep.load()? {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("the buckets' state: {e}"))?,
            None => State::default(),
        };
        let asked = keys.clone();
        let mut server = Server::new(store, state.buckets.clone(), Place::Device, move || Some(asked.head()));
        server.keys = keys.live.clone();
        server.used = keys.used.clone();
        Ok(Local { server: Arc::new(server), keep, state: Mutex::new(state), keys })
    }

    /// Saves `next`, then makes the server go by it. Nothing changes if it
    /// cannot be saved.
    fn put(&self, state: &mut State, next: State) -> Result<(), String> {
        let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        self.keep.save(&bytes)?;
        *self.server.buckets.write().unwrap_or_else(|p| p.into_inner()) = next.buckets.clone();
        *state = next;
        Ok(())
    }

    pub fn add_bucket(&self, name: &str, thing: Bucket) -> Result<(), String> {
        if !bucket_name_ok(name) {
            return Err("a bucket's name is 3 to 63 small letters, digits and single hyphens".into());
        }
        let mut state = lock(&self.state);
        if state.buckets.contains_key(name) || state.buckets.values().any(|t| *t == thing) {
            return Err("that bucket is here already".into());
        }
        let mut next = state.clone();
        next.buckets.insert(name.into(), thing);
        self.put(&mut state, next)
    }

    /// Stops serving a bucket and takes it out of the keys that reach it: a key
    /// keeps the rest of what it reaches. Its files stay.
    pub fn remove_bucket(&self, name: &str, now: u64) -> Result<(), String> {
        let mut state = lock(&self.state);
        let mut next = state.clone();
        let thing = next.buckets.remove(name).ok_or("no such bucket")?;
        // the keys first: they lose it even if the bucket then cannot be saved
        self.keys.unreach(Action::SERVICE.id, &thing, now)?;
        self.drop_questions();
        self.put(&mut state, next)
    }

    pub fn buckets(&self) -> Vec<(String, Bucket)> {
        lock(&self.state).buckets.clone().into_iter().collect()
    }

    /// A key for one bucket, or the names under `under` in it (empty: all).
    #[allow(clippy::too_many_arguments)]
    pub fn make_key(&self, name: &str, bucket: &str, under: &str, may: May, life: u64, max_bytes: u64, now: u64) -> Result<Made, String> {
        self.new_key(name, bucket, under, may, false, life, max_bytes, now)
    }

    /// The same, but replacing and deleting wait for the person's yes
    /// ([`crate::asking`]).
    #[allow(clippy::too_many_arguments)]
    pub fn make_asking_key(&self, name: &str, bucket: &str, under: &str, may: May, life: u64, max_bytes: u64, now: u64) -> Result<Made, String> {
        self.new_key(name, bucket, under, may, true, life, max_bytes, now)
    }

    pub fn waiting(&self, now: u64) -> Vec<Waiting> {
        lock(&self.server.asks).waiting(now)
    }

    pub fn answer(&self, id: u64, yes: bool, now: u64) -> bool {
        lock(&self.server.asks).answer(id, yes, now)
    }

    /// A question goes with its key, and with what the key no longer reaches.
    pub fn drop_questions(&self) {
        let kept: BTreeMap<String, Grant> = self.keys.keys().into_iter().map(|(id, g, _)| (id, g)).collect();
        lock(&self.server.asks).keep_only(|id, thing| kept.get(id).is_some_and(|g| g.names(Action::SERVICE.id, thing)));
    }

    #[allow(clippy::too_many_arguments)]
    fn new_key(&self, name: &str, bucket: &str, under: &str, may: May, asks: bool, life: u64, max_bytes: u64, now: u64) -> Result<Made, String> {
        let thing = *lock(&self.state).buckets.get(bucket).ok_or("no such bucket")?;
        self.keys.make(Grant::of(name, vec![part(&[thing], under, may, asks, max_bytes)], life, now), now)
    }

    pub fn replace_key(&self, old: &str, now: u64) -> Result<Made, String> {
        let made = self.keys.replace(old, now)?;
        self.drop_questions();
        Ok(made)
    }

    pub fn stop_key(&self, id: &str, now: u64) -> Result<(), String> {
        self.keys.stop(id, now)?;
        self.drop_questions();
        Ok(())
    }

    /// The keys that reach buckets.
    pub fn keys(&self) -> Vec<Shown> {
        let state = lock(&self.state);
        self.keys
            .keys()
            .into_iter()
            .filter(|(_, g, _)| g.reach.iter().any(|r| r.service == "bucket"))
            .map(|(id, g, last_used)| Shown {
                id,
                bucket: state.buckets.iter().find(|(_, t)| g.names("bucket", t)).map(|(n, _)| n.clone()),
                asks: g.reach.iter().any(|r| r.service == "bucket" && r.level.unwrap_or(g.level) == Level::Default),
                name: g.name,
                actions: g.actions,
                ends: g.ends,
                last_used,
            })
            .collect()
    }

    /// Writes when keys were last used, if that changed: call now and then.
    pub fn keep_used(&self) -> Result<(), String> {
        self.keys.keep_used()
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
