//! What a locked phone may put down at this box (docs/design/add-key.md). The
//! rule itself is `commonty_storage::adder`; here it is asked with what the
//! box holds: the account's newest link, the grants in its space, and how much
//! lies under its drops.
use crate::wire::{Answer, Key, Op, Request, Status};
use commonty_storage::account::{Account, ACCOUNT, ACCOUNT_HEAD};
use commonty_storage::adder::{self, Grant, Put, Room, ADDERS, DROPS};
use commonty_storage::boxes::{owner_prefix, says_absent, DirStore, PieceStore};
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};

/// Said to an adder whose part does not fit: it keeps the photo and goes on
/// once a device has taken in what waits
pub const NO_ROOM: &str = "no room for more uploads now";
/// Said of a part that is there already, and to "is this part whole"
pub const HELD: &[u8] = b"held";

// one owner's space, as read from the disk at first use
struct Space {
    grants: HashMap<Key, Grant>,
    // bytes and parts under each add key's drop
    held: HashMap<Key, (u64, u64)>,
    account: Option<Arc<Account>>,
}

pub struct Adders {
    store: Arc<DirStore>,
    spaces: Mutex<HashMap<Key, Arc<Mutex<Space>>>>,
    // tests: the disk's free and total bytes instead of the machine's own
    disk: Option<(u64, u64)>,
}

fn name_of(owner: &Key, key: &Key) -> String {
    format!("{}{ADDERS}/{}", owner_prefix(owner), hex::encode(key))
}

