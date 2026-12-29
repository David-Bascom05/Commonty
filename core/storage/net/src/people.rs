// A box's part of Friends (docs/design/people.md): the inbox a member has for
// what other people send them, in the member's own space. Whoever writes there
// is a stranger to the box: a request signed by a key that is no device's,
// let in at one of three doors.
//
// - A stamp, a blind token the users Worker gave some member: anyone may ask.
//   The item waits apart until the Worker says the stamp is good, within the
//   minute, and only then is it in the inbox. The same key may replace its
//   item once, to take the ask back.
// - A pass: its public key is on the list the member's device put here
//   (`people/passes`, padded: it says nothing of how many are real).
// - A link: its public key names a slot the member's device opened
//   (`people/links/<key>`, until when). One answer, and the slot is gone.
//
// None of them reads anything: a box answers what became of the item, no
// more. What it stores is sealed, one length, and names nobody. It does see
// where a request came from: a network address, or, over the transport, the
// device that connected. So the ways that show no device are tried first, and
// the Cloudflare relay never is.
use crate::allowance::{fetch_key, padded, post_check, verdicts, BoxEntry};
use crate::copies::Reached;
use crate::wire::{hex, now, Answer, Key, Op, Request, Status};
use commonty_accounts_worker::allowance::{self as al, Token, STAMP};
use commonty_people::item::SEALED;
use commonty_people::list::{ASK_LIFE, PADS};
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore};
use commonty_storage::kept;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub const FILE: &str = "stamps.json";
/// The name a request is made on, in the member's space
pub const INBOX: &str = "people/in";
/// The passes that may write, one public key after another
pub const PASSES: &str = "people/passes";
/// One name a link: `people/links/<its public key>`, holding until when
pub const LINKS: &str = "people/links/";
// asks whose stamp is not checked yet
const NEW: &str = "people/new/";

/// Asks waiting in one inbox. More are refused; answers never are
pub const MOST_ASKS: usize = 200;
/// Items waiting that one pass wrote
pub const MOST_A_PASS: usize = 8;
/// Asks with an unchecked stamp on the whole box: ten checks' worth
pub const MOST_UNCHECKED: usize = 10 * al::BATCH;
/// Stamps are checked at most this often, and an ask whose stamp could not be
/// checked for a day is dropped
pub const EVERY: u64 = 60;
/// A key that could not be read is asked for again after this long
const KEY_EVERY: u64 = 60 * 60;
const UNCHECKED_LIFE: u64 = 24 * 60 * 60;

// a request's `a` that asks what waits here from its own key
const HOLDS: u64 = 2;

/// By which door an item came
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Door {
    Stamp = 1,
    Pass = 2,
    Link = 3,
}

impl Door {
    fn letter(self) -> char {
        match self {
            Door::Stamp => 'a',
            Door::Pass => 'p',
            Door::Link => 'l',
        }
    }
}

/// An item's name in the inbox: `<door>.<key it was written with>.<which>.<when>`.
/// `which` is 0 for an ask and 1 for what replaced it, so a reader that has
/// seen a name need not read it again
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub door: Door,
    pub from: String,
    pub which: String,
    pub at: u64,
}

impl Named {
    pub fn parse(name: &str) -> Option<Named> {
        let name = name.rsplit('/').next()?;
        let p: Vec<&str> = name.split('.').collect();
        let [door, from, which, at] = p[..] else { return None };
        let door = match door {
            "a" => Door::Stamp,
            "p" => Door::Pass,
            "l" => Door::Link,
            _ => return None,
        };
        (from.len() == 64).then_some(())?;
        Some(Named { door, from: from.into(), which: which.into(), at: at.parse().ok()? })
    }

    pub fn file(&self) -> String {
        format!("{}.{}.{}.{}", self.door.letter(), self.from, self.which, self.at)
    }
}

