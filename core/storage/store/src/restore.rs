//! The restore test: from the recovery key and the boxes alone, on a machine
//! that holds nothing else, files are brought back and each is compared with
//! its recorded hash (docs/design/storage.md, Testing a restore). The app's
//! button and the scheduled run are both this.
//!
//! It reads only. The boxes are behind `Source`, which can fetch and list and
//! nothing else, and nothing is written on the device: a bundle is held in
//! memory while its files are compared, then dropped.
//!
//! It does not go by recovery commits: those exist only where home-loss
//! protection is on. It goes by what every release writes, the account's
//! chain and each device's catalog.
use crate::account::{newer_anchored, Account, ACCOUNT};
use crate::boxes::{says_absent, PieceStore};
use crate::catalog::{BundleRec, BundleState, Catalog, ChunkRef};
use crate::client::{change_key_of, follows_device_hand_over, manifest_id};
use crate::keys::{Key, Keys, Ring};
use crate::stripe::piece_name;
use crate::{crypto, erasure, recovery, shared, Error, Version};
use commonty_storage_core::disks::disk_of;
use commonty_storage_core::index::contains_id;
use commonty_storage_core::order::Hash;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub type Places = BTreeMap<u64, Arc<dyn PieceStore>>;

/// How long a file just saved may take to be whole on the boxes
pub const SENDING: u64 = 24 * 60 * 60;

pub struct Ask<'a> {
    pub key: &'a Keys,
    /// the account's name (its first root), where its recovery key was
    /// replaced since; none: the key's own
    pub account: Option<Key>,
    /// every disk of every box, by its place
    pub places: &'a Places,
    /// how far each device is known to have come, by its own counter: from
    /// the app's catalog or the last test's report. Older than that on every
    /// box is found by this alone
    pub known: BTreeMap<u64, u64>,
    pub amount: Amount,
    /// the time, in seconds since 1970
    pub now: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Amount {
    /// every file, and every older version kept
    Everything,
    /// files drawn by `seed` until `bytes` would be read from the boxes, one
    /// at the least; every other current file in the same bundles with them
    Sample { bytes: u64, seed: u64 },
}

/// Why nothing could be tested
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    NoBoxAnswered,
    /// boxes answered, and none has an account this key opens
    WrongKey,
    /// the account has another recovery key since
    KeyReplaced,
    /// boxes hold the account and none of the copies reads
    AccountAltered,
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Stop::NoBoxAnswered => "no box answered",
            Stop::WrongKey => "wrong key: it opens no account on these boxes",
            Stop::KeyReplaced => "wrong key: the account's recovery key was replaced by another",
            Stop::AccountAltered => "the account's record is altered on every box that has it",
        })
    }
}

/// Something wrong, whether or not the files came back in spite of it
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fault {
    /// a box that did not answer, or one files are on that is not among those given
    Silent { place: u64 },
    /// pieces that should be there and that no box has
    MissingPieces { place: u64, pieces: u64 },
    /// pieces whose bytes are not those that were stored
    AlteredPieces { place: u64, pieces: u64 },
    /// bundles whose spare pieces do not give the same bytes back
    WrongSpares { bundles: u64 },
    OldAccount { place: u64 },
    AlteredAccount { place: u64 },
    /// older than another box's, or than the mark beside it
    OldCatalog { place: u64, device: u64 },
    AlteredCatalog { place: u64, device: u64 },
    /// every box's is older than what the device is known to have written
    OldCatalogEverywhere { device: u64 },
    /// a box without a device's catalog, which another box has
    LostCatalog { place: u64, device: u64 },
    /// a device of the account with no catalog on any box
    NoCatalog { device: u64 },
}

/// What a test does not prove, said with every result
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unproven {
    /// files not read this time
    NotRead { files: u64 },
    /// files saved less than a day ago, or older versions, not whole on the
    /// boxes. Whether a device still has them is not known here
    NotWhole { files: u64, oldest: u64 },
    /// that the files outlive the loss of a home
    HomeLoss,
    /// what others share with the account: it is theirs, and not looked at
    SharedByOthers,
    /// a newer state that every box holds back: nothing here could tell
    HiddenByAll,
}

