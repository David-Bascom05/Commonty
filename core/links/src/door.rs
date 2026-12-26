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

use crate::index::{digest, Entry, Index, Parts};
use crate::link::{locks, Key};
use commonty_buckets::public::Chunk;
use std::collections::{HashMap, HashSet};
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
    pub account: Key,
    pub id: Key,
    pub pack: u32,
    pub from: u64,
    pub to: u64,
    pub proof: Option<&'a Key>,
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
    /// Each chunk and the part of it to send. The seat is given up when
    /// dropped: hold it until the last byte is sent.
    Bytes(Vec<(Chunk, u64, u64)>, Seat),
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
    /// When the Worker last answered, here and by its own clock.
    answered: Option<(u64, u64)>,
    tried: Option<u64>,
    /// Parts read, their length and when they were last asked for.
    parts: HashMap<String, (Arc<Parts>, u64, u64)>,
    used: u64,
}

#[derive(Default)]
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
    link: Key,
    address: IpAddr,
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
        let mut seats = lock(&self.seats);
        seats.all -= 1;
        less(&mut seats.links, &self.link);
        less(&mut seats.addresses, &self.address);
    }
}

pub struct Door {
    worker: Box<dyn Worker>,
    dir: PathBuf,
    members: Mutex<Members>,
    /// Held while the Worker is asked: one question at a time.
    asking: Mutex<()>,
    counts: Mutex<Counts>,
    seats: Arc<Mutex<Seats>>,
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

fn read(path: &Path, most: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    std::fs::File::open(path).ok()?.take(most + 1).read_to_end(&mut out).ok()?;
    (out.len() as u64 <= most).then_some(out)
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
    pub fn new(dir: PathBuf, worker: Box<dyn Worker>) -> io::Result<Door> {
        std::fs::create_dir_all(dir.join("parts"))?;
        let mut members = Members::default();
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            let (Some(stem), Some(kind)) = (path.file_stem().and_then(|s| s.to_str()), path.extension()) else { continue };
            let mut account = [0; 32];
            if hex::decode_to_slice(stem, &mut account).is_err() {
                continue;
            }
            let Some(bytes) = read(&path, crate::index::MOST_INDEX as u64) else { continue };
            let Some(index) = Index::read(&bytes) else { continue };
            let held = Held { index: Arc::new(index), digest: digest(&bytes) };
            match kind.to_str() {
                Some("index") => members.all.entry(account).or_default().current = Some(held),
                Some("next") => members.all.entry(account).or_default().next = Some(held),
                _ => {}
            }
        }
        let door = Door {
            worker,
            dir,
            members: Mutex::new(members),
            asking: Mutex::default(),
            counts: Mutex::default(),
            seats: Arc::default(),
        };
        door.sweep(&mut lock(&door.members));
        Ok(door)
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
        write(&self.file(account, "next"), bytes).map_err(|_| Refused::Disk)?;
        let missing = missing(&held);
        members.all.entry(*account).or_default().next = Some(held);
        self.sweep(&mut members);
        Ok(missing)
    }

    /// Takes one link's parts: only those an index here names.
    pub fn take_parts(&self, account: &Key, bytes: &[u8]) -> Result<(), Refused> {
        let name = hex::encode(digest(bytes));
        // held to the end: nothing sweeps the file away before it is counted in
        let members = lock(&self.members);
        let named = members.all.get(account).is_some_and(|m| {
            let held = [&m.current, &m.next].into_iter().flatten();
            held.flat_map(|h| h.index.links.values()).any(|e| e.parts == name && e.parts_len == bytes.len() as u64)
        });
        if !named {
            return Err(Refused::Unknown);
        }
        serde_json::from_slice::<Parts>(bytes).map_err(|_| Refused::Malformed)?;
        write(&self.parts_file(&name), bytes).map_err(|_| Refused::Disk)
    }

    /// Lets go of parts no index names.
    fn sweep(&self, members: &mut Members) {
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
        parts.flat_map(|p| p.packs.into_iter().flatten()).map(|c| c.hash).collect()
    }

