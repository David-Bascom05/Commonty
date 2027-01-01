#[path = "upload.rs"]
mod upload;
pub use upload::{Prepared, Upload};
#[path = "memo.rs"]
mod memo;
#[path = "take.rs"]
mod take;
pub use take::{take_reader, take_reader_on, Held, TakeStep, STEP};
#[path = "direct.rs"]
mod direct;
pub use direct::{Cached, Direct};

#[path = "missing.rs"]
mod missing;
#[path = "filing.rs"]
pub mod filing;
#[path = "granting.rs"]
pub mod granting;
#[path = "whole.rs"]
mod whole;
pub use missing::{Look, Resend, ShortBundle, Untold, LOOKS_APART};
#[path = "plan.rs"]
mod plan;
pub use plan::{FilePlan, Plans};
#[path = "here.rs"]
mod here;
pub use here::{forget_here, HereFile, Piece};
#[path = "arrival.rs"]
mod arrival;
pub use arrival::Read as FileRead;
#[path = "recovery_client.rs"]
mod recovery_client;
pub use recovery_client::{Protection, ProtectionStatus, VerificationStatus};
#[path = "based.rs"]
mod based;
#[cfg(test)]
#[path = "listed.rs"]
mod listed;
#[path = "last_word.rs"]
mod last_word;
pub use based::{safe_name, Saved};
use based::{usable_name, Base};
#[path = "drive.rs"]
mod drive;
pub use drive::Since;
pub(crate) use drive::is_folder_entry;
#[path = "seen.rs"]
mod seen;
pub use seen::FolderMove;
#[path = "backup.rs"]
mod backup;
pub use backup::{
    BackupEntry, BackupId, BackupRecord, BackupSize, Check, Estimate, ReadBack, Session, SessionId,
    BACKUPS, RECENTLY_DELETED, SESSION_LAPSE,
};
use crate::account::{newer_anchored, Account, Member, ACCOUNT};

// how long a box's word on taking checkpoints is kept before it is asked again
const CAPS_FOR: std::time::Duration = std::time::Duration::from_secs(3600);
use crate::boxes::{DirStore, Faults, PieceStore};
use crate::catalog::{
    frame_record, log_header, log_record, read_log_with, record_payload, BoxRec, BundleRec,
    BundleState, Catalog, ChunkLoc, ChunkRef, Entry, Setting, Stray,
};
use crate::codec::Writer;
use crate::crypto::{self, chunk_id, random_bytes, seal};
use crate::erasure;
use crate::folder::{atomic_write, Dir, Folder, Turn};
use crate::health::{Health, HEALTH};
use crate::inbox;
use crate::kept;
use crate::keys::{
    fingerprint_bytes, seal_to, show_fingerprint, DeviceKey, FileDeviceKey, GenKeys, Key,
    KeySigner, Keys, Ring, Signers,
};
use crate::locate;
use crate::piece::{self, Header};
use crate::pipeline::{self, BUNDLE_TARGET};
use crate::repair::{self, Fleet};
use crate::stripe::{hex, keep_name, parse_stripe_name, piece_name, stripe_name, Keep, Stripe};
use crate::Error;
use commonty_storage_core::account::next_rewrite;
use commonty_storage_core::durable::Holder;
use commonty_storage_core::gc::{bundle_fate, live_set, BundleFate};
use commonty_storage_core::history::{default_policy, thin, Policy};
use commonty_storage_core::index::{
    conflict_name, contains_id, Version, VersionId,
};
use commonty_storage_core::nearest::{by_distance, nearest};
use commonty_storage_core::order::Hash;
use commonty_storage_core::place::{
    choose, local_first, may_take_local, roomy_disks, spread, up_boxes, up_disks, up_regions,
    Place, Spread, LOCAL_FILE,
};
use commonty_storage_core::ratio::{
    self, effective_ratio, in_folder, ratio_for, valid_ratio, Step,
};
use rayon::prelude::*;
use std::cmp::Reverse;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

// Process-wide admission also bounds different clients/bundles, not just
// duplicate reads of one bundle. No payload is retained in these lock slots.
static REBUILD_LOCKS:[Mutex<()>;2]=[Mutex::new(()),Mutex::new(())];

// A large file is read by workers of its own: each waits on a box for as long
// as its part takes, and with rayon's own all waiting so, nothing else in the
// program that uses them went on (a sync, a small file) until it was read
fn apart<T: Send>(large: bool, read: impl FnOnce() -> T + Send) -> T {
    static WORKERS: std::sync::LazyLock<Option<rayon::ThreadPool>> =
        std::sync::LazyLock::new(|| rayon::ThreadPoolBuilder::new().thread_name(|i| format!("large-read-{i}")).build().ok());
    match WORKERS.as_ref().filter(|_| large) {
        Some(workers) => workers.install(read),
        None => read(),
    }
}

