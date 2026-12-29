//! What a box answers someone who opens a link. It knows a link by its id,
//! serves sealed bytes only, and only while the users Worker said, at most
//! [`FRESH`] seconds ago, that the index it holds is the member's current one.
//!
//! The Worker is asked about every member with links here in one question, at
//! most once in [`ASK`] seconds however many people read, and never while
//! nobody does.
//!
//! `now` is this box's own steady clock in seconds. End dates go by the
//! Worker's time, so a box whose clock is wrong keeps them too.

use crate::inbox::{Inbox, Room, Took};
use crate::index::{digest, Entry, Index, Parts};
use crate::link::{locks, Key};
use crate::opens::Opens;
use commonty_buckets::public::Chunk;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// An answer of the Worker older than this serves nothing.
pub const FRESH: u64 = 10;
/// The Worker is asked again once its answer is this old, and not before.
pub const ASK: u64 = 8;
/// Members in one question to the Worker.
pub const GROUP: usize = 100;
/// Members whose links one box serves.
pub const MOST_ACCOUNTS: usize = 1_000;

/// Sealed bytes one request may have: the page asks for more by asking again.
pub const MOST_BYTES: u64 = 4 << 20;
/// Requests one address may make in a window, and the window.
pub const WINDOW: u64 = 10;
pub const WINDOW_REQUESTS: u32 = 400;
/// Links that are not there one address may ask for in an hour.
pub const MISSES: u32 = 300;
/// Wrong passwords for one link in an hour, whoever tries.
pub const WRONG: u32 = 20;
/// Answers under way at once: in all, for one link, to one address.
pub const SEATS: usize = 64;
pub const LINK_SEATS: usize = 32;
pub const ADDRESS_SEATS: usize = 8;
/// Bytes a day for one link, and for all of one member's.
pub const LINK_DAY: u64 = 100 << 30;
pub const ACCOUNT_DAY: u64 = 200 << 30;

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
/// Addresses counted at once; past it the counts start again.
const ADDRESSES: usize = 16_384;
/// Addresses remembered to have given a link's password.
const KNOWN: usize = 1_000;
/// Parts kept in memory.
const PARTS_KEPT: u64 = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub number: u64,
    pub digest: Key,
    /// False: the member has no links.
    pub public: bool,
}

/// The users Worker, as a box asks it.
pub trait Worker: Send + Sync {
    /// Which index of each of these members holds now, in the same order, and
    /// the Worker's time. None: it did not answer, or not as itself. Someone
    /// who is no member now has no order.
    fn orders(&self, accounts: &[Key]) -> Option<(Vec<Option<Order>>, u64)>;
}

#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    /// The link's: whose it is, the door knows from the indexes it holds.
    pub id: Key,
    /// None: the list.
    pub pack: Option<u32>,
    pub from: u64,
    pub to: u64,
    pub proof: Option<&'a Key>,
    /// The number a browser made up for its opening of a link that opens so
    /// many times.
    pub opening: Option<&'a Key>,
    /// Counted in memory only, never kept.
    pub address: IpAddr,
}

#[derive(Debug)]
pub enum Answer {
    /// Never made, ended, past its end, or no such bytes: all alike.
    Nothing,
    /// A password is asked for, and this is not it.
    Password,
    /// Not now: ask again after so many seconds.
    Later(u64),
    Bytes(Box<Given>),
}

/// Someone who adds a file through a link.
#[derive(Clone, Copy, Debug)]
pub struct Adding<'a> {
    pub id: Key,
    pub proof: Option<&'a Key>,
    pub address: IpAddr,
}

/// Leave to add one piece: hold it until the piece is taken.
#[derive(Debug)]
pub struct Leave {
    account: Key,
    link: Key,
    seat: Seat,
}

/// What to send, and the place it is sent from.
#[derive(Debug)]
pub struct Given {
    /// The member whose link it is.
    pub account: Key,
    /// Each chunk and the part of it to send.
    pub chunks: Vec<(Chunk, u64, u64)>,
    /// How long the whole pack is.
    pub length: u64,
    /// Given up when dropped: hold it until the last byte is sent.
    pub seat: Seat,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not an index or parts this box may hold.
    Malformed,
    /// As old as the one held, or older.
    Old,
    /// No index held names these parts.
    Unknown,
    /// The box serves as many members as it can.
    Full,
    /// The box's own disk.
    Disk,
}