// none for a value that is not there; an error for a disk that did not say
fn got(r: io::Result<Vec<u8>>) -> io::Result<Option<Vec<u8>>> {
    match r {
        Ok(b) => Ok(Some(b)),
        Err(e) if says_absent(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

fn failed(e: io::Error) -> Answer {
    Answer::status(Status::Failed, &e.to_string())
}

impl Space {
    fn read(store: &DirStore, owner: &Key) -> io::Result<Space> {
        let prefix = owner_prefix(owner);
        let mut s = Space { grants: HashMap::new(), held: HashMap::new(), account: None };
        for n in store.list(&format!("{prefix}{ADDERS}/"))? {
            if let Some(g) = got(store.get(&n))?.and_then(|b| Grant::open(&b).ok()).filter(|g| n == name_of(owner, &g.adder)) {
                s.grants.insert(g.adder, g);
            }
        }
        for (n, len) in store.sizes(&format!("{prefix}{DROPS}/"))? {
            // what is not a drop's part counts against nobody's key, and
            // against the whole all the same
            let key = adder::drop_parts(&n[prefix.len()..]).map_or([0; 32], |(k, _, _)| k);
            let h = s.held.entry(key).or_default();
            *h = (h.0.saturating_add(len), h.1 + 1);
        }
        Ok(s)
    }

    // the account as the box holds it now. Its head is read each time, so a
    // link that came since is never missed; a chain that is not the one the
    // head names is nobody's word
    fn account(&mut self, store: &DirStore, owner: &Key) -> Option<Arc<Account>> {
        let prefix = owner_prefix(owner);
        let head = got(store.get(&format!("{prefix}{ACCOUNT_HEAD}"))).ok()??;
        if let Some(a) = self.account.as_ref().filter(|a| a.is_head(&head)) {
            return Some(a.clone());
        }
        self.account = None;
        let a = Account::decode(&got(store.get(&format!("{prefix}{ACCOUNT}"))).ok()??).ok()?;
        if a.owner != *owner || !a.is_head(&head) || !a.valid() {
            return None;
        }
        self.account = Some(Arc::new(a));
        self.account.clone()
    }

    fn highest(&self, device: &Key) -> Option<&Grant> {
        self.grants.values().filter(|g| g.device == *device).max_by_key(|g| g.number)
    }

    fn stands(&self, key: &Key, account: &Account, now: u64) -> Option<&Grant> {
        let g = self.grants.get(key)?;
        let highest = self.highest(&g.device).map_or(0, |h| h.number);
        // the member's standing was asked before: this box serves the owner
        adder::stands(g, key, account, true, highest, now).ok().map(|_| g)
    }
}

impl Adders {
    pub fn new(store: Arc<DirStore>) -> Adders {
        Adders { store, spaces: Mutex::new(HashMap::new()), disk: None }
    }

    pub(crate) fn on_a_disk_of(&mut self, free: u64, total: u64) {
        self.disk = Some((free, total));
    }

    fn space(&self, owner: &Key) -> io::Result<Arc<Mutex<Space>>> {
        if let Some(s) = self.spaces.lock().unwrap_or_else(|e| e.into_inner()).get(owner) {
            return Ok(s.clone());
        }
        // read with nothing held: the other owners do not wait for it
        let read = Space::read(&self.store, owner)?;
        let mut all = self.spaces.lock().unwrap_or_else(|e| e.into_inner());
        Ok(all.entry(*owner).or_insert_with(|| Arc::new(Mutex::new(read))).clone())
    }

    /// Whether `key` is an adder of this owner's space now. The caller has
    /// asked that the box serves the owner.
    pub fn stands(&self, owner: &Key, key: &Key, now: u64) -> bool {
        // most keys have no grant: nothing is read or kept for them
        if !self.store.exists(&name_of(owner, key)).unwrap_or(false) {
            return false;
        }
        let Ok(space) = self.space(owner) else { return false };
        let mut s = space.lock().unwrap_or_else(|e| e.into_inner());
        let Some(a) = s.account(&self.store, owner) else { return false };
        s.stands(key, &a, now).is_some()
    }

    /// An adder's request, for a name of its own drop: a part put down, or
    /// asked about. Its standing is looked at again here, under the lock the
    /// writing is done with.
    pub fn answer(&self, owner: &Key, req: &Request, now: u64) -> Answer {
        let space = match self.space(owner) {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let mut s = space.lock().unwrap_or_else(|e| e.into_inner());
        let Some(a) = s.account(&self.store, owner) else {
            return Answer::status(Status::Refused, "not a key this box knows");
        };
        let Some(g) = s.stands(&req.from, &a, now).cloned() else {
            return Answer::status(Status::Refused, "not a key this box knows");
        };
        let there = match got(self.store.get(&req.name)) {
            Ok(b) => b,
            Err(e) => return failed(e),
        };
        if req.op == Op::Exists {
            // is it whole: its length in `a`, its hash as the body
            let whole = there.is_some_and(|b| b.len() as u64 == req.a && blake3::hash(&b).as_bytes()[..] == req.body[..]);
            return Answer::ok(vec![whole as u8]);
        }
        let len = req.body.len() as u64;
        let mine = s.held.get(&req.from).copied().unwrap_or_default();
        let half = s.grants.keys().filter_map(|k| s.stands(k, &a, now)).map(|g| g.half).min().unwrap_or(0);
        let (free, total) = match self.disk.map_or_else(|| self.store.space(), Ok) {
            Ok(v) => v,
            Err(e) => return failed(e),
        };
        let room = Room {
            mine: mine.0,
            mine_parts: mine.1,
            drops: s.held.values().fold(0u64, |n, h| n.saturating_add(h.0)),
            half,
            used: total.saturating_sub(free),
            total,
        };
        let same = there.map(|b| b == req.body);
        match adder::put(same, adder::fits(&g, &room, len)) {
            Put::Held => Answer::ok(HELD.to_vec()),
            Put::Refuse if same.is_some() => Answer::status(Status::Refused, "an upload's part is never changed"),
            Put::Refuse => Answer::status(Status::Refused, NO_ROOM),
            Put::Take => match self.store.put(&req.name, &req.body) {
                Ok(()) => {
                    s.held.insert(req.from, (mine.0 + len, mine.1 + 1));
                    Answer::ok(vec![])
                }
                // it may be there all the same: counted anew at the next
                Err(e) => {
                    drop(s);
                    self.forget(owner);
                    failed(e)
                }
            },
        }
    }

    /// An owner's device writes or deletes under `adders/` or `drops/`; none
    /// for any other name
    pub fn owners(&self, owner: &Key, inner: &str, req: &Request) -> Option<Answer> {
        let under = |dir: &str| inner.split('/').next() == Some(dir);
        if !matches!(req.op, Op::Put | Op::Delete) || !(under(ADDERS) || under(DROPS)) {
            return None;
        }
        Some(self.owners_now(owner, inner, req, under(ADDERS)))
    }

    fn owners_now(&self, owner: &Key, inner: &str, req: &Request, grant: bool) -> Answer {
        let space = match self.space(owner) {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let mut s = space.lock().unwrap_or_else(|e| e.into_inner());
        if !grant {
            if req.op == Op::Put {
                return Answer::status(Status::Refused, "an upload is put down by its add key only");
            }
            let len = match self.store.sizes(&req.name) {
                Ok(all) => all.first().map(|(_, n)| *n),
                Err(e) => return failed(e),
            };
            return match self.store.delete(&req.name) {
                Ok(()) => {
                    let key = adder::drop_parts(inner).map_or([0; 32], |(k, _, _)| k);
                    if let (Some(len), Some(h)) = (len, s.held.get_mut(&key)) {
                        *h = (h.0.saturating_sub(len), h.1.saturating_sub(1));
                    }
                    Answer::ok(vec![])
                }
                Err(e) if says_absent(&e) => Answer::status(Status::NotFound, "no such blob"),
                Err(e) => failed(e),
            };
        }
        let listed = |s: &mut Space, d: &Key| s.account(&self.store, owner).is_some_and(|a| a.member(d).is_some());
        if req.op == Op::Delete {
            let Some(g) = s.grants.values().find(|g| name_of(owner, &g.adder) == req.name).cloned() else {
                return Answer::status(Status::NotFound, "no such grant");
            };
            // the newest says that the ones before it are over
            if s.highest(&g.device) == Some(&g) && listed(&mut s, &g.device) {
                return Answer::status(Status::Refused, "a device's newest grant is replaced by a newer one only");
            }
            return match self.store.delete(&req.name) {
                Ok(()) => {
                    s.grants.remove(&g.adder);
                    Answer::ok(vec![])
                }
                Err(e) => failed(e),
            };
        }
        let Some(g) = Grant::open(&req.body).ok().filter(|g| g.owner == *owner && name_of(owner, &g.adder) == req.name) else {
            return Answer::status(Status::Bad, "not a grant of this account's under its own name");
        };
        if !listed(&mut s, &g.device) {
            return Answer::status(Status::Refused, "not signed by a device of the account");
        }
        match adder::takes(s.highest(&g.device), &g) {
            Put::Held => Answer::ok(HELD.to_vec()),
            Put::Refuse => Answer::status(Status::Refused, "not newer than the device's grant here"),
            Put::Take => match self.store.put(&req.name, &req.body) {
                Ok(()) => {
                    s.grants.insert(g.adder, g);
                    Answer::ok(vec![])
                }
                Err(e) => {
                    drop(s);
                    self.forget(owner);
                    failed(e)
                }
            },
        }
    }

    // read from the disk again at the next request
    fn forget(&self, owner: &Key) {
        self.spaces.lock().unwrap_or_else(|e| e.into_inner()).remove(owner);
    }
}
