//! Guests taken off a server whose box has not heard it yet
//! (docs/design/games.md, Taking it back). The users service has the step,
//! and the feed carries the new record to every box; but only the server's
//! own box lets a guest in, so this device brings it the record and keeps
//! asking until that box says it holds it. Until then the page says that the
//! server has not heard, also after the app was closed.
use crate::device::{now, Device};
use commonty_network::records::HostedKind;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

type Key = [u8; 32];

pub const FILE: &str = "guests-taken-off.json";
/// after a box that was not reached: this, twice as long each time
const AGAIN: u64 = 15;
const AGAIN_MOST: u64 = 10 * 60;
/// the newest kept: far more than anyone takes off while a box is away
const MOST: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Off {
    thing: String,
    guest: String,
    name: String,
    username: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    account: String,
    off: Vec<Off>,
}

/// When to ask, for this run
#[derive(Debug, Default)]
struct Turn {
    busy: bool,
    /// someone was taken off, or looks at the page: not waited for
    wanted: bool,
    after: u64,
    fails: u32,
}

impl Turn {
    fn begins(&mut self, now: u64) -> bool {
        let go = !self.busy && (self.wanted || now >= self.after);
        if go {
            (self.busy, self.wanted) = (true, false);
        }
        go
    }

    // whether to go again at once, for what came meanwhile
    fn ended(&mut self, all: bool, now: u64) -> bool {
        self.busy = false;
        self.fails = if all { 0 } else { self.fails + 1 };
        self.after = if all { 0 } else { now + (AGAIN << (self.fails - 1).min(8)).min(AGAIN_MOST) };
        self.wanted
    }
}

#[derive(Default)]
pub struct TakenOff {
    kept: std::sync::Mutex<Option<Kept>>,
    turn: std::sync::Mutex<Turn>,
}

fn locked<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a server's box says of the record brought to it
#[derive(Debug, PartialEq)]
enum Word {
    Has,
    /// not reached, or it holds an older one
    Not,
    /// a box of before this was asked: it says nothing of it, ever
    Never,
}

fn word(answer: Option<&Value>, version: u64) -> Word {
    let Some(a) = answer else { return Word::Not };
    match (&a["ok"]["version"], a["error"].as_str()) {
        (v, _) if v.as_u64().is_some_and(|v| v >= version) => Word::Has,
        // game.rs of a box that does not know the ask reads it as one that names no server
        (_, Some("not an ask")) => Word::Never,
        _ => Word::Not,
    }
}

impl Device {
    // the list as kept for this account, changed by `f`, and written if it did
    fn off_kept<T>(&self, f: impl FnOnce(&mut Vec<Off>) -> T) -> Option<T> {
        let account = hex::encode(self.account_key().ok()?);
        let mut k = locked(&self.taken_off.kept);
        if k.as_ref().is_none_or(|k| k.account != account) {
            let read = match commonty_storage::kept::read(&self.dir.join(FILE)) {
                Ok(b) => b.and_then(|b| serde_json::from_slice::<Kept>(&b).ok()).filter(|k| k.account == account),
                // there but not read now: tried again at the next look
                Err(_) => return None,
            };
            *k = Some(read.unwrap_or(Kept { account, off: vec![] }));
        }
        let k = k.as_mut()?;
        let was = k.off.clone();
        let out = f(&mut k.off);
        if k.off != was {
            let kept = serde_json::to_vec(k).map_err(std::io::Error::other).and_then(|b| commonty_storage::kept::write(&self.dir.join(FILE), &b));
            if let Err(e) = kept {
                eprintln!("guests taken off, not kept: {e}");
            }
        }
        Some(out)
    }

    /// `guest` was taken off `thing` here just now: its box is told
    pub fn taken_off_now(&self, thing: &str, guest: &Key, name: &str, username: Option<String>) {
        let one = Off { thing: thing.into(), guest: hex::encode(guest), name: name.into(), username };
        self.off_kept(|l| {
            l.retain(|o| (&o.thing, &o.guest) != (&one.thing, &one.guest));
            l.push(one);
            let over = l.len().saturating_sub(MOST);
            l.drain(..over);
        });
        self.taken_off_ask();
    }

