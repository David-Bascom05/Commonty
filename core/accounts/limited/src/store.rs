//! The keys made on the member's own computer, for every service it checks
//! (docs/design/limited-keys.md): the list, the secrets, when each was last
//! used. This computer is both the maker and the checker, so nothing of them
//! leaves it. Whoever keeps the state seals it to the device.

use crate::list::{Auth, Change, Entry, Head, KeyList, Seen};
use crate::rules::Grant;
use crate::token;
use commonty_accounts_core::access::Thing;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

/// Where the state is kept. It holds the keys' secrets: whoever implements
/// this seals it to the device.
pub trait Keep: Send + Sync {
    /// None: nothing was ever saved.
    fn load(&self) -> Result<Option<Vec<u8>>, String>;
    fn save(&self, state: &[u8]) -> Result<(), String>;
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    keys: KeyList,
    secrets: BTreeMap<String, String>,
    used: BTreeMap<String, u64>,
}

/// What a checker honours.
#[derive(Default)]
pub struct Live {
    pub list: KeyList,
    pub seen: Seen,
    /// Key id to the secret this checker was given.
    pub secrets: HashMap<String, String>,
}

/// A key just made: the one time its secret is given.
#[derive(Debug, Serialize)]
pub struct Made {
    pub id: String,
    pub secret: String,
}

pub struct Store {
    keep: Box<dyn Keep>,
    state: Mutex<State>,
    head: Mutex<Head>,
    /// Shared with every checker here, and changed with the list.
    pub live: Arc<RwLock<Live>>,
    /// When each key was last let do something: the time and nothing else.
    pub used: Arc<Mutex<BTreeMap<String, u64>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Store {
    pub fn open(keep: Box<dyn Keep>) -> Result<Store, String> {
        // state that cannot be read is not replaced with none
        let state: State = match keep.load()? {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("the keys' state: {e}"))?,
            None => State::default(),
        };
        let live = Live { list: state.keys.clone(), seen: Seen::default(), secrets: state.secrets.clone().into_iter().collect() };
        Ok(Store {
            keep,
            head: Mutex::new(state.keys.head()),
            live: Arc::new(RwLock::new(live)),
            used: Arc::new(Mutex::new(state.used.clone())),
            state: Mutex::new(state),
        })
    }

    /// The head of the list as saved: what a checker here asks for.
    pub fn head(&self) -> Head {
        *lock(&self.head)
    }

    /// Asks for the head again once the last answer is too old.
    pub fn keep_fresh(&self, time: u64) {
        let head = self.head();
        let stale = {
            let live = self.live.read().unwrap_or_else(|p| p.into_inner());
            live.seen.current(&live.list, time).is_err()
        };
        if stale {
            let mut live = self.live.write().unwrap_or_else(|p| p.into_inner());
            // a head that goes back is not taken: the keys stay refused
            let _ = live.seen.answer(head, time);
        }
    }

    /// Saves `next`, then makes the checkers go by it. Nothing changes if it
    /// cannot be saved.
    fn put(&self, state: &mut State, next: State) -> Result<(), String> {
        let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        self.keep.save(&bytes)?;
        {
            // held together, so no request sees one without the other
            let mut live = self.live.write().unwrap_or_else(|p| p.into_inner());
            *lock(&self.head) = next.keys.head();
            live.list = next.keys.clone();
            live.secrets = next.secrets.clone().into_iter().collect();
            // the head is asked for again at the next request
            live.seen = Default::default();
        }
        *state = next;
        Ok(())
    }

    fn now_state(&self, state: &State) -> State {
        let mut next = state.clone();
        next.used = lock(&self.used).clone();
        next
    }

    fn change(&self, f: impl FnOnce(&mut State) -> Result<(), String>) -> Result<(), String> {
        let mut state = lock(&self.state);
        let mut next = self.now_state(&state);
        f(&mut next)?;
        let State { keys, secrets, used } = &mut next;
        secrets.retain(|id, _| keys.keys.contains_key(id));
        used.retain(|id, _| keys.keys.contains_key(id));
        self.put(&mut state, next)
    }

    /// A new key that may do what `grant` says.
    pub fn make(&self, grant: Grant, now: u64) -> Result<Made, String> {
        let id = token::new_id().map_err(|e| e.to_string())?;
        let secret = token::new_secret().map_err(|e| e.to_string())?;
        let entry = Entry { grant, auth: Auth::Secret { sealed: BTreeMap::new() } };
        self.change(|next| {
            next.keys.apply(&Change::Make { id: id.clone(), entry }, now).map_err(|e| format!("{e:?}"))?;
            next.secrets.insert(id.clone(), secret.clone());
            Ok(())
        })?;
        Ok(Made { id, secret })
    }

    /// One press: the old key stops, and a new one has the same powers.
    pub fn replace(&self, old: &str, now: u64) -> Result<Made, String> {
        let id = token::new_id().map_err(|e| e.to_string())?;
        let secret = token::new_secret().map_err(|e| e.to_string())?;
        let change = Change::Replace { old: old.into(), id: id.clone(), auth: Auth::Secret { sealed: BTreeMap::new() } };
        self.change(|next| {
            next.keys.apply(&change, now).map_err(|e| format!("{e:?}"))?;
            next.secrets.insert(id.clone(), secret.clone());
            Ok(())
        })?;
        Ok(Made { id, secret })
    }

    pub fn stop(&self, id: &str, now: u64) -> Result<(), String> {
        self.change(|next| next.keys.apply(&Change::Cancel { id: id.into() }, now).map_err(|e| format!("{e:?}")))
    }

    /// Takes a thing that is gone out of every key that reaches it: a key keeps
    /// the rest, and one left with nothing goes.
    pub fn unreach(&self, service: &str, thing: &Thing, now: u64) -> Result<(), String> {
        self.change(|next| {
            let of: Vec<String> = next.keys.keys.iter().filter(|(_, e)| e.grant.names(service, thing)).map(|(id, _)| id.clone()).collect();
            of.into_iter().try_for_each(|id| {
                next.keys.apply(&Change::Unreach { id, service: service.into(), thing: *thing }, now).map_err(|e| format!("{e:?}"))
            })
        })
    }

    /// Every key: its id, what it may do, when it was last used.
    pub fn keys(&self) -> Vec<(String, Grant, Option<u64>)> {
        let state = lock(&self.state);
        let used = lock(&self.used);
        state.keys.keys.iter().map(|(id, e)| (id.clone(), e.grant.clone(), used.get(id).copied())).collect()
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
}