/// Names of files stay out of anything printed
#[derive(Clone, PartialEq, Eq)]
pub struct Private(pub String);

impl std::fmt::Debug for Private {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("(a file)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// every file read came back as it was recorded, and nothing is wrong
    Good,
    /// the same, with something wrong that a second loss could turn on
    Weakened,
    /// a file did not come back
    Failed,
    /// there was no file to bring back: it proves nothing
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// current files, and those of them that came back as recorded
    pub files: u64,
    pub restored: u64,
    pub restored_bytes: u64,
    /// older versions kept, and those that came back (Amount::Everything)
    pub older: u64,
    pub older_restored: u64,
    /// files and older versions that did not come back as recorded
    pub failed: Vec<Private>,
    /// of those, files saved more than a day ago and not whole on the boxes
    pub lost: u64,
    pub faults: Vec<Fault>,
    pub not_read: u64,
    /// other files and older versions not whole on the boxes
    pub not_whole: u64,
    /// when the oldest of those was saved
    pub not_whole_since: u64,
    /// how far each device had come: the next test's `known`
    pub devices: BTreeMap<u64, u64>,
    pub places: Vec<u64>,
    /// what was asked of the boxes
    pub requests: u64,
    pub read_bytes: u64,
    /// a device wrote during the test, which began again for it, once
    pub again: bool,
}

impl Report {
    pub fn outcome(&self) -> Outcome {
        if !self.failed.is_empty() {
            Outcome::Failed
        } else if self.restored + self.older_restored == 0 {
            Outcome::Nothing
        } else if !self.faults.is_empty() {
            Outcome::Weakened
        } else {
            Outcome::Good
        }
    }

    pub fn unproven(&self) -> Vec<Unproven> {
        let mut out = Vec::new();
        if self.not_read > 0 {
            out.push(Unproven::NotRead { files: self.not_read });
        }
        if self.not_whole > 0 {
            out.push(Unproven::NotWhole { files: self.not_whole, oldest: self.not_whole_since });
        }
        out.extend([Unproven::HomeLoss, Unproven::SharedByOthers, Unproven::HiddenByAll]);
        out
    }

    // boxes by their number in the test, as a public log may have them
    fn number(&self, place: u64) -> String {
        match self.places.iter().position(|p| *p == place) {
            Some(i) => format!("disk {} of {}", i + 1, self.places.len()),
            None => "a disk not given".into(),
        }
    }

    fn device(&self, device: u64) -> String {
        match self.devices.keys().position(|d| *d == device) {
            Some(i) => format!("device {}", i + 1),
            None => "a device".into(),
        }
    }

    /// The report for a log anyone may read: no key, no file's name, no
    /// device's or box's
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![
            format!("{}: {} of {} files came back as recorded, {} bytes", self.outcome().word(), self.restored, self.files, self.restored_bytes),
            format!("older versions: {} of {} came back as recorded", self.older_restored, self.older),
            format!("asked of the boxes: {} requests, {} bytes read", self.requests, self.read_bytes),
        ];
        if !self.failed.is_empty() {
            out.push(format!("FAULT did not come back as recorded: {}", self.failed.len()));
        }
        if self.lost > 0 {
            out.push(format!("FAULT not whole on the boxes, a day and more after they were saved: {}", self.lost));
        }
        out.extend(self.faults.iter().map(|f| {
            "FAULT ".to_string()
                + &match *f {
                    Fault::Silent { place } => format!("{} does not answer", self.number(place)),
                    Fault::MissingPieces { place, pieces } => format!("{}: {pieces} pieces missing", self.number(place)),
                    Fault::AlteredPieces { place, pieces } => format!("{}: {pieces} pieces altered", self.number(place)),
                    Fault::WrongSpares { bundles } => format!("{bundles} bundles whose spare pieces give other bytes"),
                    Fault::OldAccount { place } => format!("{}: an old account record", self.number(place)),
                    Fault::AlteredAccount { place } => format!("{}: an altered account record", self.number(place)),
                    Fault::OldCatalog { place, device } => format!("{}: an old catalog of {}", self.number(place), self.device(device)),
                    Fault::AlteredCatalog { place, device } => format!("{}: an altered catalog of {}", self.number(place), self.device(device)),
                    Fault::OldCatalogEverywhere { device } => format!("every box: an old catalog of {}", self.device(device)),
                    Fault::LostCatalog { place, device } => format!("{}: no catalog of {}, which another disk has", self.number(place), self.device(device)),
                    Fault::NoCatalog { device } => format!("no box has a catalog of {}", self.device(device)),
                }
        }));
        out.extend(self.unproven().iter().map(|u| {
            "not proved: ".to_string()
                + &match u {
                    Unproven::NotRead { files } => format!("{files} files not read this time"),
                    Unproven::NotWhole { files, .. } => format!("{files} files or older versions not whole on the boxes"),
                    Unproven::HomeLoss => "that the files outlive the loss of a home".into(),
                    Unproven::SharedByOthers => "what others share with this account".into(),
                    Unproven::HiddenByAll => "that every box did not hold back something newer".into(),
                }
        }));
        out
    }
}