    /// The guests taken off `thing` whose box has not said it heard, as the
    /// page lists guests, but for those in `on`: invited again since
    pub fn taken_off_of(&self, thing: &str, on: &[Value]) -> Vec<Value> {
        let all = self.off_kept(|l| {
            l.retain(|o| o.thing != thing || !on.iter().any(|g| g["id"] == o.guest));
            l.clone()
        });
        let of = all.unwrap_or_default().into_iter().filter(|o| o.thing == thing);
        of.map(|o| json!({ "id": o.guest, "name": o.name, "username": o.username, "guest": true, "leaving": true })).collect()
    }

    /// Someone waits for it: the boxes are asked now
    pub fn taken_off_ask(&self) {
        locked(&self.taken_off.turn).wanted = true;
        self.taken_off_turn();
    }

    /// Every few seconds: the boxes that have not heard are told, when that
    /// is due. Never waited for
    pub fn taken_off_turn(&self) {
        if self.off_kept(|l| l.is_empty()).unwrap_or(true) || !locked(&self.taken_off.turn).begins(now()) {
            return;
        }
        let d = self.clone();
        std::thread::spawn(move || loop {
            let all = d.taken_off_tell();
            let again = locked(&d.taken_off.turn).ended(all, now());
            if !again || !locked(&d.taken_off.turn).begins(now()) {
                return;
            }
        });
    }

    // each server's box told once; whether all of them have heard
    fn taken_off_tell(&self) -> bool {
        let Some(keeper) = self.privnet_keeper() else { return false };
        let mut things: Vec<String> = self.off_kept(|l| l.iter().map(|o| o.thing.clone()).collect()).unwrap_or_default();
        things.sort();
        things.dedup();
        let facts = keeper.facts(now());
        let mut all = true;
        for t in things {
            // told of the newest record; those taken off after it wait for the next
            let before = self.off_kept(|l| l.iter().filter(|o| o.thing == t).cloned().collect::<Vec<_>>()).unwrap_or_default();
            let record = keeper.server_record(&t);
            let carrier = facts.hosted.iter().find(|h| h.kind == HostedKind::GameServer && h.thing == t).map(|h| h.carrier.0);
            let said = match (&record, carrier) {
                (Some((n, r)), Some(c)) => word(self.game_box(&c, &json!({ "guests": String::from_utf8_lossy(r) })).as_ref(), *n),
                // a users service of before servers had records: nothing to bring
                (None, _) => Word::Never,
                (_, None) => Word::Not,
            };
            if said == Word::Not {
                all = false;
                continue;
            }
            self.off_kept(|l| l.retain(|o| !before.contains(o)));
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_box_that_holds_the_record_has_heard() {
        let says = |v: Value| word(Some(&v), 5);
        assert_eq!(says(json!({ "ok": { "version": 5 } })), Word::Has);
        assert_eq!(says(json!({ "ok": { "version": 6 } })), Word::Has);
        assert_eq!(says(json!({ "ok": { "version": 4 } })), Word::Not);
        assert_eq!(says(json!({ "ok": { "version": null } })), Word::Not);
        assert_eq!(says(json!({ "error": "no game server of yours on this box" })), Word::Not);
        assert_eq!(says(json!({ "error": "not an ask" })), Word::Never);
        assert_eq!(word(None, 5), Word::Not);
    }

    #[test]
    fn a_box_that_is_away_is_asked_less_and_less_and_at_once_when_someone_looks() {
        let mut t = Turn::default();
        assert!(t.begins(100) && !t.begins(100), "one at a time");
        assert!(!t.ended(false, 100));
        assert!(!t.begins(100 + AGAIN - 1) && t.begins(100 + AGAIN));
        for _ in 0..80 {
            t.ended(false, 0);
        }
        assert_eq!(t.after, AGAIN_MOST);
        t.wanted = true;
        assert!(t.begins(1));
        // someone else taken off while it asked
        t.wanted = true;
        assert!(t.ended(true, 1) && t.begins(1));
    }
}