/// What a request carries: the door, its stamp when it has one, the item
pub fn body(door: Door, stamp: Option<&str>, sealed: &[u8]) -> Vec<u8> {
    let stamp = stamp.unwrap_or("").as_bytes();
    let mut b = vec![door as u8];
    b.extend_from_slice(&(stamp.len() as u16).to_be_bytes());
    b.extend_from_slice(stamp);
    b.extend_from_slice(sealed);
    b
}

fn parts(b: &[u8]) -> Option<(Door, &str, &[u8])> {
    let door = match b.first()? {
        1 => Door::Stamp,
        2 => Door::Pass,
        3 => Door::Link,
        _ => return None,
    };
    let n = u16::from_be_bytes(b.get(1..3)?.try_into().ok()?) as usize;
    let stamp = std::str::from_utf8(b.get(3..3 + n)?).ok()?;
    let sealed = b.get(3 + n..)?;
    (sealed.len() == SEALED && (door == Door::Stamp || n == 0)).then_some((door, stamp, sealed))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Unchecked {
    owner: String,
    from: String,
    token: String,
    at: u64,
    // replaced already
    again: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    unchecked: Vec<Unchecked>,
    // every stamp taken here whose month still counts
    held: BTreeSet<String>,
    // the month's key as the Worker gave it first (allowance.rs, learn_key)
    keys: BTreeMap<u32, String>,
    // the last check, and how many in a row brought no good stamp
    last: u64,
    vain: u32,
    // when the month's key was last asked for
    key_asked: u64,
}

pub struct Inboxes {
    path: PathBuf,
    store: Arc<DirStore>,
    state: Mutex<State>,
    feed: OnceLock<Arc<commonty_feed::Hub>>,
}

// it can never be written
fn gone(why: &str) -> Answer {
    Answer::status(Status::NotFound, why)
}
// it may be later, or at another box
fn later(why: &str) -> Answer {
    Answer::status(Status::Refused, why)
}

/// A box that has no such pass or link. Its list may be older than the key: the
/// member's device gives each box the new one when it reaches it. So this ends
/// nothing, and what ends by itself says so when its time is over
const UNKNOWN: &str = "this key is not known here";
fn unknown() -> Answer {
    later(UNKNOWN)
}

// their inbox may be on boxes the sender does not know: never "for good"
fn elsewhere() -> Answer {
    later("no inbox of theirs is here")
}

impl Inboxes {
    /// `dir`: the box's state directory; `store`: its first disk's. A state
    /// that cannot be read is an error: taken for none, a stamp used here
    /// would be good again
    pub fn at(dir: &Path, store: Arc<DirStore>) -> Result<Inboxes, String> {
        let path = dir.join(FILE);
        let state = match kept::read(&path).map_err(|e| e.to_string())? {
            Some(b) => serde_json::from_slice(&b).map_err(|e| format!("{FILE}: {e}"))?,
            None => State::default(),
        };
        Ok(Inboxes { path, store, state: Mutex::new(state), feed: OnceLock::new() })
    }

    /// The feed the owner's devices follow; set once
    pub fn set_feed(&self, hub: Arc<commonty_feed::Hub>) {
        let _ = self.feed.set(hub);
    }

    fn save(&self, s: &State) -> Result<(), String> {
        let text = serde_json::to_vec(s).map_err(|e| e.to_string())?;
        kept::write(&self.path, &text).map_err(|e| e.to_string())
    }

    pub fn answer(&self, owner: &Key, req: &Request, t: u64) -> Answer {
        if req.a == 1 {
            return match self.month_key(al::month_of(t)) {
                Some(k) => Answer::ok(k.to_vec()),
                None => later("this box has not read this month's key yet"),
            };
        }
        if req.a == HOLDS {
            return self.holds(owner, &hex(&req.from), t).map_or_else(|e| Answer::status(Status::Failed, &e), Answer::ok);
        }
        let Some((door, stamp, sealed)) = parts(&req.body) else {
            return Answer::status(Status::Bad, "not an item for an inbox");
        };
        // one at a time: what is looked at is what is written beside
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let r = match door {
            Door::Stamp => self.ask(&mut s, owner, &hex(&req.from), stamp, sealed, t),
            Door::Pass => self.by_pass(owner, &req.from, sealed, t),
            Door::Link => self.by_link(owner, &hex(&req.from), sealed, t),
        };
        r.unwrap_or_else(|e| Answer::status(Status::Failed, &e))
    }

    // what is in an inbox, without what is past its time
    fn inside(&self, owner: &Key, t: u64) -> Result<Vec<Named>, String> {
        let dir = format!("{}{INBOX}/", owner_prefix(owner));
        let mut out = vec![];
        for name in self.store.list(&dir).map_err(|e| e.to_string())? {
            match Named::parse(&name) {
                Some(n) if t < n.at.saturating_add(ASK_LIFE) => out.push(n),
                _ => {
                    let _ = self.store.delete(&name);
                }
            }
        }
        Ok(out)
    }

    fn put(&self, owner: &Key, n: &Named, sealed: &[u8]) -> Result<Answer, String> {
        let name = format!("{}{INBOX}/{}", owner_prefix(owner), n.file());
        self.store.put(&name, sealed).map_err(|e| e.to_string())?;
        if let Some(f) = self.feed.get() {
            f.stored(&name, sealed);
        }
        Ok(Answer::ok(vec![]))
    }

    fn get(&self, owner: &Key, n: &Named) -> Option<Vec<u8>> {
        self.store.get(&format!("{}{INBOX}/{}", owner_prefix(owner), n.file())).ok()
    }

    // what waits here that the key `from` wrote, as hashes: told to that key only
    fn holds(&self, owner: &Key, from: &str, t: u64) -> Result<Vec<u8>, String> {
        let _one = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let inside = self.inside(owner, t)?;
        let mut items: Vec<Vec<u8>> = inside.iter().filter(|n| n.from == from).filter_map(|n| self.get(owner, n)).collect();
        items.extend(self.store.get(&format!("{}{NEW}{from}", owner_prefix(owner))));
        Ok(items.iter().flat_map(|i| *blake3::hash(i).as_bytes()).collect())
    }

    fn ask(&self, s: &mut State, owner: &Key, from: &str, stamp: &str, sealed: &[u8], t: u64) -> Result<Answer, String> {
        let inside = self.inside(owner, t)?;
        let new = |from: &str| format!("{}{NEW}{from}", owner_prefix(owner));
        let me = hex(owner);
        // the same key again: the same item sent twice, or the one change
        if let Some(n) = inside.iter().find(|n| n.door == Door::Stamp && n.from == from) {
            if self.get(owner, n).as_deref() == Some(sealed) {
                return Ok(Answer::ok(vec![]));
            }
            if n.which != "0" {
                return Ok(gone("changed already"));
            }
            let r = self.put(owner, &Named { which: "1".into(), ..n.clone() }, sealed)?;
            let _ = self.store.delete(&format!("{}{INBOX}/{}", owner_prefix(owner), n.file()));
            return Ok(r);
        }
        if let Some(u) = s.unchecked.iter_mut().find(|u| u.owner == me && u.from == from) {
            let held = self.store.get(&new(from)).ok();
            if held.as_deref() == Some(sealed) {
                return Ok(Answer::ok(vec![]));
            }
            if u.again {
                return Ok(gone("changed already"));
            }
            // not there: the box stopped between noting the stamp and this
            u.again = held.is_some();
            self.store.put(&new(from), sealed).map_err(|e| e.to_string())?;
            self.save(s)?;
            return Ok(Answer::ok(vec![]));
        }
        let Some(token) = Token::parse(stamp).filter(|k| al::accepted(k.month, t)) else {
            return Ok(gone("no such ask here, and no stamp of this month"));
        };
        let token = token.to_string();
        if s.held.contains(&token) {
            return Ok(gone("this stamp was used"));
        }
        let waiting = inside.iter().filter(|n| n.door == Door::Stamp).count() + s.unchecked.iter().filter(|u| u.owner == me).count();
        if waiting >= MOST_ASKS || s.unchecked.len() >= MOST_UNCHECKED {
            return Ok(later("too many asks are waiting: try again later"));
        }
        // noted before it is written, so a stamp taken is never taken again
        s.held.insert(token.clone());
        s.unchecked.push(Unchecked { owner: me, from: from.into(), token: token.clone(), at: t, again: false });
        let done = self.save(s).and_then(|_| self.store.put(&new(from), sealed).map_err(|e| e.to_string()));
        if let Err(e) = done {
            s.unchecked.pop();
            s.held.remove(&token);
            let _ = self.save(s);
            return Err(e);
        }
        Ok(Answer::ok(vec![]))
    }

    // who may write to this member, as their device put it here; none while no
    // device of theirs keeps an inbox on this box
    fn list(&self, owner: &Key) -> Result<Option<Vec<u8>>, String> {
        match self.store.get(&format!("{}{PASSES}", owner_prefix(owner))) {
            Ok(l) => Ok(Some(l)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn by_pass(&self, owner: &Key, from: &Key, sealed: &[u8], t: u64) -> Result<Answer, String> {
        let Some(list) = self.list(owner)? else { return Ok(elsewhere()) };
        if list.len() > PADS[PADS.len() - 1] * 32 || !list.chunks_exact(32).any(|k| k == from) {
            return Ok(unknown());
        }
        let from = hex(from);
        let which = hex(&blake3::hash(sealed).as_bytes()[..16]);
        let inside = self.inside(owner, t)?;
        let mine: Vec<&Named> = inside.iter().filter(|n| n.door == Door::Pass && n.from == from).collect();
        if mine.iter().any(|n| n.which == which) {
            return Ok(Answer::ok(vec![]));
        }
        if mine.len() >= MOST_A_PASS {
            return Ok(later("too much is waiting from you"));
        }
        self.put(owner, &Named { door: Door::Pass, from, which, at: t }, sealed)
    }

    fn by_link(&self, owner: &Key, from: &str, sealed: &[u8], t: u64) -> Result<Answer, String> {
        let slot = format!("{}{LINKS}{from}", owner_prefix(owner));
        if let Some(n) = self.inside(owner, t)?.iter().find(|n| n.door == Door::Link && n.from == from) {
            // answered: the same answer sent again, or somebody else's
            let same = self.get(owner, n).as_deref() == Some(sealed);
            let _ = self.store.delete(&slot);
            return Ok(if same { Answer::ok(vec![]) } else { gone("this link was used") });
        }
        let until = self.store.get(&slot).ok().and_then(|b| b.try_into().ok()).map(u64::from_be_bytes);
        if until.is_none() && self.list(owner)?.is_none() {
            return Ok(elsewhere());
        }
        let Some(until) = until else { return Ok(unknown()) };
        if t >= until {
            return Ok(gone("this link is old"));
        }
        let r = self.put(owner, &Named { door: Door::Link, from: from.into(), which: "0".into(), at: t }, sealed)?;
        let _ = self.store.delete(&slot);
        Ok(r)
    }

    /// The key this month's stamps are made under, as this box read it
    pub fn month_key(&self, month: u32) -> Option<Key> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut k = [0; 32];
        hex::decode_to_slice(s.keys.get(&month)?, &mut k).ok()?;
        Some(k)
    }

    /// Kept as first read: another for the same month is refused, since a
    /// Worker with a key for each could tell stamps apart
    pub fn take_key(&self, month: u32, key: Key, t: u64) -> Result<(), String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match s.keys.get(&month) {
            Some(k) if *k == hex(&key) => return Ok(()),
            Some(_) => return Err("the users Worker gave another stamp key for this month than before".into()),
            None => s.keys.insert(month, hex(&key)),
        };
        s.keys.retain(|m, _| al::accepted(*m, t) || *m == al::month_of(t));
        self.save(&s)
    }

    /// The month's key read and the stamps waiting checked, when due
    pub fn check_due(&self, users: &str, key: &SigningKey, entry: &dyn Fn() -> Option<BoxEntry>) -> Result<(), String> {
        let t = now();
        let month = al::month_of(t);
        if self.month_key(month).is_none() {
            if !self.may_ask_key(t) {
                return Ok(());
            }
            self.take_key(month, fetch_key(&STAMP, users, month)?, t)?;
        }
        if !self.due(t) {
            return Ok(());
        }
        let entry = entry().ok_or("this box is not in the signed list yet")?;
        self.check_with(t, key, &entry, &mut |b| post_check(&STAMP, users, &b))
    }

    // whether to ask for the month's key now; noted as asked
    pub fn may_ask_key(&self, t: u64) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if t.saturating_sub(s.key_asked) < KEY_EVERY {
            return false;
        }
        s.key_asked = t;
        self.save(&s).is_ok()
    }

    fn due(&self, t: u64) -> bool {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // a Worker that fails is asked less and less, down to every half hour;
        // so is one that only finds forged stamps, or a stranger could spend
        // the Worker's requests with them
        !s.unchecked.is_empty() && t.saturating_sub(s.last) >= EVERY << s.vain.min(5)
    }

    /// One batch checked through `send`: what is good goes into its inbox,
    /// what is not goes away. The state is not held while the Worker answers
    pub fn check_with(&self, t: u64, key: &SigningKey, entry: &BoxEntry, send: &mut dyn FnMut(Vec<u8>) -> Result<(u16, String), String>) -> Result<(), String> {
        if !self.due(t) {
            return Ok(());
        }
        let real: Vec<(String, String)> = {
            let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            s.unchecked.iter().take(al::BATCH).map(|u| (u.token.clone(), u.token.clone())).collect()
        };
        let (entries, at) = padded(real, al::month_of(t));
        let got = verdicts(&STAMP, t, key, entry, &entries, send);
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.last = t;
        s.held.retain(|x| Token::parse(x).is_some_and(|k| al::accepted(k.month, t)));
        let verdict: BTreeMap<&String, bool> = match &got {
            Ok(v) => {
                at.iter().map(|(p, token)| (token, v[*p])).collect()
            }
            Err(_) => BTreeMap::new(),
        };
        s.vain = if verdict.values().any(|good| *good) { 0 } else { s.vain.saturating_add(1) };
        let mut left = vec![];
        for u in std::mem::take(&mut s.unchecked) {
            let good = verdict.get(&u.token).copied();
            if good.is_none() && t < u.at.saturating_add(UNCHECKED_LIFE) {
                left.push(u);
                continue;
            }
            if good == Some(true) && self.admit(&u).is_err() {
                // the disk did not take it: the same box is told again that
                // the stamp is good
                left.push(u);
                continue;
            }
            if let Some(o) = crate::wire::unhex32(&u.owner) {
                let _ = self.store.delete(&format!("{}{NEW}{}", owner_prefix(&o), u.from));
            }
        }
        s.unchecked = left;
        self.save(&s)?;
        got.map(|_| ())
    }

    fn admit(&self, u: &Unchecked) -> Result<(), String> {
        let owner = crate::wire::unhex32(&u.owner).ok_or("not an owner")?;
        // gone from the disk: nothing to put in
        let sealed = match self.store.get(&format!("{}{NEW}{}", owner_prefix(&owner), u.from)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.to_string()),
        };
        let which = if u.again { "1" } else { "0" };
        self.put(&owner, &Named { door: Door::Stamp, from: u.from.clone(), which: which.into(), at: u.at }, &sealed).map(|_| ())
    }
}