impl Outcome {
    fn word(self) -> &'static str {
        match self {
            Outcome::Good => "GOOD",
            Outcome::Weakened => "WEAKENED",
            Outcome::Failed => "FAILED",
            Outcome::Nothing => "NOTHING TO TEST",
        }
    }
}

/// The boxes, to be read and nothing else
struct Source<'a> {
    places: &'a Places,
    requests: AtomicU64,
    bytes: AtomicU64,
    // those that did not answer twice running: not waited for again
    silent: Mutex<BTreeSet<u64>>,
}

enum Got {
    Bytes(Vec<u8>),
    /// the box's own word that it has none
    Absent,
    Silence,
}

impl Source<'_> {
    fn ask<T>(&self, place: u64, one: impl Fn(&dyn PieceStore) -> std::io::Result<T>) -> Option<Result<T, ()>> {
        let quiet = || self.silent.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = self.places.get(&place).filter(|_| !quiet().contains(&place)) {
            for _ in 0..2 {
                self.requests.fetch_add(1, Ordering::Relaxed);
                match one(s.as_ref()) {
                    Ok(t) => return Some(Ok(t)),
                    Err(e) if says_absent(&e) => return Some(Err(())),
                    Err(_) => {}
                }
            }
        }
        quiet().insert(place);
        None
    }

    fn get(&self, place: u64, name: &str) -> Got {
        match self.ask(place, |s| s.get(name)) {
            Some(Ok(b)) => {
                self.bytes.fetch_add(b.len() as u64, Ordering::Relaxed);
                Got::Bytes(b)
            }
            Some(Err(())) => Got::Absent,
            None => Got::Silence,
        }
    }

    fn list(&self, place: u64, prefix: &str) -> Option<Vec<String>> {
        self.ask(place, |s| s.list(prefix)).map(|r| r.unwrap_or_default())
    }
}

// The account as the boxes have it
struct State {
    ring: Ring,
    cat: Catalog,
    devices: BTreeMap<u64, u64>,
    faults: BTreeSet<Fault>,
    // of everything read, to see whether a device wrote meanwhile
    print: Hash,
}

pub fn restore(ask: &Ask) -> Result<Report, Stop> {
    let from = Source { places: ask.places, requests: AtomicU64::new(0), bytes: AtomicU64::new(0), silent: Mutex::default() };
    let mut state = gather(ask, &from)?;
    let mut report = compare(ask, &from, &state);
    // Repair and cleanup move pieces, and a device tells one box after the
    // other: a fault counts only if the account stood still around it
    if !report.failed.is_empty() || !report.faults.is_empty() {
        from.silent.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let now = gather(ask, &from)?;
        if now.print != state.print {
            state = now;
            report = compare(ask, &from, &state);
            report.again = true;
        }
    }
    report.devices = state.devices;
    report.places = ask.places.keys().copied().collect();
    report.requests = from.requests.into_inner();
    report.read_bytes = from.bytes.into_inner();
    Ok(report)
}

// A box's disk besides its first, where the app writes no account and no
// catalog
fn more_disk(places: &Places, place: u64) -> bool {
    places.keys().any(|base| disk_of(*base, place).is_some_and(|d| d != 0))
}