// `read` of each of a bundle's few parts at once, each on a thread of its own:
// they wait on boxes, and never on one of rayon's workers
fn at_once<A: Sync, T: Send>(parts: &[A], read: impl Fn(&A) -> Result<T, Error> + Sync) -> Result<Vec<T>, Error> {
    if let [one] = parts {
        return Ok(vec![read(one)?]);
    }
    std::thread::scope(|scope| {
        let each: Vec<_> = parts.iter().map(|p| scope.spawn(|| read(p))).collect();
        each.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

// files above this size that change often thin their history by default
pub use commonty_storage_core::history::LARGE_FILE;
// how long a pin holds if its save never finishes (a crash)
pub const PIN_FOR: u64 = 86_400;
/// What a save is refused with when the account may keep no more
pub const ALLOWANCE_FULL: &str = "this account's storage allowance is full";
// the log is folded into a fresh catalog once it grows past this
pub const LOG_LIMIT: u64 = 32 * 1024 * 1024;
// Each save logs its open bundle's whole record, so a bundle takes so many
// chunks at most; far fewer once that many wait to be sent (an import), where
// the records of every save add up to the log's size
const BUNDLE_CHUNKS: usize = 1024;
const IMPORT_CHUNKS: usize = 192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    // the name to show and to ask for: the path, or its conflict name
    pub name: String,
    pub path: String,
    pub version: VersionId,
    pub size: u64,
    pub time: u64,
    pub conflict: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub version: VersionId,
    // where it was: the path asked for, or an earlier name before a rename
    pub path: String,
    pub time: u64,
    pub size: u64,
    pub deleted: bool,
    pub device: String,
}

// The parts of a sync's half and how long each took, one line of the log when
// the half was long: no names of files, people or boxes
struct Steps {
    began: std::time::Instant,
    last: std::time::Instant,
    took: Vec<(&'static str, u128)>,
}

impl Steps {
    fn begin() -> Steps {
        let now = std::time::Instant::now();
        Steps { began: now, last: now, took: Vec::new() }
    }
    fn done(&mut self, what: &'static str) {
        let now = std::time::Instant::now();
        self.took.push((what, (now - self.last).as_millis()));
        self.last = now;
    }
    fn say(&self, of: &str) {
        let all = self.began.elapsed().as_millis();
        if all >= 500 {
            let parts: Vec<String> = self.took.iter().map(|(w, ms)| format!("{w} {ms}")).collect();
            eprintln!("storage: a sync's {of}: {all} ms: {}", parts.join(", "));
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FlushReport {
    pub uploaded: usize,
    pub migrated: usize,
    // pieces earlier attempts left behind, now deleted
    pub strays: usize,
    pub warnings: Vec<String>,
    // stopped at `flush_budget` with bundles still to upload: flush again
    pub more: bool,
}

// the device's own version counter at its last recovery commit from a
// flush, and how it went: "ok" (protected), "best-effort <time>" or
// "failed <time>"
// there while something saved here is not yet sent (writes.rs)
pub(crate) const UNSENT: &str = "unsent";
// Where uploads on their way write (`Catalog::strays`), beside the catalog: an
// upload begins with these few bytes on the disk, not the whole catalog. Sealed
// as the catalog is, and of the catalog last written whole, which has the notes
// from before it: one written since makes them void. 0.46 does not know the
// file: the pieces of an upload cut short may then stay on the boxes, unused
const UPLOADS: &str = "uploads";
pub(crate) const FLUSH_COMMITTED: &str = "recovery-flush-seq";
// this device's mark on the boxes, and the last commit it made for others
const COVERED: &str = "recovery-covered";
const COVER_TRIED: &str = "recovery-cover-tried";

// why no good copy of a piece came: every box that should have it answered and
// none does, or one of them did not answer
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoPiece {
    Bad,
    Unknown,
}

#[derive(Clone, Debug, Default)]
pub struct SyncReport {
    pub devices: usize,
    pub published: usize,
    pub flush: Option<String>,
    // the flush stopped at its budget with bundles still to upload
    pub more: bool,
    // the account was taken back with the recovery key: records were signed
    // again (nothing is re-encrypted)
    pub resynced: bool,
    // every box of the account, known before or learned in this sync, gave its
    // list, and every other device's catalog listed there was read or already
    // known
    pub whole: bool,
    // boxes of the account, those that gave their list, and the account's
    // devices whose catalog a list named and no box gave readable
    pub boxes: usize,
    pub listed: usize,
    pub unread: usize,
}

impl SyncReport {
    /// Whether this device now has what the others wrote, as far as the boxes
    /// that answered tell: at least one did, and every catalog named was read
    pub fn took_in(&self) -> bool {
        self.listed > 0 && self.unread == 0
    }
}

/// What a sync took in, still to save and tell (`sync_finish`): the lists
/// each place gave, and whether it stopped before taking anything in.
#[derive(Debug, Default)]
pub struct Taken {
    pub report: SyncReport,
    listed: HashMap<u64, Vec<String>>,
    // catalogs of devices taken off the account, taken in: (device, place)
    left: Vec<(u64, u64)>,
    done: bool,
    // the flush's second part, still to do
    rest: Option<(FlushReport, std::time::Instant)>,
    // the client that took it in
    by: Option<Arc<crate::writes::Writes>>,
}

#[derive(Clone, Debug, Default)]
pub struct GcReport {
    // mostly-unused bundles whose live chunks moved to a new bundle
    pub repacked: usize,
    // pieces earlier upload attempts left behind, now deleted
    pub strays: usize,
    pub condemned: usize,
    pub deleted: usize,
    pub waiting_for_devices: usize,
    pub worth_repacking: usize,
}

#[derive(Clone, Debug)]
pub struct BoxStatus {
    pub rec: BoxRec,
    pub up: bool,
    pub free: u64,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub boxes: Vec<BoxStatus>,
    pub files: usize,
    pub stored_bundles: usize,
    pub pending_bundles: usize,
    // the weakest stripe's spread: what the owner can count on
    pub worst: Option<Spread>,
    pub ratios: Vec<RatioLine>,
    pub history: HistoryUse,
    pub warnings: Vec<String>,
}

// What history costs: bytes only old versions (and deleted files) still use,
// beside what the current files use. Shared chunks count as current.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryUse {
    pub current_bytes: u64,
    pub history_bytes: u64,
    pub old_versions: u64,
}

// What draining a box did: pieces moved off it, and pieces still on it
// because their box did not answer or a copy did not check out (`waiting`),
// or no other place had room (`no_room`)
/// What a device put on a box for the owner's other devices to take in
/// (docs/design/add-key.md): no catalog names it, so whatever empties a box
/// asks the box itself.
pub const DROPS: &str = "drops/";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drain {
    pub moved: u64,
    pub waiting: u64,
    pub no_room: u64,
}

// the history alert: old versions using at least this much, and at least this
// share of everything stored
pub const HISTORY_ALERT_BYTES: u64 = 1_000_000_000;
pub const HISTORY_ALERT_PERCENT: u64 = 50;

// a target ratio, the folders that ask for it, and how many bundles are
// stored at which effective ratio
#[derive(Clone, Debug)]
pub struct RatioLine {
    pub folders: Vec<String>,
    pub target: (u64, u64),
    pub effective: Vec<((u64, u64), usize)>,
}

// how long a hand-over waits before it offers the chain to the boxes again
pub const HAND_OVER_RETRY: u64 = 3;

// a device's catalog's mark is kept beside it, `index/<device>.<change key>`
// (one list reads both); a release before marks takes one for a catalog it
// cannot open, and passes over it
const MARKS: &str = "index/";
// a place told of an unchanged catalog again after this long (seconds)
const TELL_AGAIN: u64 = 3600;
// how long a place is left to what others say there before it is told anyway
const QUIET_MOST: u64 = 86_400;
// the change key, the two devices and their marks, and since when
type Quiet = (String, Vec<(u64, String)>, u64);
// how old the time a place last answered grows before it is written again
const SEEN_STEP: u64 = 60;
// a device's catalog's name under index/: its device id, 16 hex digits
fn device_name_ok(d: &str) -> bool {
    d.len() == 16 && d.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// a known box's spec once the fleet's list names it as `fresh`: its house
// address when it had none, and its transport addresses as named now (a box
// kept before it named them was never followed on the transport)
fn learned_path(old: &str, fresh: &str) -> String {
    let param = |p: &str, k: &str| p.split_once('?').and_then(|(_, q)| q.split('&').find_map(|kv| kv.strip_prefix(k)).map(str::to_string));
    let (head, query) = old.split_once('?').unwrap_or((old, ""));
    let mut pairs: Vec<String> = query.split('&').filter(|p| !p.is_empty()).map(str::to_string).collect();
    if let (None, Some(d)) = (param(old, "direct="), param(fresh, "direct=")) {
        pairs.insert(0, format!("direct={d}"));
    }
    if let Some(u) = param(fresh, "udp=").filter(|u| !u.is_empty()) {
        pairs.retain(|p| !p.starts_with("udp="));
        pairs.insert(0, format!("udp={u}"));
    }
    if pairs.is_empty() {
        head.to_string()
    } else {
        format!("{head}?{}", pairs.join("&"))
    }
}

// what a health record says, its time aside
type HealthSaid = (u64, u64, u64, u64);

// what changed in a shared catalog, leaving out the times places last
// answered and the save count, which move every sync
fn quiet_hash(c: &Catalog) -> [u8; 32] {c.quiet_digest(false)}

// A folder's setting in place of the one there, and later than it, whatever
// the clock says: devices take the latest
fn put_setting<T>(settings: &mut Vec<Setting<T>>, folder: String, value: T, now: u64, device: u64) {
    let last = settings.iter().find(|s| s.folder == folder).map(|s| s.time);
    let time = last.map_or(now, |t| now.max(t.saturating_add(1)));
    settings.retain(|s| s.folder != folder);
    settings.push(Setting { folder, value, time, device });
}

/// A file's recorded hash: its chunks' names and lengths, each name a hash of
/// the chunk's contents, both keyed to the owner
pub(crate) fn manifest_id(naming: &Key, refs: &[ChunkRef]) -> Hash {
    let mut w = Writer::default();
    w.raw(b"manifest");
    for r in refs {
        w.raw(&r.id);
        w.u64(r.len);
    }
    chunk_id(naming, &w.buf)
}

pub(crate) fn change_key_of(c: &Catalog) -> String {crate::stripe::hex(&c.quiet_digest(true)[..12])}

/// Whether a device holding `held` follows `offered`, as far as hand-overs a
/// device signed go (a lost recovery key replaced): only at the root it stands
/// on (`anchor`: the users log's, or the recovery key it was set up with).
/// With no anchor such a hand-over is refused, fail closed; the one exception
/// is a device with no chain and no anchor at all (being approved), which
/// takes what its approver wrote
pub fn follows_device_hand_over(held: &Account, offered: &Account, anchor: Option<Key>) -> bool {
    if held.links.is_empty() && anchor.is_none() {
        return true;
    }
    let from = held.common(offered);
    let by_device = offered
        .links
        .iter()
        .enumerate()
        .skip(from.max(1))
        .any(|(i, l)| l.hand_over.is_some() && l.signer != offered.root_at(i));
    !by_device || anchor.is_some_and(|k| offered.root() == k)
}

/// Places as an admission saw them: id, home, region, up, authority, latched.
type Topology = Vec<(u64, u64, u64, bool, [u8; 32], bool)>;

// the device made its account or read it with every box answering
const CONFIRMED: &str = "account-confirmed";
// devices taken out as hostile, one key a line (Client::note_hostile)
const HOSTILE: &str = "hostile-devices";

/// What a client is told of the fleet. It is needed to make a client with a
/// device key, so the app cannot forget it: without the storage Worker's key
/// the client believes no word on where boxes are, and every box is one home.
/// The key is kept beside the catalog; a service that moves to a new one is
/// followed by giving the new one (the app's comes with each release).
#[derive(Clone, Copy, Debug)]
pub struct FleetConfig {
    /// the storage Worker's public key (fleet.json `storageWorkerKey`)
    pub worker_key: Option<[u8; 32]>,
    /// a save is stored as best it can be and protected after, never refused
    /// for want of protection
    pub store_first: bool,
}

impl FleetConfig {
    /// The command line and tests: the key is given by hand
    /// (`set_worker_key`), and a protected account's save waits for its homes
    pub const TOOL: FleetConfig = FleetConfig { worker_key: None, store_first: false };

    pub fn app(worker_key: Option<[u8; 32]>) -> FleetConfig {
        FleetConfig { worker_key, store_first: true }
    }
}

/// A bundle's new name by the one it had
pub(crate) type Renamed = Arc<Mutex<HashMap<Hash, Hash>>>;

// A bundle's file in `cache`, under the name it got since if it has one: a
// box may have refused that one, and the next
pub(crate) fn cached_file(cache: &Path, renamed: &Renamed, bundle: &Hash) -> std::io::Result<File> {
    let mut name = *bundle;
    loop {
        match File::open(cache.join(hex(&name))) {
            Ok(f) => return Ok(f),
            // each name is new when it is given: the list ends
            Err(e) => match renamed.lock().unwrap_or_else(|e| e.into_inner()).get(&name) {
                Some(new) => name = *new,
                None => return Err(e),
            },
        }
    }
}

// Whether two files hold the same: read only as far as they do
fn same_bytes(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(b.read(&mut y)? == 0);
        }
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

pub struct Client {
    // told of every save (writes.rs); shared with read copies
    writes: Arc<crate::writes::Writes>,
    // which files are on this device alone, said beside the catalog (unsent.rs)
    pub(crate) alone: crate::unsent::Alone,
    // bundles looked for under another ratio in vain, not looked for again
    // until a sync takes something in or other boxes answer; and the boxes
    // that answered the last one. Shared with the read copies
    in_vain: Arc<Mutex<HashSet<Hash>>>,
    // the names bundles got here before they were sent, by the ones they had:
    // a read begun before finds the file. Shared with read copies and plans
    renamed: Renamed,
    // bundles this client made and no box was told of: no other device
    // writes pieces of them yet (clean_strays). Not kept on the disk: one
    // from an earlier start may have been told of since
    untold: Mutex<HashSet<Hash>>,
    // bundles that have the name they go to the boxes under (`name_to_send`)
    own_name: HashSet<Hash>,
    // the names waiting bundles get when it is their turn, by the ones they have
    next_name: HashMap<Hash, Hash>,
    // files of names given up, to go once the catalog on the disk has the new
    old_files: Vec<(Hash, Hash)>,
    // what the boxes listed when old pieces last had to wait (drop_migrated)
    looked: BTreeSet<String>,
    reached: Vec<u64>,
    // what another device saved and is still on its way (arrival.rs)
    coming: Arc<arrival::Coming>,
    pub(crate) dir: Dir,
    // this device's own key pair: it signs records and requests, and opens
    // the generations sealed to it
    device: Arc<dyn DeviceKey>,
    // every owner key generation this device can open
    ring: Ring,
    // the owner's account: who its devices are, which generation is current
    account: Account,
    // the recovery key, only while this device is not in the account yet
    root: Option<Keys>,
    // the device key is held elsewhere (the app's key store): no key file is
    // read or written here, and the ring lives in memory only (open_with)
    held: bool,
    // a chain the boxes offered that takes every vouched device away with no
    // vouched one taking part: not followed (`Account::strips_vouched`); the
    // owner answers it by replacing the recovery key from here
    pub stripped: bool,
    // the root in force the users log holds for this account (the app sets
    // it from the checked log): a chain from a checkpoint is taken only from
    // this root or the root of the chain held, never for its length
    pub root_anchor: Option<Key>,
    // the most bytes of sealed chunks this owner keeps, when its account has
    // a fixed allowance (a declared account: accounts.md, Declared accounts);
    // a save past it is refused before anything is written
    pub limit: Option<u64>,
    // each box's word on taking chains from a checkpoint, by place
    checkpoint_caps: HashMap<u64, (Option<bool>, std::time::Instant)>,
    // what a sync last told each place of this device's catalog (its change
    // key, when), and which of the other devices' catalogs it took in (their
    // marks): a sync with nothing new writes and reads no catalog
    told: HashMap<u64, (String, u64)>,
    taken: HashMap<u64, String>,
    // what each of those catalogs said (`Catalog::said_digest`): one that
    // says what this device would is not said again (`tell`)
    said: HashMap<u64, [u8; 32]>,
    // on a place, the two that said what this device would at a change key,
    // each with the mark it said it under, and since when: nothing more is
    // written there while both stay, for a day at most
    quiet_for: HashMap<u64, Quiet>,
    // when the catalog of a device taken off the account was first seen on a
    // place (last_word.rs)
    left_seen: HashMap<(u64, u64), u64>,
    // what devices taken off the account had signed (left.rs)
    pub(crate) left: crate::left::Read,
    health_told: Mutex<Option<(HealthSaid, u64)>>,
    // results of walks over the whole catalog (memo.rs)
    memo: Mutex<memo::Memo>,
    // the catalog as last on the disk, its times places answered aside
    // (`quiet_hash`): a sync that changed only those times does not save
    saved: Option<[u8; 32]>,
    // the catalog and the log on the disk do not hold all of this one (a sync
    // took something in, `sync_take`; a write failed): the next commit saves
    // the whole catalog, flushed, not a log record on the older one
    unsaved: bool,
    // the account may only read (closed, or banned with downloads left):
    // the boxes refuse this device's catalog, so a sync takes the others' in
    // without it (nothing is cleaned up for such an account, so nothing
    // waits on knowing this device)
    reading_only: bool,
    // with a held key, the catalog and its log are sealed under this at
    // rest; it is sealed to the device key in `local-key`
    local: Option<Key>,
    recovery_revalidation_failed: bool,
    // the commit under way moving stored pieces to other homes: when it
    // began, and whether it left some for the next one
    respread_began: Option<std::time::Instant>,
    respread_left: bool,
    recovery_facts: Mutex<recovery_client::RecoveryFacts>,
    recovery_metadata_gc:Mutex<Option<std::fs::ReadDir>>,
    recovery_admission: Option<(String, Topology)>,
    // the boxes and homes the last commit's self-checks ran with
    recovery_checked: Option<Topology>,
    pub cat: crate::catalog::Shared,
    pub(crate) stores: HashMap<u64, Arc<dyn PieceStore>>,
    // a box's other disks, each a place of its own beside the box's
    // (commonty_storage_core::disks): its place and the box's. Asked of the
    // box each time the client connects, so never kept in the catalog
    disk_places: Vec<(u64, u64)>,
    // pieces' headers as read, shared with the read copies (by fingerprint,
    // so one header never stands for another piece)
    headers: Arc<Mutex<HashMap<Hash, Arc<Header>>>>,
    // fixed time for tests and the simulation; otherwise the clock
    pub clock: Option<u64>,
    // the places that answered the last sync or repair (keeps_context)
    answered: BTreeSet<u64>,
    // injected crashes for the device's own files
    pub faults: Option<Arc<Faults>>,
    // who may rebuild which piece (the Worker's job in the fleet)
    pub arbiter: Arc<dyn repair::Arbiter>,
    // the Worker's public key, kept beside the catalog: only receipts it
    // signed count as rebuilds this device has seen
    pub worker_key: Option<[u8; 32]>,
    // the app's client (FleetConfig::app): a save is stored wherever it can be and
    // protected after (commit_recovery), never refused for want of it
    pub(crate) store_first: bool,
    // where boxes are, as the Worker signed it and the owner named homes
    // (locate.rs), kept beside the catalog
    seen: Vec<locate::Seen>,
    named: Vec<locate::Named>,
    // each box's home as the boxes worked it out from what they saw of each
    // other (homes.rs), by box key; kept beside the catalog
    observed: std::collections::BTreeMap<[u8; 32], String>,
    // the storage Worker's copy of the account (the relay's): read with the
    // boxes', and told of a newer one at once
    pub account_service: Option<Arc<dyn AccountService>>,
    // the most one flush spends uploading before it stops between bundles
    // and says there is more (the app's client goes back to the window
    // between turns); None uploads everything
    pub flush_budget: Option<std::time::Duration>,
    // saves of the inbox that could not be taken in: when each is tried
    // again, and how often it was (take_inbox)
    held_saves: BTreeMap<String, (u64, u32)>,
    // sealed bundles go up by `take_upload` and its steps (the app's
    // uploader), never inside a flush, so a sync holds the client briefly
    pub upload_elsewhere: bool,
    /// The keep records due are signed beside the client (`keeps_due`),
    /// never inside a sync
    pub keeps_elsewhere: bool,
    /// Nothing is uploaded until a sync has taken in what the boxes hold
    /// from the other devices: this device's folder may be older than that
    pub take_in_first: bool,
    // why a box has not taken this device's catalog, by place (`left_out`)
    refused: BTreeMap<u64, String>,
    // the owner's own home, named by one of its boxes (`own-home` beside the
    // catalog): large files keep a data piece there
    pub own_home: Option<String>,
    // boxes taken off the account (mine.rs): no new piece of this owner goes
    // there, and `drain` moves those it holds elsewhere; by place, with the
    // time of the removal it follows (`drained` beside the
    // catalog, by place)
    pub drained: BTreeMap<u64, u64>,
    // uploads each of them last said it still holds for this owner that no
    // device has taken in (`DROPS`): `drained-uploads`, beside it
    uploads_at: BTreeMap<u64, u64>,
    // how near each box is, nearest read first (the network layer feeds it)
    pub ranker: Arc<dyn Ranker>,
    // repair's bytes-per-second budget, from the catalog's repair_rate
    pub throttle: Arc<repair::Throttle>,
    // the account the boxes hold left this device's chain at a link the
    // recovery key signed (a take-back): the next sync re-reads and rewrites
    resync: bool,
    // changes since the last save, waiting for the next log record
    pub(crate) pending: Vec<Entry>,
    // bytes in the log file
    log_len: u64,
    // the notes of uploads in the catalog on the disk
    noted: Vec<crate::catalog::Stray>,
    /// The top folders ("photos/", "" for none) this client saved or deleted
    /// something in, for whoever holds it to tell of and empty (the app's
    /// device). Not what a sync brought
    pub changed_in: BTreeSet<String>,
    // a read copy (`read_copy`): reads only; it writes nothing beside the
    // catalog and tells the boxes nothing
    copy: bool,
    // folders whose small files' sealed chunks stay on this device once
    // read (`keep/`, docs/design/storage.md, Reading on the device): none
    // unless the app names them
    pub keep_prefixes: Vec<String>,
    // those of them that an app cannot open without: once read here, they
    // stay for as long as they are current, and are not counted in the bound
    pub keep_always: Vec<String>,
    // what is here of the boxes' files, kept or opened lately (here.rs)
    pub(crate) here: Arc<here::Here>,
    /// Folders whose files an app keeps in a cache of its own once opened:
    /// what was opened lately has no second copy of them
    pub cached_apart: Vec<String>,
    // a read copy's sitting: set when the device locks, after which the copy
    // decrypts nothing more (checked before every chunk is opened), whoever
    // still holds it
    pub revoked: Option<Arc<std::sync::atomic::AtomicBool>>,
    // this program's hold on `dir` (folder.rs); a read copy has none. The last
    // field, so the last to go: all else of the client is gone before another
    // program may open the folder
    folder: Option<Folder>,
}

// what a revoked read copy hands out for the generations' keys: none
static NO_RING: Ring = Ring { gens: BTreeMap::new() };

// what a revoked read copy hands out for the device key: its public halves,
// and nothing that unseals or signs (a signature of zeros verifies nowhere)
struct RevokedKey {
    public: Key,
    seal: Key,
}

impl KeySigner for RevokedKey {
    fn public(&self) -> Key {
        self.public
    }
    fn sign(&self, _: &[u8]) -> [u8; 64] {
        [0; 64]
    }
}

impl DeviceKey for RevokedKey {
    fn seal_public(&self) -> Key {
        self.seal
    }
    fn unseal(&self, _: &[u8]) -> Result<Vec<u8>, Error> {
        Err(Error::Refused("locked".into()))
    }
}

// what a read leaves on the device of a chunk that a box sent
#[derive(Clone, Copy, PartialEq)]
enum Stay {
    No,
    // a small state file's, in `keep/`
    Small,
    // the same of what an app cannot open without (`keep_always`)
    Always,
    // a file a person opened, in `here/`
    Lately,
}

/// The largest file whose chunks are kept on the device (`keep_prefixes`)
pub const KEEP_FILE_MAX: u64 = 4 << 20;
/// The most the kept chunks take on the device; the least recently read go first
pub const KEEP_TOTAL_MAX: u64 = 32 << 20;
const KEEP: &str = "keep";

// How a device reaches a box: the key it signs requests with, and whose
// records it asks for (boxes keep each owner's apart)
#[derive(Clone)]
pub struct Access {
    pub signer: Arc<dyn KeySigner>,
    pub owner: Option<Key>,
    // the owner's account, for whatever carries requests and must know which
    // devices are the owner's (the storage Worker's relay)
    pub account: Option<Vec<u8>>,
}

fn private_dir(dir: &Path) -> Result<(), Error> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        b.mode(0o700);
        b.create(dir)?;
        // an existing directory is tightened too
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    b.create(dir)?;
    Ok(())
}

// the stand-in for the Worker when a device repairs on its own: its receipts
// must still be trusted after the device restarts, by every device
fn local_arbiter(naming: &Key) -> repair::LocalArbiter {
    repair::LocalArbiter::from_seed(blake3::derive_key(
        "commonty storage 2026-12 local arbiter",
        naming,
    ))
}

fn read_key(dir: &Path, name: &str) -> Result<Option<Key>, Error> {
    match fs::read(dir.join(name)) {
        Ok(b) => Ok(Some(b.try_into().map_err(|_| Error::Corrupt("key file"))?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn device_key(dir: &Path) -> Result<Arc<dyn DeviceKey>, Error> {
    let secret = match read_key(dir, "device-key")? {
        Some(s) => s,
        None => {
            let s: Key = random_bytes()?;
            crate::boxes::atomic_write(dir, "device-key", &s, None)?;
            s
        }
    };
    Ok(Arc::new(FileDeviceKey::from_secret(secret)))
}

const LOCAL_MAGIC: &[u8; 8] = b"CTYLOCL1";
const CATALOG_AAD: &[u8] = b"commonty catalog at rest";
const UPLOADS_AAD: &[u8] = b"commonty uploads at rest";

fn log_aad(snapshot: u64) -> Vec<u8> {
    [&b"commonty log at rest "[..], &snapshot.to_le_bytes()].concat()
}

// The key the catalog is sealed under on this device, itself sealed to the
// device key: made the first time, opened only while the device key is.
fn local_key(dir: &Path, device: &dyn DeviceKey) -> Result<Key, Error> {
    match fs::read(dir.join("local-key")) {
        Ok(b) => {
            let body = b
                .strip_prefix(&LOCAL_MAGIC[..])
                .ok_or(Error::Corrupt("local key"))?;
            device
                .unseal(body)?
                .try_into()
                .map_err(|_| Error::Corrupt("local key"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let k: Key = random_bytes()?;
            let sealed = seal_to(&device.seal_public(), &k)?;
            crate::boxes::atomic_write(
                dir,
                "local-key",
                &[&LOCAL_MAGIC[..], &sealed].concat(),
                None,
            )?;
            Ok(k)
        }
        Err(e) => Err(e.into()),
    }
}

fn set_up(dir: &Path) -> bool {
    dir.join("account").exists() || dir.join("key").exists()
}

fn hash64(s: &str) -> u64 {
    let h = blake3::hash(s.as_bytes());
    u64::from_le_bytes(h.as_bytes()[..8].try_into().unwrap_or_default())
}

fn clean_path(path: &str) -> Result<String, Error> {
    let p: Vec<&str> = path
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if p.is_empty() || p.contains(&"..") {
        return Err(Error::Refused(format!("not a usable path: {path:?}")));
    }
    Ok(p.join("/"))
}

fn stronger(a: (u64, u64), b: (u64, u64)) -> (u64, u64) {
    // more parity first, then the smaller k (a larger share of spare)
    if (a.1, u64::MAX - a.0) >= (b.1, u64::MAX - b.0) {
        a
    } else {
        b
    }
}

// One chunk of a shared file: its name, length, own key, the plain BLAKE3
// hash a reader without the naming key holds it to (crypto::open_chunk_hashed),
// and where its sealed bytes sit in which stripe.
#[derive(Clone, Debug)]
pub struct SharedChunk {
    pub id: Hash,
    pub len: u64,
    pub key: Key,
    pub hash: Hash,
    pub offset: u64,
    pub sealed: u32,
    pub stripe: Stripe,
}

// What a revoke did: the device cut off, the generation new writes use, the
// records signed anew; nothing re-encrypted.
#[derive(Clone, Debug, Default)]
pub struct RevokeReport {
    pub device: u64,
    pub gen: u64,
    // boxes that have not taken the revoke yet: it is pushed again at every
    // sync, and status says so until they have
    pub pending: Vec<u64>,
    pub resigned: usize,
    pub rewritten: usize,
}

// What replacing the recovery key did: the generation it moved to, the boxes
// still to take the hand-over (pushed again at every sync), and the
// re-sealing done so far; `later` when it was left to the next sync
#[derive(Clone, Debug, Default)]
pub struct HandOverReport {
    pub gen: u64,
    // devices the hand-over left out: listed by a root key alone, never
    // vouched for by another device; approve them again from this one
    pub dropped: Vec<String>,
    pub pending: Vec<u64>,
    pub resigned: usize,
    pub rewritten: usize,
    pub later: bool,
}

// What taking the account back will do; shown to the owner before it is done
#[derive(Clone, Debug)]
pub struct TakeBackPlan {
    // boxes holding a branch off this device's chain
    pub forks: usize,
    pub keep: Vec<Member>,
    pub removed: Vec<Member>,
    // the generation it moves to
    pub gen: u64,
    from: usize,
    longest: usize,
    base: Account,
}

// What taking the account back did: how many boxes held a branch, the
// devices that signed one and were revoked, and the boxes still to take it.
#[derive(Clone, Debug, Default)]
pub struct TakeBack {
    pub forks: usize,
    pub removed: Vec<u64>,
    pub pending: Vec<u64>,
}

impl Client {
    // A new owner: a new recovery key, and this device the account's first,
    // added by the root's signature. The device never keeps the master key.
    pub fn init(dir: &Path, device_name: &str) -> Result<(Client, String), Error> {
        let keys = Keys::generate()?;
        let recovery = keys.recovery_key();
        let mut c = Client::make(dir, device_name, keys.owner())?;
        c.ring.gens.insert(0, keys.gen0());
        let me = c.member();
        c.account.append(
            keys.signer(),
            0,
            keys.recovery_public(),
            vec![me],
            &keys.gen0(),
            None,
            &[],
        )?;
        c.arbiter = Arc::new(local_arbiter(c.ring.naming()));
        c.save_keys()?;
        c.save()?;
        c.confirm_account()?;
        Ok((c, recovery))
    }

    // a new device from the recovery key alone; add boxes and sync to get the files back
    pub fn recover(dir: &Path, device_name: &str, recovery: &str) -> Result<Client, Error> {
        Client::create(dir, device_name, Keys::from_recovery(recovery)?)
    }

    // The same for an account whose recovery key was replaced: the key no
    // longer names the account, so its name (the first root) is given too
    pub fn recover_account(
        dir: &Path,
        device_name: &str,
        recovery: &str,
        account: Key,
    ) -> Result<Client, Error> {
        Client::create_for(dir, device_name, Keys::from_recovery(recovery)?, account)
    }

    // A device set up with the recovery key: it adds itself to the account,
    // signed by the root, the first time it reaches a box, and then forgets
    // the recovery key. Until then the key waits in `recovery-pending`.
    pub fn create(dir: &Path, device_name: &str, keys: Keys) -> Result<Client, Error> {
        let owner = keys.owner();
        Client::create_for(dir, device_name, keys, owner)
    }

    // ... of the account named `owner`: the key's own for an account that never
    // replaced its recovery key; generation 0 comes from the first root alone
    pub fn create_for(
        dir: &Path,
        device_name: &str,
        keys: Keys,
        owner: Key,
    ) -> Result<Client, Error> {
        // which step failed, said with its error (a system that refuses a
        // file operation names no file)
        let at = |what: &'static str| move |e: Error| match e {
            Error::Io(e) => Error::Io(std::io::Error::new(e.kind(), format!("{what}: {e}"))),
            e => e,
        };
        let mut c = Client::make(dir, device_name, owner).map_err(at("make the device folder"))?;
        if owner == keys.owner() {
            c.ring.gens.insert(0, keys.gen0());
        }
        crate::boxes::atomic_write(dir, "recovery-pending", keys.master(), None).map_err(Error::from).map_err(at("write the pending key"))?;
        c.root = Some(keys);
        c.arbiter = Arc::new(local_arbiter(c.ring.naming()));
        c.save_keys().map_err(at("save the keys"))?;
        c.save().map_err(at("save the catalog"))?;
        Ok(c)
    }

    // A new owner whose device key is held elsewhere (the app's key store):
    // nothing secret is written to `dir`, the catalog is sealed at rest from
    // the start, and the recovery key is returned to be shown once.
    pub fn init_with(
        dir: &Path,
        device_name: &str,
        device: Arc<dyn DeviceKey>,
    ) -> Result<(Client, String), Error> {
        let keys = Keys::generate()?;
        let recovery = keys.recovery_key();
        let c = Client::init_generated_with(dir, device_name, &keys, device)?;
        c.confirm_account()?;
        Ok((c, recovery))
    }

    /// Register an internally generated new owner before creating bootstrap
    /// state. Supplied/recovered keys cannot enter this creation path.
    pub fn init_new_with(dir:&Path,device_name:&str,device:Arc<dyn DeviceKey>,
        register:impl FnOnce(&Keys)->Result<(),Error>)->Result<(Client,String),Error> {
        let keys=Keys::generate()?;
        register(&keys)?;
        let recovery=keys.recovery_key();
        let client=Self::init_generated_with(dir,device_name,&keys,device)?;
        client.confirm_account()?;
        Ok((client,recovery))
    }

    // the same with the root made by the caller (who signs with it first)
    pub fn init_keys_with(
        dir: &Path,
        device_name: &str,
        keys: &Keys,
        device: Arc<dyn DeviceKey>,
        fleet: FleetConfig,
    ) -> Result<Client, Error> {
        let mut c=Self::init_generated_with(dir,device_name,keys,device)?;
        c.join_fleet(fleet)?;
        Ok(c)
    }

    // Only callers which generated an unpredictable new owner in this process
    // may create bootstrap state. Supplied keys can belong to a prior account.
    fn init_generated_with(dir:&Path,device_name:&str,keys:&Keys,device:Arc<dyn DeviceKey>)->Result<Client,Error> {
        let mut c = Client::make_held(dir, device_name, keys.owner(), device)?;
        c.ring.gens.insert(0, keys.gen0());
        let me = c.member();
        c.account.append(
            keys.signer(),
            0,
            keys.recovery_public(),
            vec![me],
            &keys.gen0(),
            None,
            &[],
        )?;
        c.arbiter = Arc::new(local_arbiter(c.ring.naming()));
        c.save_keys()?;
        c.save()?;
        Ok(c)
    }

    // A device set up from the recovery key with its own key held elsewhere:
    // the root stays in memory only and adds this device to the account, with
    // a link it signs, at the first sync that reaches a box.
    pub fn create_with(
        dir: &Path,
        device_name: &str,
        keys: Keys,
        device: Arc<dyn DeviceKey>,
    ) -> Result<Client, Error> {
        let owner = keys.owner();
        Client::create_with_for(dir, device_name, keys, device, owner, FleetConfig::TOOL)
    }

    // ... of the account named `owner` (create_for)
    pub fn create_with_for(
        dir: &Path,
        device_name: &str,
        keys: Keys,
        device: Arc<dyn DeviceKey>,
        owner: Key,
        fleet: FleetConfig,
    ) -> Result<Client, Error> {
        let mut c = Client::make_held(dir, device_name, owner, device)?;
        if owner == keys.owner() {
            c.ring.gens.insert(0, keys.gen0());
        }
        c.root = Some(keys);
        c.arbiter = Arc::new(local_arbiter(c.ring.naming()));
        c.save()?;
        c.join_fleet(fleet)?;
        Ok(c)
    }

    fn make_held(
        dir: &Path,
        device_name: &str,
        owner: Key,
        device: Arc<dyn DeviceKey>,
    ) -> Result<Client, Error> {
        if set_up(dir) {
            return Err(Error::Refused(format!(
                "{} is already set up",
                dir.display()
            )));
        }
        private_dir(dir)?;
        let folder = crate::folder::hold(dir)?;
        // another program may have set it up while this one asked
        if set_up(dir) {
            return Err(Error::Refused(format!("{} is already set up", dir.display())));
        }
        private_dir(&dir.join("cache"))?;
        let local = local_key(dir, device.as_ref())?;
        let mut cat = Catalog {
            device: u64::from_le_bytes(random_bytes::<8>()?),
            device_name: device_name.to_string(),
            ..Catalog::default()
        };
        cat.devices.insert(cat.device, device_name.to_string());
        let mut c = Client::bare(dir, device, owner, cat);
        c.holds(folder);
        c.held = true;
        c.local = Some(local);
        Ok(c)
    }

    fn make(dir: &Path, device_name: &str, owner: Key) -> Result<Client, Error> {
        if set_up(dir) {
            return Err(Error::Refused(format!(
                "{} is already set up",
                dir.display()
            )));
        }
        // only the owner may look inside: made private before any key exists
        private_dir(dir)?;
        let folder = crate::folder::hold(dir)?;
        // another program may have set it up while this one asked
        if set_up(dir) {
            return Err(Error::Refused(format!("{} is already set up", dir.display())));
        }
        private_dir(&dir.join("cache"))?;
        let device = device_key(dir)?;
        let mut cat = Catalog {
            device: u64::from_le_bytes(random_bytes::<8>()?),
            device_name: device_name.to_string(),
            ..Catalog::default()
        };
        cat.devices.insert(cat.device, device_name.to_string());
        let mut c = Client::bare(dir, device, owner, cat);
        c.holds(folder);
        Ok(c)
    }

    fn bare(dir: &Path, device: Arc<dyn DeviceKey>, owner: Key, cat: Catalog) -> Client {
        Client {
            writes: Default::default(),
            alone: Default::default(),
            in_vain: Default::default(),
            renamed: Default::default(),
            untold: Default::default(),
            own_name: Default::default(),
            next_name: Default::default(),
            old_files: Vec::new(),
            looked: Default::default(),
            reached: Vec::new(),
            coming: Default::default(),
            recovery_revalidation_failed: false,
            respread_began: None,
            respread_left: false,
            recovery_admission: None,
            recovery_checked: None,
            recovery_facts: Mutex::new(Default::default()),
            recovery_metadata_gc:Mutex::new(None),
            dir: Dir::new(dir),
            folder: None,
            arbiter: Arc::new(local_arbiter(&[0; 32])),
            device,
            ring: Ring::default(),
            account: Account::new(owner),
            root: None,
            held: false,
            stripped: false,
            root_anchor: None,
            limit: None,
            checkpoint_caps: HashMap::new(),
            told: HashMap::new(),
            taken: HashMap::new(),
            said: HashMap::new(),
            quiet_for: HashMap::new(),
            left_seen: HashMap::new(),
            left: Default::default(),
            health_told: Mutex::new(None),
            memo: Default::default(),
            saved: None,
            unsaved: false,
            reading_only: false,
            local: None,
            cat: cat.into(),
            stores: HashMap::new(),
            disk_places: Vec::new(),
            headers: Arc::new(Mutex::new(HashMap::new())),
            clock: None,
            answered: BTreeSet::new(),
            faults: None,
            resync: false,
            pending: Vec::new(),
            log_len: 0,
            noted: Vec::new(),
            changed_in: BTreeSet::new(),
            copy: false,
            keep_prefixes: Vec::new(),
            keep_always: Vec::new(),
            here: Default::default(),
            cached_apart: Vec::new(),
            revoked: None,
            ranker: Arc::new(Flat),
            throttle: Arc::new(repair::Throttle::new(0)),
            worker_key: None,
            store_first: false,
            seen: Vec::new(),
            named: Vec::new(),
            observed: Default::default(),
            own_home: None,
            drained: BTreeMap::new(),
            uploads_at: BTreeMap::new(),
            account_service: None,
            flush_budget: None,
            held_saves: BTreeMap::new(),
            upload_elsewhere: false,
            keeps_elsewhere: false,
            take_in_first: false,
            refused: BTreeMap::new(),
        }
    }

    fn holds(&mut self, folder: Folder) {
        self.dir.held(&folder);
        self.folder = Some(folder);
    }

    /// For what writes beside this client in a folder of its own: only while
    /// this is still the newest client of the device's folder
    pub fn turn(&self) -> Turn {
        self.dir.turn()
    }

    /// Whether this device's folder was opened again since: this client, and
    /// its read copies, write nothing more (folder.rs, `Turn`)
    pub fn replaced(&self) -> bool {
        self.dir.writing().is_err()
    }

    // the ring and the account beside the catalog, readable by this device alone
    fn save_keys(&self) -> Result<(), Error> {
        if !self.held {
            atomic_write(
                &self.dir,
                "ring",
                &self.ring.encode(),
                self.faults.as_deref(),
            )?;
        }
        atomic_write(
            &self.dir,
            "account",
            &self.account.encode(),
            self.faults.as_deref(),
        )?;
        self.note_inbox_key()
    }

    // the public key saving while locked seals to (inbox.rs), kept current
    fn note_inbox_key(&self) -> Result<(), Error> {
        let (g, keys) = self.ring.current();
        if self.ring.gens.is_empty() {
            return Ok(());
        }
        let bytes = inbox::encode_key(g, &keys.inbox_public());
        if fs::read(self.dir.join(inbox::INBOX_KEY)).ok().as_deref() != Some(bytes.as_slice()) {
            atomic_write(&self.dir, inbox::INBOX_KEY, &bytes, None)?;
        }
        Ok(())
    }

    // What was saved while locked, opened and saved as any file; each item
    // goes once its save is in the catalog. How many were taken. One that
    // cannot be opened or saved is kept, marked (inbox::hold), and tried again
    // later; those after it are still taken. Only the device's own trouble (a
    // full disk) ends the round: the next would fare no better
    pub fn take_inbox(&mut self) -> Result<usize, Error> {
        let mut n = 0;
        inbox::set_apart(&self.dir)?;
        for name in inbox::items(&self.dir)? {
            if self.held_saves.get(&name).is_some_and(|(next, _)| self.now() < *next) {
                continue;
            }
            let at = inbox::at(&self.dir, &name);
            let sealed = match fs::read(&at) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                r => r.map_err(Error::from),
            };
            let taken = match sealed.and_then(|b| inbox::open_item(&self.ring, &b)).and_then(|(path, data)| Ok((clean_path(&path)?, data))) {
                Ok((path, data)) => {
                    // a held one is out of its turn: what was saved there
                    // since stays the current one, and this goes beside it,
                    // dated when it was made (the newest date has the name)
                    let made = inbox::saved_at(&name);
                    let base = match self.heads_of(&path).first() {
                        Some(h) if inbox::is_held(&name) && h.time >= made => Base::Late(made.min(h.time.saturating_sub(1))),
                        _ => Base::Head,
                    };
                    match self.put_at(path, &data, base) {
                        Err(Error::Io(e)) => return Err(e.into()),
                        done => done,
                    }
                }
                Err(e) => Err(e),
            };
            match taken {
                Ok(_) => {
                    self.save()?;
                    self.dir.remove(&at)?;
                    self.held_saves.remove(&name);
                    n += 1;
                }
                Err(e) => {
                    eprintln!("a save kept on this device, not taken in: {e}");
                    // tried again at the next unlock, and until then after a
                    // minute, doubling to six hours
                    let tries = self.held_saves.get(&name).map_or(0, |(_, t)| *t);
                    let next = self.now().saturating_add((60u64 << tries.min(9)).min(6 * 3600));
                    self.held_saves.insert(inbox::hold(&self.dir, &name)?, (next, tries.saturating_add(1)));
                }
            }
        }
        Ok(n)
    }

    // boxes reachable as directories here, one another device added too. One
    // that does not open is tried again at every sync
    fn attach_known_boxes(&mut self) {
        for b in self.cat.boxes.clone() {
            let at = Path::new(&b.path);
            if !self.stores.contains_key(&b.place) && !b.path.starts_with("mem:") {
                match DirStore::open(at) {
                    Ok(s) => drop(self.stores.insert(b.place, Arc::new(s))),
                    Err(e) if at.is_absolute() => {
                        eprintln!("storage: the box in {} does not open, tried again at the next sync: {e}", b.path);
                        self.refused.insert(b.place, format!("does not open: {e}"));
                    }
                    Err(_) => {}
                }
            }
        }
    }

    pub fn open(dir: &Path) -> Result<Client, Error> {
        let folder = crate::folder::hold(dir)?;
        let device = device_key(dir)?;
        let pending = read_key(dir, "recovery-pending")?.map(Keys::from_master);
        let legacy = read_key(dir, "key")?;
        let cat = Catalog::decode(&fs::read(dir.join("catalog"))?)?;
        let (account, ring, root) = if dir.join("account").exists() {
            (
                Account::decode(&fs::read(dir.join("account"))?)?,
                Ring::decode(&fs::read(dir.join("ring"))?)?,
                pending,
            )
        } else if let Some(master) = legacy {
            // a device from before generations kept the master key: it joins
            // the account as the recovery key would, and then forgets it
            let keys = Keys::from_master(master);
            crate::boxes::atomic_write(dir, "recovery-pending", keys.master(), None)?;
            let mut ring = Ring::default();
            ring.gens.insert(0, keys.gen0());
            (Account::new(keys.owner()), ring, Some(keys))
        } else {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no account on this device",
            )));
        };
        let mut c = Client::bare(dir, device, account.owner, cat);
        c.holds(folder);
        c.account = account;
        c.ring = ring;
        c.root = root;
        if legacy.is_some() && !dir.join("account").exists() {
            c.save_keys()?;
            fs::remove_file(dir.join("key"))?;
        }
        c.finish_open(false)
    }

    // A device whose key is held elsewhere (the app's key store, through
    // DeviceKey): nothing secret is read from or written to `dir`. The ring
    // comes from the account, opened with the device key. A device from
    // before per-device keys still has the master key in `key` (or
    // `recovery-pending`): it is read into memory only until the account
    // lists this device, which the first sync that reaches a box does with a
    // link the recovery key signs (refresh_account); after that the file is
    // never read again, and the owner removes it.
    pub fn open_with(dir: &Path, device: Arc<dyn DeviceKey>, fleet: FleetConfig) -> Result<Client, Error> {
        let folder = crate::folder::hold(dir)?;
        let local = local_key(dir, device.as_ref())?;
        let raw = fs::read(dir.join("catalog"))?;
        // a plain catalog (from before, or the storage command) is sealed
        // at the first save, below
        let sealed = raw.starts_with(LOCAL_MAGIC);
        let cat = if sealed {
            Catalog::decode(&crypto::open(
                &local,
                CATALOG_AAD,
                &raw[LOCAL_MAGIC.len()..],
            )?)?
        } else {
            Catalog::decode(&raw)?
        };
        let account = match fs::read(dir.join("account")) {
            Ok(b) => Some(Account::decode(&b)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let listed = account
            .as_ref()
            .is_some_and(|a| a.member(&device.public()).is_some());
        let root = if listed {
            None
        } else {
            read_key(dir, "recovery-pending")?
                .or(read_key(dir, "key")?)
                .map(Keys::from_master)
        };
        let (account, ring) = match (account, &root) {
            (Some(a), None) if listed => {
                let ring = a.ring(&device.seal_public(), &|b| device.unseal(b));
                if ring.gens.is_empty() {
                    return Err(Error::Refused(
                        "the device key does not open the account's keys".into(),
                    ));
                }
                (a, ring)
            }
            (a, Some(root)) => {
                let a = a.unwrap_or_else(|| Account::new(root.owner()));
                if a.root() != root.owner() {
                    return Err(Error::Refused(
                        "the master key file here is another owner's, or was replaced".into(),
                    ));
                }
                let mut ring = a.ring(&root.recovery_public(), &|b| root.unseal(b));
                if a.owner == root.owner() {
                    ring.gens.entry(0).or_insert_with(|| root.gen0());
                }
                (a, ring)
            }
            _ => return Err(Error::Refused(
                "this device's key is not in the account here: approve it from a device already in"
                    .into(),
            )),
        };
        let mut c = Client::bare(dir, device, account.owner, cat);
        c.holds(folder);
        c.held = true;
        c.local = Some(local);
        c.account = account;
        c.ring = ring;
        c.root = root;
        if !dir.join("account").exists() {
            c.save_keys()?;
        }
        c.note_inbox_key()?;
        let mut c = c.finish_open(sealed)?;
        if !sealed {
            c.save()?;
        }
        c.join_fleet(fleet)?;
        Ok(c)
    }

    // `sealed`: the log is sealed at rest as the catalog was
    fn finish_open(self, sealed: bool) -> Result<Client, Error> {
        let mut c = self;
        c.arbiter = Arc::new(local_arbiter(c.ring.naming()));
        let dir = c.dir.to_path_buf();
        let dir = dir.as_path();
        c.find_coming();
        c.worker_key = fs::read(dir.join("worker-key"))
            .ok()
            .and_then(|b| b.try_into().ok());
        c.own_home = fs::read_to_string(dir.join("own-home"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        // a number for each place, one a line
        let by_place = |file: &str| -> BTreeMap<u64, u64> {
            fs::read_to_string(dir.join(file))
                .unwrap_or_default()
                .lines()
                .filter_map(|l| {
                    let mut f = l.split_whitespace();
                    Some((
                        f.next()?.parse().ok()?,
                        f.next().and_then(|t| t.parse().ok()).unwrap_or(0),
                    ))
                })
                .collect()
        };
        c.drained = by_place("drained");
        c.uploads_at = by_place("drained-uploads");
        if let Some((seen, named)) = fs::read(dir.join("where"))
            .ok()
            .and_then(|b| locate::decode(&b).ok())
        {
            (c.seen, c.named) = (seen, named);
        }
        if let Some(observed) = fs::read(dir.join("homes")).ok().and_then(|b| decode_homes(&b)) {
            c.observed = observed;
        }
        // the saves since the catalog was last written whole. One that
        // cannot be read now stops the opening, and is left as it is
        let log = kept::read(&dir.join("log"))?.unwrap_or_default();
        let local = c.local.filter(|_| sealed);
        let snapshot = c.cat.snapshot;
        let open = move |p: &[u8]| -> Option<Vec<u8>> {
            crypto::open(&local?, &log_aad(snapshot), p).ok()
        };
        let read = read_log_with(
            &log,
            snapshot,
            local
                .is_some()
                .then_some(&open as &crate::catalog::OpenRecord),
        )?;
        for r in read.records {
            for e in r {
                c.cat.apply(e);
            }
        }
        // before anything below writes the catalog anew. Notes that do not
        // open are left out: what they name stays on the boxes, unused. So are
        // all when a record is damaged: it may say that an upload was done
        c.noted = c.cat.strays.clone();
        if let Some(b) = kept::read(&dir.join(UPLOADS))?.filter(|_| !read.damaged) {
            let plain = match &local {
                Some(k) => crypto::open(k, UPLOADS_AAD, &b).unwrap_or_default(),
                None => b,
            };
            c.cat.take_notes(&plain);
        }
        if read.damaged {
            // what does not read is kept beside it, and every save that
            // does goes into a catalog written whole
            let aside = kept::set_aside(&dir.join("log"), &log)?;
            eprintln!("storage: the log of saves is damaged, kept as {}", aside.display());
            c.place_again()?;
        }
        if read.damaged || read.whole == 0 || !log.starts_with(&log_header(c.cat.snapshot)) {
            // no log, or one in the format before generations: written anew
            c.save()?;
        } else {
            if log.len() > read.whole {
                // a record a crash cut short: never applied, so dropped
                OpenOptions::new()
                    .write(true)
                    .open(dir.join("log"))?
                    .set_len(read.whole as u64)?;
            }
            c.log_len = read.whole as u64;
            c.saved = Some(quiet_hash(&c.cat));
        }
        c.attach_known_boxes();
        if !read.damaged {
            c.drop_second_files();
        }
        // a bundle whose file is longer than its record is closed at the
        // length on record, and the file left as it is
        let open: Vec<BundleRec> = c.cat.bundles.values().filter(|b| b.state == BundleState::Open).cloned().collect();
        for b in open {
            if fs::metadata(dir.join("cache").join(hex(&b.id))).is_ok_and(|m| m.len() > b.len) {
                if b.len > 0 {
                    c.cat.bundles.insert(b.id, BundleRec { state: BundleState::Sealed, ..b });
                    c.unsaved = true;
                } else {
                    OpenOptions::new().write(true).open(dir.join("cache").join(hex(&b.id)))?.set_len(0)?;
                }
            }
        }
        c.throttle = Arc::new(repair::Throttle::new(c.cat.repair_rate));
        Ok(c)
    }

    // Devices and keys

    fn member(&self) -> Member {
        Member {
            id: self.cat.device,
            name: self.cat.device_name.clone(),
            sign: self.device.public(),
            seal: self.device.seal_public(),
        }
    }

    pub fn owner(&self) -> Key {
        self.account.owner
    }

    // this device's folder
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn fingerprint(&self) -> String {
        show_fingerprint(&fingerprint_bytes(&self.account.owner))
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    /// The generations' keys; none from a revoked read copy
    pub fn ring(&self) -> &Ring {
        if self.is_revoked() {
            return &NO_RING;
        }
        &self.ring
    }

    // what this device signs records and requests with; from a revoked read
    // copy, a key that unseals nothing and signs nothing valid
    pub fn device_key(&self) -> Arc<dyn DeviceKey> {
        if self.is_revoked() {
            return Arc::new(RevokedKey { public: self.device.public(), seal: self.device.seal_public() });
        }
        self.device.clone()
    }

    // who may sign the owner's records now
    pub fn signers(&self) -> Signers {
        if self.account.links.is_empty() {
            Signers::root(self.account.owner)
        } else {
            self.account.signers()
        }
    }

    // How a box reaches this owner's records as this device: with the
    // recovery key's root while the account does not list the device yet
    pub fn access(&self) -> Access {
        let signer: Arc<dyn KeySigner> = match &self.root {
            Some(_) if self.is_revoked() => self.device_key(),
            Some(root) => Arc::new(root.signer().clone()),
            None => self.device_key(),
        };
        Access {
            signer,
            owner: Some(self.account.owner),
            account: (!self.account.links.is_empty()).then(|| self.account.encode()),
        }
    }

    // The account brought up to date: the longest chain the boxes hold that
    // extends this device's, this device added by the recovery key if it was
    // set up with one, the generations sealed to it taken in, devices that
    // left retired, and the chain given to boxes that lack it. A device the
    // account no longer lists is refused: it was revoked.
    // Every box this device writes to says it takes chains from a
    // checkpoint (storage.md, Checkpoints); until then none is written, since
    // a chain holding one is one an older box cannot read at all. Only a box's
    // own "yes" counts: one that says no, or does not answer, holds it back
    // (and is named, `old_boxes`). Each answer is kept for an hour, and a box
    // attached again is asked again.
    fn boxes_take_checkpoints(&mut self) -> bool {
        if self.stores.is_empty() {
            return false;
        }
        let places: Vec<u64> = self.stores.keys().copied().collect();
        for p in places {
            if self.checkpoint_caps.get(&p).is_some_and(|(_, at)| at.elapsed() < CAPS_FOR) {
                continue;
            }
            let s = self.stores[&p].clone();
            let said = (0..2).find_map(|_| s.takes_checkpoints().ok());
            self.checkpoint_caps.insert(p, (said, std::time::Instant::now()));
        }
        self.old_boxes().is_empty()
    }

    // The boxes that hold checkpoints back: too old to take one, or not
    // answering; each named with why
    pub fn old_boxes(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .stores
            .keys()
            .filter_map(|p| {
                let why = match self.checkpoint_caps.get(p).map(|(s, _)| *s) {
                    Some(Some(true)) => return None,
                    Some(Some(false)) => "too old",
                    _ => "not yet confirmed",
                };
                let name = self.cat.boxes.iter().find(|b| b.place == *p).map_or_else(|| p.to_string(), |b| b.name.clone());
                Some(format!("{name} ({why})"))
            })
            .collect();
        out.sort();
        out
    }

    // the root this device stands on besides its own chain's: the users
    // log's, or the recovery key it was set up with
    fn anchor(&self) -> Option<Key> {
        self.root_anchor.or_else(|| self.root.as_ref().map(|r| r.owner()))
    }

    fn handed_over_ok(&self, a: &Account) -> bool {
        follows_device_hand_over(&self.account, a, self.anchor())
    }

    // Devices taken out as hostile (a take-back, or any removal the root
    // signed), kept for good: their home pins are never signed again
    pub(crate) fn note_hostile(&self, keys: &[Key]) -> Result<(), Error> {
        let mut all = self.hostile_devices();
        let n = all.len();
        all.extend(keys.iter().copied());
        if all.len() == n {
            return Ok(());
        }
        let text: Vec<String> = all.iter().map(|k| hex(k)).collect();
        Ok(atomic_write(&self.dir, HOSTILE, text.join("\n").as_bytes(), self.faults.as_deref())?)
    }

    // the hostile devices written down, and those an unhandled take-back's
    // marker names (written before this set existed)
    pub(crate) fn hostile_devices(&self) -> BTreeSet<Key> {
        let keys = |s: &str| -> Vec<Key> { s.split_whitespace().filter_map(|k| hex::decode(k).ok()?.try_into().ok()).collect() };
        let mut all: BTreeSet<Key> = keys(&fs::read_to_string(self.dir.join(HOSTILE)).unwrap_or_default()).into_iter().collect();
        all.extend(self.take_back_marker().map(|m| keys(&m)).unwrap_or_default());
        all
    }

    // what an unhandled take-back's marker lists, if one is there
    fn take_back_marker(&self) -> Option<String> {
        fs::read_to_string(self.dir.join("resync")).ok()?.strip_prefix("take-back").map(str::to_string)
    }

    // a take-back's marker, with the devices any unhandled one listed too
    fn mark_take_back(&self, dropped: &[Key]) -> Result<(), Error> {
        let mut all: BTreeSet<String> = self.take_back_marker().unwrap_or_default().split_whitespace().map(str::to_string).collect();
        all.extend(dropped.iter().map(|k| hex(k)));
        let list: Vec<String> = all.into_iter().collect();
        Ok(atomic_write(&self.dir, "resync", format!("take-back {}", list.join(" ")).as_bytes(), None)?)
    }

    pub fn refresh_account(&mut self) -> Result<(), Error> {
        let before = self.account.clone();
        let mut reached = false;
        let mut all_answered = true;
        let mut gave_way = false;
        // what each box holds, so it is not read again to push to it
        let mut held: HashMap<u64, Vec<u8>> = HashMap::new();
        for (place, s) in &self.stores {
            match s.get(ACCOUNT) {
                Ok(b) => {
                    reached = true;
                    held.insert(*place, b.clone());
                    // only this owner's, and only a valid chain
                    if let Ok(a) = Account::decode(&b) {
                        if a.owner == self.account.owner && a.valid() && newer_anchored(&self.account, &a, self.anchor().as_ref()) && self.handed_over_ok(&a) {
                            if a.strips_vouched(&self.account, &self.device.public()) {
                                self.stripped = true;
                                continue;
                            }
                            self.account = a;
                        }
                    }
                }
                Err(e) => {
                    gave_way |= crate::boxes::gave_way(&e);
                    let up = s.free().is_ok();
                    reached |= up;
                    all_answered &= up;
                }
            }
        }
        // The Worker's copy counts like a box's: a device reaching only boxes
        // of another home through the relay must extend the newest chain, not
        // the older one they may hold. Only a valid chain of this owner that
        // is newer is taken, as from a box.
        if let Some(svc) = &self.account_service {
            for b in svc.newest() {
                if let Ok(a) = Account::decode(&b) {
                    if a.owner == self.account.owner && a.valid() && newer_anchored(&self.account, &a, self.anchor().as_ref()) && self.handed_over_ok(&a) {
                        if a.strips_vouched(&self.account, &self.device.public()) {
                            self.stripped = true;
                            continue;
                        }
                        self.account = a;
                    }
                }
            }
        }
        if let Some(root) = self.root.clone() {
            if self.account.links.is_empty() {
                // one not asked may hold it
                if !reached || gave_way {
                    return Ok(());
                }
                // no account on any box: an owner from before generations
                self.account.append(
                    root.signer(),
                    0,
                    root.recovery_public(),
                    vec![self.member()],
                    &root.gen0(),
                    None,
                    &[],
                )?;
            } else if self.account.member(&self.device.public()).is_none() {
                // only the root in force: a recovery key that was replaced
                // signs nothing that counts
                if self.account.root() != root.owner() {
                    return Err(Error::Refused(
                        "the account on the boxes is not this recovery key's: it may have been replaced".into(),
                    ));
                }
                let ring = self
                    .account
                    .ring(&root.recovery_public(), &|b| root.unseal(b));
                let (g, keys) = ring.current();
                if g != self.account.gen() || ring.gens.is_empty() {
                    return Err(Error::Refused(
                        "the recovery key does not open the account's newest generation".into(),
                    ));
                }
                let keys = keys.clone();
                let recovery = root.recovery_public();
                let mut devices = self.account.devices().to_vec();
                devices.push(self.member());
                let seal = self.device.seal_public();
                self.account
                    .append(root.signer(), g, recovery, devices, &keys, None, &[seal])?;

            }
            self.root = None;
        }
        if self.account.member(&self.device.public()).is_none() {
            return Err(Error::Refused(
                "this device is no longer one of the owner's: it was revoked".into(),
            ));
        }
        // devices the root took out are hostile: written down before
        // anything can sign their home pins again (resign_home_pins)
        if !before.links.is_empty() {
            self.note_hostile(&self.account.root_removed(&before))?;
        }
        // the signal of a take-back is the chain itself: it does not extend
        // this device's, and its first link off it is the recovery key's
        if !before.links.is_empty() && !self.account.extends(&before) {
            self.resync = true;
            // kept until a sync has done it, across restarts, with the devices
            // every take-back since dropped
            let dropped: Vec<Key> = before.devices().iter()
                .filter(|d| self.account.member(&d.sign).is_none())
                .map(|d| d.sign).collect();
            self.mark_take_back(&dropped)?;
        }
        // a hand-over this device had not seen: records the old root signed
        // count no more, so they are signed again
        if !before.links.is_empty() && self.account.pinned() > before.pinned() {
            self.resync = true;
            // a take-back's marker (with the devices it dropped) stays
            if !fs::read_to_string(self.dir.join("resync")).is_ok_and(|m| m.starts_with("take-back")) {
                atomic_write(&self.dir, "resync", b"hand-over", None)?;
            }
        }
        if self.account != before || !self.ring.gens.contains_key(&self.account.gen()) {
            let dev = self.device.clone();
            let mine = self.account.ring(&dev.seal_public(), &|b| dev.unseal(b));
            for (g, k) in mine.gens {
                self.ring.gens.insert(g, k);
            }
            // devices that left the account are retired: cleanup stops waiting
            let now: BTreeSet<u64> = self.account.devices().iter().map(|d| d.id).collect();
            for l in &self.account.links {
                for d in &l.devices {
                    self.cat
                        .devices
                        .entry(d.id)
                        .or_insert_with(|| d.name.clone());
                    if !now.contains(&d.id) {
                        self.cat.retired.insert(d.id);
                    }
                }
            }
            self.save_keys()?;
            if !self.held && self.dir.join("recovery-pending").exists() {
                self.dir.remove(self.dir.join("recovery-pending"))?;
            }
        }
        // every box answered: no latch or newer chain was out of reach
        if all_answered && !self.account.links.is_empty() && !self.stores.is_empty() {
            self.confirm_account()?;
        }
        // a box's latch this device saw goes into the account, for devices
        // that reach no latched box
        if !self.account.protected() && self.protection_state()? == Protection::Established {
            self.mark_account_protected()?;
        }
        self.push_account_why(&held);
        // the relay takes this device's requests once the Worker has an
        // account listing it: told now, not at the boxes' next round
        if self.account != before {
            if let Some(svc) = &self.account_service {
                svc.tell(&self.account.encode());
            }
        }
        Ok(())
    }

    // This device made the account, or once read it with every box
    // answering: a box away later cannot be hiding a latch it never saw
    // (protection_state)
    pub(crate) fn confirm_account(&self) -> Result<(), Error> {
        if !self.dir.join(CONFIRMED).exists() {
            atomic_write(&self.dir, CONFIRMED, b"1", self.faults.as_deref())?;
        }
        Ok(())
    }

    pub(crate) fn account_confirmed(&self) -> bool {
        self.dir.join(CONFIRMED).exists()
    }

    // The account says from now on that it reached home-loss protection
    // (Account::mark_protected), signed by this device while the account
    // lists it; the local latch already keeps this device protected, and
    // every sync gives the marked chain to the boxes again
    pub(crate) fn mark_account_protected(&mut self) -> Result<(), Error> {
        if !crate::protection::ON || self.account.protected() || self.account.member(&self.device.public()).is_none() {
            return Ok(());
        }
        self.account.mark_protected(self.device.as_ref())?;
        self.save_keys()?;
        self.push_account();
        if let Some(svc) = &self.account_service {
            svc.tell(&self.account.encode());
        }
        Ok(())
    }

    // the account on every reachable box that holds an older one or none;
    // how many hold this one now
    fn push_account(&self) -> usize {
        self.push_account_why(&HashMap::new()).0
    }

    // the same, with why each box that did not take it did not
    // `held`: what boxes were just read to hold
    fn push_account_why(&self, held: &HashMap<u64, Vec<u8>>) -> (usize, Vec<String>) {
        if self.account.links.is_empty() {
            return (0, vec!["this device has no account yet".into()]);
        }
        if self.stores.is_empty() {
            return (0, vec!["this device knows no boxes".into()]);
        }
        let bytes = self.account.encode();
        let mut why = Vec::new();
        let mut taken = 0;
        let mut places: Vec<_> = self.stores.iter().collect();
        places.sort_by_key(|(p, _)| **p);
        for (place, s) in places {
            if held.get(place) == Some(&bytes) {
                taken += 1;
                continue;
            }
            let refused = match s.get(ACCOUNT) {
                Ok(b) if b == bytes => None,
                Ok(b) if Account::decode(&b).is_ok_and(|a| !self.account.replaces(&a)) => {
                    Some("holds an account this one does not replace".to_string())
                }
                _ => s.put(ACCOUNT, &bytes).err().map(|e| e.to_string()),
            };
            match refused {
                None => taken += 1,
                Some(r) => {
                    let name = self.cat.boxes.iter().find(|b| b.place == *place);
                    let name = name.map_or_else(|| format!("box {place}"), |b| b.name.clone());
                    why.push(format!("{name}: {r}"));
                }
            }
        }
        (taken, why)
    }

    /// Whether this device knows any box to push the account to: a way in
    /// added with none would be made at its key or service and then refused
    pub fn knows_boxes(&self) -> bool {
        !self.stores.is_empty()
    }

    // "no box took <what>", with each box's reason
    fn untaken(&self, what: &str, why: &[String]) -> Error {
        Error::Refused(format!("no box took {what} ({})", why.join("; ")))
    }

    // The boxes that do not hold this device's account yet (away, or holding
    // a branch of their own): a revoke is not in force there until they do,
    // and every sync tries again.
    pub fn account_pending(&self) -> Vec<u64> {
        let bytes = self.account.encode();
        let mut out: Vec<u64> = self
            .stores
            .iter()
            .filter(|(_, s)| s.get(ACCOUNT).ok().as_deref() != Some(bytes.as_slice()))
            .map(|(p, _)| *p)
            .collect();
        out.sort();
        out
    }

    // (id, name, retired, this device)
    pub fn devices(&self) -> Vec<(u64, String, bool, bool)> {
        self.cat
            .devices
            .iter()
            .map(|(d, n)| {
                (
                    *d,
                    n.clone(),
                    self.cat.retired.contains(d),
                    *d == self.cat.device,
                )
            })
            .collect()
    }

    fn find_device(&self, name: &str) -> Result<u64, Error> {
        let hits: Vec<u64> = self
            .cat
            .devices
            .iter()
            .filter(|(d, n)| n.as_str() == name || format!("{d:x}") == name)
            .map(|(d, _)| *d)
            .collect();
        match hits.as_slice() {
            [d] => Ok(*d),
            [] => Err(Error::NotFound(format!("device {name}"))),
            _ => Err(Error::Refused(format!(
                "{name} names several devices: use its id"
            ))),
        }
    }

    // A device that is gone for good: cleanup stops waiting for it to sync,
    // and its catalog is no longer taken in. What it saved and never synced is lost.
    pub fn retire(&mut self, name: &str) -> Result<u64, Error> {
        let d = self.find_device(name)?;
        if d == self.cat.device {
            return Err(Error::Refused("a device cannot retire itself".into()));
        }
        self.change(|cat| { cat.retired.insert(d); })?;
        Ok(d)
    }

    // A stolen or lost device, cut off: a new link without it, at a new
    // generation sealed to the other devices and the recovery key alone, so
    // boxes refuse it from the moment they take the link and what is written
    // next uses keys it never had. Records it signed are signed again here,
    // and nothing is re-encrypted (storage.md, Key hierarchy, Revoking).
    // The recovery key typed once: a checkpoint it signs, changing nothing,
    // so the devices may make DEVICE_RUN changes again (account.rs, room)
    // and the chain starts from it
    pub fn renew_with_root(&mut self, root: &Keys) -> Result<(), Error> {
        self.refresh_account()?;
        if self.account.links.is_empty() || root.owner() != self.account.root() {
            return Err(Error::Refused("that is not this account's recovery key".into()));
        }
        let before = self.account.clone();
        // a checkpoint (storage.md, Checkpoints): the chain starts from it
        // from now on, so no cap on links or hand-overs is ever reached; with
        // a box too old to take one, a link that changes nothing, as before
        if self.boxes_take_checkpoints() {
            self.account.checkpoint(root.signer(), &self.ring)?;
            self.account = self.account.compacted();
        } else {
            let (g, keys) = self.ring.current();
            let (g, keys) = (g, keys.clone());
            let recovery = self.account.last().map_or([0; 32], |l| l.recovery);
            let devices = self.account.devices().to_vec();
            self.account.append(root.signer(), g, recovery, devices, &keys, None, &[])?;
        }
        let (taken, why) = self.push_account_why(&HashMap::new());
        if taken == 0 {
            self.account = before;
            return Err(self.untaken("it", &why));
        }
        self.save()?;
        Ok(())
    }

    pub fn revoke(&mut self, name: &str) -> Result<RevokeReport, Error> {
        self.refresh_account()?;
        // the newest home pins while their signer is still accepted
        self.adopt_home_pins();
        // a way in another device added (a security key, a passkey) is in the
        // account, not in this device's catalog: found there by its id
        let d = match self.find_device(name) {
            Err(Error::NotFound(_)) => self
                .account
                .devices()
                .iter()
                .find(|m| format!("{:x}", m.id) == name)
                .map(|m| m.id)
                .ok_or_else(|| Error::NotFound(format!("device {name}")))?,
            r => r?,
        };
        if d == self.cat.device {
            return Err(Error::Refused("a device cannot revoke itself".into()));
        }
        let gone = self
            .account
            .devices()
            .iter()
            .find(|m| m.id == d)
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("{name} among the account's devices")))?;
        // what it told the boxes until now is the account's (last_word.rs)
        let mut read = BTreeSet::new();
        let places: Vec<u64> = self.stores.keys().copied().collect();
        self.take_last_catalog(d, &places, &mut read)?;
        let (g, old) = self.ring.current();
        let (g, old) = (g, old.clone());
        let secret: Key = random_bytes()?;
        let new = GenKeys::from_secret(old.naming, &secret);
        let recovery = self.account.last().map_or([0; 32], |l| l.recovery);
        let devices: Vec<Member> = self
            .account
            .devices()
            .iter()
            .filter(|m| m.sign != gone.sign)
            .cloned()
            .collect();
        // the removal never waits for the line about it (left.rs)
        if let Err(e) = self.note_leaving(&gone.sign) {
            eprintln!("storage: what the boxes name was not noted: {e}");
        }
        let before = self.account.clone();
        self.account.append(
            self.device.as_ref(),
            g + 1,
            recovery,
            devices,
            &new,
            Some(&old),
            &[],
        )?;
        let (taken, why) = self.push_account_why(&HashMap::new());
        if taken == 0 {
            self.account = before;
            return Err(self.untaken("the revoke", &why));
        }
        self.ring.gens.insert(g + 1, new);
        self.save_keys()?;
        // and what it told meanwhile, where it is refused from now on. A box
        // that does not have the removal keeps its catalog for a later sync
        let places = self.places_without(d);
        self.take_last_catalog(d, &places, &mut read)?;
        self.cat.retired.insert(d);
        for place in places {
            self.delete_catalog(d, place);
        }
        // sealed again under the new generation at the next sync, everywhere
        self.told.clear();
        // the open bundle is closed: what is written next starts a new one
        self.cat.close_open();
        let resigned = self.resign_records();
        if let Err(e) = self.resign_home_pins(&[]) {
            eprintln!("storage: home pins not signed again: {e}");
        }
        self.save()?;
        // nothing re-encrypted (storage.md, Key hierarchy, Revoking): what
        // was written before stays under its generation
        let rewritten = 0;
        Ok(RevokeReport {
            pending: self.account_pending(),
            device: d,
            gen: g + 1,
            resigned,
            rewritten,
        })
    }

    // Replacing the recovery key (docs/design/storage.md, Replacing the
    // recovery key): `old` must be the root in force and `new` a key that was
    // never a root here. A hand-over link both sign, at a new generation sealed
    // to every device and the new recovery half alone, pushed to the boxes and
    // the Worker; refused, changing nothing, if no box takes it. Then, as for a
    // revoke, records are signed again and nothing is re-encrypted; `resync` marks it until done, so a crash resumes it at the
    // next sync (`later` leaves it to that sync).
    // Whether a hand-over from here can be made now: the boxes' chain read,
    // `old` its root in force, this device in it and vouched for (or nothing
    // is), a box reached. The app asks before the users service moves.
    pub fn hand_over_ready(&mut self, old: &Keys) -> Result<(), Error> {
        self.refresh_account()?;
        if self.account.links.is_empty() || self.account.member(&self.device.public()).is_none() {
            return Err(Error::Refused(
                "this device is not in the account yet".into(),
            ));
        }
        if old.owner() != self.account.root() {
            return Err(Error::Refused(
                "that is not this account's recovery key".into(),
            ));
        }
        let v = self.account.vouched();
        let me = self.device.public();
        if !v.is_empty() && !v.contains(&me) {
            return Err(Error::Refused(
                "this device was added with the recovery key alone, so it cannot witness a new one while devices another device approved remain: replace the key from one of those, or revoke them first".into(),
            ));
        }
        if !self.stores.values().any(|s| s.get(ACCOUNT).is_ok()) {
            return Err(Error::Refused("no box can be reached now: try again when one can".into()));
        }
        Ok(())
    }

    pub fn hand_over(
        &mut self,
        old: &Keys,
        new: &Keys,
        later: bool,
    ) -> Result<HandOverReport, Error> {
        self.hand_over_from(Some(old), new, later)
    }

    // A lost recovery key replaced from this device, once the users log took
    // this device's ask and its wait (accounts.md, Losing things): the same
    // hand-over, signed by this device instead of the old root. Boxes take it
    // only where their read of the users log holds `new`
    pub fn hand_over_by_device(&mut self, new: &Keys, later: bool) -> Result<HandOverReport, Error> {
        self.hand_over_from(None, new, later)
    }

    fn hand_over_from(
        &mut self,
        old: Option<&Keys>,
        new: &Keys,
        later: bool,
    ) -> Result<HandOverReport, Error> {
        self.refresh_account()?;
        // the newest home pins while their signer is still accepted
        self.adopt_home_pins();
        if self.account.links.is_empty() || self.account.member(&self.device.public()).is_none() {
            return Err(Error::Refused(
                "this device is not in the account yet".into(),
            ));
        }
        if old.is_some_and(|o| o.owner() != self.account.root()) {
            return Err(Error::Refused(
                "that is not this account's recovery key".into(),
            ));
        }
        let v = self.account.vouched();
        let me = self.device.public();
        if old.is_none() && !v.contains(&me) {
            return Err(Error::Refused(
                "only a device another of your devices approved replaces a lost recovery key".into(),
            ));
        }
        if !v.is_empty() && !v.contains(&me) {
            return Err(Error::Refused(
                "this device was added with the recovery key alone, so it cannot witness a new one while devices another device approved remain: replace the key from one of those, or revoke them first".into(),
            ));
        }
        let dropped: Vec<String> = self
            .account
            .devices()
            .iter()
            .filter(|d| if v.is_empty() { d.sign != me } else { !v.contains(&d.sign) })
            .map(|d| d.name.clone())
            .collect();
        let cur = self.ring.gen(self.account.gen())?.clone();
        let secret: Key = random_bytes()?;
        let keys = GenKeys::from_secret(cur.naming, &secret);
        let before = self.account.clone();
        match old {
            Some(old) => self.account.hand_over(
                old.signer(),
                new.signer(),
                self.device.as_ref(),
                new.recovery_public(),
                &keys,
                &cur,
            )?,
            None => self.account.hand_over_by_device(
                new.signer(),
                self.device.as_ref(),
                new.recovery_public(),
                &keys,
                &cur,
            )?,
        }
        // a box that read the users log just before it took the new root
        // refuses for a moment (storage/net/src/removed.rs, RETRY): once more
        let mut taken = self.push_account();
        if taken == 0 {
            std::thread::sleep(std::time::Duration::from_secs(HAND_OVER_RETRY));
            taken = self.push_account();
        }
        if taken == 0 {
            self.account = before;
            return Err(Error::Refused(
                "no box took the new recovery key, so nothing changed and the old one still works: try again when a box can be reached".into(),
            ));
        }
        if let Some(svc) = &self.account_service {
            svc.tell(&self.account.encode());
        }
        let gen = self.account.gen();
        self.ring.gens.insert(gen, keys);
        // marked before anything else is written: a crash from here resumes
        // re-sealing at the next sync. A take-back's marker not yet handled
        // stays: its sync does more (stripes read anew, everything told again)
        let take_back_owed = self.take_back_marker().is_some();
        if !take_back_owed {
            atomic_write(&self.dir, "resync", b"hand-over", self.faults.as_deref())?;
        }
        self.save_keys()?;
        self.cat.close_open();
        if later {
            self.save()?;
            return Ok(HandOverReport {
                gen,
                dropped,
                pending: self.account_pending(),
                later: true,
                ..HandOverReport::default()
            });
        }
        let resigned = self.resign_records();
        if let Err(e) = self.resign_home_pins(&[]) {
            eprintln!("storage: home pins not signed again: {e}");
        }
        self.save()?;
        let rewritten = 0;
        if !take_back_owed {
            self.dir.remove(self.dir.join("resync"))?;
            self.resync = false;
        }
        Ok(HandOverReport {
            gen,
            dropped,
            pending: self.account_pending(),
            resigned,
            rewritten,
            later: false,
        })
    }

    // What taking the account back with the recovery key would do, from the
    // chain this device holds and has checked itself, never from one a box
    // serves: the branches boxes hold off it, the devices kept, and those
    // removed because they signed a link beyond this device's chain (devices
    // such links added are not in it at all). Refused when boxes serve more
    // than one extension of this device's chain: which is the owner's is not
    // for this device to guess.
    pub fn plan_take_back(&self) -> Result<TakeBackPlan, Error> {
        let mine = self.account.clone();
        let chains: Vec<Account> = self
            .stores
            .values()
            .filter_map(|s| s.get(ACCOUNT).ok().and_then(|b| Account::decode(&b).ok()))
            .filter(|a| a.owner == mine.owner && a.valid())
            // compared from the checkpoint this device's chain starts from: a
            // box's chain from before it, from there (one that leaves before
            // it is never taken back, as before a hand-over); one from a later
            // checkpoint, this device takes at its next look
            .filter_map(|a| match a.start.cmp(&mine.start) {
                std::cmp::Ordering::Less => a.rebased(mine.start),
                std::cmp::Ordering::Equal => Some(a),
                std::cmp::Ordering::Greater => None,
            })
            .collect();
        let mut extensions: Vec<&Account> = chains
            .iter()
            .filter(|a| a.extends(&mine) && a.links.len() > mine.links.len())
            .collect();
        extensions.sort_by_key(|a| a.encode());
        extensions.dedup();
        if extensions.len() > 1 {
            return Err(Error::Refused(
                "the boxes serve more than one extension of this device's account: refused".into(),
            ));
        }
        let mut from = mine.links.len();
        let mut longest = mine.links.len();
        let mut top = mine.gen();
        let mut forkers: BTreeSet<Key> = BTreeSet::new();
        let mut forks = 0;
        for theirs in &chains {
            if mine.extends(theirs) {
                continue;
            }
            let common = mine.common(theirs);
            forks += 1;
            from = from.min(common);
            longest = longest.max(theirs.links.len());
            for (i, l) in theirs.links.iter().enumerate().skip(common) {
                top = top.max(l.gen);
                if l.signer != theirs.root_at(i) {
                    forkers.insert(l.signer);
                }
            }
        }
        // Links up to this device's last hand-over cannot be signed again
        // without the old key: a branch that leaves before it is taken back
        // only where this chain's link at the fork is the root's already (the
        // hand-over itself, say). A box that took a hand-over of its own in a
        // branch never leaves it (core::account::may_replace).
        let pinned = mine.pinned();
        for theirs in &chains {
            if mine.extends(theirs) {
                continue;
            }
            let common = mine.common(theirs);
            if theirs.pinned() > common {
                return Err(Error::Refused(
                    "a box took another hand-over of this account's recovery key: it cannot be taken back there".into(),
                ));
            }
            if common < pinned
                && mine
                    .links
                    .get(common)
                    .is_none_or(|l| l.signer != mine.root_at(common))
            {
                return Err(Error::Refused(
                    "a box holds a branch from before the recovery key was replaced: taking it back there needs the old key".into(),
                ));
            }
        }
        let from = from.max(pinned);
        let (keep, removed): (Vec<Member>, Vec<Member>) = mine
            .devices()
            .iter()
            .cloned()
            .partition(|d| !forkers.contains(&d.sign));
        if forks > 0 && !keep.iter().any(|d| d.sign == self.device.public()) {
            return Err(Error::Refused(
                "this device signed a branch itself: take the account back from another".into(),
            ));
        }
        Ok(TakeBackPlan {
            forks,
            keep,
            removed,
            gen: top.saturating_add(1),
            from: from.max(1),
            longest,
            base: mine,
        })
    }

    // The account taken back with the recovery key, as planned: the chain
    // this device holds, signed by the root from the earliest point a box's
    // branch leaves it; then a root link to a generation above every one any
    // branch made (no two keys share a number), sealed to the devices kept and
    // the recovery key alone; then more root links until it is longer than
    // every branch, so boxes take it over theirs (core::account::may_replace).
    // Records are signed again and nothing is re-encrypted; boxes that did not take it are reported and pushed again at
    // every sync.
    pub fn take_back(&mut self, root: &Keys, plan: &TakeBackPlan) -> Result<TakeBack, Error> {
        if root.owner() != self.account.root() {
            return Err(Error::Refused(
                "that is not this account's recovery key".into(),
            ));
        }
        if plan.base != self.account {
            return Err(Error::Refused(
                "the account changed since the plan was made: plan again".into(),
            ));
        }
        if plan.forks == 0 {
            return Ok(TakeBack {
                forks: 0,
                removed: vec![],
                pending: self.account_pending(),
            });
        }
        // the newest home pins while their signer is still accepted
        self.adopt_home_pins();
        let mut next = plan.base.resigned_from(plan.from, root.signer());
        let recovery = root.recovery_public();
        let cur = self.ring.gen(plan.base.gen())?.clone();
        let secret: Key = random_bytes()?;
        let new = GenKeys::from_secret(cur.naming, &secret);
        next.append(
            root.signer(),
            plan.gen,
            recovery,
            plan.keep.clone(),
            &new,
            Some(&cur),
            &[],
        )?;
        while next.links.len() <= plan.longest {
            let devices = next.devices().to_vec();
            next.append(root.signer(), plan.gen, recovery, devices, &new, None, &[])?;
        }
        // the devices taken out are hostile, written down before the chain
        // that drops them is kept: no crash between lets their pins be
        // signed again
        let hostile: Vec<Key> = plan.removed.iter().map(|d| d.sign).collect();
        self.note_hostile(&hostile)?;
        self.ring.gens.insert(plan.gen, new);
        // and a checkpoint, when every box takes one: the chain kept from it
        if self.boxes_take_checkpoints() {
            next.checkpoint(root.signer(), &self.ring)?;
            next = next.compacted();
        }
        self.account = next;
        self.save_keys()?;
        for d in &plan.removed {
            self.cat.retired.insert(d.id);
        }
        self.push_account();
        self.cat.close_open();
        self.resign_records();
        // pins a device taken out signed are not carried over
        if let Err(e) = self.resign_home_pins(&[]) {
            eprintln!("storage: {e}");
        }
        self.save()?;
        Ok(TakeBack {
            forks: plan.forks,
            removed: plan.removed.iter().map(|d| d.id).collect(),
            pending: self.account_pending(),
        })
    }

    pub(crate) fn boxes_reached(&self) -> impl Iterator<Item = &Arc<dyn PieceStore>> {
        self.stores.values()
    }

    // Every stripe and keep record signed again by this device: records a
    // revoked device signed no longer count on the boxes.
    pub fn resign_records(&mut self) -> usize {
        let ids: Vec<Hash> = self.cat.bundles.keys().copied().collect();
        let mut n = 0;
        for id in ids {
            let Some(b) = self.cat.bundles.get(&id).cloned() else {
                continue;
            };
            let mut fresh = Vec::new();
            for st in [&b.stripe, &b.old].into_iter().flatten() {
                let mut st = self.freshest_stripe(st);
                st.sign(self.device.as_ref());
                if upload::put_stripe_records_each(&self.stores, &st) {
                    n += 1;
                }
                fresh.push(st);
            }
            if let Some(rec) = self.cat.bundles.get_mut(&id) {
                if let (Some(st), Some(s)) = (rec.stripe.as_mut(), fresh.first()) {
                    *st = s.clone();
                }
            }
        }
        self.sign_keeps();
        n
    }

    // Optional, never part of a revoke (storage.md, Key hierarchy, Revoking):
    // the bundles sealed under an older generation, rewritten one at a time
    // (core::account::next_rewrite): their live chunks opened, sealed anew
    // under fresh keys into the open bundle and uploaded, and only then
    // the old bundles marked for cleanup, which deletes them once every
    // device has seen the mark. Old pieces stay until the new ones are on the
    // boxes, as for repacking. Of a bundle marked lost (backup_lost) all that
    // still opens goes along; what nobody can read stays where it is and stops
    // nothing. Returns how many bundles were rewritten.
    pub fn reencrypt(&mut self) -> Result<usize, Error> {
        let cur = self.ring.current().0;
        let ids: Vec<Hash> = self
            .cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Stored && !self.cat.condemned.contains_key(&b.id))
            .map(|b| b.id)
            .collect();
        let mut gens: Vec<u64> = ids
            .iter()
            .map(|id| self.cat.bundles.get(id).map_or(cur, |b| b.gen))
            .collect();
        let live = self.live_chunks()?;
        let mut moving = Vec::new();
        while let Some(i) = next_rewrite(&gens, cur) {
            gens[i] = cur;
            let Some(b) = self.cat.bundles.get(&ids[i]).cloned() else {
                continue;
            };
            let (_, here) = self.fate_of(&b, &live);
            moving.push((b.id, here));
        }
        // marked, and yet something names a chunk there
        let marked: Vec<(Hash, Vec<Hash>)> = self
            .cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Stored && b.gen < cur && self.cat.condemned.contains_key(&b.id))
            .map(|b| (b.id, self.fate_of(b, &live).1))
            .filter(|(_, here)| !here.is_empty())
            .collect();
        if moving.is_empty() && marked.is_empty() {
            return Ok(0);
        }
        let mut done = self.move_chunks(&moving, true)?;
        done.extend(self.move_what_opens(&marked)?);
        let live = self.live_chunks()?;
        let me = self.cat.device;
        for id in &done {
            let Some(b) = self.cat.bundles.get(id).cloned() else {
                continue;
            };
            if self.fate_of(&b, &live).0 == BundleFate::Delete && self.stored_elsewhere(&b, &live) {
                self.cat.condemned.entry(*id).or_default().insert(me);
            }
        }
        self.save()?;
        Ok(done.len())
    }

    // The owner's other devices: approve a new one. The code the new device
    // shows holds a one-time secret the box never sees. It finds the request
    // (named by a tag from the secret: nobody without the code can find,
    // read or answer it, and boxes list no join requests), proves the request's keys are the new device's (a MAC),
    // adds the device to the account, and answers with the current
    // generation sealed to that key, bound to the device and the owner.
    pub fn approve(&mut self, code: &str) -> Result<(String, String), Error> {
        self.approve_in(code, None).map(|a| (a.name, a.fingerprint))
    }

    // The same, also looking in a mailbox (the users Worker's): the request
    // may wait there instead of on a box, and the answer goes back where the
    // request was, with this device's boxes sealed to the new device and
    // MACed with the one-time secret, so a device that knows no box finds them.
    pub fn approve_in(
        &mut self,
        code: &str,
        mailbox: Option<Arc<dyn PieceStore>>,
    ) -> Result<Approved, Error> {
        self.approve_only(code, mailbox, None)
    }

    // The same, taking only the request of the key the person was shown: one
    // put in its place afterwards is refused (adding.rs)
    pub fn approve_only(
        &mut self,
        code: &str,
        mailbox: Option<Arc<dyn PieceStore>>,
        only: Option<Key>,
    ) -> Result<Approved, Error> {
        let secret = parse_join_code(code)?;
        self.refresh_account()?;
        let tag = join_key(&secret, JOIN_TAG);
        let name = join_name(&tag);
        let mut places: Vec<(bool, Arc<dyn PieceStore>)> =
            mailbox.into_iter().map(|m| (true, m)).collect();
        places.extend(self.stores.values().cloned().map(|s| (false, s)));
        for (in_mailbox, store) in places {
            {
                let Ok(bytes) = store.get(&name) else {
                    continue;
                };
                let Ok(req) = JoinRequest::decode(&bytes) else {
                    continue;
                };
                if req.tag != tag[..16] {
                    continue;
                }
                if !req.mac_ok(&secret) {
                    return Err(Error::Tampered(
                        "the join request was changed on its way: approve nothing, ask again",
                    ));
                }
                if only.is_some_and(|k| k != req.sign) {
                    return Err(Error::Tampered(
                        "another device's request took the place of the one you saw: approve nothing, show a new code",
                    ));
                }
                // a key once removed from the account never comes back: an
                // old request seen again cannot re-admit a revoked device
                if self.account.member(&req.sign).is_some()
                    || self.account.links.iter().any(|l| {
                        l.devices
                            .iter()
                            .any(|m| m.sign == req.sign || m.seal == req.public)
                    })
                {
                    return Err(Error::Refused(
                        "that device was in this account before: it joins again with a new key"
                            .into(),
                    ));
                }
                let (g, keys) = self.ring.current();
                let (g, keys) = (g, keys.clone());
                let recovery = self.account.last().map_or([0; 32], |l| l.recovery);
                let mut devices = self.account.devices().to_vec();
                devices.push(Member {
                    id: req.device,
                    name: req.name.clone(),
                    sign: req.sign,
                    seal: req.public,
                });
                let before = self.account.clone();
                self.account.append(
                    self.device.as_ref(),
                    g,
                    recovery,
                    devices,
                    &keys,
                    None,
                    &[req.public],
                )?;
                let (taken, why) = self.push_account_why(&HashMap::new());
                if taken == 0 {
                    self.account = before;
                    return Err(self.untaken("the new device", &why));
                }
                self.save_keys()?;
                let mut payload = keys.to_bytes();
                payload.extend_from_slice(&g.to_le_bytes());
                payload.extend_from_slice(&req.device.to_le_bytes());
                let sealed = seal_to(&req.public, &payload)?;
                let owner = self.account.owner;
                let mac = answer_mac(&secret, &req, &owner, &sealed);
                let mut answer = mac.to_vec();
                answer.extend_from_slice(&owner);
                answer.extend_from_slice(&sealed);
                if in_mailbox {
                    let mut w = Writer::default();
                    for b in &self.cat.boxes {
                        w.u64(b.place);
                        w.str(&b.path);
                        w.str(&b.region);
                        w.str(&b.home);
                        w.str(&b.name);
                    }
                    let sealed = seal_to(&req.public, &w.buf)?;
                    let mut boxes = boxes_mac(&secret, &req, &sealed).to_vec();
                    boxes.extend_from_slice(&sealed);
                    store.put(&format!("{name}.boxes"), &boxes)?;
                }
                store.put(&format!("{name}.answer"), &answer)?;
                self.cat.devices.insert(req.device, req.name.clone());
                self.save()?;
                return Ok(Approved {
                    name: req.name,
                    fingerprint: self.fingerprint(),
                    sign: req.sign,
                    seal: req.public,
                    device: req.device,
                });
            }
        }
        Err(Error::NotFound("a join request for that code".into()))
    }

    // A way in that is not a device (a security key, a passkey, a password):
    // its key pair, derived from what it unlocks with, joins the account like
    // a device, so the generation is sealed to it and it can approve this
    // account's next device itself. Pushed to the boxes; refused when none took it.
    pub fn add_member(&mut self, name: &str, sign: Key, seal: Key) -> Result<u64, Error> {
        self.refresh_account()?;
        if self.account.member(&sign).is_some() {
            return Err(Error::Refused("that key is already in the account".into()));
        }
        let id = u64::from_le_bytes(random_bytes::<8>()?);
        let (g, keys) = self.ring.current();
        let (g, keys) = (g, keys.clone());
        let recovery = self.account.last().map_or([0; 32], |l| l.recovery);
        let mut devices = self.account.devices().to_vec();
        devices.push(Member {
            id,
            name: name.to_string(),
            sign,
            seal,
        });
        let before = self.account.clone();
        self.account.append(
            self.device.as_ref(),
            g,
            recovery,
            devices,
            &keys,
            None,
            &[seal],
        )?;
        let (taken, why) = self.push_account_why(&HashMap::new());
        if taken == 0 {
            self.account = before;
            return Err(self.untaken("the new way in", &why));
        }
        self.save_keys()?;
        self.cat.devices.insert(id, name.to_string());
        // it never writes: cleanup does not wait for it to sync
        self.cat.retired.insert(id);
        self.save()?;
        Ok(id)
    }

    /// A copy of this client for reads only, while the client itself is
    /// away on a sync (docs/design/storage.md, Reading on the device): it
    /// shares the catalog (copied only when the client first changes it) and
    /// reaches the same boxes. It saves nothing and tells the boxes nothing;
    /// it is as new as this client is now, and never newer state is lost by
    /// it, since it is dropped when the client comes back
    pub fn read_copy(&self) -> Client {
        Client {
            writes: self.writes.clone(),
            alone: Default::default(),
            in_vain: self.in_vain.clone(),
            renamed: self.renamed.clone(),
            untold: Default::default(),
            own_name: Default::default(),
            next_name: Default::default(),
            old_files: Vec::new(),
            looked: Default::default(),
            reached: self.reached.clone(),
            coming: self.coming.clone(),
            folder: None,
            dir: self.dir.clone(),
            device: self.device.clone(),
            ring: self.ring.clone(),
            account: self.account.clone(),
            root: self.root.clone(),
            held: self.held,
            stripped: self.stripped,
            root_anchor: self.root_anchor,
            limit: self.limit,
            checkpoint_caps: self.checkpoint_caps.clone(),
            told: self.told.clone(),
            taken: self.taken.clone(),
            said: self.said.clone(),
            quiet_for: self.quiet_for.clone(),
            left_seen: self.left_seen.clone(),
            left: self.left.clone(),
            health_told: Mutex::new(*self.health_told.lock().unwrap_or_else(|e| e.into_inner())),
            memo: Default::default(),
            saved: self.saved,
            unsaved: self.unsaved,
            reading_only: true,
            // a read copy commits no recovery and keeps no admission of its own
            recovery_revalidation_failed: self.recovery_revalidation_failed,
            respread_began: None,
            respread_left: false,
            recovery_facts: Mutex::new(Default::default()),
            recovery_metadata_gc: Mutex::new(None),
            recovery_admission: None,
            recovery_checked: None,
            observed: self.observed.clone(),
            local: self.local,
            cat: self.cat.clone(),
            stores: self.stores.clone(),
            disk_places: self.disk_places.clone(),
            headers: self.headers.clone(),
            clock: self.clock,
            answered: self.answered.clone(),
            faults: self.faults.clone(),
            arbiter: self.arbiter.clone(),
            worker_key: self.worker_key,
            store_first: self.store_first,
            seen: self.seen.clone(),
            named: self.named.clone(),
            account_service: self.account_service.clone(),
            flush_budget: self.flush_budget,
            held_saves: BTreeMap::new(),
            upload_elsewhere: true,
            keeps_elsewhere: true,
            take_in_first: false,
            refused: BTreeMap::new(),
            own_home: self.own_home.clone(),
            drained: self.drained.clone(),
            uploads_at: self.uploads_at.clone(),
            ranker: self.ranker.clone(),
            throttle: self.throttle.clone(),
            resync: false,
            pending: self.pending.clone(),
            log_len: self.log_len,
            noted: Vec::new(),
            changed_in: BTreeSet::new(),
            copy: true,
            keep_prefixes: self.keep_prefixes.clone(),
            keep_always: self.keep_always.clone(),
            here: self.here.clone(),
            cached_apart: self.cached_apart.clone(),
            revoked: self.revoked.clone(),
        }
    }

    /// Whether this is a read copy (`read_copy`)
    pub fn is_copy(&self) -> bool {
        self.copy
    }

    /// Whether this copy's sitting ended (`revoked`): it opens nothing more
    pub fn is_revoked(&self) -> bool {
        self.revoked.as_ref().is_some_and(|r| r.load(std::sync::atomic::Ordering::SeqCst))
    }

    // before anything is decrypted or a key handed out
    fn still_open(&self) -> Result<(), Error> {
        if self.is_revoked() {
            return Err(Error::Refused("locked".into()));
        }
        Ok(())
    }

    pub fn now(&self) -> u64 {
        self.clock.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        })
    }

    // The whole catalog written anew and flushed: the save's one flush. Then
    // an empty log begun after it in place, not flushed: until the next
    // record's flush the log on disk may still be the old one, cut, or empty,
    // and each of those reads as no log for this catalog (its header names
    // another snapshot), so opening saves again from the catalog, which
    // holds everything. Saves in between only append to the log (`commit_log`).
    pub fn save(&mut self) -> Result<(), Error> {
        if self.copy {
            return Err(Error::Refused("a read copy writes nothing".into()));
        }
        let was = (self.cat.snapshot, self.log_len);
        let all_saved = !self.unsaved && self.pending.is_empty();
        let done = self.write_catalog();
        if done.is_ok() || self.faults.as_ref().is_some_and(|f| f.crashed()) {
            return done;
        }
        // what the disk has decides: a failed save never shows later, and one
        // with nothing new in it does not make the changes before it failed (the
        // chunks in use alone are no change)
        let Some(mut cat) = self.on_disk() else { return done };
        if cat.snapshot > was.0 {
            // in its place, and only the flush of its name failed: once more
            return self.write_catalog();
        }
        cat.pins.clone_from(&self.cat.pins);
        if all_saved && quiet_hash(&cat) == quiet_hash(&self.cat) {
            (self.cat.snapshot, self.log_len) = was;
            self.unsaved = false;
            return Ok(());
        }
        done
    }

    // The catalog as opening the folder would find it, log and all
    fn on_disk(&self) -> Option<Catalog> {
        let raw = fs::read(self.dir.join("catalog")).ok()?;
        let mut cat = match &self.local {
            Some(k) => Catalog::decode(&crypto::open(k, CATALOG_AAD, raw.strip_prefix(&LOCAL_MAGIC[..])?).ok()?),
            None => Catalog::decode(&raw),
        }
        .ok()?;
        let log = kept::read(&self.dir.join("log")).ok()?.unwrap_or_default();
        let (local, snapshot) = (self.local, cat.snapshot);
        let open = move |p: &[u8]| -> Option<Vec<u8>> { crypto::open(&local?, &log_aad(snapshot), p).ok() };
        let read = read_log_with(&log, snapshot, local.is_some().then_some(&open as &crate::catalog::OpenRecord)).ok()?;
        if read.damaged {
            return None;
        }
        for e in read.records.into_iter().flatten() {
            cat.apply(e);
        }
        if let Some(b) = kept::read(&self.dir.join(UPLOADS)).ok()? {
            cat.take_notes(&match &self.local {
                Some(k) => crypto::open(k, UPLOADS_AAD, &b).unwrap_or_default(),
                None => b,
            });
        }
        Some(cat)
    }

    fn write_catalog(&mut self) -> Result<(), Error> {
        self.pending.clear();
        // until all of it is on the disk
        self.unsaved = true;
        self.cat.snapshot += 1;
        let plain = self.cat.encode(false);
        let bytes = match &self.local {
            Some(k) => [&LOCAL_MAGIC[..], &seal(k, CATALOG_AAD, &plain)?].concat(),
            None => plain,
        };
        // a log begun part way is not appended to: the next commit saves again
        self.log_len = 0;
        atomic_write(&self.dir, "catalog", &bytes, self.faults.as_deref())?;
        self.noted = self.cat.strays.clone();
        // saved from here on: with no log begun the next commit saves whole again
        self.saved = Some(quiet_hash(&self.cat));
        self.unsaved = false;
        let _turn = self.dir.writing()?;
        match self.begin_log() {
            Ok(len) => self.log_len = len,
            Err(e) if self.faults.as_ref().is_some_and(|f| f.crashed()) => return Err(e.into()),
            Err(e) => eprintln!("storage: no log begun, the next save writes the catalog whole: {e}"),
        }
        Ok(())
    }

    fn begin_log(&self) -> std::io::Result<u64> {
        let head = log_header(self.cat.snapshot);
        let step = |f: Option<&Faults>| f.map_or(Ok(()), |f| f.step());
        let path = self.dir.join("log");
        let new = !path.exists();
        step(self.faults.as_deref())?;
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut f = options.open(&path)?;
        step(self.faults.as_deref())?;
        f.write_all(&head)?;
        step(self.faults.as_deref())?;
        // a log made here for the first time: its name on the disk before a
        // record's flush relies on it
        if new {
            crate::boxes::sync_dir(&self.dir)?;
        }
        #[cfg(not(unix))]
        let _ = new;
        Ok(head.len() as u64)
    }

    /// When the log of saves here was last found damaged (seconds): some of
    /// the newest saves may be missing
    pub fn damaged_at(&self) -> Option<u64> {
        let names = match fs::read_dir(&*self.dir) {
            Ok(n) => n.flatten(),
            Err(e) => {
                eprintln!("storage: {}: {e}", self.dir.display());
                return None;
            }
        };
        names
            .filter(|e| e.file_name().to_string_lossy().starts_with("log.unreadable-"))
            .filter_map(|e| e.metadata().ok()?.modified().ok())
            .max()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
    }

    // One save's changes as one log record: written, flushed to disk, done.
    // A crash part way leaves a record that fails its checksum on reopening.
    // On an error the record is cut off again, so opening does not find it; a
    // disk that refuses that too may still show it until the next save
    fn commit_log(&mut self) -> Result<(), Error> {
        // noted before it is on the disk: a change kept is never forgotten
        self.note_write()?;
        self.append_log()
    }

    // The same with nothing to send because of it (an upload that is done)
    pub(crate) fn append_log(&mut self) -> Result<(), Error> {
        let entries = std::mem::take(&mut self.pending);
        // a record is added to a log that ends with a whole one: until this
        // one is on the disk, the next save writes the catalog whole
        let whole = std::mem::replace(&mut self.unsaved, true);
        if whole || self.log_len == 0 || self.log_len > LOG_LIMIT {
            return self.save();
        }
        let rec = match &self.local {
            Some(k) => frame_record(&seal(
                k,
                &log_aad(self.cat.snapshot),
                &record_payload(&entries),
            )?),
            None => log_record(&entries),
        };
        let step = |f: Option<&Faults>| f.map_or(Ok(()), |f| f.step());
        let _turn = self.dir.writing()?;
        step(self.faults.as_deref())?;
        let mut f = OpenOptions::new().append(true).open(self.dir.join("log"))?;
        let half = rec.len() / 2;
        let done = (|| {
            f.write_all(&rec[..half])?;
            step(self.faults.as_deref())?;
            f.write_all(&rec[half..])?;
            step(self.faults.as_deref())?;
            f.sync_all()
        })();
        if done.is_err() && !self.faults.as_ref().is_some_and(|f| f.crashed()) {
            let _ = f.set_len(self.log_len).and_then(|()| f.sync_all());
        }
        done?;
        self.log_len += rec.len() as u64;
        self.unsaved = false;
        Ok(())
    }

    // New versions, in memory already, on the disk: or, on an error, out of
    // memory again, so no later save or sync brings back what was told as not
    // saved. Their numbers are not given again
    fn commit_new(&mut self, new: &[VersionId]) -> Result<(), Error> {
        let as_before = self.note_alone(new);
        let done = self.commit_log();
        if done.is_err() {
            as_before(self);
            self.drop_new(new);
        }
        done
    }

    // new versions out of memory again, none of them on the disk
    fn drop_new(&mut self, new: &[VersionId]) {
        let contents: Vec<Hash> = self.cat.index.versions.iter().filter(|v| new.contains(&v.id)).map(|v| v.content).collect();
        self.cat.index.versions.retain(|v| !new.contains(&v.id));
        for c in contents {
            if !self.cat.index.versions.iter().any(|v| v.content == c) {
                self.cat.manifests.remove(&c);
            }
        }
        self.pending.clear();
        self.unsaved = true;
        self.find_coming();
    }

    // A change of the catalog, saved whole: or, on an error, not made
    fn change(&mut self, with: impl FnOnce(&mut Catalog)) -> Result<(), Error> {
        let before = self.cat.clone();
        with(&mut self.cat);
        let done = self.save();
        if done.is_err() {
            let snapshot = self.cat.snapshot;
            self.cat = before;
            self.cat.snapshot = snapshot;
        }
        done
    }

    // The notes of where uploads write, on the disk before they write
    pub(crate) fn note_uploads(&mut self) -> Result<(), Error> {
        // what is to go up is on the disk before its pieces are elsewhere
        if self.unsaved || !self.pending.is_empty() || self.log_len == 0 {
            return self.save();
        }
        let plain = self.cat.encode_notes();
        let bytes = match &self.local {
            Some(k) => seal(k, UPLOADS_AAD, &plain)?,
            None => plain,
        };
        Ok(atomic_write(&self.dir, UPLOADS, &bytes, self.faults.as_deref())?)
    }

    // What is in memory on the disk too, before it is answered from
    fn settle(&mut self) -> Result<(), Error> {
        if self.unsaved || !self.pending.is_empty() {
            self.commit_log()?;
        }
        Ok(())
    }

    fn note_write(&mut self) -> Result<(), Error> {
        self.say_alone()?;
        self.writes.note();
        Ok(())
    }

    /// When this device last wrote its catalog, by the disk
    pub fn catalog_written(&self) -> Option<u64> {
        ["catalog", "log"].iter()
            .filter_map(|f| fs::metadata(self.dir.join(f)).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs()).max()
    }

    /// Where saves are noted (writes.rs): what the app's sender waits on
    pub fn writes(&self) -> Arc<crate::writes::Writes> {
        self.writes.clone()
    }

    /// Whether something saved here is not yet on the boxes and told to the
    /// other devices
    /// Asks the app's sender for a send, as a write does, also for what no
    /// write was noted for (chunks put ahead of their record)
    pub fn ask_send(&mut self) -> Result<(), Error> {
        self.note_write()
    }

    pub fn unsent(&self) -> bool {
        self.dir.join(UNSENT).exists() || self.waiting_uploads() > 0
    }

    /// Whether anything of this account is on the boxes yet
    pub fn stored_any(&self) -> bool {
        self.cat.bundles.values().any(|b| b.state == BundleState::Stored)
    }

    /// The first step of a send (the app's sender): what was saved goes into
    /// bundles closed for upload
    pub fn seal_open(&mut self) -> Result<(), Error> {
        if self.cat.close_open() {
            self.save()?;
        }
        Ok(())
    }

    // A closed bundle gets the name it goes to the boxes under, another than
    // it was filled under, on the disk before anything of it is sent. A folder
    // put back from an older copy, or a copy of it used elsewhere, has the
    // bundle still open and closes it with other content: that goes under a
    // name of its own. A bundle with notes of an attempt at it keeps its name:
    // pieces may be on the boxes under it, and its content is settled. One
    // bundle at a time, when it is its turn: where a second name is a copy, a
    // small disk has room for one. With no room for that either it goes under
    // the name it has
    pub(crate) fn name_to_send(&mut self, id: &Hash) -> Result<Hash, Error> {
        if self.has_its_name(id) {
            return Ok(*id);
        }
        use std::io::ErrorKind::{QuotaExceeded, StorageFull};
        match self.move_bundle(id) {
            Err(Error::Io(e)) if matches!(e.kind(), StorageFull | QuotaExceeded) && self.cat.bundles.contains_key(id) => {
                self.own_name.insert(*id);
                Ok(*id)
            }
            done => done,
        }
    }

    // the name `id` goes to the boxes under, now or once it is its turn
    pub(crate) fn name_ahead(&mut self, id: &Hash) -> Result<Hash, Error> {
        if self.has_its_name(id) {
            return Ok(*id);
        }
        if let Some(new) = self.next_name.get(id) {
            return Ok(*new);
        }
        let new: Hash = random_bytes()?;
        self.next_name.insert(*id, new);
        Ok(new)
    }

    fn has_its_name(&self, id: &Hash) -> bool {
        self.own_name.contains(id) || self.cat.strays.iter().any(|x| x.bundle == *id)
    }

    /// The step of a send that tells: this device's catalog to every place,
    /// which signals the other devices (during a long upload too: what is not
    /// up yet reads as on its way there, arrival.rs). `count`:
    /// `Writes::now` when the send began. True when a place has it and what
    /// was written by then is sent; false to try again, and while a sync has
    /// to take in the boxes' state first
    pub fn send_catalog(&mut self, count: u64) -> Result<bool, Error> {
        if self.copy || self.reading_only || self.take_in_first {
            return Ok(false);
        }
        if self.unsaved {
            self.save()?;
        }
        let mine = format!("index/{:016x}", self.cat.device);
        let mut listed = HashMap::new();
        for (place, s) in &self.stores {
            match s.list("index/") {
                Ok(names) => {
                    if !names.contains(&mine) {
                        self.told.remove(place);
                    }
                    listed.insert(*place, names);
                }
                Err(e) => drop(self.refused.insert(*place, e.to_string())),
            }
        }
        let key = self.change_key();
        if self.tell(&key, &listed, false)? == 0 {
            return Ok(false);
        }
        let all_up = !self.cat.bundles.values().any(|b| b.state == BundleState::Sealed && !self.stays_here(b));
        // the note stays while a bundle still being filled waits (unsent.rs)
        if all_up && self.writes.sent(count) && self.waiting_uploads() == 0 {
            match self.dir.remove(self.dir.join(UNSENT)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(true)
    }

    /// Why the boxes have not taken this device's catalog: the first three
    /// by name, each with what it said last. None when none was asked
    pub fn left_out(&self) -> Option<String> {
        let name = |place: &u64| {
            let of = self.disk_places.iter().find(|(p, _)| p == place).map_or(*place, |(_, b)| *b);
            self.cat.boxes.iter().find(|b| b.place == of).map(|b| b.name.as_str())
        };
        let said: Vec<String> = self.refused.iter().filter_map(|(p, e)| Some(format!("{}: {e}", name(p)?))).take(3).collect();
        (!said.is_empty()).then(|| said.join("; "))
    }

    /// An upload that failed: where a box holds other content under one of its
    /// piece names, the bundle goes under a new name, to be sent again.
    pub fn upload_failed(&mut self, p: &upload::Prepared, why: &Error) -> Result<(), Error> {
        if name_taken(why) {
            self.move_bundle(&p.bundle())?;
        }
        Ok(())
    }

    // What bundle `id` holds here under a new name, waiting to be sent; the
    // name it has then. The new name's file is on the disk and in the catalog
    // before the old one goes. Nothing on a box is deleted: the pieces under
    // the old name stay, and the notes of an attempt at it are dropped so
    // clean_strays leaves them
    fn move_bundle(&mut self, id: &Hash) -> Result<Hash, Error> {
        let Some(len) = self.cat.bundles.get(id).filter(|b| b.state != BundleState::Stored && b.len > 0).map(|b| b.len) else {
            return Ok(*id);
        };
        if !fs::metadata(self.cache_path(id)).is_ok_and(|m| m.len() >= len) {
            // not whole here: the upload finds that, and `set_apart` keeps
            // what there is
            self.own_name.insert(*id);
            return Ok(*id);
        }
        let new = match self.next_name.get(id) {
            Some(new) => *new,
            None => random_bytes()?,
        };
        if let Err(e) = self.also_as(id, &new, len) {
            if !self.faults.as_ref().is_some_and(|f| f.crashed()) {
                let _ = self.dir.remove(self.cache_path(&new));
            }
            return Err(e);
        }
        self.cat.chunks.change(|l| l.bundle == *id, |l| l.bundle = new);
        if let Some(rec) = self.cat.bundles.remove(id) {
            self.cat.bundles.insert(new, BundleRec { id: new, state: BundleState::Sealed, stripe: None, old: None, ..rec });
        }
        self.made(new);
        self.next_name.remove(id);
        self.own_name.insert(new);
        self.cat.strays.retain(|x| x.bundle != *id);
        self.old_files.push((*id, new));
        self.unsaved = true;
        self.save()?;
        for (old, new) in std::mem::take(&mut self.old_files) {
            // told before the file goes: a read that misses it looks here
            self.renamed.lock().unwrap_or_else(|e| e.into_inner()).insert(old, new);
            let _ = self.dir.remove(self.cache_path(&old));
        }
        Ok(new)
    }

    // The file of a bundle the catalog does not know goes when a bundle it
    // knows has the same bytes: a stop while a bundle got its name leaves two.
    // Any other file stays
    fn drop_second_files(&self) {
        let Ok(dir) = fs::read_dir(self.dir.join("cache")) else { return };
        let known: HashSet<String> = self.cat.bundles.keys().map(|b| hex(b)).collect();
        let unknown: Vec<(PathBuf, String, u64)> = dir
            .flatten()
            .filter_map(|e| Some((e.path(), e.file_name().into_string().ok()?, e.metadata().ok()?.len())))
            .filter(|(_, name, len)| name.len() == 64 && *len > 0 && !known.contains(name))
            .collect();
        if unknown.is_empty() {
            return;
        }
        let used: HashSet<String> = self.cat.chunks.values().map(|l| l.bundle).collect::<HashSet<Hash>>().iter().map(|b| hex(b)).collect();
        let mut by_len: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        for p in self.cat.bundles.keys().map(|b| self.cache_path(b)) {
            if let Ok(m) = fs::metadata(&p) {
                by_len.entry(m.len()).or_default().push(p);
            }
        }
        for (path, name, len) in unknown {
            if !used.contains(&name) && by_len.get(&len).is_some_and(|like| like.iter().any(|p| same_bytes(p, &path).unwrap_or(false))) {
                let _ = self.dir.remove(path);
            }
        }
    }

    // A bundle's file under a second name too: the same file where the file
    // system can do that, else a copy
    fn also_as(&self, id: &Hash, new: &Hash, len: u64) -> Result<(), Error> {
        let old = self.cache_path(id);
        let linked = {
            let _turn = self.dir.writing()?;
            if let Some(f) = &self.faults {
                f.step()?;
            }
            if self.faults.as_ref().is_some_and(|f| f.no_links.load(std::sync::atomic::Ordering::SeqCst)) {
                Err(std::io::ErrorKind::PermissionDenied.into())
            } else {
                fs::hard_link(&old, self.cache_path(new)).and_then(|()| crate::boxes::sync_dir(&self.dir.join("cache")))
            }
        };
        if linked.is_err() {
            let bytes = fs::read(&old)?;
            let bytes = bytes.get(..len as usize).ok_or(Error::Corrupt("bundle missing from the cache"))?;
            // the catalog is written whole right after it, beside the one there
            let catalog = fs::metadata(self.dir.join("catalog")).map_or(0, |m| m.len());
            let tight = crate::boxes::disk_space(&self.dir).is_ok_and(|(free, _)| free < len + 2 * catalog + (1 << 20));
            if tight || self.faults.as_ref().is_some_and(|f| f.no_room.load(std::sync::atomic::Ordering::SeqCst)) {
                return Err(Error::Io(std::io::ErrorKind::StorageFull.into()));
            }
            atomic_write(&self.dir, &format!("cache/{}", hex(new)), bytes, self.faults.as_deref())?;
        }
        Ok(())
    }

    // a bundle's file, for a read
    fn cached_file(&self, bundle: &Hash) -> std::io::Result<File> {
        cached_file(&self.dir.join("cache"), &self.renamed, bundle)
    }

    fn cache_path(&self, bundle: &Hash) -> PathBuf {
        self.dir.join("cache").join(hex(bundle))
    }

    // Boxes

    pub fn add_box(
        &mut self,
        path: &Path,
        region: &str,
        home: &str,
        name: &str,
    ) -> Result<u64, Error> {
        let store = DirStore::create(path)?;
        let path = fs::canonicalize(path)?.to_string_lossy().into_owned();
        let place = hash64(&path);
        self.register(place, &path, region, home, name, Arc::new(store));
        self.save()?;
        Ok(place)
    }

    // a box that is not a directory (tests and the simulation use memory)
    pub fn attach(
        &mut self,
        place: u64,
        region: &str,
        home: &str,
        name: &str,
        store: Arc<dyn PieceStore>,
    ) {
        self.register(place, &format!("mem:{place}"), region, home, name, store);
    }

    /// One more disk of a box already attached: a place of its own, in the
    /// same region, home and box. Disk 0 is the box's own place
    pub fn attach_disk(&mut self, base: u64, disk: u64, store: Arc<dyn PieceStore>) -> Option<u64> {
        if !self.cat.boxes.iter().any(|b| b.place == base) {
            return None;
        }
        // never a place another box or disk is, nor one disk twice: a box
        // cannot take over another's place by the numbers it says
        let taken: Vec<u64> = self
            .cat
            .boxes
            .iter()
            .map(|b| b.place)
            .chain(self.disk_places.iter().map(|(p, _)| *p))
            .collect();
        let place = commonty_storage_core::disks::admit_disk(&taken, base, disk)?;
        self.disk_places.push((place, base));
        if !self.account.links.is_empty() && store.get(ACCOUNT).is_err() {
            let _ = store.put(ACCOUNT, &self.account.encode());
        }
        self.stores.insert(place, store);
        Some(place)
    }

    fn register(
        &mut self,
        place: u64,
        path: &str,
        region: &str,
        home: &str,
        name: &str,
        store: Arc<dyn PieceStore>,
    ) {
        // a box attached again is asked again what it takes
        self.checkpoint_caps.remove(&place);
        if !self.cat.boxes.iter().any(|b| b.place == place) {
            self.cat.boxes.push(BoxRec {
                place,
                path: path.to_string(),
                region: region.to_string(),
                home: home.to_string(),
                name: name.to_string(),
            });
        }
        // a new box learns the account first, so it can check what this device signs
        if !self.account.links.is_empty() && store.get(ACCOUNT).is_err() {
            let _ = store.put(ACCOUNT, &self.account.encode());
        }
        self.stores.insert(place, store);
    }

    /// A box of the fleet put in the catalog by name and spec, not reached
    /// yet (the app connects it): whether it was new. Where it is comes from
    /// what the Worker signs (`take_where`), so region and home are unknown
    pub fn know_box(&mut self, place: u64, spec: &str, name: &str) -> Result<bool, Error> {
        // a known box reached only through the relay that now names
        // addresses of its own: those go first, everything else it had kept
        // (the box itself the same: its place is its key's)
        if let Some(i) = self.cat.boxes.iter().position(|b| b.place == place) {
            let path = learned_path(&self.cat.boxes[i].path, spec);
            if path != self.cat.boxes[i].path {
                self.cat.boxes[i].path = path;
                self.save()?;
            }
            return Ok(false);
        }
        self.cat.boxes.push(BoxRec {
            place,
            path: spec.to_string(),
            region: crate::locate::UNKNOWN.to_string(),
            home: crate::locate::UNKNOWN.to_string(),
            name: name.to_string(),
        });
        self.save()?;
        Ok(true)
    }

    pub fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> {
        if self.is_revoked() {
            return None;
        }
        self.stores.get(&place)
    }

    /// Every place's store: what a read with no client held asks
    /// (shared::RefReader over `keyed_file`).
    pub fn stores(&self) -> HashMap<u64, Arc<dyn PieceStore>> {
        if self.is_revoked() {
            return HashMap::new();
        }
        self.stores.clone()
    }

    // What the Worker says of where boxes are, and the owner's names for
    // homes: only what the Worker's key or the owner's signers signed is
    // kept, the newest per box. Without the Worker's key, nothing is taken.
    pub fn take_where(
        &mut self,
        seen: Vec<locate::Seen>,
        named: Vec<locate::Named>,
    ) -> Result<(), Error> {
        let Some(worker) = self.worker_key else {
            return Ok(());
        };
        let signers = self.account.signers();
        let mut all_seen: Vec<locate::Seen> = self.seen.clone();
        all_seen.extend(seen.into_iter().filter(|s| s.valid(&worker)));
        let mut all_named: Vec<locate::Named> = self.named.clone();
        all_named.extend(named.into_iter().filter(|n| n.valid(&signers)));
        // the newest per box; at the same second, what was just heard
        let mut s: HashMap<[u8; 32], locate::Seen> = HashMap::new();
        for x in all_seen {
            if s.get(&x.box_key).is_none_or(|o| x.at >= o.at) {
                s.insert(x.box_key, x);
            }
        }
        let mut n: HashMap<[u8; 32], locate::Named> = HashMap::new();
        for x in all_named {
            if n.get(&x.box_key).is_none_or(|o| x.at >= o.at) {
                n.insert(x.box_key, x);
            }
        }
        let mut seen: Vec<_> = s.into_values().collect();
        let mut named: Vec<_> = n.into_values().collect();
        seen.sort_by_key(|x| x.box_key);
        named.sort_by_key(|x| x.box_key);
        if (&seen, &named) != (&self.seen, &self.named) {
            atomic_write(&self.dir, "where", &locate::encode(&seen, &named), None)?;
            (self.seen, self.named) = (seen, named);
        }
        Ok(())
    }

    // Each box's home as homes::compute made it from the observer statements
    // the boxes hand out (the app reads them in the reach book): the one
    // source of homes for placement, repair and protection; the owner's own
    // names override it. Kept beside the catalog.
    pub fn set_observed_homes(&mut self, homes: std::collections::BTreeMap<[u8; 32], String>) -> Result<(), Error> {
        if homes != self.observed {
            atomic_write(&self.dir, "homes", &encode_homes(&homes), None)?;
            self.observed = homes;
            // what the last commit found no longer holds: the next flush
            // commits again, though nothing of this device's own changed.
            // Homes heard for the first time count: a commit made without
            // them may not survive the loss of one house. Not on a device
            // that saved nothing: it has nothing to protect, and that commit
            // reads everything stored back while someone waits for the sync
            if self.cat.seq == 0 {
                return Ok(());
            }
            self.commit_again()?;
        }
        Ok(())
    }

    // The next flush commits recovery, whatever the last commit found
    pub(crate) fn commit_again(&self) -> Result<(), Error> {
        Ok(self.dir.remove_flushed(FLUSH_COMMITTED)?)
    }

    // Versions gone for good. The last commit still names them, so there is to
    // be a new one: said first, as nothing else of this device changes by it
    // and the boxes would keep them for as long as nothing is saved
    pub(crate) fn forget_versions(&mut self, ids: &[VersionId]) -> Result<(), Error> {
        self.commit_again()?;
        self.change(|cat| cat.index.forget(ids))
    }

    // the opaque label for this owner's own name of a home (homes::label),
    // keyed by a secret only the owner's devices hold
    pub fn home_label(&self, name: &str) -> String {
        crate::homes::label(self.ring.naming(), name)
    }

    pub fn observed_homes(&self) -> &std::collections::BTreeMap<[u8; 32], String> {
        &self.observed
    }

    // Each box's region and home for placement. With the Worker's key, only
    // what it signed (and the owner's names for homes): a box no statement
    // places is in the unknown region and home, never one it claims. The
    // region and home given when the box was added count only on a device
    // with no Worker: offline and in tests.
    pub fn located(&self) -> HashMap<u64, (String, String)> {
        let Some(worker) = self.worker_key else {
            return self
                .cat
                .boxes
                .iter()
                .map(|b| (b.place, (b.region.clone(), b.home.clone())))
                .collect();
        };
        let known = locate::locate(&self.seen, &self.named, &worker, &self.account.signers(), &self.observed);
        self.cat
            .boxes
            .iter()
            .map(|b| {
                let at = known
                    .get(&b.place)
                    .cloned()
                    .unwrap_or_else(|| (locate::UNKNOWN.to_string(), locate::UNKNOWN.to_string()));
                (b.place, at)
            })
            .collect()
    }

    pub fn places(&self) -> Vec<Place> {
        self.places_and_totals().0
    }

    // the places, and each one's total bytes (0 when its box does not say)
    fn places_and_totals(&self) -> (Vec<Place>, Vec<u64>) {
        self.place_view().places_and_totals()
    }

    // names the owner's own home by one of its boxes; None forgets it
    pub fn set_own_home(&mut self, box_name: Option<&str>) -> Result<(), Error> {
        match box_name {
            Some(n) => {
                if !self.cat.boxes.iter().any(|b| b.name == n) {
                    return Err(Error::NotFound(n.to_string()));
                }
                atomic_write(&self.dir, "own-home", n.as_bytes(), None)?;
                self.own_home = Some(n.to_string());
            }
            None => {
                atomic_write(&self.dir, "own-home", b"", None)?;
                self.own_home = None;
            }
        }
        Ok(())
    }

    // Boxes taken off the account, each with when: kept beside the catalog,
    // so placement leaves them out from now on (mine::settle decides)
    pub fn set_drained(&mut self, places: BTreeMap<u64, u64>) -> Result<(), Error> {
        if places != self.drained {
            let text: String = places.iter().map(|(p, at)| format!("{p} {at}\n")).collect();
            atomic_write(&self.dir, "drained", text.as_bytes(), None)?;
            self.drained = places;
        }
        Ok(())
    }

    // The sealed "this box is mine" records this device has taken while
    // their signers were in the account, by hash (mine.rs): a record of a
    // device that has left counts only if it is one of these
    pub fn mine_known(&self) -> BTreeSet<Hash> {
        fs::read_to_string(self.dir.join("mine-known"))
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(crate::stripe::unhex)
            .collect()
    }

    pub fn set_mine_known(&self, known: &BTreeSet<Hash>) -> Result<(), Error> {
        if self.copy {
            // what boxes are known is the client's to keep: a copy's word
            // could be older than the client's
            return Ok(());
        }
        let text: String = known.iter().map(|h| format!("{}\n", hex(h))).collect();
        Ok(atomic_write(
            &self.dir,
            "mine-known",
            text.as_bytes(),
            None,
        )?)
    }

    // the records this device last had, each with its slot and when this
    // device last wrote it there (mine.rs, `Kept`)
    pub fn mine_kept(&self) -> String {
        fs::read_to_string(self.dir.join("mine-kept")).unwrap_or_default()
    }

    pub fn set_mine_kept(&self, text: &str) -> Result<(), Error> {
        if self.copy {
            // what boxes are known is the client's to keep: a copy's word
            // could be older than the client's
            return Ok(());
        }
        Ok(atomic_write(&self.dir, "mine-kept", text.as_bytes(), None)?)
    }

    // the places as placement sees them: a drained box takes nothing new
    // (no room: every piece has a header), and is still read while its
    // pieces move off
    fn without_drained(&self, places: Vec<Place>) -> Vec<Place> {
        upload::without_drained(&self.drained, places)
    }

    // What this owner's pieces take on the boxes, spares included
    // (docs/design/accounts.md, Storage limits): each piece kept once, at
    // its stripe's piece length, however many copies repair left meanwhile
    pub fn stored_bytes(&self) -> u64 {
        let mut total: u64 = 0;
        for b in self.cat.bundles.values() {
            for st in [&b.stripe, &b.old].into_iter().flatten() {
                let pieces: BTreeSet<u64> = st.holders.iter().map(|h| h.piece).collect();
                total = total.saturating_add(st.piece_len.saturating_mul(pieces.len() as u64));
            }
        }
        total
    }

    // Moves this owner's pieces off `place` (a box taken off the account,
    // docs/design/storage.md, Removing a box). Each piece there is read from
    // it and checked whole, written to a place placement picks among the
    // others (never a disk holding another piece of the stripe, never a
    // drained box), and checked whole there. Only then are the stripe
    // record and a new keep record written without `place`, and the copy on
    // it deleted with the stripe's records there. A piece that cannot move
    // (the box away, no room elsewhere, a copy that does not check out) stays
    // where it is: nothing is deleted that is not whole somewhere else.
    //
    // A box that does not answer is asked once, not for each stripe, and
    // left out of the pass: it counts as holding what the records say, and
    // hears of the new ones from the other boxes when it is back (repair).
    pub fn drain(&mut self, place: u64) -> Result<Drain, Error> {
        // asked once: each box's free space, as placement weighs it
        let places = self.places();
        let up = |p: &u64| places.iter().any(|x| x.id == *p && x.up);
        let from = self.stores.get(&place).cloned().map(|s| (s, up(&place)));
        let silent: Vec<u64> = self.stores.keys().copied().filter(|p| *p != place && !up(p)).collect();
        let silent: Vec<_> = silent.into_iter().filter_map(|p| self.stores.remove_entry(&p)).collect();
        let out = self.drain_reached(place, from, places);
        self.stores.extend(silent);
        out
    }

    fn drain_reached(&mut self, place: u64, from: Option<(Arc<dyn PieceStore>, bool)>, places: Vec<Place>) -> Result<Drain, Error> {
        let mut out = Drain::default();
        let Some((from, answers)) = from else {
            out.waiting = self.held_at(place);
            return Ok(out);
        };
        if !answers {
            self.stores.remove(&place);
        }
        let done = self.drain_from(place, answers.then_some(from.as_ref()), places, &mut out);
        self.stores.insert(place, from);
        done.map(|()| out)
    }

    fn drain_from(&mut self, place: u64, from: Option<&dyn PieceStore>, places: Vec<Place>, out: &mut Drain) -> Result<(), Error> {
        let places = self.without_drained(places);
        let all = self.places();
        let on = |place: u64| repair::box_of(&all, place);
        let ids: Vec<Hash> = self.cat.bundles.keys().copied().collect();
        for id in ids {
            let Some(known) = self.cat.bundles.get(&id).and_then(|b| b.stripe.clone()) else {
                continue;
            };
            // the catalog's lists, brought up to date at each sync, say where to look
            if !known.holders.iter().any(|h| h.place == place) {
                continue;
            }
            self.may_move()?;
            let mut st = self.freshest_stripe(&known);
            if !st.holders.iter().any(|h| h.place == place) {
                continue;
            }
            let mut moved_all = true;
            let at_place: Vec<u64> = st
                .holders
                .iter()
                .filter(|h| h.place == place)
                .map(|h| h.piece)
                .collect();
            let mut added: Vec<Holder> = Vec::new();
            let keep = self.last_keep(&st).0;
            for i in at_place {
                // already whole elsewhere: nothing to copy
                let elsewhere = st.holders.iter().chain(&added).find(|h| {
                    h.piece == i
                        && h.place != place
                        && self.stores.get(&h.place).is_some_and(|s| {
                            repair::good_piece(s.as_ref(), &st, i as u32).is_some()
                        })
                });
                // and what can be reached still sits on a box for each piece
                // without this one: a box may hold two (repair::run_box_names),
                // its second only until this copy moves
                if elsewhere.is_some_and(|e| {
                    // nothing to ask when that box is listed for this piece alone
                    !st.holders.iter().chain(&added).any(|h| on(h.place) == on(e.place) && h.piece != i)
                        || self.apart_without(&st, &added, place)
                }) {
                    continue;
                }
                let name = piece_name(&st.bundle, st.k, st.m, i as u32);
                let file = match from.map(|s| (s, s.get(&name))) {
                    Some((s, Ok(f))) if repair::good_piece(s, &st, i as u32).is_some() => f,
                    _ => {
                        out.waiting += 1;
                        moved_all = false;
                        continue;
                    }
                };
                // the disks that hold a piece of the stripe: a holder list is a
                // hint, and may still name a copy repair has since removed; a
                // box that does not answer counts as holding its piece
                let mut existing: Vec<u64> = st
                    .holders
                    .iter()
                    .chain(&added)
                    .filter(|h| h.place != place)
                    .filter(|h| {
                        self.stores.get(&h.place).is_none_or(|s| {
                            s.exists(&piece_name(&st.bundle, st.k, st.m, h.piece as u32))
                                .unwrap_or(true)
                        })
                    })
                    .map(|h| h.place)
                    .collect();
                // nor a place the owner's keep record lets this piece go from:
                // its box would drop the copy again
                if let Some(kp) = &keep {
                    existing.extend(self.places().iter().map(|p| p.id).filter(|p| {
                        commonty_storage_core::repair::give_way_to(&kp.kept, i, *p).is_some_and(|y| {
                            y != place && self.stores.get(&y).is_some_and(|s| repair::good_piece(s.as_ref(), &st, i as u32).is_some())
                        })
                    }));
                }
                let Some(to) = choose(&places, &existing, 1, file.len() as u64)
                    .and_then(|c| c.first().copied())
                else {
                    out.no_room += 1;
                    moved_all = false;
                    continue;
                };
                let Some(target) = self.stores.get(&to).cloned() else {
                    out.waiting += 1;
                    moved_all = false;
                    continue;
                };
                eprintln!("commonty-storage: moving {name} off place {place} to place {to}");
                if target.put(&name, &file).is_err()
                    || repair::good_piece(target.as_ref(), &st, i as u32).is_none()
                {
                    out.waiting += 1;
                    moved_all = false;
                    continue;
                }
                added.push(Holder {
                    piece: i,
                    place: to,
                    gen: 0,
                });
                out.moved += 1;
            }
            // the boxes that will hold the new record have the file without it
            let told: BTreeSet<u64> = st.holders.iter().chain(&added)
                .filter(|h| h.place != place && self.stores.contains_key(&h.place)).map(|h| h.piece).collect();
            if moved_all && told.len() < st.k as usize {
                out.waiting += 1;
                moved_all = false;
            }
            if !moved_all {
                // what was copied stays listed beside the old copy
                if !added.is_empty() {
                    st.holders.extend(added);
                    st.rev += 1;
                    self.put_stripe_records(&st)?;
                    self.set_stripe(&id, st);
                }
                continue;
            }
            st.holders.extend(added);
            st.holders.retain(|h| h.place != place);
            st.rev += 1;
            self.put_stripe_records(&st)?;
            let (last, top) = self.last_keep(&st);
            let seen = last
                .map(|k| k.seen)
                .filter(|s| s.len() == st.n() as usize)
                .unwrap_or_else(|| vec![0; st.n() as usize]);
            // past any record a pass is on its way to the boxes with (keeps.rs)
            self.put_keep(&st, &st.holders.clone(), top.saturating_add(2), seen);
            self.set_stripe(&id, st.clone());
            let Some(from) = from else { continue };
            for i in 0..st.n() {
                let _ = from.delete(&piece_name(&st.bundle, st.k, st.m, i));
            }
            let _ = from.delete(&stripe_name(&st.bundle, st.k, st.m));
            let _ = from.delete(&keep_name(&st.bundle, st.k, st.m));
        }
        if let Some(from) = from {
            self.may_move()?;
            self.drop_strays(place, from);
        }
        // nothing moves these: a device takes them in, and until then the box
        // is not empty. One that does not say holds what it last said
        if let Some(Ok(names)) = from.map(|s| s.list(DROPS)) {
            self.set_uploads_at(place, names.len() as u64)?;
        }
        out.waiting += self.uploads_at.get(&place).copied().unwrap_or(0);
        self.save()?;
        Ok(())
    }

    fn set_uploads_at(&mut self, place: u64, n: u64) -> Result<(), Error> {
        if self.uploads_at.get(&place).copied().unwrap_or(0) == n {
            return Ok(());
        }
        let mut now = self.uploads_at.clone();
        if n == 0 { now.remove(&place) } else { now.insert(place, n) };
        let text: String = now.iter().map(|(p, n)| format!("{p} {n}\n")).collect();
        atomic_write(&self.dir, "drained-uploads", text.as_bytes(), None)?;
        self.uploads_at = now;
        Ok(())
    }

    // The newer client moves the files off a box too: two at one stripe would
    // each write a record of their own
    fn may_move(&self) -> Result<(), Error> {
        if self.replaced() {
            return Err(Error::Refused("the folder was opened again since: a newer client moves the files".into()));
        }
        Ok(())
    }

    // whether the pieces of `st` that are there sit on different disks, and on
    // as many boxes as there are for them, `place` left out; not known (false)
    // when a box does not say
    fn apart_without(&self, st: &Stripe, added: &[Holder], place: u64) -> bool {
        let mut choices = vec![Vec::new(); st.n() as usize];
        for h in st.holders.iter().chain(added).filter(|h| h.place != place) {
            let (Some(s), Some(c)) = (self.stores.get(&h.place), choices.get_mut(h.piece as usize)) else { continue };
            match s.exists(&piece_name(&st.bundle, st.k, st.m, h.piece as u32)) {
                Ok(true) => c.push(h.place),
                Ok(false) => {}
                Err(_) => return false,
            }
        }
        choices.retain(|c| !c.is_empty());
        let places = self.places();
        let boxes: Vec<Vec<u64>> = choices.iter().map(|c| c.iter().map(|p| repair::box_of(&places, *p)).collect()).collect();
        let mut there: BTreeSet<u64> = places.iter().filter(|p| p.id != place && p.up && p.free > st.piece_len).map(|p| p.box_id).collect();
        there.extend(boxes.iter().flatten());
        repair::distinct_places(&choices) && repair::apart(&boxes).len() >= choices.len().min(there.len())
    }

    // Copies on a drained box the catalog does not put there, so the loop
    // above never sees them: a rebuild onto it the catalog has not heard of
    // is learnt from the records, for the next drain; a copy no record lists
    // (a rebuild whose commit failed) goes once its piece is whole on a box
    // the stripe lists and the pieces sit apart without it, else it stays.
    fn drop_strays(&mut self, place: u64, from: &dyn PieceStore) {
        let Ok(names) = from.list("pieces/") else {
            return;
        };
        let there: BTreeSet<String> = names.into_iter().collect();
        let ids: Vec<Hash> = self.cat.bundles.keys().copied().collect();
        for id in ids {
            let Some(known) = self.cat.bundles.get(&id).and_then(|b| b.stripe.clone()) else {
                continue;
            };
            let stray = |st: &Stripe| {
                (0..st.n())
                    .filter(|i| there.contains(&piece_name(&st.bundle, st.k, st.m, *i)))
                    .collect::<Vec<u32>>()
            };
            if stray(&known).is_empty() {
                continue;
            }
            let st = self.freshest_stripe(&known);
            // the box's own record lists it there (a rebuild the catalog has
            // not heard of): the catalog learns it, and the next drain moves it
            if st.holders.iter().any(|h| h.place == place) {
                self.set_stripe(&id, st);
                continue;
            }
            for i in stray(&st) {
                let whole = st.holders.iter().any(|h| {
                    h.piece == i as u64
                        && h.place != place
                        && self.stores.get(&h.place).is_some_and(|s| {
                            repair::good_piece(s.as_ref(), &st, i).is_some()
                        })
                });
                if whole && self.apart_without(&st, &[], place) {
                    let _ = from.delete(&piece_name(&st.bundle, st.k, st.m, i));
                }
            }
        }
    }

    pub(crate) fn set_stripe(&mut self, id: &Hash, st: Stripe) {
        if let Some(b) = self.cat.bundles.get_mut(id) {
            b.stripe = Some(st);
        }
    }

    // pieces of this owner the catalog still puts at `place`, and uploads
    // there that no device has taken in, as a drain last saw them
    pub fn held_at(&self, place: u64) -> u64 {
        let uploads = self.uploads_at.get(&place).copied().unwrap_or(0);
        let pieces: u64 = self.cat
            .bundles
            .values()
            .filter_map(|b| b.stripe.as_ref())
            .map(|st| st.holders.iter().filter(|h| h.place == place).count() as u64)
            .sum();
        pieces + uploads
    }

    // The places in the owner's own home that may take a large file's local
    // piece: up, and neither past the fill limit nor fuller than the boxes
    // on average (core::place::may_take_local).
    fn local_places(&self, places: &[Place], totals: &[u64]) -> Vec<u64> {
        self.place_view().local_places(places, totals)
    }

    // whether a bundle holds part of a file of LOCAL_FILE bytes or more
    fn holds_large_file(&self, rec: &BundleRec) -> bool {
        let ids: HashSet<Hash> = rec.chunks.iter().map(|c| c.id).collect();
        self.cat.index.versions.iter().any(|v| {
            v.size >= LOCAL_FILE
                && self
                    .cat
                    .manifests
                    .get(&v.content)
                    .is_some_and(|m| m.iter().any(|c| ids.contains(&c.id)))
        })
    }

    // Saving

    pub fn put(&mut self, path: &str, data: &[u8]) -> Result<VersionId, Error> {
        self.put_at(clean_path(path)?, data, Base::Head)
    }

    fn put_at(&mut self, path: String, data: &[u8], base: Base) -> Result<VersionId, Error> {
        let cuts = pipeline::cut(data);
        let ids = pipeline::name_chunks(self.ring.naming(), data, &cuts);
        // pinned before the dedup check: cleanup cannot take a chunk this save reuses
        self.pin(&ids);
        let known = |id: &Hash| self.has_chunk(id);
        let v = pipeline::prepare(data, &cuts, &ids, &known)
            .and_then(|prepared| self.append_chunks(prepared))
            .and_then(|refs| self.commit_on(&path, refs, data.len() as u64, false, base));
        self.unpin(&ids);
        v
    }

    /// Several files saved (`Some`) or deleted (`None`) in one: all of them
    /// or, on an error or after a crash, none
    pub fn put_all(&mut self, changes: &[(&str, Option<&[u8]>)]) -> Result<(), Error> {
        let mut pinned = Vec::new();
        let done = self.put_all_pinned(changes, &mut pinned);
        self.unpin(&pinned);
        done
    }

    fn put_all_pinned(&mut self, changes: &[(&str, Option<&[u8]>)], pinned: &mut Vec<Hash>) -> Result<(), Error> {
        self.settle()?;
        // the contents first: closing a bundle saves the catalog
        let mut ready = Vec::new();
        for (path, data) in changes {
            let refs = match data {
                Some(data) => {
                    let cuts = pipeline::cut(data);
                    let ids = pipeline::name_chunks(self.ring.naming(), data, &cuts);
                    self.pin(&ids);
                    pinned.extend_from_slice(&ids);
                    let prepared = {
                        let known = |id: &Hash| self.has_chunk(id);
                        pipeline::prepare(data, &cuts, &ids, &known)?
                    };
                    Some((clean_path(path)?, self.append_chunks(prepared)?, data.len() as u64))
                }
                None => None,
            };
            ready.push((*path, refs));
        }
        let mut new = Vec::new();
        for (path, refs) in ready {
            let id = match refs {
                Some((path, refs, size)) => self.add_version(&path, refs, size, false, Base::Head).0,
                None => match self.resolve(path).cloned() {
                    Ok(v) => self.add_version(&String::from_utf8_lossy(&v.path), vec![], 0, true, Base::On(Some(v.id))).0,
                    Err(e) => {
                        self.drop_new(&new);
                        return Err(e);
                    }
                },
            };
            new.push(id);
        }
        if new.is_empty() {
            return Ok(());
        }
        self.commit_new(&new)
    }

    // a reader is taken in segments, so a file larger than memory can be saved
    pub fn put_reader(&mut self, path: &str, reader: impl Read) -> Result<VersionId, Error> {
        self.put_reader_at(clean_path(path)?, reader, Base::Head)
    }

    fn put_reader_at(&mut self, path: String, reader: impl Read, base: Base) -> Result<VersionId, Error> {
        take::take_at(path, reader, base, &mut |step| step(self))
    }

    // Pins: chunks a save in progress uses. Cleanup treats them as used, so a
    // chunk found by the dedup check cannot go before its version is saved.
    pub fn pin(&mut self, ids: &[Hash]) {
        let until = self.now() + PIN_FOR;
        for id in ids {
            self.cat.pins.insert(*id, until);
        }
    }

    pub fn unpin(&mut self, ids: &[Hash]) {
        for id in ids {
            self.cat.pins.remove(id);
        }
    }

    // a chunk counts as stored unless its bundle is marked for cleanup
    fn has_chunk(&self, id: &Hash) -> bool {
        match self.cat.chunks.get(id) {
            Some(loc) => {
                self.cat.bundles.contains_key(&loc.bundle)
                    && !self.cat.condemned.contains_key(&loc.bundle)
            }
            None => false,
        }
    }

    // the bundle new chunks go into, under the current generation; one left
    // open under an older generation is closed first
    fn open_bundle(&mut self) -> Result<Hash, Error> {
        let cur = self.ring.current().0;
        let open: Vec<(Hash, u64, u64)> = self.cat.bundles.values().filter(|b| b.state == BundleState::Open).map(|b| (b.id, b.gen, b.len)).collect();
        for (id, gen, len) in open {
            if gen == cur {
                return Ok(id);
            }
            // one with nothing in it has no bytes to store: it goes
            if len == 0 {
                self.cat.bundles.remove(&id);
            } else if let Some(b) = self.cat.bundles.get_mut(&id) {
                b.state = BundleState::Sealed;
            }
        }
        let id: Hash = random_bytes()?;
        self.cat.bundles.insert(
            id,
            BundleRec {
                id,
                len: 0,
                state: BundleState::Open,
                chunks: vec![],
                stripe: None,
                old: None,
                gen: cur,
            },
        );
        self.made(id);
        Ok(id)
    }

    // After a record of the log was lost: the chunks later records name in a
    // bundle that record began, or went on with, have no place in the
    // catalog. Their bytes are in the bundle's file, and are put into a new
    // bundle. Those bundles take nothing more: their files hold bytes past
    // what is known of them
    fn place_again(&mut self) -> Result<(), Error> {
        let known: HashSet<(Hash, Hash)> = self.cat.bundles.values().flat_map(|b| b.chunks.iter().map(|r| (b.id, r.id))).collect();
        let lost: Vec<(Hash, ChunkLoc)> = self.cat.chunks.iter().filter(|(id, l)| !known.contains(&(l.bundle, **id))).map(|(id, l)| (*id, *l)).collect();
        let mut again = Vec::new();
        for (id, loc) in lost {
            self.cat.chunks.remove(&id);
            // one that does not open is another device's to give
            match self.sealed_here(&id, &loc) {
                Some(sealed) => again.push(pipeline::Prepared { id, len: loc.plain as usize, sealed: Some(sealed), key: loc.key }),
                None => eprintln!("storage: chunk {} went with the damaged record", hex(&id[..6])),
            }
        }
        self.cat.close_open();
        self.append_chunks(again).map(|_| ())
    }

    // a chunk's sealed bytes from this device's bundle file, if they are that chunk
    fn sealed_here(&self, id: &Hash, loc: &ChunkLoc) -> Option<Vec<u8>> {
        let mut f = self.cached_file(&loc.bundle).ok()?;
        f.seek(SeekFrom::Start(loc.offset)).ok()?;
        let mut sealed = vec![0u8; loc.sealed as usize];
        f.read_exact(&mut sealed).ok()?;
        let (mut opened, mut out) = (sealed.clone(), vec![0u8; loc.plain as usize]);
        crypto::open_chunk(&loc.key?, self.ring.naming(), id, &mut opened, &mut out).ok()?;
        Some(sealed)
    }

    // what this owner keeps: every bundle's sealed bytes, sent or not
    pub fn kept_bytes(&self) -> u64 {
        self.cat.bundles.values().fold(0u64, |t, b| t.saturating_add(b.len))
    }

    fn append_chunks(&mut self, prepared: Vec<pipeline::Prepared>) -> Result<Vec<ChunkRef>, Error> {
        if let Some(limit) = self.limit {
            let adding = prepared
                .iter()
                .filter(|p| !self.has_chunk(&p.id))
                .filter_map(|p| p.sealed.as_ref().map(|s| s.len() as u64))
                .fold(0u64, |t, n| t.saturating_add(n));
            if adding > 0 && self.kept_bytes().saturating_add(adding) > limit {
                return Err(Error::Refused(ALLOWANCE_FULL.into()));
            }
        }
        let refs = prepared.iter().map(|p| ChunkRef { id: p.id, len: p.len as u64 }).collect();
        let mut new = HashSet::new();
        let new = prepared.into_iter().filter(|p| p.sealed.is_some() && !self.has_chunk(&p.id) && new.insert(p.id)).collect();
        self.write_chunks(new)?;
        Ok(refs)
    }

    // Sealed chunks into the open bundle, on the disk when this returns Ok.
    // On an error none of them counts as here, and a bundle it wrote to takes
    // nothing more: it is as long as its record says, whatever its file holds
    fn write_chunks(&mut self, new: Vec<pipeline::Prepared>) -> Result<(), Error> {
        let (mut chunks, mut bundles, logged) = (Vec::new(), Vec::new(), self.pending.len());
        let done = self.append_to_bundles(new, &mut chunks, &mut bundles);
        if done.is_err() {
            for (id, was) in chunks.into_iter().rev() {
                match was {
                    Some(loc) => self.cat.chunks.insert(id, loc),
                    None => self.cat.chunks.remove(&id),
                };
            }
            for was in bundles {
                if was.len > 0 {
                    self.cat.bundles.insert(was.id, BundleRec { state: BundleState::Sealed, ..was });
                } else {
                    self.cat.bundles.remove(&was.id);
                    let _ = self.dir.remove(self.cache_path(&was.id));
                }
            }
            self.pending.truncate(logged);
            self.unsaved = true;
        }
        done
    }

    // `chunks`, `bundles`: what each was before this changed it
    fn append_to_bundles(&mut self, new: Vec<pipeline::Prepared>, chunks: &mut Vec<(Hash, Option<ChunkLoc>)>, bundles: &mut Vec<BundleRec>) -> Result<(), Error> {
        let mut files: Vec<(Hash, File)> = Vec::new();
        let mut waiting: usize = self.cat.bundles.values().filter(|b| b.state != BundleState::Stored).map(|b| b.chunks.len()).sum();
        let dir = self.dir.clone();
        let _turn = dir.writing()?;
        for p in new {
            let Some(sealed) = p.sealed else { continue };
            let mut bundle = self.open_bundle()?;
            while files.last().map(|f| f.0) != Some(bundle) {
                let rec = self.cat.bundles.get_mut(&bundle).ok_or(Error::Corrupt("open bundle"))?;
                bundles.push(rec.clone());
                let f = match OpenOptions::new().create(rec.len == 0).append(true).open(self.dir.join("cache").join(hex(&bundle))) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound && rec.len > 0 => None,
                    f => Some(f?),
                };
                // a file that does not end where its record says takes nothing
                let ends = f.as_ref().map(|f| f.metadata()).transpose()?.map(|m| m.len());
                if let Some(f) = f.filter(|_| ends == Some(rec.len)) {
                    files.push((bundle, f));
                } else {
                    if rec.len > 0 {
                        rec.state = BundleState::Sealed;
                    } else {
                        self.cat.bundles.remove(&bundle);
                        let _ = fs::remove_file(self.cache_path(&bundle));
                    }
                    self.unsaved = true;
                    bundle = self.open_bundle()?;
                }
            }
            if let Some((_, f)) = files.last_mut() {
                f.write_all(&sealed)?;
            }
            let offset = self.cat.bundles.get(&bundle).ok_or(Error::Corrupt("open bundle"))?.len;
            let loc = ChunkLoc {
                bundle,
                offset,
                sealed: sealed.len() as u32,
                plain: p.len as u32,
                key: p.key,
            };
            chunks.push((p.id, self.cat.chunks.insert(p.id, loc)));
            let rec = self.cat.bundles.get_mut(&bundle).ok_or(Error::Corrupt("open bundle"))?;
            rec.len += sealed.len() as u64;
            rec.chunks.push(ChunkRef {
                id: p.id,
                len: sealed.len() as u64,
            });
            waiting += 1;
            let most = if waiting > BUNDLE_CHUNKS { IMPORT_CHUNKS } else { BUNDLE_CHUNKS };
            if rec.len >= BUNDLE_TARGET || rec.chunks.len() >= most {
                rec.state = BundleState::Sealed;
            }
            self.pending.push(Entry::Chunk(p.id, loc));
        }
        // every bundle touched is logged whole: the version before this one
        // takes a bundle to be as long as its last whole record, and cuts the
        // cache file to that when it opens the folder
        for (b, f) in files {
            if let Some(rec) = self.cat.bundles.get(&b) {
                self.pending.push(Entry::Bundle(Box::new(rec.clone())));
            }
            f.sync_all()?;
        }
        Ok(())
    }

    fn manifest_hash(&self, refs: &[ChunkRef]) -> Hash {
        manifest_id(self.ring.naming(), refs)
    }

    // whether nothing at hand was saved over a version, nor let it go
    fn is_newest(&self, v: &Version) -> bool {
        let replaced = self.cat.index.versions.is_replaced(&v.id) && !self.coming.still_newest.contains(&v.id);
        !replaced && !self.coming.unread.contains(&v.id) && !contains_id(&self.cat.index.forgotten, &v.id)
    }

    // the version holding the name at `path`, deleted ones last
    fn head_of(&self, path: &str) -> Option<&Version> {
        let mut best: Option<&Version> = None;
        for v in self.cat.index.versions.of_path(path.as_bytes()) {
            if !self.is_newest(v) {
                continue;
            }
            best = match best {
                None => Some(v),
                Some(b) => {
                    let better = (!v.deleted, v.time, v.id.device, v.id.seq)
                        > (!b.deleted, b.time, b.id.device, b.id.seq);
                    Some(if better { v } else { b })
                }
            };
        }
        best
    }

    fn commit(
        &mut self,
        path: &str,
        refs: Vec<ChunkRef>,
        size: u64,
        deleted: bool,
    ) -> Result<VersionId, Error> {
        self.commit_on(path, refs, size, deleted, Base::Head)
    }

    fn commit_on(
        &mut self,
        path: &str,
        refs: Vec<ChunkRef>,
        size: u64,
        deleted: bool,
        base: Base,
    ) -> Result<VersionId, Error> {
        match self.add_version(path, refs, size, deleted, base) {
            (id, true) => self.commit_new(&[id]).map(|()| id),
            (id, false) => self.settle().map(|()| id),
        }
    }

    // a version in memory, for `commit_new`; false: it was there already
    fn add_version(
        &mut self,
        path: &str,
        refs: Vec<ChunkRef>,
        size: u64,
        deleted: bool,
        base: Base,
    ) -> (VersionId, bool) {
        let content = self.manifest_hash(&refs);
        let parent = self.parent_for(path, base);
        // the same bytes on the same base again (a save given again after a
        // crash): the version already there
        if let Some(v) = self.same_save(path, content, parent, base) {
            return (v, false);
        }
        self.pending.push(Entry::Manifest(content, refs.clone()));
        self.cat.manifests.insert(content, refs.into());
        let id = self.cat.next_id();
        let v = Version {
            id,
            path: path.as_bytes().to_vec(),
            parent,
            content,
            size,
            time: self.time_for(path, base, &[]),
            deleted,
        };
        self.pending.push(Entry::Version(v.clone()));
        self.pending.push(Entry::Seq(self.cat.seq));
        self.insert_version(v);
        (id, true)
    }

    fn insert_version(&mut self, v: Version) {
        let parent = v.parent;
        let folder = String::from_utf8_lossy(&v.path[..v.path.iter().position(|b| *b == b'/').map_or(0, |i| i + 1)]).into_owned();
        if !self.cat.index.versions.insert(v) {
            return;
        }
        self.changed_in.insert(folder);
        // made on a version on its way, or on the last one readable before it
        if parent.is_some_and(|p| self.coming.still_newest.contains(&p) || self.coming.unread.contains(&p)) {
            self.find_coming();
        }
    }

    /// `data` saved at `path` on `base` (the version it was made from, none
    /// for a new file), taking the place of the conflict copies in `over`,
    /// all in one commit: a crash leaves all of it or none. Refused if `base`
    /// is no longer the path's version or one of `over` is no longer live.
    /// The deletes of `over` follow the save's id one by one, which is how
    /// `merged` knows later what the save was made from
    pub fn put_over(&mut self, path: &str, data: &[u8], base: Option<VersionId>, over: &[VersionId]) -> Result<VersionId, Error> {
        let path = clean_path(path)?;
        let live: Vec<VersionId> = self.heads_of(&path).iter().map(|v| v.id).collect();
        if live.first().copied() != base || over.iter().any(|o| !live.contains(o) || Some(*o) == base) {
            return Err(Error::Refused(format!("{path} changed while it was being merged")));
        }
        let cuts = pipeline::cut(data);
        let ids = pipeline::name_chunks(self.ring.naming(), data, &cuts);
        self.pin(&ids);
        let prepared = {
            let known = |id: &Hash| self.has_chunk(id);
            pipeline::prepare(data, &cuts, &ids, &known)?
        };
        let refs = self.append_chunks(prepared)?;
        let time = self.now();
        let done = self.commit_over(&path, refs, data.len() as u64, base, time, over);
        self.unpin(&ids);
        done
    }

    // a version and the deletes of what it took the place of, in one commit
    // and at one time, one by one after it (merged.rs, `History`)
    pub(super) fn commit_over(&mut self, path: &str, refs: Vec<ChunkRef>, size: u64, parent: Option<VersionId>, time: u64, over: &[VersionId]) -> Result<VersionId, Error> {
        let content = self.manifest_hash(&refs);
        self.pending.push(Entry::Manifest(content, refs.clone()));
        self.cat.manifests.insert(content, refs.into());
        let id = self.cat.next_id();
        let mut new = vec![Version {
            id,
            path: path.as_bytes().to_vec(),
            parent,
            content,
            size,
            time,
            deleted: false,
        }];
        let empty = self.manifest_hash(&[]);
        if !over.is_empty() {
            self.pending.push(Entry::Manifest(empty, vec![]));
            self.cat.manifests.insert(empty, vec![].into());
        }
        for o in over {
            new.push(Version {
                id: self.cat.next_id(),
                path: path.as_bytes().to_vec(),
                parent: Some(*o),
                content: empty,
                size: 0,
                time,
                deleted: true,
            });
        }
        let ids_new: Vec<VersionId> = new.iter().map(|v| v.id).collect();
        for v in new {
            self.pending.push(Entry::Version(v.clone()));
            self.insert_version(v);
        }
        self.pending.push(Entry::Seq(self.cat.seq));
        self.commit_new(&ids_new).map(|()| id)
    }

    /// The live versions at exactly `path`: the one that holds the name
    /// first, then its conflict copies
    pub fn heads_of(&self, path: &str) -> Vec<Version> {
        let idx = &self.cat.index;
        let mut heads = idx.versions.of_path(path.as_bytes());
        heads.retain(|v| !v.deleted && !self.cat.index.versions.is_replaced(&v.id) && !contains_id(&idx.forgotten, &v.id));
        heads.sort_by_key(|v| Reverse((v.time, v.id.device, v.id.seq)));
        heads.into_iter().cloned().collect()
    }

    /// Every version ever saved at exactly `path`, deletes and versions the
    /// history rules have since let go included: what was made from what
    pub fn versions_of(&self, path: &str) -> Vec<Version> {
        self.cat.index.versions.of_path(path.as_bytes()).into_iter().cloned().collect()
    }

    /// Every version there is, at every path: what was ever written, for a
    /// check of its form
    pub fn every_version(&self) -> Vec<Version> {
        self.cat.index.versions.iter().cloned().collect()
    }

    /// Whether the history rules have let a version go: its content may be gone
    pub fn is_forgotten(&self, id: VersionId) -> bool {
        contains_id(&self.cat.index.forgotten, &id)
    }

    /// The paths under `prefix` that were saved and then deleted
    pub fn deleted_under(&self, prefix: &str) -> BTreeSet<String> {
        let mut deleted = BTreeSet::new();
        let mut live = BTreeSet::new();
        for v in &self.cat.index.versions {
            if !v.path.starts_with(prefix.as_bytes()) {
                continue;
            }
            if v.deleted {
                deleted.insert(v.path.as_slice());
            } else if !self.cat.index.versions.is_replaced(&v.id) && !contains_id(&self.cat.index.forgotten, &v.id) {
                live.insert(v.path.as_slice());
            }
        }
        deleted.difference(&live).map(|p| String::from_utf8_lossy(p).into_owned()).collect()
    }

    pub fn delete(&mut self, name: &str) -> Result<(), Error> {
        self.settle()?;
        let v = self.resolve(name)?.clone();
        self.delete_this(v)
    }

    /// This very version of `path` deleted, if it is one of the path's current
    /// ones: false, and nothing done, if it was replaced or deleted already.
    /// For whoever holds a version from an earlier listing: a conflict copy's
    /// name can pass to another copy once one is gone
    pub fn delete_version(&mut self, path: &str, version: VersionId) -> Result<bool, Error> {
        self.settle()?;
        let path = clean_path(path)?;
        let Some(v) = self.heads_of(&path).into_iter().find(|v| v.id == version) else {
            return Ok(false);
        };
        self.delete_this(v).map(|()| true)
    }

    fn delete_this(&mut self, v: Version) -> Result<(), Error> {
        let refs = vec![];
        let content = self.manifest_hash(&refs);
        self.pending.push(Entry::Manifest(content, refs.clone()));
        self.cat.manifests.insert(content, refs.into());
        let id = self.cat.next_id();
        let gone = Version {
            id,
            path: v.path.clone(),
            parent: Some(v.id),
            content,
            size: 0,
            time: self.now(),
            deleted: true,
        };
        self.pending.push(Entry::Version(gone.clone()));
        self.pending.push(Entry::Seq(self.cat.seq));
        self.insert_version(gone);
        self.commit_new(&[id])
    }

    pub fn restore(&mut self, path: &str, version: VersionId) -> Result<VersionId, Error> {
        let path = clean_path(path)?;
        let old = self
            .cat
            .index
            .versions
            .iter()
            .find(|v| v.id == version && !contains_id(&self.cat.index.forgotten, &v.id))
            .cloned()
            .ok_or_else(|| {
                Error::NotFound(format!("version {}:{}", version.device, version.seq))
            })?;
        let refs = self
            .cat
            .manifests
            .get(&old.content)
            .cloned()
            .ok_or(Error::Corrupt("manifest"))?;
        self.commit(&path, refs.to_vec(), old.size, false)
    }

    // Reading

    pub fn list(&self) -> Vec<Listed> {
        self.list_without(&self.coming.unread)
    }

    /// The files whose names start with `prefix`, as `list` has them: a
    /// folder of a large library costs what the folder holds
    pub fn list_under(&self, prefix: &str) -> Vec<Listed> {
        // a conflict copy's name leaves its path at the space before
        // "(conflict from", and a path that is not text at its first such
        // byte: all rows that can start with `prefix`, or that share a name
        // with one, have paths that start with this
        let name = prefix.rfind('/').map_or(0, |i| i + 1);
        let cut = prefix[name..].find([' ', char::REPLACEMENT_CHARACTER]).map_or(prefix.len(), |i| name + i);
        // none that another replaced, as `head_of` has it: what replaced one
        // may be of another path
        let live = |v: &Version| !self.coming.unread.contains(&v.id) && (!self.cat.index.versions.is_replaced(&v.id) || self.coming.still_newest.contains(&v.id));
        let mut out = self.named(self.cat.index.listing_under(&prefix.as_bytes()[..cut], live));
        out.retain(|l| l.name.starts_with(prefix));
        out
    }

    // every row under a name of its own: a second conflict copy from the same
    // device (or from another of the same name) has its version's number too,
    // else only the first could be opened or deleted
    fn list_without(&self, unread: &BTreeSet<VersionId>) -> Vec<Listed> {
        self.named(self.cat.index.listing(unread))
    }

    fn named(&self, mut rows: Vec<(&Version, bool)>) -> Vec<Listed> {
        // a folder's own entry is no file (drive.rs)
        rows.retain(|(v, _)| !is_folder_entry(&v.path));
        // only a conflict copy looks for a name that is free: without one, no
        // set of every name is built, which was most of a listing's time
        let copies = rows.iter().any(|(_, conflict)| *conflict);
        let mut taken: HashSet<Cow<str>> = rows.iter().filter(|(_, conflict)| copies && !conflict).map(|(v, _)| String::from_utf8_lossy(&v.path)).collect();
        rows.into_iter()
            .map(|(v, conflict)| {
                let path = String::from_utf8_lossy(&v.path).into_owned();
                let name = if conflict {
                    let device = self
                        .cat
                        .devices
                        .get(&v.id.device)
                        .cloned()
                        .unwrap_or_else(|| format!("{:x}", v.id.device));
                    let named = |from: String| String::from_utf8_lossy(&conflict_name(&v.path, from.as_bytes())).into_owned();
                    let numbered = format!("{device} {}", v.id.seq);
                    [device, numbered.clone(), format!("{numbered} {:x}", v.id.device)]
                        .into_iter()
                        .map(named)
                        .find(|n| taken.insert(n.clone().into()))
                        .unwrap_or_else(|| named(numbered))
                } else {
                    path.clone()
                };
                Listed {
                    name,
                    path,
                    version: v.id,
                    size: v.size,
                    time: v.time,
                    conflict,
                }
            })
            .collect()
    }

    // whether every file under `prefix` is on the boxes: each of its chunks in
    // a bundle whose pieces were placed, none only on this device
    pub fn on_boxes(&self, prefix: &str) -> bool {
        let versions: BTreeMap<VersionId, &Version> = self.cat.index.versions.iter().map(|v| (v.id, v)).collect();
        // the whole catalog: a version on its way counts, and is not there
        self.list_without(&BTreeSet::new()).iter().filter(|l| l.path.starts_with(prefix)).all(|l| {
            let Some(refs) = versions.get(&l.version).and_then(|v| self.manifest(v).ok()) else { return false };
            refs.iter().all(|r| {
                self.cat.chunks.get(&r.id).and_then(|c| self.cat.bundles.get(&c.bundle)).is_some_and(|b| b.state == BundleState::Stored && b.stripe.is_some())
            })
        })
    }

    // a listed name to its version: a path's current version, or a conflict copy
    pub fn resolve(&self, name: &str) -> Result<&Version, Error> {
        let path = clean_path(name)?;
        if let Some(v) = self.head_of(&path) {
            if !v.deleted {
                return Ok(v);
            }
        }
        // no file at that path: only a conflict copy has a name that is not
        // its path, or a path that is not text
        if path.contains(" (conflict from ") || path.contains(char::REPLACEMENT_CHARACTER) {
            for l in self.list_under(&path) {
                if l.name == path {
                    if let Some(v) = self.cat.index.versions.iter().find(|v| v.id == l.version) {
                        return Ok(v);
                    }
                }
            }
        }
        if self.on_its_way(&path) {
            return Err(Error::OnItsWay(path));
        }
        Err(Error::NotFound(name.to_string()))
    }

    pub fn get(&self, name: &str) -> Result<Vec<u8>, Error> {
        let v = self.resolve(name)?;
        self.read_version(v)
    }

    /// The file's bytes and the version they are, for a change made over
    /// exactly what was read (`put_over`)
    pub fn get_versioned(&self, name: &str) -> Result<(Vec<u8>, VersionId), Error> {
        let v = self.resolve(name)?;
        let id = v.id;
        Ok((self.read_version(v)?, id))
    }

    pub fn read_version(&self, v: &Version) -> Result<Vec<u8>, Error> {
        self.read_version_as(v, false)
    }

    // `opened`: by a person, so its chunks stay for the next time
    fn read_version_as(&self, v: &Version, opened: bool) -> Result<Vec<u8>, Error> {
        self.still_open()?;
        let keep = if self.always(&v.path) && v.size <= KEEP_FILE_MAX {
            Stay::Always
        } else if self.kept_kind(&v.path, v.size) {
            Stay::Small
        } else if opened {
            Stay::Lately
        } else {
            Stay::No
        };
        let refs = self
            .cat
            .manifests
            .get(&v.content)
            .ok_or(Error::Corrupt("manifest"))?;
        let total: u64 = refs.iter().map(|r| r.len).sum();
        if total != v.size {
            return Err(Error::Corrupt("file size does not match its record"));
        }
        // each chunk decrypted straight into its own part of the file
        let mut out = vec![0u8; total as usize];
        let mut slots: Vec<&mut [u8]> = Vec::with_capacity(refs.len());
        let mut rest: &mut [u8] = &mut out;
        for r in refs.iter() {
            let (slot, tail) = rest.split_at_mut(r.len as usize);
            slots.push(slot);
            rest = tail;
        }
        apart(v.size > KEEP_FILE_MAX, || {
            slots
                .into_par_iter()
                .zip(refs.par_iter())
                .try_for_each(|(slot, r)| self.read_chunk_as(r, slot, keep))
        })?;
        Ok(out)
    }

    /// A file's chunks in their order, each given to `each` as it comes while
    /// the next few are on their way: for what looks at a file before it is
    /// whole here
    pub fn get_in_order(&self, name: &str, each: &mut dyn FnMut(Vec<u8>) -> Result<(), Error>) -> Result<(), Error> {
        const AHEAD: usize = 8;
        self.still_open()?;
        let refs = self.manifest(self.resolve(name)?)?;
        let way = crate::boxes::carried();
        std::thread::scope(|scope| {
            let mut rest = refs.iter();
            let mut coming = std::collections::VecDeque::new();
            loop {
                while coming.len() < AHEAD {
                    let Some(r) = rest.next() else { break };
                    let way = &way;
                    coming.push_back(scope.spawn(move || crate::boxes::carry_on(way, || self.read_chunk(r))));
                }
                let Some(next) = coming.pop_front() else { return Ok(()) };
                each(next.join().unwrap_or_else(|e| std::panic::resume_unwind(e))?)?;
            }
        })
    }

    /// Whether a file's chunks stay on the device once read: small, and in
    /// a folder the app named (`keep_prefixes`)
    pub fn kept_kind(&self, path: &[u8], size: u64) -> bool {
        size <= KEEP_FILE_MAX && (self.keep_prefixes.iter().any(|p| path.starts_with(p.as_bytes())) || self.always(path))
    }

    fn always(&self, path: &[u8]) -> bool {
        self.keep_always.iter().any(|p| path.starts_with(p.as_bytes()))
    }

    // the chunks of the current files that always stay
    fn staying(&self) -> HashSet<Hash> {
        let live = |v: &Version| !self.cat.index.versions.is_replaced(&v.id);
        let all = self.keep_always.iter().flat_map(|p| self.cat.index.listing_under(p.as_bytes(), live));
        let here = all.filter(|(v, _)| v.size <= KEEP_FILE_MAX);
        here.filter_map(|(v, _)| self.cat.manifests.get(&v.content)).flat_map(|m| m.iter().map(|r| r.id)).collect()
    }

    /// The files of the kept kind whose current version is not wholly on
    /// this device: what a background refresh reads (and so keeps) after a
    /// sync, so a screen never waits on a box for them
    pub fn kept_missing(&self) -> Vec<String> {
        self.list()
            .into_iter()
            .filter(|l| self.kept_kind(l.path.as_bytes(), l.size))
            .filter(|l| {
                let Some(v) = self.cat.index.versions.iter().rev().find(|v| v.id == l.version) else { return false };
                let Some(refs) = self.cat.manifests.get(&v.content) else { return false };
                refs.iter().any(|r| !self.chunk_here(r))
            })
            .map(|l| l.name)
            .collect()
    }

    /// Whether `name` reads wholly from this device (its chunks kept or in
    /// their bundles' cache): such a read never waits on a box
    pub fn is_here(&self, name: &str) -> bool {
        let Ok(v) = self.resolve(name) else { return false };
        self.cat.manifests.get(&v.content).is_some_and(|refs| refs.iter().all(|r| self.chunk_here(r)))
    }

    /// The same of one version
    pub fn version_here(&self, v: &Version) -> bool {
        self.cat.manifests.get(&v.content).is_some_and(|refs| refs.iter().all(|r| self.chunk_here(r)))
    }

    // whether what it holds is still in the catalog: if not, a read of it asks
    // no box
    pub(crate) fn version_listed(&self, v: &Version) -> bool {
        self.cat.manifests.contains_key(&v.content)
    }

    // a chunk readable here with no box: kept, or in its bundle's cache
    fn chunk_here(&self, r: &ChunkRef) -> bool {
        if self.dir.join(KEEP).join(hex(&r.id)).exists() {
            return true;
        }
        let Some(loc) = self.cat.chunks.get(&r.id) else { return false };
        if self.here.has(&self.dir, &r.id, loc.sealed as u64) {
            return true;
        }
        self.cached_file(&loc.bundle).and_then(|f| f.metadata()).is_ok_and(|m| m.len() >= loc.offset.saturating_add(loc.sealed as u64))
    }

    // the kept chunks over their bound: the least recently read go, never
    // those that always stay
    fn trim_kept(&self) {
        let Ok(dir) = fs::read_dir(self.dir.join(KEEP)) else { return };
        let mut all: Vec<(std::time::SystemTime, u64, PathBuf)> = dir
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((m.modified().ok()?, m.len(), e.path()))
            })
            .collect();
        let mut total: u64 = all.iter().map(|a| a.1).sum();
        if total <= KEEP_TOTAL_MAX {
            return;
        }
        if !self.keep_always.is_empty() {
            let staying: HashSet<String> = self.staying().iter().map(|id| hex(id)).collect();
            all.retain(|(_, len, path)| {
                let stays = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| staying.contains(n));
                total -= if stays { *len } else { 0 };
                !stays
            });
        }
        all.sort();
        for (_, len, path) in all {
            if total <= KEEP_TOTAL_MAX {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
    }

    // a chunk into `out` (its exact length): from the device's cache, else
    // through the boxes
    pub fn read_chunk_into(&self, r: &ChunkRef, out: &mut [u8]) -> Result<(), Error> {
        self.read_chunk_as(r, out, Stay::No)
    }

    // the same, the sealed chunk left on the device after a box sent it as
    // `keep` says; a kept chunk is opened with its key and id like any other, so
    // a changed or another chunk's bytes are refused, and then read again
    fn read_chunk_as(&self, r: &ChunkRef, out: &mut [u8], keep: Stay) -> Result<(), Error> {
        self.still_open()?;
        let loc = self
            .cat
            .chunks
            .get(&r.id)
            .ok_or_else(|| Error::NotUploaded(hex(&r.id)[..12].to_string()))?;
        if out.len() as u64 != r.len
            || loc.sealed as usize > crypto::padded_len(out.len()) + crypto::OVERHEAD
        {
            return Err(Error::Tampered("chunk length"));
        }
        let gen = self
            .cat
            .bundles
            .get(&loc.bundle)
            .ok_or_else(|| Error::NotUploaded(hex(&loc.bundle)[..12].to_string()))?
            .gen;
        // its own key, or for a chunk from before chunk keys its generation's
        let key = match &loc.key {
            Some(k) => k,
            None => &self.ring.gen(gen)?.data,
        };
        #[cfg(unix)]
        if let Ok(f) = self.cached_file(&loc.bundle) {
            use std::os::unix::fs::FileExt;
            if f.metadata()?.len() >= loc.offset.saturating_add(loc.sealed as u64) {
                let mut sealed = vec![0u8; loc.sealed as usize];
                f.read_exact_at(&mut sealed, loc.offset)?;
                self.still_open()?;
                let whole = (keep == Stay::Always).then(|| sealed.clone());
                let here = crypto::open_chunk(key, self.ring.naming(), &r.id, &mut sealed, out);
                if let (Ok(_), Some(whole)) = (&here, whole) {
                    self.keep_chunk(r, &whole);
                }
                if here.is_ok() || self.cat.bundles.get(&loc.bundle).is_none_or(|b| b.stripe.is_none()) {
                    return here;
                }
                let mut sealed = self.sealed_from_boxes(loc)?;
                self.still_open()?;
                return crypto::open_chunk(key, self.ring.naming(), &r.id, &mut sealed, out);
            }
        }
        let kept = self.dir.join(KEEP).join(hex(&r.id));
        self.still_open()?;
        if let Ok(mut sealed) = fs::read(&kept) {
            if sealed.len() == loc.sealed as usize && crypto::open_chunk(key, self.ring.naming(), &r.id, &mut sealed, out).is_ok() {
                // read now: the last to go when the bound is passed
                if let Ok(f) = File::options().append(true).open(&kept) {
                    let _ = f.set_modified(std::time::SystemTime::now());
                }
                return Ok(());
            }
            let _ = fs::remove_file(&kept);
        }
        if let Some(mut sealed) = self.here.get(&self.dir, &r.id, loc.sealed as u64) {
            let whole = (keep == Stay::Always).then(|| sealed.clone());
            if crypto::open_chunk(key, self.ring.naming(), &r.id, &mut sealed, out).is_ok() {
                // what is here may be let go of, and this always stays
                if let Some(whole) = whole {
                    self.keep_chunk(r, &whole);
                }
                return Ok(());
            }
            // spoiled on the disk: asked for again below
            self.here.forget(&self.dir, &r.id);
        }
        let sealed = self.read_sealed(&loc.bundle, loc.offset, loc.sealed as u64)?;
        self.still_open()?;
        let mut opened = sealed.clone();
        crypto::open_chunk(key, self.ring.naming(), &r.id, &mut opened, out)?;
        if keep == Stay::Lately {
            self.here.lately(&self.dir, &r.id, &sealed);
        }
        if keep == Stay::Always || (keep == Stay::Small && !self.dir.join("cache").join(hex(&loc.bundle)).exists()) {
            self.keep_chunk(r, &sealed);
        }
        Ok(())
    }

    // a chunk as the boxes hold it, kept beside the catalog
    fn keep_chunk(&self, r: &ChunkRef, sealed: &[u8]) {
        let name = format!("{KEEP}/{}", hex(&r.id));
        if !self.dir.join(&name).exists() && atomic_write(&self.dir, &name, sealed, None).is_ok() {
            self.trim_kept();
        }
    }

    // A file's chunks as someone it is shared with reads them (an album
    // pointing at the owner's copy, storage.md, Key hierarchy): each chunk's
    // own key and where its sealed bytes are. A chunk from before chunk keys
    // is first moved into a bundle under a key of its own and uploaded, so no
    // generation key is ever handed out.
    pub fn shared_chunks(&mut self, name: &str) -> Result<Vec<SharedChunk>, Error> {
        let v = self.resolve(name)?.clone();
        let refs = self.manifest(&v)?.to_vec();
        let mut sent = HashSet::new();
        while let Some(up) = self.own_keys(name, &mut sent)? {
            self.send_whole(up)?;
        }
        refs.iter()
            .map(|r| {
                let loc = self.cat.chunks.get(&r.id).ok_or(Error::Corrupt("chunk"))?;
                let key = loc.key.ok_or(Error::Corrupt("a chunk without a key of its own"))?;
                let bundle = self.cat.bundles.get(&loc.bundle).ok_or(Error::Corrupt("bundle"))?;
                let stripe = bundle.stripe.clone().ok_or_else(|| Error::NotUploaded(hex(&loc.bundle)[..12].to_string()))?;
                let hash = *blake3::hash(&self.read_chunk(r)?).as_bytes();
                Ok(SharedChunk { id: r.id, len: r.len, key, hash, offset: loc.offset, sealed: loc.sealed, stripe })
            })
            .collect()
    }

    // A file's chunks as a box converting it for this owner reads them
    // (movies.md, Playing): each chunk's own key and where its sealed bytes
    // are, with no hash (shared::RefReader::range_keyed), and nothing read or
    // written here. A chunk from before chunk keys, or not uploaded yet, is
    // refused: no generation key is ever handed out.
    pub fn keyed_file(&self, name: &str) -> Result<crate::shared::SharedFile, Error> {
        self.still_open()?;
        let v = self.resolve(name)?.clone();
        let chunks = self
            .manifest(&v)?
            .iter()
            .map(|r| {
                let loc = self.cat.chunks.get(&r.id).ok_or(Error::Corrupt("chunk"))?;
                let key = loc.key.ok_or(Error::Corrupt("a chunk without a key of its own"))?;
                let bundle = self.cat.bundles.get(&loc.bundle).ok_or(Error::Corrupt("bundle"))?;
                let stripe = bundle.stripe.clone().ok_or_else(|| Error::NotUploaded(hex(&loc.bundle)[..12].to_string()))?;
                Ok(SharedChunk { id: r.id, len: r.len, key, hash: [0; 32], offset: loc.offset, sealed: loc.sealed, stripe })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        Ok(crate::shared::SharedFile { signers: self.signers(), chunks })
    }

    // The same with the keys that sign this owner's stripes, as a reader
    // checks them (shared::SharedFile)
    pub fn shared_file(&mut self, name: &str) -> Result<crate::shared::SharedFile, Error> {
        let chunks = self.shared_chunks(name)?;
        Ok(crate::shared::SharedFile { signers: self.signers(), chunks })
    }

    pub fn manifest(&self, v: &Version) -> Result<&[ChunkRef], Error> {
        self.cat
            .manifests
            .get(&v.content)
            .map(|m| &m[..])
            .ok_or(Error::Corrupt("manifest"))
    }

    pub fn read_chunk(&self, r: &ChunkRef) -> Result<Vec<u8>, Error> {
        let mut out = vec![0u8; r.len as usize];
        self.read_chunk_into(r, &mut out)?;
        Ok(out)
    }

    fn read_sealed(&self, bundle: &Hash, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let rec = self
            .cat
            .bundles
            .get(bundle)
            .ok_or_else(|| Error::NotUploaded(hex(bundle)[..12].to_string()))?;
        if let Ok(mut f) = self.cached_file(bundle) {
            if f.metadata()?.len() >= offset.saturating_add(len) {
                f.seek(SeekFrom::Start(offset))?;
                let mut out = vec![0u8; len as usize];
                f.read_exact(&mut out)?;
                return Ok(out);
            }
        }
        let stripe = rec
            .stripe
            .as_ref()
            .ok_or_else(|| Error::NotUploaded(hex(bundle)[..12].to_string()))?;
        // nothing to rebuild a bundle for
        if offset.checked_add(len).is_none_or(|end| end > stripe.len) {
            return Err(Error::Corrupt("chunk beyond its bundle"));
        }
        if let Ok(b) = self.fetch_range(stripe, offset, len) {
            return Ok(b);
        }
        // A waiter rechecks the cache after the first reader finished. Locks
        // contain no payload and have a fixed count, including for hostile IDs.
        let _rebuild = REBUILD_LOCKS[bundle[0] as usize % REBUILD_LOCKS.len()].lock().unwrap();
        if let Ok(mut f) = self.cached_file(bundle) {
            if f.metadata()?.len() >= offset.checked_add(len).ok_or(Error::Corrupt("chunk range overflow"))? {
                f.seek(SeekFrom::Start(offset))?;
                let mut out = vec![0; len as usize];
                f.read_exact(&mut out)?;
                return Ok(out);
            }
        }
        // a data piece is missing or bad: rebuild the bundle from any k and keep it
        let whole = self.fetch_bundle_one_by_one(stripe)?;
        let _ = atomic_write(&self.dir, &format!("cache/{}", hex(bundle)), &whole, None);
        let end = (offset + len) as usize;
        whole
            .get(offset as usize..end)
            .map(|s| s.to_vec())
            .ok_or(Error::Corrupt("chunk beyond its bundle"))
    }

    // A bundle rebuilt for a read whose pieces were not where the known list
    // says (docs/design/storage.md, Reading on the device, rule 3): from the
    // known holders first, then the holder lists asked of the boxes one at a
    // time, nearest first, the bundle tried again after each box that adds
    // a holder; the boxes past the first that works are never asked
    fn fetch_bundle_one_by_one(&self, known: &Stripe) -> Result<Vec<u8>, Error> {
        let mut last = match self.fetch_bundle(known) {
            Ok(b) => return Ok(b),
            Err(e) => e,
        };
        let mut best = known.clone();
        for place in self.places_nearest_first() {
            if !self.join_stripe_from(place, &mut best) {
                continue;
            }
            match self.fetch_bundle(&best) {
                Ok(b) => return Ok(b),
                Err(e) => last = e,
            }
        }
        match self.cut_anew(known) {
            Some((_, bytes)) => Ok(bytes),
            None => Err(last),
        }
    }

    // Another device may have cut a bundle anew (more boxes answer now than
    // when it was saved) and dropped the pieces known here: its record in
    // another ratio, asked of the boxes once the known one cannot be read.
    // Only the ratios the bundle can have are asked for, each of each box,
    // then those the boxes list for it (a folder's ratio this device was
    // never told of); only a record whose pieces read counts. Nothing found is
    // remembered: scrolling an album with a box off asks once a bundle, not
    // once a picture. It reads pieces only (fetch_bundle), so it never looks
    // again from within
    fn cut_anew(&self, known: &Stripe) -> Option<(Stripe, Vec<u8>)> {
        if self.in_vain.lock().unwrap_or_else(|e| e.into_inner()).contains(&known.bundle) {
            return None;
        }
        let default = ratio_for(&self.cat.rules(), b"");
        let target = self.wanted_ratios().get(&known.bundle).copied().unwrap_or(default);
        let mut ratios: Vec<(u64, u64)> = Vec::new();
        for (k, m) in [target, default] {
            for disks in (1..=k + m).rev() {
                if let Some(r) = effective_ratio(k, m, disks) {
                    if r != (known.k as u64, known.m as u64) && !ratios.contains(&r) {
                        ratios.push(r);
                    }
                }
            }
        }
        if let Some(found) = ratios.iter().find_map(|r| self.cut_in(known, *r)) {
            return Some(found);
        }
        let from = format!("stripes/{}.", hex(&known.bundle));
        let mut listed: BTreeSet<(u64, u64)> = BTreeSet::new();
        for s in self.stores.values() {
            let names = s.list_page("stripes/", &from, 16).unwrap_or_default();
            listed.extend(names.iter().filter_map(|n| parse_stripe_name(n)).filter(|(b, ..)| *b == known.bundle).map(|(_, k, m)| (k as u64, m as u64)));
        }
        listed.retain(|r| *r != (known.k as u64, known.m as u64) && !ratios.contains(r) && valid_ratio(r.0, r.1));
        if let Some(found) = listed.iter().find_map(|r| self.cut_in(known, *r)) {
            return Some(found);
        }
        self.in_vain.lock().unwrap_or_else(|e| e.into_inner()).insert(known.bundle);
        None
    }

    // a bundle by its signed record in this ratio, when its pieces read
    fn cut_in(&self, known: &Stripe, (k, m): (u64, u64)) -> Option<(Stripe, Vec<u8>)> {
        let signers = self.signers();
        let name = stripe_name(&known.bundle, k as u32, m as u32);
        let st = self.places_nearest_first().into_iter().find_map(|place| {
            let st = Stripe::decode(&self.stores[&place].get(&name).ok()?).ok()?;
            let same = (st.bundle, st.k as u64, st.m as u64, st.len) == (known.bundle, k, m, known.len);
            (same && st.valid(&signers)).then_some(st)
        })?;
        let st = self.freshest_stripe(&st);
        self.fetch_bundle(&st).ok().map(|bytes| (st, bytes))
    }

    /// The places reachable now, nearest first by the ranker (the reach
    /// book's guess, then measured round trips)
    pub fn places_nearest_first(&self) -> Vec<u64> {
        let mut places: Vec<u64> = self.stores.keys().copied().collect();
        places.sort_by_key(|p| (self.ranker.distance(*p), *p));
        places
    }

    // one box's word on a stripe's holders joined into `best`, as
    // `freshest_stripe` joins all of them; true when it added a holder
    fn join_stripe_from(&self, place: u64, best: &mut Stripe) -> bool {
        let Some(s) = self.stores.get(&place) else { return false };
        let Ok(bytes) = s.get(&stripe_name(&best.bundle, best.k, best.m)) else { return false };
        let Ok(st) = Stripe::decode(&bytes) else { return false };
        let same = (st.bundle, st.k, st.m) == (best.bundle, best.k, best.m)
            && st.fingerprints == best.fingerprints
            && st.piece_len == best.piece_len
            && st.len == best.len;
        if !same || !st.valid(&self.signers()) {
            return false;
        }
        let mut added = false;
        for &h in &st.holders {
            if h.piece < st.n() as u64 && !best.holders.contains(&h) {
                best.holders.push(h);
                added = true;
            }
        }
        best.rev = best.rev.max(st.rev);
        added
    }

    // The stripe as all reachable boxes describe it. Only the owner-signed part
    // is trusted; the holder lists are hints from boxes, so they are joined,
    // never taken from whoever claims the highest revision.
    pub fn freshest_stripe(&self, known: &Stripe) -> Stripe {
        let mut best = known.clone();
        let name = stripe_name(&known.bundle, known.k, known.m);
        let signers = self.signers();
        for s in self.stores.values() {
            let Ok(bytes) = s.get(&name) else { continue };
            join_holders(&mut best, &bytes, known, &signers);
        }
        best
    }

    fn holders_of(&self, stripe: &Stripe, piece: u32) -> Vec<Holder> {
        let mut hs: Vec<Holder> = stripe
            .holders
            .iter()
            .filter(|h| h.piece == piece as u64)
            .copied()
            .collect();
        hs.sort_by_key(|h| (self.ranker.distance(h.place), std::cmp::Reverse(h.gen)));
        hs
    }

    fn header(
        &self,
        store: &dyn PieceStore,
        name: &str,
        stripe: &Stripe,
        piece: u32,
    ) -> Result<Arc<Header>, Error> {
        let fp = stripe
            .fingerprints
            .get(piece as usize)
            .ok_or(Error::Corrupt("piece index"))?;
        if let Some(h) = self
            .headers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(fp)
        {
            return Ok(h.clone());
        }
        let size = piece::header_size_for(stripe.piece_len);
        let bytes = store.get_range(name, 0, size as u64)?;
        let h = piece::parse_header(&bytes, fp)?;
        if h.len != stripe.piece_len || h.index != piece || h.bundle != stripe.bundle {
            return Err(Error::Tampered("piece header names another piece"));
        }
        let h = Arc::new(h);
        self.headers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(*fp, h.clone());
        Ok(h)
    }

    // part of one piece's data, checked block by block
    fn read_piece_range(
        &self,
        stripe: &Stripe,
        piece: u32,
        offset: u64,
        len: u64,
    ) -> Result<Vec<u8>, Error> {
        let mut last = Error::NotEnoughPieces { have: 0, need: 1 };
        for h in self.holders_of(stripe, piece) {
            let Some(store) = self.stores.get(&h.place) else {
                continue;
            };
            let name = piece_name(&stripe.bundle, stripe.k, stripe.m, piece);
            let attempt = (|| {
                let head = self.header(store.as_ref(), &name, stripe, piece)?;
                let (first, start, span) = piece::block_span(&head, offset, len);
                let bytes = store.get_range(&name, head.size() as u64 + start, span)?;
                if bytes.len() as u64 != span {
                    return Err(Error::Tampered("piece shorter than its header says"));
                }
                piece::check_blocks(&head, first, &bytes)?;
                let from = (offset - start) as usize;
                Ok(bytes[from..from + len as usize].to_vec())
            })();
            match attempt {
                Ok(b) => return Ok(b),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    // A byte range of a bundle, from the nearest pieces (docs/design/storage.md,
    // Placement: "Reads come from the nearest pieces"). The code is
    // systematic, so the data pieces are the bundle itself: a data piece
    // among the k nearest is read alone, touching only the blocks needed.
    // When it is not (it is far, or nobody holds it), the same range of the
    // k nearest pieces is read and decoded; if that fails, the data piece.
    pub fn fetch_range(&self, stripe: &Stripe, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        // where the catalog says a chunk is may not fit the bundle it names
        let plen = stripe.piece_len;
        let mut parts = Vec::new();
        let mut pos = offset;
        let end = offset.checked_add(len).filter(|end| *end <= stripe.len && plen > 0).ok_or(Error::Corrupt("chunk beyond its bundle"))?;
        while pos < end {
            let piece = (pos / plen) as u32;
            let within = pos % plen;
            let take = (end - pos).min(plen - within);
            parts.push((piece, within, take));
            pos += take;
        }
        let near = nearest(&self.piece_distances(stripe), stripe.k as u64);
        let read = at_once(&parts, |&(p, o, l)| {
            if near.len() == stripe.k as usize && !near.contains(&(p as u64)) {
                if let Ok(b) = self.decode_range(stripe, &near, p, o, l) {
                    return Ok(b);
                }
            }
            self.read_piece_range(stripe, p, o, l)
        })?;
        Ok(read.concat())
    }

    // part of data piece `piece`, rebuilt from the same 64-byte-aligned range
    // of the pieces in `from` (k of them)
    fn decode_range(
        &self,
        stripe: &Stripe,
        from: &[u64],
        piece: u32,
        offset: u64,
        len: u64,
    ) -> Result<Vec<u8>, Error> {
        let plen = stripe.piece_len;
        let a = offset / 64 * 64;
        let b = (offset + len).div_ceil(64).saturating_mul(64).min(plen);
        let got = at_once(from, |&i| Ok((i, self.read_piece_range(stripe, i as u32, a, b - a)?)))?;
        let mut pieces: Vec<Option<Vec<u8>>> = vec![None; stripe.n() as usize];
        for (i, bytes) in got {
            pieces[i as usize] = Some(bytes);
        }
        let data = erasure::restore_data(
            &pieces,
            stripe.k as usize,
            stripe.m as usize,
            (b - a) as usize,
        )?;
        let from = (offset - a) as usize;
        Ok(data[piece as usize][from..from + len as usize].to_vec())
    }

    fn fetch_piece(&self, stripe: &Stripe, piece: u32) -> Option<Vec<u8>> {
        self.ask_piece(stripe, piece).ok()
    }

    // a piece that checks out, or whether a box that should have one did not
    // say (away, or could not be asked): then nothing is known of the piece
    fn ask_piece(&self, stripe: &Stripe, piece: u32) -> Result<Vec<u8>, NoPiece> {
        let Some(fp) = stripe.fingerprints.get(piece as usize) else {
            return Err(NoPiece::Bad);
        };
        let mut none = NoPiece::Bad;
        for h in self.holders_of(stripe, piece) {
            let Some(store) = self.stores.get(&h.place) else {
                none = NoPiece::Unknown;
                continue;
            };
            match store.get(&piece_name(&stripe.bundle, stripe.k, stripe.m, piece)) {
                Ok(file) => {
                    if let Ok((head, data)) = piece::verify(&file, fp) {
                        if head.len == stripe.piece_len {
                            return Ok(data.to_vec());
                        }
                    }
                }
                Err(e) if crate::boxes::says_absent(&e) => {}
                Err(_) => none = NoPiece::Unknown,
            }
        }
        Err(none)
    }

    // the whole bundle from any k good pieces, data pieces tried first
    // how far the nearest holder of each piece is, for the core's pick
    fn piece_distances(&self, stripe: &Stripe) -> Vec<u64> {
        (0..stripe.n())
            .map(|i| {
                stripe
                    .holders
                    .iter()
                    .filter(|h| h.piece == i as u64 && self.stores.contains_key(&h.place))
                    .map(|h| self.ranker.distance(h.place))
                    .min()
                    .unwrap_or(u64::MAX)
            })
            .collect()
    }

    // the whole bundle from any k good pieces, the nearest first
    pub fn fetch_bundle(&self, stripe: &Stripe) -> Result<Vec<u8>, Error> {
        let (k, m) = (stripe.k as usize, stripe.m as usize);
        let distance = self.piece_distances(stripe);
        let first = nearest(&distance, k as u64);
        let mut pieces: Vec<Option<Vec<u8>>> = vec![None; k + m];
        // on threads of its own, never rayon's: read_sealed calls this holding
        // a rebuild lock, and a rayon worker waiting here steals other reads,
        // one of which can want that same lock on that same thread: it never
        // returns (net.rs files_survive_a_box_going_away_and_coming_back hung
        // so on GitHub, 2026-12-21)
        let got: Vec<(u64, Option<Vec<u8>>)> = std::thread::scope(|scope| {
            let each: Vec<_> = first.iter().map(|&i| scope.spawn(move || (i, self.fetch_piece(stripe, i as u32)))).collect();
            each.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
        });
        for (i, p) in got {
            pieces[i as usize] = p;
        }
        // any that failed: the rest, nearest first
        for i in by_distance(&distance) {
            if pieces.iter().flatten().count() >= k {
                break;
            }
            if pieces[i as usize].is_none() && !first.contains(&i) {
                pieces[i as usize] = self.fetch_piece(stripe, i as u32);
            }
        }
        let all = erasure::restore_data(&pieces, k, m, stripe.piece_len as usize)?;
        Ok(erasure::join(&all, k, stripe.len as usize))
    }

    pub fn reader(&self, name: &str) -> Result<crate::reader::FileReader<'_>, Error> {
        let v = self.resolve(name)?;
        crate::reader::FileReader::new(self, v)
    }

    /// One of a path's versions, as its history names it, opened for reading
    pub fn reader_of(&self, name: &str, version: VersionId) -> Result<crate::reader::FileReader<'_>, Error> {
        let path = clean_path(name)?;
        let v = self.cat.index.versions.of_path(path.as_bytes())
            .into_iter()
            .find(|v| v.id == version && !v.deleted && !contains_id(&self.cat.index.forgotten, &v.id))
            .ok_or_else(|| Error::NotFound(format!("{name} at {}", show_version(&version))))?;
        crate::reader::FileReader::new(self, v)
    }

    // History

    pub fn history(&self, name: &str) -> Result<Vec<HistoryEntry>, Error> {
        let path = clean_path(name)?;
        let here = self.cat.index.versions.of_path(path.as_bytes());
        let before = self.renamed_from(&here);
        let mut out: Vec<HistoryEntry> = here
            .into_iter()
            .chain(before)
            .filter(|v| !contains_id(&self.cat.index.forgotten, &v.id))
            .map(|v| HistoryEntry {
                version: v.id,
                path: String::from_utf8_lossy(&v.path).into_owned(),
                time: v.time,
                size: v.size,
                deleted: v.deleted,
                device: self
                    .cat
                    .devices
                    .get(&v.id.device)
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect();
        out.sort_by(|a, b| {
            (b.time, b.version.device, b.version.seq).cmp(&(
                a.time,
                a.version.device,
                a.version.seq,
            ))
        });
        if out.is_empty() {
            return Err(Error::NotFound(name.to_string()));
        }
        Ok(out)
    }

    pub fn set_keep(&mut self, folder: &str, policy: Policy) -> Result<(), Error> {
        self.note_write()?;
        let folder = if folder.trim_matches('/').is_empty() {
            String::new()
        } else {
            clean_path(folder)?
        };
        let (now, device) = (self.now(), self.cat.device);
        self.change(|cat| put_setting(&mut cat.keep, folder, policy, now, device))
    }

    // a folder's setting, or the default by the file's size and how often it changes
    fn policy_for(&self, path: &[u8], largest: u64, times: &[u64], now: u64) -> Policy {
        let mut best: Option<&Setting<Policy>> = None;
        for s in &self.cat.keep {
            if in_folder(s.folder.as_bytes(), path)
                && best.is_none_or(|b| s.folder.len() > b.folder.len())
            {
                best = Some(s);
            }
        }
        match best {
            Some(s) => s.value,
            None => default_policy(largest, times, now),
        }
    }

    // forgets the versions the history rules no longer keep; returns how many
    pub fn thin_history(&mut self) -> Result<usize, Error> {
        let now = self.now();
        let mut gone = Vec::new();
        let mut all = self.cat.index.versions.iter().peekable();
        while let Some(first) = all.next() {
            let mut live = vec![first];
            while let Some(v) = all.next_if(|v| v.path == first.path) {
                live.push(v);
            }
            // backups keep by their own rules: retention, and 30 days once deleted
            if first.path.starts_with(BACKUPS.as_bytes()) {
                continue;
            }
            live.retain(|v| !contains_id(&self.cat.index.forgotten, &v.id));
            let largest = live.iter().map(|v| v.size).max().unwrap_or(0);
            let times: Vec<u64> = live.iter().map(|v| v.time).collect();
            let policy = self.policy_for(&first.path, largest, &times, now);
            let heads: Vec<bool> = live.iter().map(|v| !self.cat.index.versions.is_replaced(&v.id)).collect();
            let keep = thin(&times, &heads, now, &policy);
            for (v, k) in live.iter().zip(keep) {
                if !k {
                    gone.push(v.id);
                }
            }
        }
        let n = gone.len();
        if n > 0 {
            self.forget_versions(&gone)?;
        }
        Ok(n)
    }

    // deleting for good, which needs the path typed again
    pub fn purge(&mut self, name: &str, confirm: &str) -> Result<usize, Error> {
        self.settle()?;
        self.note_write()?;
        let path = clean_path(name)?;
        if clean_path(confirm).ok().as_deref() != Some(path.as_str()) {
            return Err(Error::Refused(
                "purging needs the path typed again to confirm".into(),
            ));
        }
        let ids: Vec<VersionId> = self.cat.index.versions.of_path(path.as_bytes())
            .into_iter()
            .map(|v| v.id)
            .collect();
        if ids.is_empty() {
            return Err(Error::NotFound(name.to_string()));
        }
        self.forget_versions(&ids)?;
        self.purged_alone();
        Ok(ids.len())
    }

    // Ratios and uploading

    // what the fleet is to this client, set as it is made
    fn join_fleet(&mut self, fleet: FleetConfig) -> Result<(), Error> {
        self.store_first = fleet.store_first;
        match fleet.worker_key {
            Some(key) if self.worker_key != Some(key) => self.set_worker_key(key),
            _ => Ok(()),
        }
    }

    // bytes per second repair may move from this device's boxes; 0 for no limit
    // the Worker's public key (fleet.json's storageWorkerKey)
    pub fn set_worker_key(&mut self, key: [u8; 32]) -> Result<(), Error> {
        atomic_write(&self.dir, "worker-key", &key, None)?;
        self.worker_key = Some(key);
        Ok(())
    }

    pub fn set_repair_rate(&mut self, rate: u64) -> Result<(), Error> {
        self.change(|cat| cat.repair_rate = rate)?;
        self.throttle = Arc::new(repair::Throttle::new(rate));
        Ok(())
    }

    pub fn set_ratio(&mut self, folder: &str, k: u64, m: u64) -> Result<(), Error> {
        self.note_write()?;
        if !valid_ratio(k, m) {
            return Err(Error::BadRatio);
        }
        let folder = if folder.trim_matches('/').is_empty() {
            String::new()
        } else {
            clean_path(folder)?
        };
        let (now, device) = (self.now(), self.cat.device);
        self.change(|cat| put_setting(&mut cat.ratios, folder, (k, m), now, device))
    }

    // each bundle's ratio: the strongest any kept version using it asks for
    fn walk_wanted_ratios(&self) -> HashMap<Hash, (u64, u64)> {
        let rules = self.cat.rules();
        let mut out: HashMap<Hash, (u64, u64)> = HashMap::new();
        let mut by_bundle_default = |b: Hash, r: (u64, u64)| {
            let e = out.entry(b).or_insert(r);
            *e = stronger(*e, r);
        };
        for v in &self.cat.index.versions {
            if contains_id(&self.cat.index.forgotten, &v.id) {
                continue;
            }
            let r = ratio_for(&rules, &v.path);
            if let Some(refs) = self.cat.manifests.get(&v.content) {
                for c in refs.iter() {
                    if let Some(loc) = self.cat.chunks.get(&c.id) {
                        by_bundle_default(loc.bundle, r);
                    }
                }
            }
        }
        out
    }

    // The ratio a bundle of `len` bytes can have now: its target, or less when
    // there are fewer disks with room than pieces (one piece per disk, ever).
    pub fn effective_for(
        &self,
        places: &[Place],
        target: (u64, u64),
        len: u64,
    ) -> Option<(u64, u64)> {
        upload::effective_for(places, target, len)
    }

    pub fn flush(&mut self) -> Result<FlushReport, Error> {
        let mut report = FlushReport::default();
        let began = std::time::Instant::now();
        if self.flush_send(&mut report, began)? {
            self.flush_rest(&mut report, began)?;
        }
        Ok(report)
    }

    // A flush's first part: what was written here goes to the boxes. False
    // when there is no going on (no box yet, or the budget is spent)
    fn flush_send(&mut self, report: &mut FlushReport, began: std::time::Instant) -> Result<bool, Error> {
        self.refresh_account()?;
        self.send_bundles(report, began)
    }

    // `flush_send` with the account just refreshed (a sync's)
    fn send_bundles(&mut self, report: &mut FlushReport, began: std::time::Instant) -> Result<bool, Error> {
        if self.account.member(&self.device.public()).is_none() {
            report
                .warnings
                .push("this device has not reached a box yet: nothing uploaded".into());
            return Ok(false);
        }
        // looked for first: a catalog taken to be changed is another version
        if self.cat.bundles.values().any(|b| b.state == BundleState::Open && b.len > 0) {
            self.cat.close_open();
        }
        let wanted = self.wanted_ratios();
        let default = ratio_for(&self.cat.rules(), b"");
        let places = self.without_drained(self.places());
        let sealed: Vec<Hash> = self
            .cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Sealed && !self.stays_here(b))
            .map(|b| b.id)
            .collect();
        // the app's uploader takes sealed bundles (upload.rs): this flush
        // only seals and migrates
        let sealed = if self.upload_elsewhere || self.take_in_first { Vec::new() } else { sealed };
        for id in sealed {
            if spent(&self.flush_budget, report, began) {
                report.more = true;
                return Ok(false);
            }
            let target = wanted.get(&id).copied().unwrap_or(default);
            let len = self.cat.bundles.get(&id).map_or(0, |b| b.len);
            let eff = self
                .effective_for(&places, target, len)
                .ok_or_else(|| upload::nowhere(&places, target.0 + target.1, self.stores.values()))?;
            if eff != target {
                report.warnings.push(shortfall(eff, target));
            }
            let id = self.name_to_send(&id)?;
            let warning = match self.upload(&id, eff) {
                // the next flush sends it, under its new name
                Err(e) if name_taken(&e) => {
                    self.move_bundle(&id)?;
                    report.more = true;
                    continue;
                }
                Err(Error::Tampered(_) | Error::Corrupt(_)) if self.set_apart(&id)? => {
                    report.warnings.push("a file's part on this device is damaged and stays here: see which files are not on the boxes".into());
                    report.more = true;
                    continue;
                }
                sent => sent?,
            };
            report.warnings.extend(warning);
            report.uploaded += 1;
            self.save()?;
        }
        Ok(true)
    }

    // The rest of a flush: stored bundles cut anew for the boxes there are
    // now, strays taken away, the recovery commit. A sync does it only once
    // it has taken in what other devices did: one of them may have cut a
    // bundle anew already and dropped the pieces known here
    fn flush_rest(&mut self, report: &mut FlushReport, began: std::time::Instant) -> Result<(), Error> {
        let wanted = self.wanted_ratios();
        let places = self.without_drained(self.places());
        let stored: Vec<Hash> = self
            .cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Stored)
            .map(|b| b.id)
            .collect();
        for id in stored {
            if spent(&self.flush_budget, report, began) {
                report.more = true;
                return Ok(());
            }
            let Some(rec) = self.cat.bundles.get(&id) else {
                continue;
            };
            let Some(cur) = rec.stripe.as_ref().map(|s| (s.k as u64, s.m as u64)) else {
                continue;
            };
            // only the dropping is left, below
            if rec.old.is_some() {
                continue;
            }
            let target = wanted.get(&id).copied().unwrap_or(cur);
            let Some(eff) = self.effective_for(&places, target, rec.len) else {
                continue;
            };
            // A new target re-encodes; the same target only grows with the
            // disks. A box that is away for a while never shrinks a stripe.
            let on_path = (1..=target.0 + target.1)
                .any(|d| effective_ratio(target.0, target.1, d) == Some(cur));
            let grows = eff.0 + eff.1 > cur.0 + cur.1;
            let in_vain = || self.in_vain.lock().unwrap_or_else(|e| e.into_inner()).contains(&id);
            if eff != cur && (!on_path || grows) && !in_vain() {
                match self.migrate(&id, eff) {
                    Err(Error::Tampered(why)) => {
                        let why = format!("bundle {} stays as it is on the boxes: {why}", hex(&id[..6]));
                        eprintln!("storage: {why}");
                        report.warnings.push(why);
                        self.in_vain.lock().unwrap_or_else(|e| e.into_inner()).insert(id);
                    }
                    done => report.migrated += done? as usize,
                }
            }
        }
        report.migrated += self.drop_migrated(report, began)?;
        let strays = self.cat.strays.len();
        report.strays = self.clean_strays();
        if self.cat.strays.len() != strays {
            self.save()?;
        }
        // off: no recovery commit, so nothing to note or try again
        if !crate::protection::ON {
            return Ok(());
        }
        // A flush that uploaded nothing, on a device that made no version of
        // its own since its last recovery commit from a flush, commits
        // nothing: a device catching up on another's changes has nothing of
        // its own to protect (the device that saved them commits them). A
        // commit that failed is tried again by such a flush at most hourly,
        // as a failed verification is: each try re-admits every recovery
        // record in a new process (a minute for a device back after a week,
        // storage-speed-net), and its failure stays reported meanwhile.
        // the note: "<seq> ok" only for a commit that left this device's
        // state protected; "<seq> best-effort <time>" or "<seq> failed
        // <time>" otherwise, tried again within the hour
        let note = fs::read_to_string(self.dir.join(FLUSH_COMMITTED)).unwrap_or_default();
        let note: Vec<&str> = note.split_whitespace().collect();
        let now = self.now();
        let same = note.first().and_then(|s| s.parse::<u64>().ok()) == Some(self.cat.seq);
        let recent = |at: Option<&&str>| at.and_then(|t| t.parse::<u64>().ok()).is_some_and(|t| t <= now && now - t < 3600);
        if report.uploaded + report.migrated + report.strays == 0 && same {
            match note.get(1).copied() {
                Some("ok") if note.len() == 2 => return Ok(()),
                // a device that saved nothing has nothing to try again for
                Some("best-effort") if self.cat.seq == 0 || recent(note.get(2)) => {
                    report.warnings.push("BEST EFFORT: recovery metadata is retained, but full home-loss protection is not established".into());
                    return Ok(());
                }
                Some("failed") if recent(note.get(2)) => {
                    report.warnings.push("RECOVERY COMMIT PENDING: the last try failed; tried again within the hour".into());
                    return Ok(());
                }
                _ => {}
            }
        }
        let commit = self.commit_recovery();
        let mark = match &commit {
            Err(_) if self.respread_left => {
                report.more = true;
                format!("{} moving", self.cat.seq)
            }
            // what arrives changes nothing of this device's own: every flush
            // tries again until it has
            Ok(p) if p.on_their_way > 0 => format!("{} waiting", self.cat.seq),
            Ok(p) if p.current_protected => {
                self.mark_covered();
                format!("{} ok", self.cat.seq)
            }
            Ok(_) => format!("{} best-effort {now}", self.cat.seq),
            Err(_) => format!("{} failed {now}", self.cat.seq),
        };
        if let Err(e) = atomic_write(&self.dir, FLUSH_COMMITTED, mark.as_bytes(), None) {
            report.warnings.push(format!("the recovery commit's outcome was not noted ({e}): the next flush commits again"));
        }
        match commit {
            Err(_) if self.respread_left => report.warnings.push("MOVING: stored data is being spread across the boxes' homes; it is protected once that is done".into()),
            Ok(protection) if protection.on_their_way > 0 => {}
            Ok(protection) if protection.current_protected => {},
            Ok(_) => report.warnings.push("BEST EFFORT: recovery metadata is retained, but full home-loss protection is not established".into()),
            Err(e) => report.warnings.push(format!("RECOVERY COMMIT PENDING: {e}; uploaded pieces are not a protected save")),
        }
        Ok(())
    }

    // The mark for the saves this catalog holds: keyed, so a box can neither
    // read it nor make one up (hiding one costs a commit more, no worse)
    fn covered_mark(&self) -> String {
        let mut held: Vec<(u64, u64, bool)> = self.cat.index.versions.iter().map(|v| (v.id.device, v.id.seq, v.deleted)).collect();
        held.sort_unstable();
        let mut hash = blake3::Hasher::new_keyed(&self.ring.current().1.index);
        hash.update(b"commonty saves covered v1\0");
        for (device, seq, deleted) in held {
            hash.update(&device.to_le_bytes());
            hash.update(&seq.to_le_bytes());
            hash.update(&[u8::from(deleted)]);
        }
        format!("{MARKS}covered.{:016x}.{}", self.cat.device, &hash.finalize().to_hex()[..32])
    }

    // tells the account's other devices that the saves held here are covered,
    // and takes this device's earlier word away
    fn mark_covered(&mut self) {
        let mark = self.covered_mark();
        let before = fs::read_to_string(self.dir.join(COVERED)).unwrap_or_default();
        for store in self.stores.values() {
            if store.put(&mark, b"1").is_ok() && before != mark && before.starts_with(MARKS) {
                let _ = store.delete(&before);
            }
        }
        let _ = atomic_write(&self.dir, COVERED, mark.as_bytes(), None);
    }

    /// Saves of the account's devices that no protected commit covers are
    /// committed by whichever device sees them. A device cannot be counted on
    /// to commit its own: it may have been closed, or lost, between sending
    /// them and committing. Where no mark comes of it, tried again hourly
    fn cover_saves(&mut self, listed: &HashMap<u64, Vec<String>>) -> Result<(), Error> {
        // its own saves a flush commits; this is for the others'
        if !crate::protection::ON || self.account.links.is_empty() || self.reading_only || self.cat.index.versions.iter().all(|v| v.id.device == self.cat.device) {
            return Ok(());
        }
        // this device's earlier words on a box that was away when they went
        let (mine, now) = (format!("{MARKS}covered.{:016x}.", self.cat.device), fs::read_to_string(self.dir.join(COVERED)).unwrap_or_default());
        for (place, names) in listed {
            for old in names.iter().filter(|n| n.starts_with(&mine) && **n != now) {
                let _ = self.stores.get(place).map(|s| s.delete(old));
            }
        }
        let mark = self.covered_mark();
        let hash = mark.rsplit('.').next().unwrap_or_default().to_string();
        if listed.values().flatten().any(|n| n.starts_with(&format!("{MARKS}covered.")) && n.ends_with(&hash)) {
            return Ok(());
        }
        // where no commit could protect them, none reads everything back
        if !self.can_protect()? {
            return Ok(());
        }
        let now = self.now();
        let note = fs::read_to_string(self.dir.join(COVER_TRIED)).unwrap_or_default();
        if note.split_once(' ').is_some_and(|(h, at)| h == hash && at.parse::<u64>().is_ok_and(|at| at <= now && now - at < 3600)) {
            return Ok(());
        }
        atomic_write(&self.dir, COVER_TRIED, format!("{hash} {now}").as_bytes(), None)?;
        let status = self.commit_recovery()?;
        if status.current_protected && status.on_their_way == 0 {
            self.mark_covered();
        }
        Ok(())
    }

    // a bundle's bytes to cut into pieces: this device's copy, or the boxes'
    // when it does not open, and never bytes that do not
    fn bundle_bytes(&self, rec: &BundleRec) -> Result<Vec<u8>, Error> {
        let opens = self.opens(rec);
        let here = fs::read(self.cache_path(&rec.id)).ok().filter(|b| b.len() as u64 >= rec.len);
        if let Some(mut b) = here {
            b.truncate(rec.len as usize);
            if opens.all(&b) {
                return Ok(b);
            }
        }
        let Some(s) = &rec.stripe else {
            return Err(Error::Corrupt("bundle missing from the cache"));
        };
        let b = self.fetch_bundle(&self.freshest_stripe(s))?;
        if !opens.all(&b) {
            return Err(Error::Tampered("a chunk in it does not open"));
        }
        Ok(b)
    }

    // pieces made, signed, placed and written; the stripe record beside them
    fn write_stripe(
        &mut self,
        rec: &BundleRec,
        bytes: Vec<u8>,
        k: u64,
        m: u64,
        rev: u64,
    ) -> Result<(Stripe, Vec<String>), Error> {
        let (plen, files) = pipeline::pieces(&rec.id, &bytes, k as usize, m as usize)?;
        let mut st = Stripe {
            bundle: rec.id,
            k: k as u32,
            m: m as u32,
            piece_len: plen,
            len: rec.len,
            fingerprints: files.iter().map(|f| f.fingerprint).collect(),
            roots: files.iter().map(|f| f.root).collect(),
            signer: [0; 32],
            signature: [0; 64],
            rev,
            holders: vec![],
        };
        st.sign(self.device.as_ref());
        let (mut places, totals) = self.places_and_totals();
        let wait_for_homes = !self.store_first && self.protection_established();
        if wait_for_homes {
            places = self.protection_places()?;
            for p in &mut places {
                p.up &= self.stores.get(&p.id).is_some_and(|s|s.retention_capability().unwrap_or(false));
            }
        }
        let places = self.without_drained(places);
        let size = files.first().map_or(0, |f| f.file.len() as u64);
        let mut chosen =
            choose(&places, &[], k + m, size).ok_or_else(|| upload::nowhere(&places, k + m, self.stores.values()))?;
        // a large file keeps a data piece at home, when the spread allows it
        if self.own_home.is_some() && self.holds_large_file(rec) {
            let local = self.local_places(&places, &totals);
            if !local.is_empty() {
                chosen = local_first(&places, &[], &chosen, k, m, size, &local);
            }
        }
        st.holders = chosen
            .iter()
            .enumerate()
            .map(|(i, &place)| Holder {
                piece: i as u64,
                place,
                gen: 0,
            })
            .collect();
        if wait_for_homes && !commonty_storage_core::durable::survives_home_loss(&st.holders,&places,k,m) {
            return Err(Error::Refused("protected upload is pending enough capacity in independent homes".into()));
        }
        // where this attempt writes, on disk before it writes: a retry that
        // picks other places leaves these behind, and clean_strays finds them.
        // One note a piece and place, an earlier try's with it
        self.cat.strays.retain(|x| {
            (x.bundle, x.k as u64, x.m as u64) != (rec.id, k, m) || chosen.get(x.piece as usize) != Some(&x.place)
        });
        for (i, &place) in chosen.iter().enumerate() {
            self.cat.strays.push(Stray {
                bundle: rec.id,
                k: k as u32,
                m: m as u32,
                piece: i as u32,
                place,
            });
        }
        self.save()?;
        files
            .par_iter()
            .zip(chosen.par_iter())
            .enumerate()
            .try_for_each(|(i, (f, place))| -> Result<(), Error> {
                let file = &f.file;
                let store = self
                    .stores
                    .get(place)
                    .ok_or(Error::Corrupt("place without a store"))?;
                let name=piece_name(&rec.id,k as u32,m as u32,i as u32);
                crate::recovery::reserve_write(store.as_ref(),&name,file)?;
                store.put(&name, file)?;
                Ok(())
            })?;
        self.put_stripe_records(&st)?;
        self.put_keep(&st, &st.holders, 1, vec![0; st.n() as usize]);
        // the pieces of this attempt are where they belong now
        self.cat.strays.retain(|x| {
            !(x.bundle == rec.id
                && x.k == k as u32
                && x.m == m as u32
                && chosen.get(x.piece as usize) == Some(&x.place))
        });
        Ok((st.clone(), self.spread_warnings(&places, &chosen, m)))
    }

    // Deletes pieces earlier upload attempts left where no stripe record puts
    // them; those on unreachable boxes wait for the next try. Returns how many went.
    // None of a bundle that is not stored yet: its pieces may be on their way
    // now, or its next attempt may write where this one deletes, and a box may
    // carry out a deletion late. A bundle sent straight from its source is not
    // in the catalog before it is stored: that one says so itself (Sending)
    pub fn clean_strays(&mut self) -> usize {
        let mut left = Vec::new();
        let mut gone = 0;
        if self.cat.strays.is_empty() {
            return 0;
        }
        for x in self.cat.strays.clone() {
            if upload::is_sending(&x.bundle) || self.cat.bundles.get(&x.bundle).is_some_and(|b| b.stripe.is_none()) {
                left.push(x);
                continue;
            }
            // an upload no longer on its way may have been finished by the
            // client that has the folder now: its pieces are not strays
            if self.replaced() {
                left.push(x);
                continue;
            }
            if let Some(st) = self.cat.bundles.get(&x.bundle).and_then(|b| b.stripe.as_ref()) {
                // it is where it belongs
                if (st.k, st.m) == (x.k, x.m) && st.holders.iter().any(|h| h.piece == x.piece as u64 && h.place == x.place) {
                    continue;
                }
                // another device that knows the bundle cuts it anew by itself,
                // and its pieces have the same names: whatever this catalog
                // says, one there may be the other's, told of or not. It stays
                if !self.untold.lock().unwrap_or_else(|e| e.into_inner()).contains(&x.bundle) {
                    left.push(x);
                    continue;
                }
            }
            let Some(store) = self.stores.get(&x.place).cloned() else {
                left.push(x);
                continue;
            };
            if store.free().is_err() {
                left.push(x);
                continue;
            }
            // still listed (repair may have put a piece back there): it stays
            let listed = self.cat.bundles.get(&x.bundle).is_some_and(|b| {
                [&b.stripe, &b.old].into_iter().flatten().any(|st| {
                    st.k == x.k
                        && st.m == x.m
                        && self
                            .freshest_stripe(st)
                            .holders
                            .iter()
                            .any(|h| h.piece == x.piece as u64 && h.place == x.place)
                })
            });
            if !listed
                && store
                    .delete(&piece_name(&x.bundle, x.k, x.m, x.piece))
                    .is_ok()
            {
                gone += 1;
            } else if !listed {
                left.push(x);
            }
        }
        // written back only when one has gone: a catalog taken to be changed is
        // another version, and every idle sync would work it all out again
        if left.len() != self.cat.strays.len() {
            self.cat.strays = left;
        }
        gone
    }

    pub(crate) fn put_stripe_records(&self, st: &Stripe) -> Result<(), Error> {
        upload::put_stripe_records(&self.stores, st)
    }

    // The owner's record of where each piece is kept, signed, on every listed
    // box that does not have this list already; whether any took it
    pub(crate) fn put_keep(&self, st: &Stripe, kept: &[Holder], rev: u64, seen: Vec<u64>) -> bool {
        upload::put_keep(&self.stores, self.device.as_ref(), &self.signers(), st, kept, rev, seen)
    }

    // The newest keep record for a stripe that a current signer made, and
    // the highest revision any record there has (one a revoked device
    // signed included: a new record must go above it to be taken)
    pub(crate) fn last_keep(&self, st: &Stripe) -> (Option<Keep>, u64) {
        let name = keep_name(&st.bundle, st.k, st.m);
        let places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
        let signers = self.signers();
        let all: Vec<Keep> = places
            .iter()
            .filter_map(|p| self.stores.get(p))
            .filter_map(|s| s.get(&name).ok())
            .filter_map(|b| Keep::decode(&b).ok())
            .filter(|kp| (kp.bundle, kp.k, kp.m) == (st.bundle, st.k, st.m))
            .collect();
        let top = crate::keeps::top(&all, &self.account.signers_ever());
        let valid = all
            .into_iter()
            .filter(|kp| kp.valid(&signers))
            .max_by_key(|kp| kp.rev);
        (valid, top)
    }

    /// Every stripe's keep record (keeps.rs); how many got a new one
    pub fn sign_keeps(&mut self) -> usize {
        self.sign_all(self.keeps(true))
    }

    fn sign_all(&self, due: crate::keeps::Keeps) -> usize {
        while due.step() {}
        due.save();
        due.signed()
    }

    // A sync's keep records: those due, and none worked out while the last
    // look found none due and nothing it rests on has changed (memo.rs)
    fn sign_due_keeps(&mut self) {
        let now = self.now();
        let places: Vec<String> = self.answered.iter().filter(|p| self.stores.contains_key(*p)).map(u64::to_string).collect();
        let context = format!("{} @{}", places.join(" "), hex(&self.account.head()));
        if self.keeps_current(&context, now) {
            return;
        }
        // the boxes this sync has just heard from: not asked again
        let there = self.stores.iter().filter(|(p, _)| self.answered.contains(*p)).map(|(p, s)| (*p, s.clone())).collect();
        let due = self.keeps_among(there);
        let until = due.none_until();
        self.sign_all(due);
        if let Some(until) = until {
            self.keeps_none_due(context, now, until);
        }
    }

    fn upload(&mut self, id: &Hash, (k, m): (u64, u64)) -> Result<Vec<String>, Error> {
        let rec = self
            .cat
            .bundles
            .get(id)
            .cloned()
            .ok_or(Error::Corrupt("bundle"))?;
        let (st, warnings) = self.write_stripe(&rec, self.bundle_bytes(&rec)?, k, m, 1)?;
        if let Some(r) = self.cat.bundles.get_mut(id) {
            r.stripe = Some(st);
            r.state = BundleState::Stored;
        }
        Ok(warnings)
    }

    fn drop_stripe(&self, st: &Stripe) {
        for h in &st.holders {
            if let Some(s) = self.stores.get(&h.place) {
                let _ = s.delete(&piece_name(&st.bundle, st.k, st.m, h.piece as u32));
                let _ = s.delete(&stripe_name(&st.bundle, st.k, st.m));
                let _ = s.delete(&keep_name(&st.bundle, st.k, st.m));
            }
        }
    }

    // A ratio change, step by step as the core's migration says: the new set
    // written in full and recorded before any old piece goes, and the old ones
    // go once each new one answers with its signed header and its length
    // (`drop_migrated`). Whether another device's was taken over instead.
    fn migrate(&mut self, id: &Hash, (k, m): (u64, u64)) -> Result<bool, Error> {
        let rec = self
            .cat
            .bundles
            .get(id)
            .cloned()
            .ok_or(Error::Corrupt("bundle"))?;
        let Some(cur) = rec.stripe.clone() else {
            return Ok(false);
        };
        if rec.old.is_some() || (cur.k as u64, cur.m as u64) == (k, m) {
            return Ok(false);
        }
        // the pieces known here may be gone, cut anew by another
        // device: its record is taken over, nothing written
        let bytes = match self.bundle_bytes(&rec) {
            Ok(b) => b,
            Err(e) => {
                let (other, _) = self.cut_anew(&cur).ok_or(e)?;
                if let Some(r) = self.cat.bundles.get_mut(id) {
                    r.stripe = Some(other);
                }
                self.save()?;
                return Ok(true);
            }
        };
        let mut mig = ratio::start(cur.k as u64, cur.m as u64, k, m).ok_or(Error::BadRatio)?;
        let (new, _) = self.write_stripe(&rec, bytes, k, m, cur.rev + 1)?;
        while let Step::WriteNew(i) = ratio::next_step(&mig) {
            mig = ratio::apply(&mig, Step::WriteNew(i));
        }
        debug_assert_eq!(ratio::current(&mig), (k, m));
        if let Some(r) = self.cat.bundles.get_mut(id) {
            r.old = Some(cur);
            r.stripe = Some(new);
        }
        self.save()?;
        Ok(false)
    }

    // The old pieces of the bundles in a new ratio go once every box has the
    // catalog that names the new ones and each new one answers as whole.
    // With no ratio ever set, every device cuts along the one path of
    // `effective_ratio` and only to more pieces, so the largest whole set is
    // never an old one, whoever cuts at the same time. A ratio set by hand
    // can go back to fewer pieces: then every other device that is not
    // retired must have told a catalog that has these settings and names the
    // new set, read after this one is told, and the new set is looked at
    // last. Of two devices going opposite ways the one to more pieces drops
    // its old ones, and the other finds that its set is not named. A cut to
    // more pieces waits for no device to name it, only while one tells that
    // it is dropping that very set (`old`). Until then the catalog keeps the
    // old ones, for a later flush. How many
    fn drop_migrated(&mut self, report: &mut FlushReport, began: std::time::Instant) -> Result<usize, Error> {
        let waiting: Vec<(Hash, Stripe, Stripe)> =
            self.cat.bundles.values().filter_map(|b| Some((b.id, b.stripe.clone()?, b.old.clone()?))).collect();
        if waiting.is_empty() || self.take_in_first {
            return Ok(0);
        }
        let was_set = !self.cat.ratios.is_empty();
        // nothing told since the last look: one list a box, and no more
        let listed = if was_set { self.catalogs_listed() } else { Some(BTreeMap::new()) };
        let Some(listed) = listed else { return Ok(0) };
        let mut look: BTreeSet<String> = waiting.iter().map(|(id, n, _)| stripe_name(id, n.k, n.m)).collect();
        look.extend(listed.iter().flat_map(|(p, names)| names.iter().map(move |n| format!("{p} {n}"))));
        look.extend(self.waited_for().iter().map(|d| format!("{d:x}")));
        if was_set && look == self.looked {
            return Ok(0);
        }
        self.save()?;
        if !self.publish_to_all()? {
            return Ok(0);
        }
        let others = if was_set { self.told_by_others(&listed) } else { Some(Vec::new()) };
        let Some(others) = others else { return Ok(0) };
        let (mut dropped, mut changed) = (0, false);
        for (id, new, old) in waiting {
            if spent(&self.flush_budget, report, began) {
                report.more = true;
                break;
            }
            let now = self.freshest_stripe(&new);
            if !(Cached { bundle: id, stripe: now.clone(), stores: self.stores.clone() }).stored_safely() {
                // the new set gone: another that is there takes its place
                if self.fetch_bundle(&now).is_err() {
                    if let Some((there, _)) = self.cut_anew(&now) {
                        let same = (there.k, there.m) == (old.k, old.m);
                        if let Some(r) = self.cat.bundles.get_mut(&id) {
                            r.stripe = Some(Stripe { rev: there.rev.max(now.rev + 1), ..there });
                            r.old = (!same).then_some(old);
                            changed = true;
                        }
                    }
                }
                continue;
            }
            let knows = |c: &Catalog| self.cat.ratios.iter().all(|s| {
                c.ratios.iter().any(|o| o.folder == s.folder && (o.time, o.device) >= (s.time, s.device))
            });
            let names = |c: &Catalog| knows(c) && c.bundles.get(&id).and_then(|b| b.stripe.as_ref()).is_some_and(|s| (s.k, s.m) == (new.k, new.m));
            let drops = |c: &Catalog| c.bundles.get(&id).and_then(|b| b.old.as_ref()).is_some_and(|s| (s.k, s.m) == (new.k, new.m));
            if !others.iter().all(|c| if new.n() > old.n() { !drops(c) } else { names(c) }) {
                continue;
            }
            self.drop_stripe(&self.freshest_stripe(&old));
            if let Some(r) = self.cat.bundles.get_mut(&id) {
                r.old = None;
            }
            dropped += 1;
        }
        if dropped > 0 || changed {
            self.save()?;
        }
        // (a device of an older release writes no mark: looked at every time)
        let marked = |c: &Catalog| listed.values().flatten().any(|n| n.starts_with(&format!("{MARKS}{:016x}.", c.device)));
        if was_set && !report.more && !changed && others.iter().all(marked) {
            self.looked = look;
        }
        Ok(dropped)
    }

    /// The devices old pieces wait for after a ratio was set to fewer pieces,
    /// by name and id; none when no such old pieces are left
    pub(crate) fn old_pieces_wait_for(&self) -> Vec<String> {
        if self.cat.ratios.is_empty() || !self.cat.bundles.values().any(|b| b.old.as_ref().zip(b.stripe.as_ref()).is_some_and(|(o, n)| n.n() <= o.n())) {
            return Vec::new();
        }
        self.waited_for().iter().map(|d| format!("{} ({d:x})", self.cat.devices.get(d).map_or("", String::as_str))).collect()
    }

    fn waited_for(&self) -> Vec<u64> {
        self.cat.devices.keys().copied().filter(|d| *d != self.cat.device && !self.cat.retired.contains(d)).collect()
    }

    // The other devices' catalogs and marks on each box; None when a box does
    // not answer
    fn catalogs_listed(&self) -> Option<BTreeMap<u64, Vec<String>>> {
        let mine = format!("index/{:016x}", self.cat.device);
        let places = self.cat.boxes.iter().map(|b| b.place).filter(|p| !self.drained.contains_key(p));
        places.map(|p| {
            let mut names = self.stores.get(&p)?.list("index/").ok()?;
            names.retain(|n| !n.starts_with(&mine));
            Some((p, names))
        }).collect()
    }

    // The newest catalog each other device that is not retired has on the
    // boxes; None when a box does not answer, or a device has none there
    fn told_by_others(&self, listed: &BTreeMap<u64, Vec<String>>) -> Option<Vec<Catalog>> {
        let others = self.waited_for();
        let mut newest: BTreeMap<u64, Catalog> = BTreeMap::new();
        let mut read: HashSet<Hash> = HashSet::new();
        for (place, there) in listed {
            let s = self.stores.get(place)?;
            for d in &others {
                let name = format!("index/{d:016x}");
                if !there.contains(&name) {
                    continue;
                }
                let sealed = s.get(&name).ok()?;
                if !read.insert(*blake3::hash(&sealed).as_bytes()) {
                    continue;
                }
                let c = self.open_catalog(&name, &sealed).filter(|c| c.device == *d)?;
                if newest.get(d).is_none_or(|n| (n.seq, n.snapshot) < (c.seq, c.snapshot)) {
                    newest.insert(*d, c);
                }
            }
        }
        (newest.len() == others.len()).then(|| newest.into_values().collect())
    }

    fn spread_warnings(&self, places: &[Place], chosen: &[u64], m: u64) -> Vec<String> {
        upload::spread_warnings(places, chosen, m)
    }

    // Devices

    /// Syncs for an account that may only read: others' catalogs are taken
    /// in though no place takes this device's (accounts.md, Closing an
    /// account; Bans and download access)
    pub fn set_reading_only(&mut self, on: bool) {
        self.reading_only = on;
    }

    pub fn sync(&mut self) -> Result<SyncReport, Error> {
        let taken = self.sync_take()?;
        self.sync_finish(taken)
    }

    /// A sync's first half: the account read, this device's bundles sent,
    /// and every other device's catalog taken in, in memory. What it took in
    /// can be read at once; it is on the disk and told to the places only by
    /// `sync_finish`, in that order (a place is never told what this device
    /// could forget in a crash: its marks of what others may delete). A
    /// commit in between saves the whole catalog, flushed. A client dropped
    /// in between takes it all in again at its next sync.
    pub fn sync_take(&mut self) -> Result<Taken, Error> {
        let mut steps = Steps::begin();
        let out = self.sync_take_timed(&mut steps);
        steps.say("taking in");
        out
    }

    fn sync_take_timed(&mut self, steps: &mut Steps) -> Result<Taken, Error> {
        let mut report = SyncReport::default();
        // an earlier take not finished yet: on the disk before anything is told
        if self.unsaved {
            self.save()?;
        }
        self.attach_known_boxes();
        steps.done("begun");
        self.refresh_account()?;
        steps.done("account");
        // the owner's home pins, from another of their devices
        self.adopt_home_pins();
        if self.resync || self.dir.join("resync").exists() {
            // records signed again by this device, and what boxes hold read
            // anew (a branch's records count no more); nothing re-encrypted
            self.headers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            self.refresh_stripes();
            self.resign_records();
            // after a take-back, the devices it dropped are hostile
            // (resign_home_pins reads them itself)
            if let Err(e) = self.resign_home_pins(&[]) {
                eprintln!("storage: home pins not signed again: {e}");
            }
            self.cat.close_open();
            report.resynced = true;
            self.resync = false;
            self.told.clear();
            self.taken.clear();
            self.said.clear();
            self.quiet_for.clear();
            self.save()?;
            self.dir.remove(self.dir.join("resync"))?;
        }
        steps.done("signed again");
        let mut sent = FlushReport::default();
        let began = std::time::Instant::now();
        let rest = match self.send_bundles(&mut sent, began) {
            Ok(go_on) => go_on,
            Err(e) => {
                report.flush = Some(e.to_string());
                false
            }
        };
        report.more = sent.more;
        steps.done("sent");
        let mine = format!("index/{:016x}", self.cat.device);
        // What each place holds of the devices' catalogs and their marks
        // (`index/<device>.<change key>`): one list a place. A place that no
        // longer lists this device's catalog is told again
        let mut listed: HashMap<u64, Vec<String>> = HashMap::new();
        let mut whole = !self.stores.is_empty();
        for (place, s) in &self.stores {
            match s.list("index/") {
                Ok(names) => {
                    if !names.contains(&mine) {
                        self.told.remove(place);
                    }
                    listed.insert(*place, names);
                }
                Err(e) => {
                    whole = false;
                    self.refused.insert(*place, e.to_string());
                }
            }
        }
        steps.done("boxes listed");
        // Published before taking anything in: a device must be known to the
        // others before it can reuse their chunks, or cleanup would not wait
        // for it. Nothing is taken in unless some place holds it now
        let key = self.change_key();
        if self.tell(&key, &listed, false)? == 0 && !self.reading_only {
            return Ok(Taken { report, listed, left: Vec::new(), done: true, rest: None, by: None });
        }
        steps.done("told");
        // Only a catalog whose mark is not the one taken in last is read; a
        // device that writes no mark (an older release) is read every time.
        // A box's list is not trusted: a name that is not a device's catalog
        // is passed over
        let mut theirs: HashMap<u64, Catalog> = HashMap::new();
        // devices whose catalog a box named and did not give readable, and
        // those known or read from one
        let (mut missed, mut had) = (HashSet::new(), HashSet::new());
        // those of devices taken off the account: each box's own, since one
        // may hold more than another (last_word.rs)
        let (mut last, mut left) = (Vec::new(), Vec::new());
        for (place, names) in &listed {
            let Some(s) = self.stores.get(place).cloned() else { continue };
            // a device's marks; more than one (an old one not yet taken
            // away) says nothing, and its catalog is read
            let mut all: HashMap<&str, Vec<&str>> = HashMap::new();
            for (d, k) in names.iter().filter_map(|n| n.strip_prefix(MARKS)?.split_once('.')) {
                all.entry(d).or_default().push(k);
            }
            let marks: HashMap<&str, &str> = all.into_iter().filter(|(_, ks)| ks.len() == 1).map(|(d, ks)| (d, ks[0])).collect();
            for name in names {
                if *name == mine {
                    continue;
                }
                let Some(dev) = name.strip_prefix("index/").filter(|d| device_name_ok(d)) else {
                    continue;
                };
                let id = u64::from_str_radix(dev, 16).ok();
                if let Some(d) = id.filter(|d| self.taken_off(*d)) {
                    if self.left_behind(d, *place) {
                        // one that does not open here stays
                        if let Some(c) = self.last_catalog(d, *place) {
                            last.push((c, *place));
                        }
                    }
                    continue;
                }
                let mark = marks.get(dev).copied();
                let known = id.and_then(|d| self.taken.get(&d));
                if mark.is_some() && known.map(String::as_str) == mark {
                    had.extend(id);
                    continue;
                }
                let Ok(sealed) = s.get(name) else {
                    missed.extend(id);
                    whole = false;
                    continue;
                };
                let Some(c) = self.open_catalog(name, &sealed) else {
                    // a device's of the account: what it says is not known
                    missed.extend(id);
                    whole &= id.is_none_or(|d| self.cat.retired.contains(&d) || !self.account.devices().iter().any(|m| m.id == d));
                    continue;
                };
                had.extend(id);
                // moving a chunk or marking a bundle is a save of the catalog
                // that numbers no version
                let old = theirs.get(&c.device);
                let newer = old.is_none_or(|old| (old.seq, old.snapshot) < (c.seq, c.snapshot));
                // a mark counts only for the catalog it names, and only when
                // that is the one taken in, from this box or another
                if let Some(m) = mark.filter(|m| *m == change_key_of(&c) && (newer || old.is_some_and(|old| *m == change_key_of(old)))) {
                    self.taken.insert(c.device, m.to_string());
                    self.said.insert(c.device, c.said_digest());
                }
                if newer {
                    theirs.insert(c.device, c);
                }
            }
        }
        steps.done("catalogs read");
        // another device's record of a bundle not sent from here: where it
        // does not hold all of this one's, this one's goes under a new name
        let taken_names: Vec<Hash> = theirs
            .values()
            .filter(|c| !self.cat.retired.contains(&c.device))
            .flat_map(|c| c.bundles.values())
            .filter(|b| {
                b.state == BundleState::Stored
                    && self.cat.bundles.get(&b.id).is_some_and(|mine| {
                        mine.state != BundleState::Stored && !(b.len >= mine.len && b.chunks.starts_with(&mine.chunks))
                    })
            })
            .map(|b| b.id)
            .collect();
        for id in &taken_names {
            self.move_bundle(id)?;
        }
        // the catalog of a device retired by hand is not taken in any more
        for c in theirs.values() {
            if !self.cat.retired.contains(&c.device) {
                self.cat.absorb(c);
            }
        }
        // what an unlock held back goes now, before it is told of as sent
        if std::mem::take(&mut self.take_in_first) {
            let mut held = FlushReport::default();
            match self.flush_send(&mut held, std::time::Instant::now()) {
                Ok(_) => report.more |= held.more,
                Err(e) => report.flush = Some(e.to_string()),
            }
        }
        steps.done("taken in");
        let mut reached: Vec<u64> = listed.keys().copied().collect();
        reached.sort_unstable();
        if !theirs.is_empty() || !last.is_empty() || reached != self.reached {
            self.in_vain.lock().unwrap_or_else(|e| e.into_inner()).clear();
            self.reached = reached;
        }
        if !last.is_empty() {
            for (c, place) in last {
                if self.add_from_removed(&c) {
                    left.push((c.device, place));
                } else {
                    eprintln!("storage: what {} left on a box does not all fit; the rest stays there", c.device_name);
                    self.left_later(c.device, place);
                }
            }
        }
        // pins that have run out hold nothing, and every device hands them to
        // the others. Looked for first: a catalog taken to be changed is
        // another version
        let now = self.now();
        if self.cat.pins.values().any(|until| *until <= now) {
            self.cat.pins.retain(|_, until| *until > now);
        }
        self.refresh_views();
        self.attach_known_boxes();
        report.devices = theirs.len();
        // every box this device knows by now, those just learned included; one
        // taken off the account does not count
        report.whole = whole && self.cat.boxes.iter().all(|b| listed.contains_key(&b.place) || self.drained.contains_key(&b.place));
        report.boxes = self.cat.boxes.iter().filter(|b| !self.drained.contains_key(&b.place)).count();
        report.listed = listed.len();
        // a name a box made up is no device's
        report.unread = missed.difference(&had).filter(|d| !self.cat.retired.contains(d) && self.account.devices().iter().any(|m| m.id == **d)).count();
        let me = self.cat.device;
        let name = self.cat.device_name.clone();
        if self.cat.devices.get(&me) != Some(&name) {
            self.cat.devices.insert(me, name);
        }
        // a mark is acknowledged only for a bundle nothing this device knows
        // of still uses: its own backup uploads, which no other device sees
        // until their next checkpoint, keep their chunks this way
        let unacked: Vec<Hash> = self
            .cat
            .condemned
            .iter()
            .filter(|(_, seen_by)| !seen_by.contains(&me))
            .map(|(b, _)| *b)
            .collect();
        for b in self.acks(&unacked) {
            if let Some(seen_by) = self.cat.condemned.get_mut(&b) {
                seen_by.insert(me);
            }
        }
        // a look not written down is a look less: the days count on from the last
        if let Err(e) = self.watch_deleted() {
            eprintln!("storage: the days of deleted backups are not counted now: {e}");
        }
        let now = self.now();
        steps.done("removed devices'");
        let answered: BTreeSet<u64> = self.stores.iter().filter(|(_, s)| s.free().is_ok()).map(|(p, _)| *p).collect();
        steps.done("boxes seen");
        for place in &answered {
            match self.cat.seen.get(place) {
                None => {
                    self.cat.seen.insert(*place, now);
                }
                Some(at) if now.abs_diff(*at) >= SEEN_STEP => {
                    self.cat.times_mut().insert(*place, now);
                }
                Some(_) => {}
            }
        }
        self.answered = answered.into_iter().collect();
        if !self.keeps_elsewhere {
            self.sign_due_keeps();
            steps.done("keeps signed");
        }
        if !(self.pending.is_empty() && self.log_len > 0 && self.saved == Some(self.quiet_now())) {
            self.unsaved = true;
        }
        Ok(Taken { report, listed, left, done: false, rest: rest.then_some((sent, began)), by: Some(self.writes.clone()) })
    }

    /// A sync's second half (`sync_take`): what it took in saved, flushed,
    /// then this device's catalog told to every place, as `sync` always did.
    pub fn sync_finish(&mut self, taken: Taken) -> Result<SyncReport, Error> {
        let mut steps = Steps::begin();
        let out = self.sync_finish_timed(taken, &mut steps);
        steps.say("finishing");
        out
    }

    fn sync_finish_timed(&mut self, taken: Taken, steps: &mut Steps) -> Result<SyncReport, Error> {
        let Taken { mut report, listed, left, done, rest, by } = taken;
        if done {
            return Ok(report);
        }
        // taken in by a client since replaced: this one has none of it, and
        // must not tell the boxes that it has
        if !by.is_some_and(|w| Arc::ptr_eq(&w, &self.writes)) {
            return Err(Error::Refused("the device was locked during the sync: the next one takes it in again".into()));
        }
        // nothing new but the times places answered (which move every sync
        // and are left out of what is told): kept for the next save, not
        // flushed alone. Everything else a sync took in is on the disk
        // before it is told
        let took_in = self.unsaved || !(self.pending.is_empty() && self.log_len > 0 && self.saved == Some(self.quiet_now()));
        if took_in {
            self.save()?;
        }
        steps.done("saved");
        // cut anew only now that what others did is here and on the disk
        if let Some((mut sent, began)) = rest {
            match self.flush_rest(&mut sent, began) {
                Ok(()) => report.more |= sent.more,
                Err(e) => report.flush = Some(e.to_string()),
            }
        }
        steps.done("cut anew, strays, recovery");
        // bundles under an older generation stay as they are: a revoke
        // re-encrypts nothing (storage.md, Key hierarchy, Revoking)
        let key = self.change_key();
        report.published = self.tell(&key, &listed, true)?;
        steps.done("told");
        // on this device's disk and told by it: the removed device's own go
        if report.published > 0 {
            for (device, place) in left {
                self.delete_catalog(device, place);
            }
        }
        if let Err(e)=self.cover_saves(&listed) {
            report.flush.get_or_insert(format!("RECOVERY COMMIT PENDING: {e}"));
        }
        if let Err(e)=self.verify_recovery_if_due(took_in) {
            let warning=format!("recovery verification failed: {e}");
            report.flush=Some(match report.flush {Some(old)=>format!("{old}; {warning}"),None=>warning});
        }
        steps.done("recovery checked");
        self.publish_health();
        steps.done("health");
        Ok(report)
    }

    // What changed in the shared catalog, as a short hash of it without the
    // times places last answered (which move every sync)

    // Before the catalog goes out: what a failed first try of a bundle left
    // goes while no other device can know the bundle. The next save writes the
    // notes without it (sync_finish sees they differ): a disk that takes none
    // now does not hold up the telling, and an old note of a bundle told of
    // deletes nothing
    pub(crate) fn first_tries_gone(&mut self) {
        let first = {
            let untold = self.untold.lock().unwrap_or_else(|e| e.into_inner());
            self.cat.strays.iter().any(|x| untold.contains(&x.bundle))
        };
        if first {
            self.clean_strays();
        }
        self.telling();
    }

    // The catalog goes out, and names every bundle stored by now
    fn telling(&self) {
        let stored = |id: &Hash| self.cat.bundles.get(id).is_some_and(|b| b.state == BundleState::Stored);
        self.untold.lock().unwrap_or_else(|e| e.into_inner()).retain(|id| !stored(id));
    }

    pub(crate) fn made(&self, id: Hash) {
        self.untold.lock().unwrap_or_else(|e| e.into_inner()).insert(id);
    }

    // This device's catalog, sealed, and its mark, on every reachable place
    // not told of this one yet (or told more than TELL_AGAIN ago, so the
    // times places answered spread too); its older marks taken away. How
    // many places have it now
    // `taken_in`: what the others have said has just been read
    fn tell(&mut self, key: &str, listed: &HashMap<u64, Vec<String>>, taken_in: bool) -> Result<usize, Error> {
        self.first_tries_gone();
        let now = self.now();
        let name = format!("index/{:016x}", self.cat.device);
        let mark = format!("{MARKS}{:016x}.{key}", self.cat.device);
        let mut sealed = None;
        let mut have = 0;
        let mut told = Vec::new();
        let mut said = None;
        let mut quiet = Vec::new();
        for (place, s) in &self.stores {
            // a place that did not answer the list is not written to
            let Some(names) = listed.get(place) else {
                continue;
            };
            if self.told.get(place).is_some_and(|(k, at)| k == key && now.saturating_sub(*at) < TELL_AGAIN) {
                have += 1;
                continue;
            }
            // What two other devices' catalogs there say already is not said
            // again: every device that took a change in would write its own,
            // each a signal, and each would read all of them. Two, not one: a
            // device whose folder is put back from an older copy writes its
            // catalog over, and another's on the box still says what it said.
            // A device not on the place yet tells it in any case: the others
            // know it by that
            let stays = |d: &u64| !self.cat.retired.contains(d) && !self.taken_off(*d) && names.contains(&format!("index/{d:016x}"));
            // the very marks they said it under: a box set back to an older
            // state lists their catalogs with older ones
            let said_there = |(d, mark): &(u64, String)| stays(d) && names.contains(mark);
            let before = self.quiet_for.get(place).filter(|(k, _, _)| k == key);
            let aged = taken_in && before.is_some_and(|(_, _, since)| now.abs_diff(*since) >= QUIET_MOST);
            // before the others are taken in they may well have moved on: then
            // only that both are there still
            let as_before = before.is_some_and(|(_, two, _)| two.iter().all(|one| if taken_in { said_there(one) } else { stays(&one.0) }));
            let mut others_say_it = || {
                let mine = *said.get_or_insert_with(|| self.cat.said_digest());
                let saying = self.said.iter().filter(|(d, h)| **h == mine && stays(d)).filter_map(|(d, _)| {
                    let mark = format!("{MARKS}{d:016x}.{}", self.taken.get(d)?);
                    names.contains(&mark).then_some((*d, mark))
                });
                let two: Vec<(u64, String)> = saying.take(2).collect();
                let enough = two.len() == 2;
                if enough {
                    quiet.push((*place, (key.to_string(), two, now)));
                }
                enough
            };
            // nor while pieces are being moved: the old ones go only once each
            // device's own catalog names the new
            let moving = || self.cat.bundles.values().any(|b| b.old.is_some());
            if names.contains(&name) && !aged && !moving() && (as_before || others_say_it()) {
                have += 1;
                self.refused.remove(place);
                continue;
            }
            if sealed.is_none() {
                sealed = Some(seal(&self.ring.current().1.index, name.as_bytes(), &self.cat.encode(true))?);
            }
            let Some(b) = &sealed else { continue };
            // never an older catalog over the newer client's
            if self.replaced() {
                return Err(Error::Refused("the folder was opened again since: a newer client tells the boxes".into()));
            }
            if let Err(e) = s.put(&name, b).and_then(|()| s.put(&mark, b"1")) {
                self.refused.insert(*place, e.to_string());
                continue;
            }
            self.refused.remove(place);
            // the older marks, from the list already read: a box lists only
            // whole folders ("index/"), so a list of "index/<device>." was
            // refused and old marks were never taken away (found by the
            // live change feed's test, 2026-12-10)
            // and the mark told earlier in this same sync, which that list
            // predates (a sync tells before and after taking others in)
            let old = format!("{MARKS}{:016x}.", self.cat.device);
            let earlier = self.told.get(place).map(|(k, _)| format!("{old}{k}"));
            let mut gone: Vec<&str> = listed.get(place).into_iter().flatten().map(String::as_str).filter(|n| n.starts_with(&old)).collect();
            gone.extend(earlier.as_deref());
            gone.sort();
            gone.dedup();
            for n in gone.into_iter().filter(|n| *n != mark) {
                let _ = s.delete(n);
            }
            told.push(*place);
            have += 1;
        }
        self.quiet_for.extend(quiet);
        for place in told {
            self.quiet_for.remove(&place);
            self.told.insert(place, (key.to_string(), now));
        }
        if have > 0 {
            self.told_alone();
        }
        Ok(have)
    }

    // What the boxes' alerts need from this owner (health.rs): history's
    // room, and files and pieces short of the target ratios.
    pub fn health(&self) -> Health {
        let h = self.history_use();
        let (k, m) = ratio_for(&self.cat.rules(), b"");
        let wanted = self.wanted_ratios();
        let mut short: HashSet<Hash> = HashSet::new();
        let mut missing = 0u64;
        for b in self.cat.bundles.values() {
            let Some(st) = &b.stripe else { continue };
            let target = wanted.get(&b.id).copied().unwrap_or((k, m));
            let held = (0..st.n() as u64)
                .filter(|i| st.holders.iter().any(|x| x.piece == *i))
                .count() as u64;
            let lack = (target.0 + target.1).saturating_sub(held);
            if lack > 0 || (st.k as u64, st.m as u64) != target {
                short.insert(b.id);
                missing += lack;
            }
        }
        let under = self
            .cat
            .index
            .listing(&BTreeSet::new())
            .iter()
            .filter(|(v, _)| {
                self.cat
                    .manifests
                    .get(&v.content)
                    .is_some_and(|refs| {
                        refs.iter().any(|r| {
                            self.cat
                                .chunks
                                .get(&r.id)
                                .is_some_and(|l| short.contains(&l.bundle))
                        })
                    })
            })
            .count() as u64;
        let mut out = Health {
            at: self.now(),
            history_bytes: h.history_bytes,
            current_bytes: h.current_bytes,
            under_target_files: under,
            missing_pieces: missing,
            ..Health::default()
        };
        out.sign(self.device.as_ref());
        out
    }

    // the health record on every reachable box, when what it says changed
    // or an hour after it was last put; how many took it
    pub fn publish_health(&self) -> usize {
        if self.copy || self.health_stands() {
            return 0;
        }
        let h = self.health();
        let said = (h.history_bytes, h.current_bytes, h.under_target_files, h.missing_pieces);
        {
            let mut last = self.health_told.lock().unwrap_or_else(|e| e.into_inner());
            if last.is_some_and(|(s, at)| s == said && h.at.saturating_sub(at) < TELL_AGAIN) {
                return 0;
            }
            *last = Some((said, h.at));
        }
        let bytes = h.encode();
        self.stores
            .values()
            .filter(|s| s.put(HEALTH, &bytes).is_ok())
            .count()
    }

    // this device's catalog, sealed, on every reachable box, told or not;
    // how many took it
    pub fn publish(&self) -> Result<usize, Error> {
        Ok(self.publish_where()?.len())
    }

    // The same; whether every box of the account took it, one its pieces are
    // moved off aside
    fn publish_to_all(&self) -> Result<bool, Error> {
        let took = self.publish_where()?;
        Ok(self.cat.boxes.iter().map(|b| b.place).filter(|p| !self.drained.contains_key(p)).all(|p| took.contains(&p)))
    }

    fn publish_where(&self) -> Result<Vec<u64>, Error> {
        if self.copy {
            return Err(Error::Refused("a read copy tells the boxes nothing".into()));
        }
        self.telling();
        let name = format!("index/{:016x}", self.cat.device);
        let sealed = seal(
            &self.ring.current().1.index,
            name.as_bytes(),
            &self.cat.encode(true),
        )?;
        Ok(self
            .stores
            .iter()
            .filter(|(_, s)| s.put(&name, &sealed).is_ok())
            .map(|(p, _)| *p)
            .collect())
    }

    // Cleanup

    // Two rounds: a bundle nothing uses is first marked, and deleted only once
    // every device has published a catalog that saw the mark, because a device
    // stops reusing a marked bundle's chunks once it has seen the mark.
    // What nothing may free: every chunk of a kept version, of a backup, listed
    // or recently deleted, and of an upload on its way. The one answer to that
    // question: whatever marks or frees a bundle asks here, and frees nothing
    // on an error (a backup's list that cannot be read now)
    fn live_chunks(&self) -> Result<Vec<Hash>, Error> {
        let sorted = |mut v: Vec<Hash>| {
            v.sort_unstable();
            v.dedup();
            v
        };
        let mut named = self.versions_chunks();
        named.extend(self.backups_chunks()?);
        let mut pinned = self.pinned_chunks();
        pinned.extend(self.session_pins()?);
        Ok(live_set(&sorted(named), &sorted(pinned)))
    }

    // the chunks of kept versions: a backup's record and list among them, not
    // yet what the list names
    fn versions_chunks(&self) -> Vec<Hash> {
        let mut live: Vec<Hash> = Vec::new();
        for v in &self.cat.index.versions {
            if contains_id(&self.cat.index.forgotten, &v.id) {
                continue;
            }
            if let Some(refs) = self.cat.manifests.get(&v.content) {
                live.extend(refs.iter().map(|r| r.id));
            }
        }
        live
    }

    // the chunks pinned by saves in progress
    fn pinned_chunks(&self) -> Vec<Hash> {
        let now = self.now();
        self.cat.pins.iter().filter(|(_, until)| **until > now).map(|(id, _)| *id).collect()
    }

    // A bundle's fate by the core's rule, counting only the live chunks that
    // still live in it (a repacked chunk lives in its new bundle). Also the
    // live chunks it holds.
    fn fate_of(&self, b: &BundleRec, live: &[Hash]) -> (BundleFate, Vec<Hash>) {
        let ids: Vec<Hash> = b.chunks.iter().map(|c| c.id).collect();
        let sizes: Vec<u64> = b.chunks.iter().map(|c| c.len).collect();
        let mut here: Vec<Hash> = ids
            .iter()
            .filter(|id| {
                live.binary_search(id).is_ok()
                    && self.cat.chunks.get(*id).is_some_and(|l| l.bundle == b.id)
            })
            .copied()
            .collect();
        here.sort_unstable();
        here.dedup();
        (bundle_fate(&ids, &sizes, &here), here)
    }

    // Whether every live chunk that was in a bundle is on the boxes where it
    // is now: a flush may have only sealed what was moved
    fn stored_elsewhere(&self, b: &BundleRec, live: &[Hash]) -> bool {
        let stored = |l: &ChunkLoc| self.cat.bundles.get(&l.bundle).is_some_and(|n| n.id != b.id && n.state == BundleState::Stored && n.stripe.is_some());
        b.chunks.iter().filter(|c| live.binary_search(&c.id).is_ok()).all(|c| self.cat.chunks.get(&c.id).is_some_and(stored))
    }

    // Two rounds: a bundle nothing uses is first marked, and deleted only once
    // every device that is not retired has published a catalog that saw the
    // mark, because a device stops reusing a marked bundle's chunks once it has
    // seen the mark. A bundle mostly unused is repacked first: its live chunks
    // go up in a new bundle, and once that is stored the old one is unused.
    pub fn gc(&mut self) -> Result<GcReport, Error> {
        // the newest catalog of every device that could still be using a bundle
        let heard = self.sync()?;
        let mut report = GcReport::default();
        // backups deleted long enough ago stop naming their chunks
        self.backup_expire(heard.whole)?;
        let live = self.live_chunks()?;
        let repack: Vec<(Hash, Vec<Hash>)> = self
            .cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Stored && !self.cat.condemned.contains_key(&b.id))
            .filter_map(|b| match self.fate_of(b, &live) {
                (BundleFate::Repack, here) => Some((b.id, here)),
                _ => None,
            })
            .collect();
        if !repack.is_empty() {
            // a failure stops here: nothing old goes
            report.repacked = self.move_chunks(&repack, false)?.len();
        }
        // read again just before freeing, every backup's chunk list included
        let live = self.live_chunks()?;
        // every device that could still reuse a chunk, retired ones aside
        let devices: BTreeSet<u64> = self
            .cat
            .devices
            .keys()
            .copied()
            .chain([self.cat.device])
            .filter(|d| !self.cat.retired.contains(d))
            .collect();
        let me = self.cat.device;
        let stored: Vec<BundleRec> = self
            .cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Stored)
            .cloned()
            .collect();
        let mut unused = Vec::new();
        for b in stored {
            match self.fate_of(&b, &live).0 {
                BundleFate::Delete if self.stored_elsewhere(&b, &live) => {
                    let seen = self.cat.condemned.entry(b.id).or_default();
                    if seen.is_empty() {
                        report.condemned += 1;
                    }
                    seen.insert(me);
                    if devices.is_subset(seen) {
                        unused.push(b);
                    } else {
                        report.waiting_for_devices += 1;
                    }
                }
                BundleFate::Repack => report.worth_repacking += 1,
                BundleFate::Keep | BundleFate::Delete => {}
            }
        }
        // The catalog that needs none of them is on this disk and on every
        // box before anything goes: a crash here, or a device that has only
        // some of the boxes to go by, never looks for a file where it was
        if !unused.is_empty() {
            self.save()?;
            if !self.publish_to_all()? {
                return Err(Error::Refused("not every box took this device's catalog: nothing was deleted".into()));
            }
        }
        for b in unused {
            for st in [&b.stripe, &b.old].into_iter().flatten() {
                self.drop_stripe(&self.freshest_stripe(st));
            }
            self.cat.bundles.remove(&b.id);
            self.cat.condemned.remove(&b.id);
            self.cat.gone.insert(b.id, ());
            self.cat.chunks.retain(|_, l| l.bundle != b.id);
            let _ = self.dir.remove(self.cache_path(&b.id));
            report.deleted += 1;
        }
        report.strays = self.clean_strays();
        self.save()?;
        // the marks made here reach the other devices at their next sync
        self.publish()?;
        Ok(report)
    }

    // Repair and status

    pub fn history_use(&self) -> HistoryUse {
        let idx = &self.cat.index;
        let listed: BTreeSet<VersionId> = idx.listing(&BTreeSet::new()).iter().map(|(v, _)| v.id).collect();
        let mut current: HashMap<Hash, u64> = HashMap::new();
        let mut old: HashMap<Hash, u64> = HashMap::new();
        let mut old_versions = 0;
        for v in &idx.versions {
            if contains_id(&idx.forgotten, &v.id) {
                continue;
            }
            let into = if listed.contains(&v.id) {
                &mut current
            } else {
                old_versions += 1;
                &mut old
            };
            if let Some(refs) = self.cat.manifests.get(&v.content) {
                for r in refs.iter() {
                    into.insert(r.id, r.len);
                }
            }
        }
        HistoryUse {
            current_bytes: current.values().sum(),
            history_bytes: old
                .iter()
                .filter(|(id, _)| !current.contains_key(*id))
                .map(|(_, l)| l)
                .sum(),
            old_versions,
        }
    }

    pub fn history_alert(h: &HistoryUse, min_bytes: u64, percent: u64) -> Option<String> {
        let total = h.current_bytes.saturating_add(h.history_bytes);
        let share = if total == 0 {
            0
        } else {
            (h.history_bytes as u128 * 100 / total as u128) as u64
        };
        if h.history_bytes >= min_bytes && share >= percent {
            Some(format!(
                "HISTORY TAKES A LOT OF ROOM: {} old version(s) use {} bytes, {share}% of everything; thin history or purge what is not needed",
                h.old_versions, h.history_bytes
            ))
        } else {
            None
        }
    }

    // what repair runs on: a drained box is read, never chosen
    pub fn fleet(&self) -> Fleet {
        let places = self.without_drained(self.places());
        let stores = places
            .iter()
            .map(|p| self.stores.get(&p.id).cloned())
            .collect();
        Fleet { places, stores }
    }

    // Runs every reachable box's own repair round (in the fleet each box does
    // this alone, with no keys), then takes in the stripe records they left.
    pub fn repair(&mut self, assume_lost: bool) -> Result<repair::Report, Error> {
        // the account reaches every box first: a revoke is in force there
        self.refresh_account()?;
        let now = self.now();
        let fleet = self.fleet();
        for p in &fleet.places {
            if p.up {
                self.cat.seen.insert(p.id, now);
            }
        }
        self.answered = fleet.places.iter().filter(|p| p.up).map(|p| p.id).collect();
        let seen = self.cat.seen.clone();
        let silence = |place: u64| -> u64 {
            if assume_lost {
                return commonty_storage_core::repair::LOST;
            }
            match seen.get(&place) {
                Some(t) => now.saturating_sub(*t),
                None => commonty_storage_core::repair::LOST,
            }
        };
        // the owner's word on where pieces are kept, before boxes act on it
        self.sign_keeps();
        let owner = self.signers();
        let quiet = repair::Quiet::open(&self.dir, "repair-quiet", 1);
        let mut total = repair::Report::default();
        // rounds until quiet: a returning box learns in one round what it missed,
        // and drops its stale copies in the next
        for _ in 0..4 {
            let mut round = repair::Report::default();
            for i in 0..fleet.places.len() {
                if fleet.places[i].up {
                    round.add(&repair::run_box(
                        &fleet,
                        i,
                        &owner,
                        &silence,
                        &repair::Helpers { spots: repair::SPOT_EVERY,
                            arbiter: self.arbiter.as_ref(),
                            throttle: self.throttle.as_ref(),
                            now,
                            full: repair::FullCheck::ALWAYS,
                            quiet: &quiet, frames: &repair::Unmetered
                        },
                    ));
                }
            }
            let changed = round.changed();
            if total.stripes == 0 {
                total = round;
            } else {
                total.rebuilt += round.rebuilt;
                total.removed += round.removed;
                total.bad_pieces += round.bad_pieces;
                total.records_sent += round.records_sent;
                total.lease_refused += round.lease_refused;
                total.throttled = round.throttled;
                total.waiting = round.waiting;
                total.stuck = round.stuck;
                total.no_room = round.no_room;
            }
            if !changed {
                break;
            }
        }
        // rebuilt copies checked while the boxes they replace are still away
        self.sign_keeps();
        // a rebuild no box asked for this time is done or no longer due
        self.throttle.forget_unasked(now);
        quiet.save(now)?;
        self.refresh_stripes();
        self.save()?;
        Ok(total)
    }

    // the catalog's stripe records brought up to date from the boxes
    pub fn refresh_stripes(&mut self) {
        let ids: Vec<Hash> = self.cat.bundles.keys().copied().collect();
        for id in ids {
            let Some(st) = self.cat.bundles.get(&id).and_then(|b| b.stripe.clone()) else {
                continue;
            };
            let fresh = self.freshest_stripe(&st);
            if fresh.rev > st.rev || fresh.holders != st.holders {
                if let Some(b) = self.cat.bundles.get_mut(&id) {
                    b.stripe = Some(fresh);
                }
            }
        }
    }

    pub fn status(&self) -> Status {
        let places = self.places();
        let located = self.located();
        let home_places: Vec<Place> = places.iter().copied().map(|mut p| {
            let base = self.disk_places.iter().find(|(disk, _)| *disk == p.id)
                .map_or(p.id, |(_, base)| *base);
            if !located.get(&base).is_some_and(|(region, home)| {
                !region.is_empty() && !home.is_empty()
                    && region != locate::UNKNOWN && home != locate::UNKNOWN
            }) {
                p.up = false;
            }
            p
        }).collect();
        let boxes: Vec<BoxStatus> = self
            .cat
            .boxes
            .iter()
            .zip(&places)
            .map(|(b, p)| BoxStatus {
                // where placement takes the box to be
                rec: BoxRec {
                    region: located[&b.place].0.clone(),
                    home: located[&b.place].1.clone(),
                    ..b.clone()
                },
                up: p.up,
                free: p.free,
            })
            .collect();
        let mut worst: Option<Spread> = None;
        let mut stored = 0;
        let mut pending = 0;
        let mut home_loss_unverified = 0;
        for b in self.cat.bundles.values() {
            match (&b.state, &b.stripe) {
                (BundleState::Stored, Some(st)) => {
                    stored += 1;
                    let survives_home = commonty_storage_core::durable::survives_home_loss(
                        &st.holders, &home_places, st.k as u64, st.m as u64,
                    );
                    if !survives_home {
                        home_loss_unverified += 1;
                    }
                    let chosen: Vec<u64> = (0..st.n() as u64)
                        .map(|i| {
                            st.holders
                                .iter()
                                .filter(|h| h.piece == i)
                                .map(|h| h.place)
                                .next()
                                .unwrap_or(u64::MAX)
                        })
                        .collect();
                    let mut s = spread(&places, &chosen, st.m as u64);
                    if !survives_home {
                        // The display's topology estimate must not contradict
                        // the conservative check of actual piece availability.
                        s.home_failures = 0;
                    }
                    worst = Some(worst.map_or(s, |w| missing::least(w, s)));
                }
                (BundleState::Stored, None) => home_loss_unverified += 1,
                _ if b.len > 0 => pending += 1,
                _ => {}
            }
        }
        let mut warnings = Vec::new();
        if home_loss_unverified > 0 {
            // A stored bundle with no stripe must also lower the aggregate;
            // it never entered the per-stripe spread calculation above.
            if let Some(spread) = &mut worst {
                spread.home_failures = 0;
            }
            warnings.push(format!(
                "HOME-LOSS PROTECTION UNMET: {home_loss_unverified} stored bundle(s) lack known available pieces sufficient after losing any one home"
            ));
        }
        let protection=self.protection_status();
        if matches!(self.protection_state(), Ok(Protection::Unknown) | Err(_)) {
            warnings.push("PROTECTION UNKNOWN: a box could not be asked whether the account is protected; new changes wait until it answers".into());
        } else if !protection.established {
            warnings.push("BEST EFFORT: personal-file home-loss protection for data, recovery metadata and keys is not yet verified".into());
        } else if !protection.current_protected {
            warnings.push("PROTECTED POLICY: new changes remain pending a verified immutable recovery commitment; existing protection is not downgraded".into());
        }
        match protection.on_their_way {
            0 => {}
            1 => warnings.push("ON ITS WAY: 1 file from another device has not arrived yet; it is protected once it does".into()),
            n => warnings.push(format!("ON ITS WAY: {n} files from another device have not arrived yet; they are protected once they do")),
        }
        // the checks read the protection's records: without it there are none
        // to read, and nothing is overdue
        let kept=if crate::protection::ON {stored} else {0};
        let verification=self.recovery_verification_status();
        if kept>0 && (verification.last_success==0 || self.now()<verification.last_success
            || self.now().saturating_sub(verification.last_success)>14*86_400) {
            warnings.push("RECOVERY VERIFICATION OVERDUE: an unlocked authorized device must verify retained plaintext recovery".into());
        } else if verification.checked_at>0 && !verification.success && !verification.skipped {
            warnings.push("RECOVERY VERIFICATION FAILED: retained plaintext recovery needs attention".into());
        }
        for (record,label,period) in [("recovery-ciphertext-verification","ciphertext",2*86_400),("recovery-synthetic-verification","synthetic",14*86_400)] {
            let check=self.verification_record(record);
            if kept>0 && (check.last_success==0 || self.now()<check.last_success || self.now().saturating_sub(check.last_success)>period) {
                warnings.push(format!("RECOVERY VERIFICATION OVERDUE: {label} check needs an unlocked authorized device"));
            } else if check.checked_at>0 && !check.success && !check.skipped {
                warnings.push(format!("RECOVERY VERIFICATION FAILED: {label} check needs attention"));
            }
        }
        let lagging = self.account_pending();
        if !self.account.links.is_empty() && !lagging.is_empty() {
            let names: Vec<String> = lagging
                .iter()
                .map(|p| {
                    self.cat
                        .boxes
                        .iter()
                        .find(|b| b.place == *p)
                        .map_or(format!("{p:x}"), |b| b.name.clone())
                })
                .collect();
            warnings.push(format!(
                "ACCOUNT NOT EVERYWHERE YET: {} do not hold this device's account; a revoke is not in force there until they do (each sync tries again)",
                names.join(", ")
            ));
        }
        let (k, m) = ratio_for(&self.cat.rules(), b"");
        let disks = up_disks(&places);
        let nboxes = up_boxes(&places);
        if self.cat.boxes.is_empty() {
            warnings.push("NO BOXES: files are only on this device".to_string());
        } else {
            if nboxes <= 1 {
                warnings.push(format!(
                    "ONE BOX: the {k}+{m} ratio only protects against a disk failing; losing the box loses everything"
                ));
            }
            if disks < k + m {
                warnings.push(format!(
                    "FEWER DISKS THAN PIECES: {} ({disks} disk(s), {} region(s) for {} pieces)",
                    shortfall(effective_ratio(k, m, disks).unwrap_or((0, 0)), (k, m)),
                    up_regions(&places),
                    k + m
                ));
            }
            let down = places.iter().filter(|p| !p.up).count();
            if down > 0 {
                warnings.push(format!("{down} box(es) cannot be reached"));
            }
        }
        if let Some(w) = &worst {
            if w.box_failures == 0 && m > 0 {
                warnings.push("some files do not survive losing one box".into());
            }
        }
        if pending > 0 {
            warnings.push(format!(
                "{pending} bundle(s) saved here but not uploaded yet"
            ));
        }
        // target against effective ratio, per target, with the folders asking for it
        let wanted = self.wanted_ratios();
        let mut ratios: Vec<RatioLine> = Vec::new();
        for b in self.cat.bundles.values() {
            let Some(st) = &b.stripe else { continue };
            let target = wanted.get(&b.id).copied().unwrap_or((k, m));
            let eff = (st.k as u64, st.m as u64);
            let line = match ratios.iter_mut().position(|l| l.target == target) {
                Some(i) => &mut ratios[i],
                None => {
                    let mut folders: Vec<String> = self
                        .cat
                        .ratios
                        .iter()
                        .filter(|r| r.value == target)
                        .map(|r| {
                            if r.folder.is_empty() {
                                "/".to_string()
                            } else {
                                r.folder.clone()
                            }
                        })
                        .collect();
                    if target == (k, m) && !folders.contains(&"/".to_string()) {
                        folders.insert(0, "/".to_string());
                    }
                    ratios.push(RatioLine {
                        folders,
                        target,
                        effective: vec![],
                    });
                    let at = ratios.len() - 1;
                    &mut ratios[at]
                }
            };
            match line.effective.iter_mut().find(|e| e.0 == eff) {
                Some(e) => e.1 += 1,
                None => line.effective.push((eff, 1)),
            }
            if eff != target {
                let w = shortfall(eff, target);
                if !warnings.iter().any(|x| x.contains(&w)) {
                    warnings.push(w);
                }
            }
        }
        ratios.sort_by_key(|r| r.target);
        let history = self.history_use();
        if let Some(w) = Client::history_alert(&history, HISTORY_ALERT_BYTES, HISTORY_ALERT_PERCENT)
        {
            warnings.push(w);
        }
        Status {
            history,
            ratios,
            boxes,
            files: self.cat.index.listing(&BTreeSet::new()).iter().filter(|(v, _)| !is_folder_entry(&v.path)).count(),
            stored_bundles: stored,
            pending_bundles: pending,
            worst,
            warnings,
        }
    }
}

// The storage Worker's copy of the owner's account (net's arbiter::Worker)
pub trait AccountService: Send + Sync {
    // the newest account it took for this owner; nothing when it cannot say
    fn newest(&self) -> Vec<Vec<u8>>;
    fn tell(&self, account: &[u8]);
}

// How far a box is: lower is nearer. The network layer will feed this with
// measured latency; until then every box is as near as any other.
pub trait Ranker: Send + Sync {
    fn distance(&self, place: u64) -> u64;
}

pub struct Flat;

impl Ranker for Flat {
    fn distance(&self, _: u64) -> u64 {
        0
    }
}

pub(crate) const JOIN_TAG: &str = "commonty storage 2026-12 join lookup tag";
const JOIN_REQUEST: &str = "commonty storage 2026-12 join request mac";
const JOIN_ANSWER: &str = "commonty storage 2026-12 join answer mac";
const JOIN_BOXES: &str = "commonty storage 2026-12 join boxes mac";

pub(crate) fn join_key(secret: &[u8; 16], context: &str) -> [u8; 32] {
    blake3::derive_key(context, secret)
}

// where a join request waits on a box: "join/<the tag's 16 bytes, hex>"
pub fn join_name(tag: &[u8; 32]) -> String {
    format!("join/{}", hex(&tag[..16]))
}

// The code a new device shows and the approving device types in full: a
// 128-bit one-time secret and one check byte, in Crockford base32 groups.
pub fn join_code(secret: &[u8; 16]) -> String {
    let mut b = secret.to_vec();
    b.push(blake3::hash(secret).as_bytes()[0]);
    crate::keys::grouped(&crate::keys::base32(&b))
}

// Either code: the new device's long one (a 128-bit secret) or the short one
// a signed-in device shows (adding.rs), each with its check byte
pub fn parse_join_code(code: &str) -> Result<[u8; 16], Error> {
    let clean: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let bytes = crate::keys::unbase32(&clean)
        .ok_or_else(|| Error::Refused("that code has a letter it cannot have".into()))?;
    let Some((&check, body)) = bytes.split_last().filter(|(_, b)| b.len() == 16 || b.len() == crate::adding::SHORT)
    else {
        return Err(Error::Refused(
            "that code is the wrong length: type all of it".into(),
        ));
    };
    if blake3::hash(body).as_bytes()[0] != check {
        return Err(Error::Refused("that code has a typo".into()));
    }
    Ok(match <[u8; 16]>::try_from(body) {
        Ok(secret) => secret,
        Err(_) => crate::adding::widen(body),
    })
}

// What a new device posts on a box, asking to join: its keys, its name and a
// tag. The box sees them, never the secret, and cannot change them unnoticed.
pub struct JoinRequest {
    pub device: u64,
    pub name: String,
    // X25519: the generation is sealed to it
    pub public: [u8; 32],
    // Ed25519: the account lists it, boxes take its requests
    pub sign: [u8; 32],
    pub tag: [u8; 16],
    pub mac: [u8; 32],
}

impl JoinRequest {
    fn mac_for(secret: &[u8; 16], device: u64, name: &str, public: &Key, sign: &Key) -> [u8; 32] {
        let mut w = Writer::default();
        w.u64(device);
        w.str(name);
        w.raw(public);
        w.raw(sign);
        *blake3::keyed_hash(&join_key(secret, JOIN_REQUEST), &w.buf).as_bytes()
    }

    pub(crate) fn mac_ok(&self, secret: &[u8; 16]) -> bool {
        // compared as BLAKE3 outputs: Hash's == is constant-time
        blake3::Hash::from(JoinRequest::mac_for(
            secret,
            self.device,
            &self.name,
            &self.public,
            &self.sign,
        )) == blake3::Hash::from(self.mac)
    }

    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(b"CTYJOIN3");
        w.u64(self.device);
        w.str(&self.name);
        w.raw(&self.public);
        w.raw(&self.sign);
        w.raw(&self.tag);
        w.raw(&self.mac);
        w.buf
    }

    pub(crate) fn decode(b: &[u8]) -> Result<JoinRequest, Error> {
        let mut r = crate::codec::Reader::new(b);
        if r.raw(8)? != b"CTYJOIN3" {
            return Err(Error::Corrupt("join request"));
        }
        Ok(JoinRequest {
            device: r.u64()?,
            name: r.string()?,
            public: r.hash()?,
            sign: r.hash()?,
            tag: r
                .raw(16)?
                .try_into()
                .map_err(|_| Error::Corrupt("join tag"))?,
            mac: r.hash()?,
        })
    }
}

// what approving added: the new device's name, the owner's fingerprint to
// compare on both screens, and its keys
#[derive(Clone, Debug)]
pub struct Approved {
    pub name: String,
    pub fingerprint: String,
    pub sign: Key,
    pub seal: Key,
    pub device: u64,
}

fn boxes_mac(secret: &[u8; 16], req: &JoinRequest, sealed: &[u8]) -> [u8; 32] {
    let mut w = Writer::default();
    w.raw(&req.public);
    w.raw(&req.sign);
    w.u64(req.device);
    w.bytes(sealed);
    *blake3::keyed_hash(&join_key(secret, JOIN_BOXES), &w.buf).as_bytes()
}

// binds the answer to the new device's keys, its id, the owner key and the
// sealed generation itself
fn answer_mac(secret: &[u8; 16], req: &JoinRequest, owner: &Key, sealed: &[u8]) -> [u8; 32] {
    let mut w = Writer::default();
    w.raw(&req.public);
    w.raw(&req.sign);
    w.u64(req.device);
    w.raw(owner);
    w.bytes(sealed);
    *blake3::keyed_hash(&join_key(secret, JOIN_ANSWER), &w.buf).as_bytes()
}

// The new device's half of joining, before it has any of the owner's keys: a
// device key of its own, a one-time secret, a request on one box. Returns the
// code to type on a device already set up.
pub fn request_join(
    dir: &Path,
    name: &str,
    store: Arc<dyn PieceStore>,
    boxrec: &BoxRec,
) -> Result<String, Error> {
    if set_up(dir) {
        return Err(Error::Refused(format!(
            "{} is already set up",
            dir.display()
        )));
    }
    private_dir(dir)?;
    let device_secret: [u8; 32] = random_bytes()?;
    let secret: [u8; 16] = random_bytes()?;
    crate::boxes::atomic_write(dir, "device-key", &device_secret, None)?;
    let key = FileDeviceKey::from_secret(device_secret);
    let device = u64::from_le_bytes(random_bytes::<8>()?);
    let (public, sign) = (key.seal_public(), key.public());
    let mut tag = [0u8; 16];
    tag.copy_from_slice(&join_key(&secret, JOIN_TAG)[..16]);
    let req = JoinRequest {
        device,
        name: name.to_string(),
        public,
        sign,
        tag,
        mac: JoinRequest::mac_for(&secret, device, name, &public, &sign),
    };
    let mut w = Writer::default();
    w.u64(req.device);
    w.str(name);
    w.u64(boxrec.place);
    w.str(&boxrec.path);
    w.str(&boxrec.region);
    w.str(&boxrec.home);
    w.str(&boxrec.name);
    w.raw(&secret);
    crate::boxes::atomic_write(dir, "joining", &w.buf, None)?;
    store.put(&join_name(&join_key(&secret, JOIN_TAG)), &req.encode())?;
    Ok(join_code(&secret))
}

// Once approved: the answer checked against the one-time secret before
// anything is written, then the generation opened with this device's key,
// the account taken from the box and checked to list this device, and the
// device set up as the owner's and synced. The fingerprint returned matches
// the one the approving device showed.
pub fn finish_join(dir: &Path, store: Arc<dyn PieceStore>) -> Result<(Client, String), Error> {
    finish_join_with(dir, store, &|_| None)
}

// The same, for a box the new device could only ask as a stranger: once the
// owner is known, `reopen` reaches the box as the owner's device.
pub fn finish_join_with(
    dir: &Path,
    store: Arc<dyn PieceStore>,
    reopen: &dyn Fn(Access) -> Option<Arc<dyn PieceStore>>,
) -> Result<(Client, String), Error> {
    let state = fs::read(dir.join("joining"))?;
    let mut r = crate::codec::Reader::new(&state);
    let device = r.u64()?;
    let name = r.string()?;
    let boxrec = BoxRec {
        place: r.u64()?,
        path: r.string()?,
        region: r.string()?,
        home: r.string()?,
        name: r.string()?,
    };
    let secret: [u8; 16] = r
        .raw(16)?
        .try_into()
        .map_err(|_| Error::Corrupt("join secret"))?;
    let key: Arc<dyn DeviceKey> = Arc::new(FileDeviceKey::from_secret(
        read_key(dir, "device-key")?.ok_or(Error::Corrupt("device key"))?,
    ));
    let answer = store
        .get(&format!(
            "{}.answer",
            join_name(&join_key(&secret, JOIN_TAG))
        ))
        .map_err(|_| {
            Error::Refused("not approved yet: approve the code on a device that is set up".into())
        })?;
    if answer.len() < 64 {
        return Err(Error::Tampered("the approval is cut short"));
    }
    let mac: [u8; 32] = answer[..32]
        .try_into()
        .map_err(|_| Error::Corrupt("join answer"))?;
    let owner: Key = answer[32..64]
        .try_into()
        .map_err(|_| Error::Corrupt("join answer"))?;
    let sealed = &answer[64..];
    let req = JoinRequest {
        device,
        name: name.clone(),
        public: key.seal_public(),
        sign: key.public(),
        tag: [0; 16],
        mac: [0; 32],
    };
    if blake3::Hash::from(answer_mac(&secret, &req, &owner, sealed)) != blake3::Hash::from(mac) {
        return Err(Error::Tampered(
            "the approval did not come from a device that saw this code: refused",
        ));
    }
    let payload = key
        .unseal(sealed)
        .map_err(|_| Error::Tampered("the approval does not open with this device's key"))?;
    if payload.len() != 112 || payload[104..] != device.to_le_bytes() {
        return Err(Error::Tampered("the approval names another device"));
    }
    let keys = GenKeys::from_bytes(&payload[..96])?;
    let gen = u64::from_le_bytes(payload[96..104].try_into().unwrap_or_default());
    let owned = reopen(Access {
        signer: key.clone(),
        owner: Some(owner),
        account: None,
    })
    .unwrap_or_else(|| store.clone());
    let account = owned
        .get(ACCOUNT)
        .ok()
        .and_then(|b| Account::decode(&b).ok())
        .filter(|a| a.owner == owner && a.valid() && a.member(&key.public()).is_some())
        .ok_or(Error::Tampered(
            "the box has no account of that owner listing this device",
        ))?;
    let dev = key.clone();
    let ring = account.ring(&dev.seal_public(), &|b| dev.unseal(b));
    if ring.gens.get(&gen) != Some(&keys) {
        return Err(Error::Tampered(
            "the approval's keys are not the account's: refused",
        ));
    }
    let mut cat = Catalog {
        device,
        device_name: name.clone(),
        ..Catalog::default()
    };
    cat.devices.insert(device, name);
    private_dir(&dir.join("cache"))?;
    let folder = crate::folder::hold(dir)?;
    let mut c = Client::bare(dir, key, owner, cat);
    c.holds(folder);
    c.account = account;
    c.ring = ring;
    c.arbiter = Arc::new(local_arbiter(c.ring.naming()));
    c.save_keys()?;
    c.register(
        boxrec.place,
        &boxrec.path,
        &boxrec.region,
        &boxrec.home,
        &boxrec.name,
        owned,
    );
    c.save()?;
    let jname = join_name(&join_key(&secret, JOIN_TAG));
    let _ = store.delete(&format!("{jname}.answer"));
    let _ = store.delete(&jname);
    let _ = fs::remove_file(dir.join("joining"));
    c.sync()?;
    let fp = c.fingerprint();
    Ok((c, fp))
}

// how a joining device reaches one of the boxes it was given
pub type Connect<'a> = dyn Fn(&BoxRec, Access) -> Option<Arc<dyn PieceStore>> + 'a;

// A new device asking through a mailbox rather than a box, with its key held
// elsewhere (the app's key store): nothing secret is written to `dir`, only
// what it asked with (its id, name and the one-time secret, in `joining`).
pub fn request_join_in(
    dir: &Path,
    name: &str,
    key: &dyn DeviceKey,
    mailbox: &dyn PieceStore,
) -> Result<String, Error> {
    let secret: [u8; 16] = random_bytes()?;
    request_join_under(dir, name, &secret, key, mailbox)?;
    Ok(join_code(&secret))
}

// The same under a secret already chosen (the code a signed-in device shows)
pub(crate) fn request_join_under(
    dir: &Path,
    name: &str,
    secret: &[u8; 16],
    key: &dyn DeviceKey,
    mailbox: &dyn PieceStore,
) -> Result<JoinRequest, Error> {
    if set_up(dir) {
        return Err(Error::Refused(format!(
            "{} is already set up",
            dir.display()
        )));
    }
    private_dir(dir)?;
    let device = u64::from_le_bytes(random_bytes::<8>()?);
    let (public, sign) = (key.seal_public(), key.public());
    let mut tag = [0u8; 16];
    tag.copy_from_slice(&join_key(secret, JOIN_TAG)[..16]);
    let req = JoinRequest {
        device,
        name: name.to_string(),
        public,
        sign,
        tag,
        mac: JoinRequest::mac_for(secret, device, name, &public, &sign),
    };
    let mut w = Writer::default();
    w.u64(device);
    w.str(name);
    w.raw(secret);
    crate::boxes::atomic_write(dir, "joining", &w.buf, None)?;
    mailbox.put(&join_name(&join_key(secret, JOIN_TAG)), &req.encode())?;
    Ok(req)
}

// where in the mailbox this device's request is, by the code it showed
pub fn join_mailbox_name(dir: &Path) -> Result<String, Error> {
    let state = fs::read(dir.join("joining"))?;
    let mut r = crate::codec::Reader::new(&state);
    r.u64()?;
    r.string()?;
    let secret: [u8; 16] = r
        .raw(16)?
        .try_into()
        .map_err(|_| Error::Corrupt("join secret"))?;
    Ok(join_name(&join_key(&secret, JOIN_TAG)))
}

// Once approved through a mailbox: the answer and the box list checked
// against the one-time secret before anything is used, the generation
// opened with this device's key, the boxes reached through `connect` as the
// owner's device, the account taken from them and checked to list this
// device, then set up and synced. Not approved yet: Refused, and nothing changes.
pub fn finish_join_in(
    dir: &Path,
    key: Arc<dyn DeviceKey>,
    mailbox: &dyn PieceStore,
    connect: &Connect<'_>,
) -> Result<(Client, String), Error> {
    finish_join_as(dir, key, mailbox, connect, None)
}

// The same when the new device already knows whose account it is joining
// (the users log's, for the name the code carried): another owner's approval
// is refused before anything is written
pub fn finish_join_as(
    dir: &Path,
    key: Arc<dyn DeviceKey>,
    mailbox: &dyn PieceStore,
    connect: &Connect<'_>,
    expect: Option<Key>,
) -> Result<(Client, String), Error> {
    let state = fs::read(dir.join("joining"))?;
    let mut r = crate::codec::Reader::new(&state);
    let device = r.u64()?;
    let name = r.string()?;
    let secret: [u8; 16] = r
        .raw(16)?
        .try_into()
        .map_err(|_| Error::Corrupt("join secret"))?;
    let jname = join_name(&join_key(&secret, JOIN_TAG));
    let answer = mailbox.get(&format!("{jname}.answer")).map_err(|_| {
        Error::Refused("not approved yet: approve the code on a device that is set up".into())
    })?;
    let boxes = mailbox
        .get(&format!("{jname}.boxes"))
        .map_err(|_| Error::Refused("the approval is still arriving: trying again".into()))?;
    if answer.len() < 64 || boxes.len() < 32 {
        return Err(Error::Tampered("the approval is cut short"));
    }
    let mac: [u8; 32] = answer[..32]
        .try_into()
        .map_err(|_| Error::Corrupt("join answer"))?;
    let owner: Key = answer[32..64]
        .try_into()
        .map_err(|_| Error::Corrupt("join answer"))?;
    let sealed = &answer[64..];
    let req = JoinRequest {
        device,
        name: name.clone(),
        public: key.seal_public(),
        sign: key.public(),
        tag: [0; 16],
        mac: [0; 32],
    };
    if blake3::Hash::from(answer_mac(&secret, &req, &owner, sealed)) != blake3::Hash::from(mac) {
        return Err(Error::Tampered(
            "the approval did not come from a device that saw this code: refused",
        ));
    }
    if expect.is_some_and(|e| e != owner) {
        return Err(Error::Tampered(
            "the approval is another account's, not the one that showed this code: refused",
        ));
    }
    let bmac: [u8; 32] = boxes[..32]
        .try_into()
        .map_err(|_| Error::Corrupt("join boxes"))?;
    if blake3::Hash::from(boxes_mac(&secret, &req, &boxes[32..])) != blake3::Hash::from(bmac) {
        return Err(Error::Tampered(
            "the box list was changed on its way: refused",
        ));
    }
    let payload = key
        .unseal(sealed)
        .map_err(|_| Error::Tampered("the approval does not open with this device's key"))?;
    if payload.len() != 112 || payload[104..] != device.to_le_bytes() {
        return Err(Error::Tampered("the approval names another device"));
    }
    let keys = GenKeys::from_bytes(&payload[..96])?;
    let gen = u64::from_le_bytes(payload[96..104].try_into().unwrap_or_default());
    let list = key
        .unseal(&boxes[32..])
        .map_err(|_| Error::Tampered("the box list does not open with this device's key"))?;
    let mut r = crate::codec::Reader::new(&list);
    let mut recs = Vec::new();
    while !r.done() {
        recs.push(BoxRec {
            place: r.u64()?,
            path: r.string()?,
            region: r.string()?,
            home: r.string()?,
            name: r.string()?,
        });
    }
    let access = Access {
        signer: key.clone(),
        owner: Some(owner),
        account: None,
    };
    let reached: Vec<(BoxRec, Arc<dyn PieceStore>)> = recs
        .into_iter()
        .filter_map(|b| connect(&b, access.clone()).map(|s| (b, s)))
        .collect();
    // a box behind, or one not knowing this device yet, is waited for (the
    // caller asks again on Refused); a record that does not check out is
    // tampering, and said only when no box has a good one
    let mut wrong = false;
    let account = reached
        .iter()
        .filter_map(|(_, s)| {
            let bytes = s.get(ACCOUNT).ok()?;
            let Some(a) = Account::decode(&bytes).ok().filter(|a| a.owner == owner && a.valid()) else {
                wrong = true;
                return None;
            };
            a.member(&key.public())?;
            // only a chain that opens to the keys the approving device sealed
            // (anyone can list this device in a chain of a root of their own)
            match a.ring(&key.seal_public(), &|b| key.unseal(b)).gens.get(&gen) {
                Some(k) if *k == keys => Some(a),
                Some(_) => {
                    wrong = true;
                    None
                }
                None => None,
            }
        })
        .max_by_key(|a| a.len())
        .ok_or_else(|| {
            if wrong {
                Error::Tampered("the account record a box gave does not check out: refused")
            } else {
                Error::Refused("your boxes do not have this device's account yet: trying again".into())
            }
        })?;
    let dev = key.clone();
    let ring = account.ring(&dev.seal_public(), &|b| dev.unseal(b));
    if ring.gens.get(&gen) != Some(&keys) {
        return Err(Error::Tampered(
            "the approval's keys are not the account's: refused",
        ));
    }
    let mut cat = Catalog {
        device,
        device_name: name.clone(),
        ..Catalog::default()
    };
    cat.devices.insert(device, name);
    private_dir(&dir.join("cache"))?;
    let folder = crate::folder::hold(dir)?;
    let local = local_key(dir, key.as_ref())?;
    let mut c = Client::bare(dir, key, owner, cat);
    c.holds(folder);
    c.held = true;
    c.local = Some(local);
    c.account = account;
    c.ring = ring;
    c.arbiter = Arc::new(local_arbiter(c.ring.naming()));
    c.save_keys()?;
    for (b, s) in reached {
        c.register(b.place, &b.path, &b.region, &b.home, &b.name, s);
    }
    c.save()?;
    // the one-time request and answer are spent: cleared from the mailbox
    for n in [
        format!("{jname}.answer"),
        format!("{jname}.boxes"),
        format!("{jname}.way"),
        jname.clone(),
    ] {
        let _ = mailbox.delete(&n);
    }
    crate::adding::clear(&secret, mailbox);
    let _ = fs::remove_file(dir.join("joining"));
    if let Err(e) = c.sync() {
        eprintln!("first sync: {e}");
    }
    let fp = c.fingerprint();
    Ok((c, fp))
}

// where in the mailbox the request for this code is
pub fn join_mailbox_name_for(code: &str) -> Result<String, Error> {
    Ok(join_name(&join_key(&parse_join_code(code)?, JOIN_TAG)))
}

// A new device signed in with a way that is not a device (a security key, a
// passkey, a password): the way's key, a member of the account, opens the
// generation from the account the boxes hold and adds this device with a
// link it signs; the device is then set up with its own key, held elsewhere.
pub fn join_with_way(
    dir: &Path,
    device_name: &str,
    way: Arc<dyn DeviceKey>,
    device: Arc<dyn DeviceKey>,
    owner: Key,
    boxes: Vec<(BoxRec, Arc<dyn PieceStore>)>,
) -> Result<Client, Error> {
    join_with_way_at(dir, device_name, way, device, owner, None, boxes)
}

// The same, with the root in force the users log holds for the account
// (`anchor`): a chain from a checkpoint is taken only when that root signed
// the checkpoint; with no anchor, only a chain from the first root's link
pub fn join_with_way_at(
    dir: &Path,
    device_name: &str,
    way: Arc<dyn DeviceKey>,
    device: Arc<dyn DeviceKey>,
    owner: Key,
    anchor: Option<Key>,
    boxes: Vec<(BoxRec, Arc<dyn PieceStore>)>,
) -> Result<Client, Error> {
    let mut why = Vec::new();
    if boxes.is_empty() {
        why.push("this device knows no boxes".to_string());
    }
    let account = boxes
        .iter()
        .filter_map(|(b, s)| {
            let a = match s.get(ACCOUNT).map(|b| Account::decode(&b)) {
                Ok(Ok(a)) => a,
                Ok(Err(_)) => {
                    why.push(format!("{}: holds no readable account", b.name));
                    return None;
                }
                Err(e) => {
                    why.push(format!("{}: {e}", b.name));
                    return None;
                }
            };
            let problem = if a.owner != owner {
                Some("holds another owner's account")
            } else if !a.valid() {
                Some("holds an account that does not check")
            } else if !a.base_anchored(&Account::new(owner), anchor.as_ref()) {
                Some("holds an account from a checkpoint the users log's root did not sign")
            } else if a.member(&way.public()).is_none() {
                Some("its account does not list that way in")
            } else {
                None
            };
            match problem {
                Some(p) => {
                    why.push(format!("{}: {p}", b.name));
                    None
                }
                None => Some(a),
            }
        })
        .max_by_key(|a| a.len())
        .ok_or_else(|| {
            Error::Refused(format!(
                "no box reached has this account listing that way in ({})",
                why.join("; ")
            ))
        })?;
    let w = way.clone();
    let ring = account.ring(&w.seal_public(), &|b| w.unseal(b));
    let (g, keys) = ring.current();
    let (g, keys) = (g, keys.clone());
    if ring.gens.is_empty() || g != account.gen() {
        return Err(Error::Refused(
            "that way in does not open the account's current keys".into(),
        ));
    }
    // the folder is the device's (its local key sealed to it); the way signs
    // the one link that adds it
    let mut c = Client::make_held(dir, device_name, owner, device.clone())?;
    c.device = way;
    c.account = account;
    c.ring = ring;
    c.arbiter = Arc::new(local_arbiter(c.ring.naming()));
    for (b, s) in boxes {
        c.register(b.place, &b.path, &b.region, &b.home, &b.name, s);
    }
    let me = Member {
        id: c.cat.device,
        name: device_name.to_string(),
        sign: device.public(),
        seal: device.seal_public(),
    };
    let recovery = c.account.last().map_or([0; 32], |l| l.recovery);
    let mut devices = c.account.devices().to_vec();
    devices.push(me);
    c.account.append(
        c.device.as_ref(),
        g,
        recovery,
        devices,
        &keys,
        None,
        &[device.seal_public()],
    )?;
    let (taken, why) = c.push_account_why(&Default::default());
    if taken == 0 {
        return Err(c.untaken("this device", &why));
    }
    // from here on the device's own key
    c.device = device;
    c.save_keys()?;
    c.save()?;
    if let Err(e) = c.sync() {
        eprintln!("first sync: {e}");
    }
    Ok(c)
}

pub fn shortfall(eff: (u64, u64), target: (u64, u64)) -> String {
    format!(
        "only {} of {} pieces stored ({}+{} instead of {}+{}): not enough disks/boxes/homes/regions; add more",
        eff.0 + eff.1,
        target.0 + target.1,
        eff.0,
        eff.1,
        target.0,
        target.1
    )
}

pub fn parse_version(s: &str) -> Option<VersionId> {
    let (d, q) = s.split_once(':')?;
    Some(VersionId {
        device: u64::from_str_radix(d, 16).ok()?,
        seq: q.parse().ok()?,
    })
}

pub fn show_version(v: &VersionId) -> String {
    format!("{:x}:{}", v.device, v.seq)
}

// one box's record of the stripe `known`, joined into `best`: its holders,
// only when the owner-signed part is the same
pub(crate) fn join_holders(best: &mut Stripe, record: &[u8], known: &Stripe, signers: &Signers) {
    let Ok(st) = Stripe::decode(record) else { return };
    let same = (st.bundle, st.k, st.m) == (known.bundle, known.k, known.m)
        && st.fingerprints == known.fingerprints
        && st.piece_len == known.piece_len
        && st.len == known.len;
    if !same || !st.valid(signers) {
        return;
    }
    for &h in &st.holders {
        if h.piece < st.n() as u64 && !best.holders.contains(&h) {
            best.holders.push(h);
        }
    }
    best.rev = best.rev.max(st.rev);
}

pub fn stripe_names_on(store: &dyn PieceStore) -> Vec<(Hash, u32, u32)> {
    store
        .list("stripes/")
        .unwrap_or_default()
        .iter()
        .filter_map(|n| parse_stripe_name(n))
        .collect()
}

// the observed homes file: a line a box, its key and its home
fn encode_homes(homes: &std::collections::BTreeMap<[u8; 32], String>) -> Vec<u8> {
    homes.iter().map(|(k, h)| format!("{} {h}\n", hex(k))).collect::<String>().into_bytes()
}

fn decode_homes(bytes: &[u8]) -> Option<std::collections::BTreeMap<[u8; 32], String>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = std::collections::BTreeMap::new();
    for line in text.lines() {
        let (k, h) = line.split_once(' ')?;
        let key: [u8; 32] = (0..32).map(|i| u8::from_str_radix(k.get(2 * i..2 * i + 2)?, 16).ok()).collect::<Option<Vec<u8>>>()?.try_into().ok()?;
        if h.is_empty() || h.len() > 64 || !h.bytes().all(|b| (0x21..0x7f).contains(&b)) {
            return None;
        }
        out.insert(key, h.to_string());
    }
    Some(out)
}

// a box's refusal to put other content under a piece's name, known by its
// text: the wire has no status of its own for it (server.rs says why)
fn name_taken(e: &Error) -> bool {
    matches!(e, Error::Io(e) if e.to_string().contains(crate::stripe::OTHER_PIECE))
}

// a flush that did something and has used up its time: at least one bundle a
// flush, so a small budget still goes forward
fn spent(budget: &Option<std::time::Duration>, r: &FlushReport, began: std::time::Instant) -> bool {
    r.uploaded + r.migrated > 0 && budget.is_some_and(|b| began.elapsed() >= b)
}