/// What became of an item sent
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Left {
    /// a box has it
    Taken,
    /// a box refused it for good, and none may take it later
    Gone,
    /// every box answered, and none knows this key: one may yet
    Unknown,
    /// not now, and why: sent again later
    Later(String),
}

// The ways to a box that show no device first; the Cloudflare relay never
fn call(b: &Reached, link: Option<&Arc<crate::link::Link>>, by: &SigningKey, owner: &Key, a: u64, body: Vec<u8>) -> Result<Answer, String> {
    use crate::remote::{RemoteStore, Route};
    let mut routes: Vec<Route> = b.routes.iter().filter(|r| !matches!(r, Route::Relay(_))).cloned().collect();
    routes.sort_by_key(|r| !matches!(r, Route::Direct(_)));
    if routes.is_empty() {
        return Err("no way to it but the Cloudflare relay".into());
    }
    let mut store = RemoteStore::new(b.key, Arc::new(by.clone()), routes);
    if let Some(l) = link {
        store = store.with_link(l.clone());
    }
    store.call(Op::People, &format!("{}{INBOX}", owner_prefix(owner)), a, 0, body).map_err(|e| e.to_string())
}

/// Leave an item in `owner`'s inbox, at the first box that takes it. `by`: the
/// one-off key, the pass or the link's key, never a device's
pub fn leave(boxes: &[Reached], link: Option<&Arc<crate::link::Link>>, by: &SigningKey, owner: &Key, body: &[u8]) -> Left {
    let (mut why, mut refused, mut unknown) = (None, false, false);
    for b in boxes {
        match call(b, link, by, owner, 0, body.to_vec()) {
            Ok(a) if a.status == Status::Ok => return Left::Taken,
            Ok(a) if a.status == Status::NotFound => refused = true,
            Ok(a) if a.body == UNKNOWN.as_bytes() => unknown = true,
            Ok(a) => why = Some(String::from_utf8_lossy(&a.body).into_owned()),
            Err(e) => why = Some(e),
        }
    }
    match why {
        Some(w) => Left::Later(w),
        None if refused => Left::Gone,
        None if unknown => Left::Unknown,
        None => Left::Later("no box to leave it at".into()),
    }
}