#[derive(Clone)]
struct Held {
    index: Arc<Index>,
    digest: Key,
}

#[derive(Default)]
struct Member {
    current: Option<Held>,
    /// Sent ahead of its order, so that nothing stops while it changes.
    next: Option<Held>,
    /// Whether the Worker's last answer was that `current` holds.
    holds: bool,
}

#[derive(Default)]
struct Members {
    all: HashMap<Key, Member>,
    /// Whose each link is.
    ids: HashMap<Key, Key>,
    /// Of the ids that more than one member names: who sent it first. Kept.
    taken: BTreeMap<Key, Key>,
    /// When the Worker last answered, here and by its own clock.
    answered: Option<(u64, u64)>,
    tried: Option<u64>,
    /// Parts read, their length and when they were last asked for.
    parts: HashMap<String, (Arc<Parts>, u64, u64)>,
    used: u64,
}

#[derive(Default, Debug)]
struct Counts {
    window: u64,
    requests: HashMap<IpAddr, u32>,
    hour: u64,
    misses: HashMap<IpAddr, u32>,
    wrong: HashMap<Key, u32>,
    known: HashMap<Key, HashSet<IpAddr>>,
    day: u64,
    links: HashMap<Key, u64>,
    accounts: HashMap<Key, u64>,
}

#[derive(Default, Debug)]
struct Seats {
    all: usize,
    links: HashMap<Key, usize>,
    addresses: HashMap<IpAddr, usize>,
}

/// One answer under way.
#[derive(Debug)]
pub struct Seat {
    seats: Arc<Mutex<Seats>>,
    counts: Arc<Mutex<Counts>>,
    link: Key,
    account: Key,
    address: IpAddr,
    /// Bytes set aside of the day's, and not sent yet.
    unsent: u64,
    day: u64,
}

impl Seat {
    /// So many bytes went out. What is not said here by the end is given back
    /// to the day's limits: they count what was sent, not what was asked for.
    pub fn sent(&mut self, bytes: u64) {
        self.unsent = self.unsent.saturating_sub(bytes);
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        fn less<K: std::hash::Hash + Eq>(of: &mut HashMap<K, usize>, key: &K) {
            if let Some(n) = of.get_mut(key) {
                *n -= 1;
                if *n == 0 {
                    of.remove(key);
                }
            }
        }
        {
            let mut seats = lock(&self.seats);
            seats.all -= 1;
            less(&mut seats.links, &self.link);
            less(&mut seats.addresses, &self.address);
        }
        let mut c = lock(&self.counts);
        if c.day == self.day {
            let c = &mut *c;
            for (of, key) in [(&mut c.links, &self.link), (&mut c.accounts, &self.account)] {
                if let Some(n) = of.get_mut(key) {
                    *n = n.saturating_sub(self.unsent);
                }
            }
        }
    }
}

pub struct Door {
    worker: Box<dyn Worker>,
    dir: PathBuf,
    members: Mutex<Members>,
    /// Held while the Worker is asked: one question at a time.
    asking: Mutex<()>,
    counts: Arc<Mutex<Counts>>,
    seats: Arc<Mutex<Seats>>,
    /// What was added and waits for its owner.
    pub inbox: Inbox,
    /// Who opened the links that open so many times.
    pub opens: Opens,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Whose requests these are: a home has a whole IPv6 /64.
fn counted(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(a) => IpAddr::V6(Ipv6Addr::from(u128::from(a) >> 64 << 64)),
        four => four,
    }
}

// an index read is checked to have ids of 64 hex digits only
fn id_of(hex: &str) -> Key {
    let mut out = [0; 32];
    let _ = hex::decode_to_slice(hex, &mut out);
    out
}

pub(crate) fn read(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    std::fs::File::open(path)?.take(most + 1).read_to_end(&mut out)?;
    (out.len() as u64 <= most).then_some(out).ok_or_else(|| io::Error::other("a file too large to be the door's"))
}

/// Whole or not at all.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    let mut file = std::fs::File::create(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(new, path)
}