// The devices whose catalogs the app takes in no more: those the account's
// chain once listed and does no longer, and those retired by hand, as the
// catalogs that do count say
fn retired(account: &Account, newest: &BTreeMap<u64, Catalog>) -> BTreeSet<u64> {
    let on: BTreeSet<u64> = account.devices().iter().map(|m| m.id).collect();
    let mut out: BTreeSet<u64> = account.links.iter().flat_map(|l| &l.devices).map(|m| m.id).filter(|d| !on.contains(d)).collect();
    // the account's own first: one taken off long ago retires nobody
    let (own, others): (Vec<_>, Vec<_>) = newest.iter().partition(|(d, _)| on.contains(d));
    for (device, c) in own.into_iter().chain(others) {
        if !out.contains(device) {
            out.extend(&c.retired);
        }
    }
    out
}

fn gather(ask: &Ask, from: &Source) -> Result<State, Stop> {
    let mut faults = BTreeSet::new();
    let mut print = blake3::Hasher::new();
    let root = ask.key.owner();
    let owner = ask.account.unwrap_or(root);

    let mut chains: BTreeMap<u64, Account> = BTreeMap::new();
    let mut answered = 0;
    let (mut altered, mut anothers) = (0, false);
    for &place in from.places.keys() {
        match from.get(place, ACCOUNT) {
            Got::Bytes(b) => {
                answered += 1;
                match Account::decode(&b).ok().filter(|a| a.valid()) {
                    Some(a) if a.owner == owner => {
                        chains.insert(place, a);
                    }
                    Some(_) => anothers = true,
                    None => {
                        altered += 1;
                        faults.insert(Fault::AlteredAccount { place });
                    }
                }
            }
            Got::Absent => {
                answered += 1;
                if !more_disk(from.places, place) {
                    faults.insert(Fault::OldAccount { place });
                }
            }
            Got::Silence => {}
        }
    }
    if answered == 0 {
        return Err(Stop::NoBoxAnswered);
    }
    let mut account = Account::new(owner);
    for a in chains.values() {
        if newer_anchored(&account, a, Some(&root)) && follows_device_hand_over(&account, a, Some(root)) {
            account = a.clone();
        }
    }
    if chains.values().any(|a| a.root() != root) && account.root() != root || account.is_empty() && !chains.is_empty() {
        return Err(Stop::KeyReplaced);
    }
    if account.is_empty() {
        return Err(if altered > 0 && !anothers { Stop::AccountAltered } else { Stop::WrongKey });
    }
    let ring = account.ring(&ask.key.recovery_public(), &|b| ask.key.unseal(b));
    if !ring.gens.contains_key(&account.gen()) {
        return Err(Stop::WrongKey);
    }
    for (place, a) in &chains {
        if *a != account {
            faults.insert(Fault::OldAccount { place: *place });
        }
    }
    print.update(&account.encode());

    // each device's catalogs, by the place that has them, and the newest
    let mut found: BTreeMap<u64, BTreeMap<u64, (u64, u64)>> = BTreeMap::new();
    let mut newest: BTreeMap<u64, Catalog> = BTreeMap::new();
    let mut every_answered = true;
    let mut listed = Vec::new();
    // of catalogs, by device: a retired one's count for nothing
    let mut wrong: BTreeSet<(u64, Fault)> = BTreeSet::new();
    for &place in from.places.keys() {
        let Some(names) = from.list(place, "index/") else {
            every_answered = false;
            continue;
        };
        listed.push(place);
        let mut devices: BTreeMap<u64, Vec<&str>> = BTreeMap::new();
        for name in names.iter().filter_map(|n| n.strip_prefix("index/")) {
            let (device, mark) = name.split_once('.').map_or((name, None), |(d, m)| (d, Some(m)));
            let Some(device) = u64::from_str_radix(device, 16).ok().filter(|_| device.len() == 16) else { continue };
            devices.entry(device).or_default().extend(mark);
        }
        for (device, marks) in devices {
            let name = format!("index/{device:016x}");
            let sealed = match from.get(place, &name) {
                Got::Bytes(b) => b,
                // its mark is there without it
                Got::Absent => {
                    wrong.insert((device, Fault::AlteredCatalog { place, device }));
                    continue;
                }
                Got::Silence => {
                    every_answered = false;
                    continue;
                }
            };
            let plain = ring.gens.values().rev().find_map(|k| crypto::open(&k.index, name.as_bytes(), &sealed).ok());
            let Some((cat, plain)) = plain.and_then(|p| Some((Catalog::decode(&p).ok()?, p))).filter(|(c, _)| c.device == device) else {
                wrong.insert((device, Fault::AlteredCatalog { place, device }));
                continue;
            };
            // a catalog in an older form has a mark this version cannot make
            if !marks.is_empty() && cat.encode(true) == plain && !marks.contains(&change_key_of(&cat).as_str()) {
                wrong.insert((device, Fault::OldCatalog { place, device }));
            }
            let at = (cat.seq, cat.snapshot);
            found.entry(device).or_default().insert(place, at);
            if newest.get(&device).is_none_or(|n| (n.seq, n.snapshot) < at) {
                newest.insert(device, cat);
            }
        }
    }
    let retired = retired(&account, &newest);
    newest.retain(|d, _| !retired.contains(d));
    // on every box its device knew when it wrote it
    for (device, c) in newest.iter().filter(|(d, _)| account.devices().iter().any(|m| m.id == **d)) {
        for place in listed.iter().copied().filter(|p| c.boxes.iter().any(|b| b.place == *p) && !found[device].contains_key(p)) {
            if !wrong.contains(&(*device, Fault::AlteredCatalog { place, device: *device })) {
                faults.insert(Fault::LostCatalog { place, device: *device });
            }
        }
    }
    faults.extend(wrong.into_iter().filter(|(d, _)| !retired.contains(d)).map(|(_, f)| f));
    let mut cat = Catalog::default();
    let mut devices = BTreeMap::new();
    for (device, c) in &newest {
        cat.absorb(c);
        devices.insert(*device, c.seq);
        print.update(&c.quiet_digest(true));
        for (place, at) in &found[device] {
            if *at < (c.seq, c.snapshot) {
                faults.insert(Fault::OldCatalog { place: *place, device: *device });
            }
        }
    }
    // what others took in from a device, and what the asker knows of it
    let mut known = ask.known.clone();
    for v in &cat.index.versions {
        let k = known.entry(v.id.device).or_default();
        *k = (*k).max(v.id.seq);
    }
    for (device, seq) in &known {
        if devices.get(device).is_some_and(|have| have < seq) {
            faults.insert(Fault::OldCatalogEverywhere { device: *device });
        }
    }
    if every_answered {
        for m in account.devices().iter().filter(|m| !newest.contains_key(&m.id) && !retired.contains(&m.id)) {
            faults.insert(Fault::NoCatalog { device: m.id });
        }
    }
    Ok(State { ring, cat, devices, faults, print: *print.finalize().as_bytes() })
}