/// The same where a box may have something from `by` already, and its answer been
/// lost: the boxes are asked first. `had` are the hashes of this item as it was or
/// is: sealed anew it is another to that box, "used" or "changed already", so one
/// that has it is enough. What changes an ask (`change`) goes to every box that has
/// one, since the stamp counts at one of them alone. A box that does not say is left
/// out this time
pub fn leave_again(boxes: &[Reached], link: Option<&Arc<crate::link::Link>>, by: &SigningKey, owner: &Key, body: &[u8], had: &BTreeSet<Key>, change: bool) -> Left {
    let (mut free, mut others, mut there, mut silent) = (vec![], vec![], false, false);
    for b in boxes {
        match call(b, link, by, owner, HOLDS, vec![]) {
            Ok(a) if a.status == Status::Ok => {
                let box_ = Reached { key: b.key, routes: b.routes.clone() };
                if a.body.chunks_exact(32).any(|h| Key::try_from(h).is_ok_and(|h| had.contains(&h))) {
                    there = true;
                } else if change && !a.body.is_empty() {
                    others.push(box_);
                } else {
                    free.push(box_);
                }
            }
            _ => silent = true,
        }
    }
    // changed there before is changed for good
    let changed: Vec<Left> = others.iter().map(|b| leave(std::slice::from_ref(b), link, by, owner, body)).collect();
    if let Some(l) = changed.iter().find(|l| matches!(l, Left::Later(_))) {
        return l.clone();
    }
    if there || changed.contains(&Left::Taken) {
        return Left::Taken;
    }
    // another device's change came first everywhere, and no box is left to try
    if free.is_empty() && !silent && !changed.is_empty() {
        return Left::Gone;
    }
    match leave(&free, link, by, owner, body) {
        Left::Gone | Left::Unknown if silent => Left::Later("a box did not say whether it has this already".into()),
        l => l,
    }
}

/// The key this month's stamps are made under, as a box read it
/// (`Wallet::refill`'s witness)
pub fn stamp_key(boxes: &[Reached], link: Option<&Arc<crate::link::Link>>, by: &SigningKey, owner: &Key) -> Option<Key> {
    boxes.iter().find_map(|b| {
        let a = call(b, link, by, owner, 1, vec![]).ok().filter(|a| a.status == Status::Ok)?;
        a.body.try_into().ok()
    })
}
