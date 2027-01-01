//! The page of the app on a TV (docs/design/tv.md, On the TV): its one
//! command and its addresses, answered by the apps the TV was given
//! (Movies' movies_on_tv.rs). What is the TV's own is here: its code, its
//! steps and its lock.
use crate::on_tv::OnTv;
use crate::played::Played;
use commonty_storage_net::film::Film;
use commonty_storage_net::tv_watch::Watching;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// An app's part of a TV's page, read from what the list holds of that app
/// now, and nothing else. `None`: it is not this app's
pub trait TvApp: Send + Sync {
    /// The pictures the list names, which this TV keeps
    fn keeps(&self, tv: &OnTv) -> Result<BTreeSet<String>, String>;
    fn answer(&self, tv: &OnTv, action: &Value) -> Option<Result<Value, String>>;
    /// A picture under `/<kind>/<id>`
    fn picture(&self, tv: &OnTv, kind: &str, id: &str) -> Option<Result<Vec<u8>, String>>;
    /// A part of a file it plays
    fn bytes(&self, tv: &OnTv, id: &str, start: u64, len: u64) -> Option<Result<Played, String>>;
    /// Nobody is at the TV any more: what was at hand is kept, before the lock
    fn left(&self, _tv: &OnTv, _action: &Value) {}
    /// Whether something plays
    fn playing(&self) -> bool;
    /// The TV was locked or removed: what it holds in memory goes
    fn let_go(&self);
}

pub(crate) fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Playing {
    id: String,
    // it was let in by this letter: a film does not outlive a removal
    by: Arc<Watching>,
    film: Arc<Film>,
}

/// The stored file an app plays now
#[derive(Default)]
pub struct Plays(Mutex<Option<Playing>>);

impl Plays {
    /// The file `id`, whose chunk keys `keys` asks for
    pub fn film(&self, tv: &OnTv, id: &str, keys: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Arc<Film>, String> {
        let by = tv.watching().ok_or("this TV is locked, or not let in")?;
        if let Some(p) = held(&self.0).as_ref().filter(|p| p.id == id && Arc::ptr_eq(&p.by, &by)) {
            return Ok(p.film.clone());
        }
        // asked for without holding up a film that plays; of two at once the
        // later is kept, and either reads the same
        let film = Arc::new(by.film(&keys()?)?);
        *held(&self.0) = Some(Playing { id: id.into(), by, film: film.clone() });
        Ok(film)
    }

    pub fn any(&self) -> bool {
        held(&self.0).is_some()
    }

    pub fn end(&self) {
        *held(&self.0) = None;
    }
}

pub struct TvPage {
    tv: OnTv,
    apps: Vec<Box<dyn TvApp>>,
    // the list whose pictures alone are kept here
    tidied: Mutex<Option<u64>>,
}

impl TvPage {
    pub fn new(tv: OnTv, apps: Vec<Box<dyn TvApp>>) -> TvPage {
        TvPage { tv, apps, tidied: Mutex::default() }
    }

    pub fn tv(&self) -> &OnTv {
        &self.tv
    }

    fn let_go(&self) {
        self.apps.iter().for_each(|a| a.let_go());
    }

    // one step on (`OnTv::step`). It asks over the network
    fn step(&self) {
        // said in the log by `step`; the next one tries again
        let _ = self.tv.step();
        let Some(now) = self.tv.shelf() else { return self.let_go() };
        // the pictures of what went, once a newer list was read, by every app
        if *held(&self.tidied) == Some(now.number) {
            return;
        }
        if let Ok(names) = self.apps.iter().map(|a| a.keeps(&self.tv)).collect::<Result<Vec<_>, _>>() {
            self.tv.keep_only(&names.into_iter().flatten().collect());
            *held(&self.tidied) = Some(now.number);
        }
    }

    /// Whether a film is open in the player
    pub fn playing(&self) -> bool {
        self.apps.iter().any(|a| a.playing())
    }

    /// The page's one question. All but "shows" may wait for the network:
    /// never on the window's thread
    pub fn answer(&self, action: &Value) -> Result<Value, String> {
        match action["do"].as_str().unwrap_or_default() {
            // from memory: the page asks often
            "shows" => {
                let mut v = serde_json::to_value(self.tv.shows()).map_err(|e| e.to_string())?;
                v["number"] = json!(self.tv.shelf().map(|s| s.number));
                Ok(v)
            }
            // the page asks again after `ms`; one that is under way goes on
            "step" => {
                self.step();
                Ok(json!({ "ms": self.tv.pause().as_millis() as u64 }))
            }
            // nobody is at the TV any more. What was at hand goes with it, as
            // nothing is taken once it is locked
            "lock" => {
                self.apps.iter().for_each(|a| a.left(&self.tv, action));
                self.tv.lock();
                if self.tv.shelf().is_none() {
                    self.let_go();
                }
                self.tv.send_note_or_later();
                Ok(json!({ "ok": true }))
            }
            "unlock" => Ok(json!({ "ok": self.tv.unlock(action["pin"].as_str().unwrap_or_default())? })),
            _ => self.apps.iter().find_map(|a| a.answer(&self.tv, action)).unwrap_or_else(|| Err("a TV has no such thing".into())),
        }
    }

    /// A picture the list names
    pub fn picture(&self, kind: &str, id: &str) -> Result<Vec<u8>, String> {
        self.apps.iter().find_map(|a| a.picture(&self.tv, kind, id)).unwrap_or_else(|| Err("no such picture".into()))
    }

    /// A part of a film the list names
    pub fn bytes(&self, id: &str, start: u64, len: u64) -> Result<Played, String> {
        let got = self.apps.iter().find_map(|a| a.bytes(&self.tv, id, start, len)).unwrap_or_else(|| Err("no such film".into()))?;
        // locked or removed while it was read
        self.tv.shelf().ok_or("this TV is locked, or was removed")?;
        Ok(got)
    }
}