impl Door {
    /// `dir` is the door's own: what it was given is taken up again from there.
    /// `room`: for what is added and waits in it.
    pub fn new(dir: PathBuf, room: Room, worker: Box<dyn Worker>) -> io::Result<Door> {
        std::fs::create_dir_all(dir.join("parts"))?;
        let mut members = Members::default();
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            let (Some(stem), Some(kind)) = (path.file_stem().and_then(|s| s.to_str()), path.extension()) else { continue };
            let mut account = [0; 32];
            if hex::decode_to_slice(stem, &mut account).is_err() {
                continue;
            }
            // one that cannot be read now is not none: its parts would go
            let bytes = read(&path, crate::index::MOST_INDEX as u64)?;
            let Some(index) = Index::read(&bytes) else { continue };
            let held = Held { index: Arc::new(index), digest: digest(&bytes) };
            match kind.to_str() {
                Some("index") => members.all.entry(account).or_default().current = Some(held),
                Some("next") => members.all.entry(account).or_default().next = Some(held),
                _ => {}
            }
        }
        members.taken = match read(&dir.join("taken"), crate::index::MOST_INDEX as u64) {
            Ok(bytes) => {
                let all: Vec<(String, String)> = serde_json::from_slice(&bytes)?;
                all.iter().map(|(id, a)| (id_of(id), id_of(a))).collect()
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        let door = Door {
            inbox: Inbox::new(dir.join("added"), room)?,
            opens: Opens::new(dir.join("opens"))?,
            worker,
            dir,
            members: Mutex::new(members),
            asking: Mutex::default(),
            counts: Arc::default(),
            seats: Arc::default(),
        };
        door.sweep(&mut lock(&door.members));
        Ok(door)
    }

    fn keep_taken(&self, taken: &BTreeMap<Key, Key>) -> io::Result<()> {
        let all: Vec<(String, String)> = taken.iter().map(|(id, a)| (hex::encode(id), hex::encode(a))).collect();
        write(&self.dir.join("taken"), &serde_json::to_vec(&all)?)
    }

    fn file(&self, account: &Key, kind: &str) -> PathBuf {
        self.dir.join(format!("{}.{kind}", hex::encode(account)))
    }

    fn parts_file(&self, digest: &str) -> PathBuf {
        self.dir.join("parts").join(digest)
    }

    /// Takes the index a member's device means to order next, and says which
    /// parts it names that are not here. It serves nothing before the Worker
    /// names it. The caller has checked that a device of `account` sent it.
    pub fn stage(&self, account: &Key, bytes: &[u8]) -> Result<Vec<String>, Refused> {
        let index = Index::read(bytes).ok_or(Refused::Malformed)?;
        let mut members = lock(&self.members);
        if !members.all.contains_key(account) && members.all.len() >= MOST_ACCOUNTS {
            return Err(Refused::Full);
        }
        let held = Held { index: Arc::new(index), digest: digest(bytes) };
        let missing = |held: &Held| {
            let mut names: Vec<String> = held.index.links.values().map(|e| e.parts.clone()).collect();
            names.sort();
            names.dedup();
            names.retain(|p| !self.parts_file(p).exists());
            names
        };
        if let Some(m) = members.all.get(account) {
            // sent again: the same answer
            if [&m.current, &m.next].into_iter().flatten().any(|h| h.digest == held.digest) {
                return Ok(missing(&held));
            }
            // two devices may both have made the next one: the last one sent is
            // kept, and the one whose order holds sends again
            if m.current.as_ref().is_some_and(|h| held.index.number <= h.index.number) {
                return Err(Refused::Old);
            }
        }
        // An id is 256 bits a device made: another member who names it was given
        // the link. It stays with who sent it first, and costs the other that
        // one link and no more. Kept before the index is: a restart must know
        let mut taken = members.taken.clone();
        for id in held.index.links.keys().map(|id| id_of(id)) {
            if let Some(first) = members.ids.get(&id).filter(|a| *a != account) {
                taken.insert(id, *first);
            }
        }
        if taken != members.taken {
            self.keep_taken(&taken).map_err(|_| Refused::Disk)?;
            members.taken = taken;
        }
        write(&self.file(account, "next"), bytes).map_err(|_| Refused::Disk)?;
        let missing = missing(&held);
        members.all.entry(*account).or_default().next = Some(held);
        self.sweep(&mut members);
        Ok(missing)
    }

    /// How long the parts of this digest are, if an index of the member's here
    /// names them: asked before a byte of them is received.
    pub fn parts_len(&self, account: &Key, digest: &Key) -> Option<u64> {
        Self::named(&lock(&self.members), account, &hex::encode(digest))
    }

    fn named(members: &Members, account: &Key, name: &str) -> Option<u64> {
        let m = members.all.get(account)?;
        let held = [&m.current, &m.next].into_iter().flatten();
        held.flat_map(|h| h.index.links.values()).find(|e| e.parts == name).map(|e| e.parts_len)
    }

    /// The index with this digest, if it is one the member's devices sent: for
    /// another of them that has to go on from it.
    pub fn index_with(&self, account: &Key, digest: &Key) -> Option<Vec<u8>> {
        let members = lock(&self.members);
        let m = members.all.get(account)?;
        let held = [&m.current, &m.next].into_iter().flatten().find(|h| h.digest == *digest)?;
        Some(held.index.bytes())
    }

    /// Takes one link's parts: only those an index here names.
    pub fn take_parts(&self, account: &Key, bytes: &[u8]) -> Result<(), Refused> {
        let name = hex::encode(digest(bytes));
        // held to the end: nothing sweeps the file away before it is counted in
        let members = lock(&self.members);
        if Self::named(&members, account, &name) != Some(bytes.len() as u64) {
            return Err(Refused::Unknown);
        }
        serde_json::from_slice::<Parts>(bytes).map_err(|_| Refused::Malformed)?;
        write(&self.parts_file(&name), bytes).map_err(|_| Refused::Disk)
    }

    /// Notes whose each link is, and lets go of parts no index names.
    fn sweep(&self, members: &mut Members) {
        let mut whose: HashMap<Key, BTreeSet<Key>> = HashMap::new();
        for (a, m) in &members.all {
            for id in [&m.current, &m.next].into_iter().flatten().flat_map(|h| h.index.links.keys()) {
                whose.entry(id_of(id)).or_default().insert(*a);
            }
        }
        // who had it keeps it while they name it
        let holder = |(id, all): (&Key, &BTreeSet<Key>)| {
            let had = [members.taken.get(id), members.ids.get(id)].into_iter().flatten().find(|a| all.contains(*a));
            Some((*id, *had.or(all.first())?))
        };
        let ids: HashMap<Key, Key> = whose.iter().filter_map(holder).collect();
        let taken: BTreeMap<Key, Key> = ids.iter().filter(|(id, _)| whose[*id].len() > 1).map(|(id, a)| (*id, *a)).collect();
        if taken != members.taken && self.keep_taken(&taken).is_ok() {
            members.taken = taken;
        }
        // not from one sent and not ordered: it may be an old one
        let here: HashSet<String> = members.all.iter().filter(|(_, m)| m.current.is_some()).map(|(a, _)| hex::encode(a)).collect();
        self.opens.back(&|account| here.contains(account));
        self.opens.keep(&|link| ids.contains_key(&id_of(link)));
        members.ids = ids;
        let named: HashSet<&str> = members
            .all
            .values()
            .flat_map(|m| [&m.current, &m.next].into_iter().flatten())
            .flat_map(|h| h.index.links.values())
            .map(|e| e.parts.as_str())
            .collect();
        members.parts.retain(|name, _| named.contains(name.as_str()));
        let Ok(files) = std::fs::read_dir(self.dir.join("parts")) else { return };
        for f in files.flatten() {
            if !f.file_name().to_str().is_some_and(|n| named.contains(n)) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }

    /// Every chunk some link here still has: a cache may let go of the rest.
    pub fn chunks(&self) -> HashSet<String> {
        let names: HashSet<String> = lock(&self.members)
            .all
            .values()
            .flat_map(|m| [&m.current, &m.next].into_iter().flatten())
            .flat_map(|h| h.index.links.values())
            .map(|e| e.parts.clone())
            .collect();
        let parts = names.iter().filter_map(|n| self.read_parts(n));
        parts.flat_map(|p| p.packs.into_values().flatten()).map(|c| c.hash).collect()
    }

    fn read_parts(&self, name: &str) -> Option<Parts> {
        let bytes = read(&self.parts_file(name), crate::index::MOST_PARTS).ok()?;
        (hex::encode(digest(&bytes)) == name).then(|| serde_json::from_slice(&bytes).ok())?
    }

    /// Asks the Worker which index of each member holds, if its last answer is
    /// old and it was not asked just now.
    fn refresh(&self, now: u64) {
        let _one = lock(&self.asking);
        let accounts: Vec<Key> = {
            let mut members = lock(&self.members);
            // tried counts, answered or not: a Worker that is down is not
            // asked more often than one that is up
            if members.tried.is_some_and(|t| now.saturating_sub(t) < ASK) {
                return;
            }
            members.tried = Some(now);
            members.all.keys().copied().collect()
        };
        let mut answers = Vec::new();
        let mut time = u64::MAX;
        for group in accounts.chunks(GROUP) {
            let Some((orders, at)) = self.worker.orders(group).filter(|(o, _)| o.len() == group.len()) else { return };
            time = time.min(at);
            answers.extend(group.iter().copied().zip(orders));
        }
        let mut members = lock(&self.members);
        members.answered = Some((now, time));
        let mut dropped = false;
        for (account, order) in answers {
            let Some(m) = members.all.get_mut(&account) else { continue };
            let is = |h: &Option<Held>| order.is_some_and(|o| h.as_ref().is_some_and(|h| h.digest == o.digest));
            if is(&m.next) {
                m.current = m.next.take();
                let _ = std::fs::rename(self.file(&account, "next"), self.file(&account, "index"));
                dropped = true;
            }
            m.holds = is(&m.current) && order.is_some_and(|o| o.public);
            // only the member's own word lets go of what is here: with no order
            // it serves nothing, and stays for when there is one again
            if order.is_some_and(|o| !o.public) && m.current.take().is_some() {
                let _ = std::fs::remove_file(self.file(&account, "index"));
                dropped = true;
            }
        }
        // full: the room is for those with a link that holds
        if members.all.len() >= MOST_ACCOUNTS {
            let dir = &self.dir;
            members.all.retain(|account, m| {
                let mut links = [&m.current, &m.next].into_iter().flatten().flat_map(|h| h.index.links.keys());
                // before what names them goes: a door that stops in between knows
                let stays = m.holds || self.opens.leave(account, &mut links).is_err();
                if !stays {
                    for kind in ["next", "index"] {
                        let _ = std::fs::remove_file(dir.join(format!("{}.{kind}", hex::encode(account))));
                    }
                }
                stays
            });
            dropped = true;
        }
        if dropped {
            self.sweep(&mut members);
        }
    }

    /// How often each link of a member that opens so many times was opened,
    /// and when last.
    pub fn opened(&self, account: &Key) -> BTreeMap<String, (usize, u64)> {
        let members = lock(&self.members);
        let links = members.all.get(account).and_then(|m| m.current.as_ref()).map(|h| h.index.clone());
        drop(members);
        links.map(|i| self.opens.opened(&mut i.links.iter().filter(|(_, e)| e.opens > 0).map(|(id, _)| id))).unwrap_or_default()
    }

    /// Ends what the Worker says has ended, also with nobody reading: call it
    /// now and then.
    pub fn tidy(&self, now: u64) {
        self.refresh(now);
        self.inbox.tidy(now);
    }

    /// Whether this address may ask now.
    fn may_ask(&self, address: IpAddr, now: u64) -> Result<(), Answer> {
        {
            let mut c = lock(&self.counts);
            if c.window != now / WINDOW || c.requests.len() >= ADDRESSES {
                c.window = now / WINDOW;
                c.requests.clear();
            }
            if c.hour != now / HOUR || c.misses.len() >= ADDRESSES {
                if c.hour != now / HOUR {
                    c.wrong.clear();
                }
                c.hour = now / HOUR;
                c.misses.clear();
            }
            if c.day != now / DAY {
                c.day = now / DAY;
                c.links.clear();
                c.accounts.clear();
                c.known.clear();
            }
            let n = c.requests.entry(address).or_default();
            if *n >= WINDOW_REQUESTS {
                return Err(Answer::Later(WINDOW));
            }
            *n += 1;
            if c.misses.get(&address).is_some_and(|m| *m >= MISSES) {
                return Err(Answer::Later(HOUR - now % HOUR));
            }
        }
        Ok(())
    }

    /// Whose link this is and what the index in force says of it.
    fn entry(&self, id: &Key, address: IpAddr, now: u64) -> Result<(Key, Entry), Answer> {
        let miss = || {
            *lock(&self.counts).misses.entry(address).or_default() += 1;
            Err(Answer::Nothing)
        };
        // a link that no index here has costs the Worker no question
        let (account, stale) = {
            let members = lock(&self.members);
            let Some(account) = members.ids.get(id).copied() else {
                drop(members);
                return miss();
            };
            (account, members.answered.is_none_or(|(at, _)| now.saturating_sub(at) >= ASK))
        };
        if stale {
            self.refresh(now);
        }
        let (entry, time) = {
            let members = lock(&self.members);
            let word = members.answered.filter(|(at, _)| now.saturating_sub(*at) <= FRESH);
            let again = ASK - members.tried.map_or(0, |t| now.saturating_sub(t)).min(ASK - 1);
            let Some((at, time)) = word else { return Err(Answer::Later(again)) };
            let Some(m) = members.all.get(&account) else {
                drop(members);
                return miss();
            };
            let Some(current) = m.current.as_ref().filter(|_| m.holds) else {
                // ordered, and not here yet or not known to be
                return Err(if m.next.is_some() || m.current.is_some() { Answer::Later(again) } else { Answer::Nothing });
            };
            let entry: Option<Entry> = current.index.links.get(&hex::encode(id)).cloned();
            // made moments ago: its index is here and its order not yet seen
            let coming = m.next.as_ref().is_some_and(|n| n.index.links.contains_key(&hex::encode(id)));
            match entry {
                Some(e) => (e, time + now.saturating_sub(at)),
                None if coming => return Err(Answer::Later(again)),
                None => {
                    drop(members);
                    return miss();
                }
            }
        };
        if entry.until != 0 && time >= entry.until {
            return Err(Answer::Nothing);
        }
        Ok((account, entry))
    }

    pub fn serve(&self, req: &Request, now: u64) -> Answer {
        let address = counted(req.address);
        let (account, entry) = match self.may_ask(address, now).and_then(|()| self.entry(&req.id, address, now)) {
            Ok(e) => e,
            Err(a) => return a,
        };
        if let Some(lock_) = &entry.lock {
            if let Some(refused) = self.password(&req.id, req.proof, lock_, address, now) {
                return refused;
            }
        }
        if entry.opens > 0 && self.opens.over(&req.id, entry.opens, now) {
            return Answer::Nothing;
        }
        let bytes = req.to.saturating_sub(req.from);
        if bytes == 0 || bytes > MOST_BYTES {
            return Answer::Nothing;
        }
        // the parts are sent right after the index
        let Some(parts) = self.parts(&entry.parts) else { return Answer::Later(ASK) };
        let pack = req.pack.unwrap_or(parts.list);
        let Some(length) = parts.len_of(pack) else { return Answer::Nothing };
        // how long the list is nobody knows before: asked for past its end, it is given to there
        let to = if req.pack.is_none() { req.to.min(length) } else { req.to };
        let Some(chunks) = parts.range(pack, req.from, to) else { return Answer::Nothing };
        let bytes = to - req.from;
        let Some(mut seat) = self.seat(req.id, account, address) else { return Answer::Later(1) };
        // the list says what there is, and may be read before it is opened
        if entry.opens > 0 && pack != parts.list {
            match req.opening.map(|o| self.opens.open(&req.id, o, entry.opens, now)) {
                Some(Ok(true)) => {}
                Some(Err(_)) => return Answer::Later(ASK),
                None | Some(Ok(false)) => return Answer::Nothing,
            }
        }
        let mut c = lock(&self.counts);
        let used = |of: &HashMap<Key, u64>, key: &Key| of.get(key).copied().unwrap_or(0).saturating_add(bytes);
        if used(&c.links, &req.id) > LINK_DAY || used(&c.accounts, &account) > ACCOUNT_DAY {
            drop(c);
            return Answer::Later(DAY - now % DAY);
        }
        *c.links.entry(req.id).or_default() += bytes;
        *c.accounts.entry(account).or_default() += bytes;
        (seat.unsent, seat.day) = (bytes, c.day);
        drop(c);
        Answer::Bytes(Box::new(Given { account, chunks, length, seat }))
    }

    /// Whether someone may add a piece of a file now: known before a byte of it
    /// is received. All a link takes no files for is answered as if it were
    /// not there.
    pub fn adding(&self, req: &Adding, now: u64) -> Result<Leave, Answer> {
        let address = counted(req.address);
        self.may_ask(address, now)?;
        let (account, entry) = self.entry(&req.id, address, now)?;
        if !entry.adds {
            return Err(Answer::Nothing);
        }
        if let Some(refused) = entry.lock.as_ref().and_then(|l| self.password(&req.id, req.proof, l, address, now)) {
            return Err(refused);
        }
        let seat = self.seat(req.id, account, address).ok_or(Answer::Later(1))?;
        Ok(Leave { account, link: req.id, seat })
    }

    /// Takes the piece there was leave for, unless the link ended while it came.
    pub fn added(&self, leave: Leave, id: &Key, (at, of): (u64, u64), bytes: &[u8], now: u64) -> Result<Took, Answer> {
        let (account, entry) = self.entry(&leave.link, leave.seat.address, now)?;
        if !entry.adds || account != leave.account {
            return Err(Answer::Nothing);
        }
        Ok(self.inbox.take(&account, &leave.link, id, (at, of), bytes, now))
    }

    // None: go on. Whoever gave the password once today goes on while others
    // guess; past the limit nobody new is let in for the hour, right or wrong,
    // or a guess would still learn something
    fn password(&self, id: &Key, proof: Option<&Key>, wanted: &str, address: IpAddr, now: u64) -> Option<Answer> {
        let Some(proof) = proof else { return Some(Answer::Password) };
        let right = hex::encode(locks(proof)) == wanted;
        let mut c = lock(&self.counts);
        let known = c.known.get(id).is_some_and(|k| k.contains(&address));
        if right && known {
            return None;
        }
        if c.wrong.get(id).is_some_and(|w| *w >= WRONG) {
            return Some(Answer::Later(HOUR - now % HOUR));
        }
        if !right {
            *c.wrong.entry(*id).or_default() += 1;
            return Some(Answer::Password);
        }
        let known = c.known.entry(*id).or_default();
        if known.len() < KNOWN {
            known.insert(address);
        }
        None
    }

    fn seat(&self, link: Key, account: Key, address: IpAddr) -> Option<Seat> {
        let mut seats = lock(&self.seats);
        let of_link = seats.links.get(&link).copied().unwrap_or(0);
        let of_address = seats.addresses.get(&address).copied().unwrap_or(0);
        if seats.all >= SEATS || of_link >= LINK_SEATS || of_address >= ADDRESS_SEATS {
            return None;
        }
        seats.all += 1;
        seats.links.insert(link, of_link + 1);
        seats.addresses.insert(address, of_address + 1);
        Some(Seat { seats: self.seats.clone(), counts: self.counts.clone(), link, account, address, unsent: 0, day: 0 })
    }

    fn parts(&self, name: &str) -> Option<Arc<Parts>> {
        {
            let mut members = lock(&self.members);
            members.used += 1;
            let used = members.used;
            if let Some((parts, _, last)) = members.parts.get_mut(name) {
                *last = used;
                return Some(parts.clone());
            }
        }
        let parts = Arc::new(self.read_parts(name)?);
        let size = std::fs::metadata(self.parts_file(name)).map_or(0, |m| m.len());
        let mut members = lock(&self.members);
        while members.parts.values().map(|(_, s, _)| s).sum::<u64>() + size > PARTS_KEPT {
            let Some(oldest) = members.parts.iter().min_by_key(|(_, (_, _, last))| *last).map(|(n, _)| n.clone()) else { break };
            members.parts.remove(&oldest);
        }
        let used = members.used;
        members.parts.insert(name.to_string(), (parts.clone(), size, used));
        Some(parts)
    }
}