// The bundles a version is in; none when it is not whole on the boxes
fn bundles_of(cat: &Catalog, v: &Version) -> Option<BTreeSet<Hash>> {
    cat.manifests
        .get(&v.content)?
        .iter()
        .map(|r| {
            let b = cat.chunks.get(&r.id)?.bundle;
            cat.bundles.get(&b).filter(|b| b.state == BundleState::Stored).map(|_| b)
        })
        .collect()
}

fn compare(ask: &Ask, from: &Source, state: &State) -> Report {
    let cat = &state.cat;
    let mut report = Report::default();
    let current: BTreeSet<_> = cat.index.listing(&BTreeSet::new()).iter().map(|(v, _)| v.id).collect();
    let mut sent: Vec<(&Version, BTreeSet<Hash>)> = Vec::new();
    // a version deleted for good is no file any more
    let there = |v: &&Version| !v.deleted && !v.path.ends_with(b"/") && !contains_id(&cat.index.forgotten, &v.id);
    for v in cat.index.versions.iter().filter(there) {
        let now = current.contains(&v.id);
        if now {
            report.files += 1;
        } else {
            report.older += 1;
        }
        match bundles_of(cat, v) {
            Some(b) => sent.push((v, b)),
            // its device may have it, or a cleanup took too much: the boxes
            // cannot bring it back either way. A time ahead is a wrong clock's
            None if now && v.time.abs_diff(ask.now) > SENDING => {
                report.lost += 1;
                report.failed.push(Private(String::from_utf8_lossy(&v.path).into_owned()));
            }
            None => {
                report.not_whole += 1;
                report.not_whole_since = if report.not_whole == 1 { v.time } else { report.not_whole_since.min(v.time) };
            }
        }
    }
    let wanted = match ask.amount {
        Amount::Everything => sent.iter().flat_map(|(_, b)| b).copied().collect(),
        Amount::Sample { bytes, seed } => {
            sent.retain(|(v, _)| current.contains(&v.id));
            draw(cat, &sent, bytes, seed)
        }
    };
    let all = sent.len();
    sent.retain(|(_, b)| b.is_subset(&wanted));
    report.not_read = (all - sent.len()) as u64;

    // the chunks of those files, by the bundle they are in
    let mut chunks: BTreeMap<Hash, BTreeMap<Hash, u64>> = wanted.iter().map(|b| (*b, BTreeMap::new())).collect();
    for r in sent.iter().filter_map(|(v, _)| cat.manifests.get(&v.content)).flat_map(|m| m.iter()) {
        if let Some(at) = cat.chunks.get(&r.id).and_then(|l| chunks.get_mut(&l.bundle)) {
            at.insert(r.id, r.len);
        }
    }
    let mut pieces = Pieces::default();
    let mut back: BTreeSet<Back> = BTreeSet::new();
    for (id, wanted) in &chunks {
        let Some(rec) = cat.bundles.get(id) else { continue };
        if let Ok(bytes) = bundle(from, rec, &mut pieces) {
            back.extend(wanted.iter().filter(|(id, len)| chunk(state, rec, &bytes, id, **len).is_ok()).map(|(id, len)| (*id, *len)));
        }
    }
    for (v, _) in &sent {
        let whole = cat.manifests.get(&v.content).is_some_and(|refs: &Arc<[ChunkRef]>| {
            refs.iter().all(|r| back.contains(&(r.id, r.len)))
                && refs.iter().try_fold(0u64, |n, r| n.checked_add(r.len)) == Some(v.size)
                && manifest_id(state.ring.naming(), refs) == v.content
        });
        match (whole, current.contains(&v.id)) {
            (false, _) => report.failed.push(Private(String::from_utf8_lossy(&v.path).into_owned())),
            (true, true) => {
                report.restored += 1;
                report.restored_bytes += v.size;
            }
            (true, false) => report.older_restored += 1,
        }
    }
    let mut faults = state.faults.clone();
    faults.extend(from.silent.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|p| Fault::Silent { place: *p }));
    faults.extend(pieces.missing.iter().map(|(p, n)| Fault::MissingPieces { place: *p, pieces: *n }));
    faults.extend(pieces.altered.iter().map(|(p, n)| Fault::AlteredPieces { place: *p, pieces: *n }));
    if pieces.wrong_spares > 0 {
        faults.insert(Fault::WrongSpares { bundles: pieces.wrong_spares });
    }
    report.faults = faults.into_iter().collect();
    report
}