    fn read_parts(&self, name: &str) -> Option<Parts> {
        let bytes = read(&self.parts_file(name), crate::index::MOST_PARTS)?;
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
                if !m.holds {
                    for kind in ["next", "index"] {
                        let _ = std::fs::remove_file(dir.join(format!("{}.{kind}", hex::encode(account))));
                    }
                }
                m.holds
            });
            dropped = true;
        }
        if dropped {
            self.sweep(&mut members);
        }
    }

    /// Ends what the Worker says has ended, also with nobody reading: call it
    /// now and then.
    pub fn tidy(&self, now: u64) {
        self.refresh(now);
    }

    pub fn serve(&self, req: &Request, now: u64) -> Answer {
        let address = counted(req.address);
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
                return Answer::Later(WINDOW);
            }
            *n += 1;
            if c.misses.get(&address).is_some_and(|m| *m >= MISSES) {
                return Answer::Later(HOUR - now % HOUR);
            }
        }
        let miss = || {
            *lock(&self.counts).misses.entry(address).or_default() += 1;
            Answer::Nothing
        };
        // a member with nothing here costs the Worker no question
        let stale = {
            let members = lock(&self.members);
            if !members.all.contains_key(&req.account) {
                drop(members);
                return miss();
            }
            members.answered.is_none_or(|(at, _)| now.saturating_sub(at) >= ASK)
        };
        if stale {
            self.refresh(now);
        }
        let (entry, time) = {
            let members = lock(&self.members);
            let word = members.answered.filter(|(at, _)| now.saturating_sub(*at) <= FRESH);
            let again = ASK - members.tried.map_or(0, |t| now.saturating_sub(t)).min(ASK - 1);
            let Some((at, time)) = word else { return Answer::Later(again) };
            let Some(m) = members.all.get(&req.account) else {
                drop(members);
                return miss();
            };
            let Some(current) = m.current.as_ref().filter(|_| m.holds) else {
                // ordered, and not here yet or not known to be
                return if m.next.is_some() || m.current.is_some() { Answer::Later(again) } else { Answer::Nothing };
            };
            let entry: Option<Entry> = current.index.links.get(&hex::encode(req.id)).cloned();
            // made moments ago: its index is here and its order not yet seen
            let coming = m.next.as_ref().is_some_and(|n| n.index.links.contains_key(&hex::encode(req.id)));
            match entry {
                Some(e) => (e, time + now.saturating_sub(at)),
                None if coming => return Answer::Later(again),
                None => {
                    drop(members);
                    return miss();
                }
            }
        };
        if entry.until != 0 && time >= entry.until {
            return Answer::Nothing;
        }
        if let Some(lock_) = &entry.lock {
            if let Some(refused) = self.password(req, lock_, address, now) {
                return refused;
            }
        }
        let bytes = req.to.saturating_sub(req.from);
        if bytes == 0 || bytes > MOST_BYTES {
            return Answer::Nothing;
        }
        // the parts are sent right after the index
        let Some(parts) = self.parts(&entry.parts) else { return Answer::Later(ASK) };
        let Some(chunks) = parts.range(req.pack, req.from, req.to) else { return Answer::Nothing };
        let Some(seat) = self.seat(req.id, address) else { return Answer::Later(1) };
        let mut c = lock(&self.counts);
        let used = |of: &HashMap<Key, u64>, key: &Key| of.get(key).copied().unwrap_or(0).saturating_add(bytes);
        if used(&c.links, &req.id) > LINK_DAY || used(&c.accounts, &req.account) > ACCOUNT_DAY {
            return Answer::Later(DAY - now % DAY);
        }
        *c.links.entry(req.id).or_default() += bytes;
        *c.accounts.entry(req.account).or_default() += bytes;
        Answer::Bytes(chunks, seat)
    }

    // None: go on. Whoever gave the password once today goes on while others
    // guess; past the limit nobody new is let in for the hour, right or wrong,
    // or a guess would still learn something
    fn password(&self, req: &Request, wanted: &str, address: IpAddr, now: u64) -> Option<Answer> {
        let Some(proof) = req.proof else { return Some(Answer::Password) };
        let right = hex::encode(locks(proof)) == wanted;
        let mut c = lock(&self.counts);
        let known = c.known.get(&req.id).is_some_and(|k| k.contains(&address));
        if right && known {
            return None;
        }
        if c.wrong.get(&req.id).is_some_and(|w| *w >= WRONG) {
            return Some(Answer::Later(HOUR - now % HOUR));
        }
        if !right {
            *c.wrong.entry(req.id).or_default() += 1;
            return Some(Answer::Password);
        }
        let known = c.known.entry(req.id).or_default();
        if known.len() < KNOWN {
            known.insert(address);
        }
        None
    }

    fn seat(&self, link: Key, address: IpAddr) -> Option<Seat> {
        let mut seats = lock(&self.seats);
        let of_link = seats.links.get(&link).copied().unwrap_or(0);
        let of_address = seats.addresses.get(&address).copied().unwrap_or(0);
        if seats.all >= SEATS || of_link >= LINK_SEATS || of_address >= ADDRESS_SEATS {
            return None;
        }
        seats.all += 1;
        seats.links.insert(link, of_link + 1);
        seats.addresses.insert(address, of_address + 1);
        Some(Seat { seats: self.seats.clone(), link, address })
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