// a chunk's name and length
type Back = (Hash, u64);

// The bundles of files taken in an order drawn from the seed, while they fit
fn draw(cat: &Catalog, sent: &[(&Version, BTreeSet<Hash>)], most: u64, seed: u64) -> BTreeSet<Hash> {
    let cost = |b: &Hash| cat.bundles.get(b).and_then(|b| b.stripe.as_ref()).map_or(0, |s| s.piece_len.saturating_mul(s.n() as u64));
    let mut order: Vec<(Hash, &BTreeSet<Hash>)> = sent
        .iter()
        .map(|(v, b)| {
            let mut h = blake3::Hasher::new();
            for n in [seed, v.id.device, v.id.seq] {
                h.update(&n.to_le_bytes());
            }
            (*h.finalize().as_bytes(), b)
        })
        .collect();
    order.sort();
    let adding = |out: &BTreeSet<Hash>, b: &BTreeSet<Hash>| b.difference(out).map(cost).fold(0u64, u64::saturating_add);
    let mut out = BTreeSet::new();
    let mut spent = 0u64;
    for (_, b) in &order {
        let more = adding(&out, b);
        if spent.saturating_add(more) <= most {
            spent += more;
            out.extend(b.iter().copied());
        }
    }
    if out.is_empty() {
        // none fits: the least that is a file
        out.extend(order.iter().filter(|(_, b)| !b.is_empty()).min_by_key(|(_, b)| adding(&out, b)).into_iter().flat_map(|(_, b)| b.iter().copied()));
    }
    out
}

#[derive(Default)]
struct Pieces {
    missing: BTreeMap<u64, u64>,
    altered: BTreeMap<u64, u64>,
    wrong_spares: u64,
}

// A bundle from its pieces, every one of them read: a spare that is gone is
// a fault before the day it is needed
fn bundle(from: &Source, rec: &BundleRec, seen: &mut Pieces) -> Result<Vec<u8>, Error> {
    let stripe = rec.stripe.as_ref().ok_or(Error::Corrupt("a stored bundle without its record"))?;
    shared::check_stripe(stripe)?;
    let (k, m, len) = (stripe.k as usize, stripe.m as usize, stripe.piece_len as usize);
    let mut good: Vec<Option<Vec<u8>>> = vec![None; k + m];
    for (i, slot) in good.iter_mut().enumerate() {
        let name = piece_name(&stripe.bundle, stripe.k, stripe.m, i as u32);
        let holders: Vec<u64> = stripe.holders.iter().filter(|h| h.piece == i as u64).map(|h| h.place).collect();
        // repair may have moved it since the catalog was written
        let others = from.places.keys().copied().filter(|p| !holders.contains(p));
        let (mut gone, mut wrong, mut silent) = (vec![], false, false);
        for place in holders.iter().copied().chain(others) {
            match from.get(place, &name) {
                Got::Bytes(b) => match recovery::verified_piece(stripe, i, &b) {
                    Ok(data) => {
                        *slot = Some(data.to_vec());
                        break;
                    }
                    Err(_) => {
                        wrong = true;
                        *seen.altered.entry(place).or_default() += 1;
                    }
                },
                Got::Absent => gone.push(place),
                Got::Silence => silent = true,
            }
        }
        // a silent box may have it: that box is the fault
        if slot.is_none() && !wrong && !silent {
            let at = holders.first().or(gone.first()).copied().unwrap_or_default();
            *seen.missing.entry(at).or_default() += 1;
        }
    }
    // from k of them, and again from the k at the other end: a spare counts
    // only if it gives the same bytes back
    let have: Vec<usize> = (0..k + m).filter(|i| good[*i].is_some()).collect();
    let made = |only: &[usize]| {
        let some: Vec<Option<Vec<u8>>> = good.iter().enumerate().map(|(i, p)| p.clone().filter(|_| only.contains(&i))).collect();
        erasure::restore_data(&some, k, m, len).map(|d| erasure::join(&d, k, stripe.len as usize))
    };
    let bytes = made(&have[..k.min(have.len())])?;
    if have.len() > k && made(&have[have.len() - k..]).ok().as_ref() != Some(&bytes) {
        seen.wrong_spares += 1;
    }
    Ok(bytes)
}

// Whether the chunk opens from its bundle to the contents its name was made of
fn chunk(state: &State, rec: &BundleRec, bytes: &[u8], id: &Hash, len: u64) -> Result<(), Error> {
    let at = state.cat.chunks.get(id).ok_or(Error::Corrupt("chunk"))?;
    if len > crate::pipeline::MAX_CHUNK as u64 {
        return Err(Error::Corrupt("chunk size"));
    }
    let end = at.offset.checked_add(at.sealed as u64).ok_or(Error::Corrupt("chunk range"))?;
    let mut sealed = bytes.get(at.offset as usize..end as usize).ok_or(Error::Corrupt("chunk range"))?.to_vec();
    let key = match &at.key {
        Some(k) => k,
        None => &state.ring.gen(rec.gen)?.data,
    };
    crypto::open_chunk(key, state.ring.naming(), id, &mut sealed, &mut vec![0; len as usize])
}
