// The signed records a node keeps, as they reach it over the live change feed
// (docs/design/compute.md, Networking; feed.md). The feed only carries them:
// every record is checked here on arrival, by the rules of whoever made it,
// and a node keeps only what checks and is newer than what it holds. No box
// or device is taken at its word.
//
// - the users log, a page at a time: each page carries on from the log held,
//   checked as every client checks it (the chain, every signature, every
//   rule), so it says who is a member or a guest now and who was removed;
// - an account's chain: its devices, taken only where it replaces the chain
//   held (storage's own rule), and used only at the root the log holds;
// - an organisation's access record, a page of signed changes at a time, each
//   with the users Worker's word on its place, folded as every device does;
// - the guests ledger, signed whole by the users Worker's names key, a newer
//   version replacing an older;
// - a game server's invite list (who manages it, which members it invited),
//   signed by a device of its owner or of a manager of the owning
//   organisation, a newer version replacing an older;
// - the controller's placements (`book::Placement`), a later one for the same
//   thing replacing an earlier: a higher count, or the same count (the same
//   decision, said again) lasting longer;
// - a device's network key (`netkey`), signed by that device, a higher number
//   replacing a lower, while the account's newest chain lists the device.
//
// A record that fails its check is forged; one that adds nothing to what is
// held is stale. Both are refused, and what is held is unchanged.

use crate::book::{self, Records, Signed};
use crate::marks::Marks;
use crate::netkey::{self, NetKey};
use crate::records::{Facts, Key, Org, Server};
use commonty_storage::kept;
use std::sync::atomic::Ordering::SeqCst;
use base64::Engine;
use commonty_accounts_core::access::{self, Kind as AccessKind};
use commonty_accounts_core::log;
use commonty_accounts_core::signin;
use commonty_accounts_guests::{Grant, Guest, Guests};
use commonty_accounts_worker::orgs::{placed_by, Chain, Checker, Stored, AT_SLACK};
use commonty_accounts_worker::service::{check_more, State};
use commonty_accounts_worker::wire::{heads_part, Record, SignedHead};
use commonty_storage::account::Account;
use commonty_transport::NodeKey;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Mutex, RwLock};

const GUESTS: &[u8] = b"commonty network guests v1\0";
const INVITES: &[u8] = b"commonty network invites v1\0";
/// log entries or access changes in one record: a feed frame holds a few
pub const PAGE: usize = 32;
/// one record, encoded, at most
pub const MOST: usize = 48 << 10;
/// records kept of each kind, at most: far above a fleet's
const MOST_CHAINS: usize = 100_000;
const MOST_RECORDS: usize = 10_000;
/// computers and game servers one owner, a person or an organisation, ever
/// had on the networks: each keeps the highest number seen after it is gone.
/// One new name a day for five years; a full share is under 1 MB in memory.
/// It is the owner's own: nobody's servers wait for another's
pub const MOST_NAMES_PER_OWNER: usize = 2_000;

/// One signed record as it travels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Rec {
    Log { from: u64, records: Vec<Record> },
    /// the users Worker's signed head of the log (`SignedHead`): with the
    /// fleet's names key known, log records count only up to one
    Head { head: SignedHead },
    /// an account chain, base64 of `Account::encode`
    Chain { chain: String },
    /// an access record's changes from `from`; `id` hex
    Access { id: String, from: u64, changes: Vec<Stored> },
    /// the ledger's JSON (`Ledger`) and the names key's signature, hex
    Guests { body: String, sig: String },
    /// a game server's invite list's JSON (`Invites`), the signing device's
    /// key and its signature, hex
    Invites { body: String, by: String, sig: String },
    Placement(Signed),
    /// a device's network key (netkey.rs): its JSON, the device's signature
    /// and the network key's own, hex
    NetKey {
        body: String,
        sig: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        own: Option<String>,
    },
}

impl Rec {
    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a record serialises")
    }

    pub fn decode(b: &[u8]) -> Option<Rec> {
        if b.len() > MOST {
            return None;
        }
        serde_json::from_slice(b).ok()
    }

    // the order a batch is taken in: what later ones are checked against first
    fn rank(&self) -> u8 {
        match self {
            Rec::Head { .. } => 0,
            Rec::Log { .. } => 0,
            Rec::Chain { .. } => 1,
            Rec::Access { .. } => 2,
            Rec::Guests { .. } => 3,
            // after placements: a list stands only for a server placed
            Rec::Placement(_) => 4,
            Rec::Invites { .. } => 5,
            // after the chains, for its device, and the placements, whose
            // boxes' keys it may not be
            Rec::NetKey { .. } => 6,
        }
    }
}

/// Why a record was not kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// not a record, or too large
    Malformed,
    /// its signature or its chain does not check
    Forged,
    /// nothing newer than what is held
    Stale,
    /// it needs a record not held yet (the log behind it): sent again later
    Early,
    /// numbered by a clock too far ahead of this one
    Ahead,
}

/// The guests ledger as the names key signs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    pub version: u64,
    pub guests: Vec<LedgerGuest>,
    pub grants: Vec<LedgerGrant>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerGuest {
    pub key: String,
    pub name: String,
    pub joined: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerGrant {
    pub guest: String,
    pub thing: String,
    pub by: String,
    pub at: u64,
}

fn unhex(s: &str) -> Option<Key> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(s, &mut k).ok()?;
    Some(k)
}

impl Ledger {
    pub fn of(version: u64, g: &Guests) -> Ledger {
        Ledger {
            version,
            guests: g.guests.iter().map(|x| LedgerGuest { key: hex::encode(x.key), name: x.name.clone(), joined: x.joined }).collect(),
            grants: g
                .grants
                .iter()
                .map(|x| LedgerGrant { guest: hex::encode(x.guest), thing: x.thing.clone(), by: hex::encode(x.by), at: x.at })
                .collect(),
        }
    }

    fn guests(&self) -> Option<Guests> {
        Some(Guests {
            guests: self.guests.iter().map(|x| Some(Guest { key: unhex(&x.key)?, name: x.name.clone(), joined: x.joined })).collect::<Option<_>>()?,
            grants: self
                .grants
                .iter()
                .map(|x| Some(Grant { guest: unhex(&x.guest)?, thing: x.thing.clone(), by: unhex(&x.by)?, at: x.at }))
                .collect::<Option<_>>()?,
            invites: vec![],
            now: 0,
        })
    }
}

/// A game server's invite list, as its owner's device signs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invites {
    /// `commonty_accounts_guests::game_thing(owner, name)`
    pub thing: String,
    pub version: u64,
    /// accounts, hex
    pub managers: Vec<String>,
    pub invited: Vec<String>,
}

/// most accounts one invite list names
pub const MOST_INVITED: usize = 1000;
/// invite lists one owner's servers hold at once, at most
pub const MOST_LISTS_PER_OWNER: usize = 64;

impl Invites {
    fn server(&self) -> Option<Server> {
        let keys = |v: &[String]| v.iter().map(|k| unhex(k)).collect::<Option<Vec<Key>>>();
        Some(Server { thing: self.thing.clone(), managers: keys(&self.managers)?, invited: keys(&self.invited)? })
    }
}

/// An invite list signed with one of the owner's (or a manager's) devices.
pub fn sign_invites(device: &SigningKey, list: &Invites) -> Rec {
    sign_invites_with(device.verifying_key().to_bytes(), |m| device.sign(m).to_bytes(), list)
}

/// The same, by a device key that signs for itself (a keystore's)
pub fn sign_invites_with(public: Key, sign: impl Fn(&[u8]) -> [u8; 64], list: &Invites) -> Rec {
    let body = serde_json::to_string(list).expect("an invite list serialises");
    let mut m = INVITES.to_vec();
    m.extend_from_slice(body.as_bytes());
    Rec::Invites { body, by: hex::encode(public), sig: hex::encode(sign(&m)) }
}

/// The ledger signed with the users Worker's names key.
pub fn sign_guests(names: &SigningKey, ledger: &Ledger) -> Rec {
    let body = serde_json::to_string(ledger).expect("a ledger serialises");
    let mut m = GUESTS.to_vec();
    m.extend_from_slice(body.as_bytes());
    Rec::Guests { body, sig: hex::encode(names.sign(&m).to_bytes()) }
}

/// Whose word each record needs: fleet.json's usersOwner and adminKeys (the
/// log), usersNamesKey (access changes' places, the guests ledger) and
/// controlKey (placements).
#[derive(Clone, Debug)]
pub struct Signers {
    pub owner: Key,
    pub admins: Vec<String>,
    pub names: Key,
    pub controller: Key,
}

struct Log {
    // checked, and with the names key known reaching `signed`
    records: Vec<Record>,
    st: State,
    head: [u8; 32],
    // the newest signed head the records reach
    signed: Option<SignedHead>,
    // the newest signed head past them, and the records that came for it,
    // checked when they reach it
    want: Option<SignedHead>,
    pending: Vec<Record>,
    // the state and head after the records waiting: each is checked as it
    // comes (a forged one is refused at once), and again when taken
    pst: State,
    phead: [u8; 32],
    // proof the Worker signed two histories, in words: no log is taken after
    forked: Option<String>,
}

/// log records held past the newest signed head, waiting for it, at most
const MOST_PENDING: usize = 20_000;

/// records that came before what they need (an account chain before the
/// signed head counting its account, an invite list before its server's
/// placement), held to be taken when it comes, at most: in all, from one
/// sender, and copies of one account's chain or one server's list. Only a
/// chain valid by its own keys or a list its signer speaks for is held; a
/// sender at its share drops its own oldest, never another's; with all held
/// full nothing more is held, and the sender is asked for everything again
pub const MOST_EARLY: usize = 512;
pub const MOST_EARLY_PER_SENDER: usize = 32;
pub const MOST_EARLY_COPIES: usize = 4;
/// and in bytes (512 records of MOST could take 24 MiB): in all, and from
/// one sender
pub const MOST_EARLY_BYTES: usize = 4 << 20;
pub const MOST_EARLY_BYTES_PER_SENDER: usize = 256 << 10;
/// a record held this long is let go. A signed head follows the change it
/// counts within seconds, and a placement follows its server's records
/// within the controller's round (minutes), so an hour is past any real
/// wait; a record that will never fit (an account the log will never
/// count) frees its sender's share. A box linked again gets it all anew
pub const EARLY_FOR: u64 = 3600;

/// who sent a record: a box or device key, or `LOCAL` for this node's own
pub type Sender = Key;
pub const LOCAL: Sender = [0; 32];

struct Held {
    log: Log,
    // by the chain's owner (the account's storage key)
    chains: BTreeMap<Key, Account>,
    // by the record's id
    access: BTreeMap<Key, Checker>,
    // records whose next change, placed by the users Worker, this keeper
    // cannot take (a newer version made it): it may be the one that takes
    // somebody out, so nobody has anything by these until a keeper that can
    unread: BTreeSet<Key>,
    guests: Option<(Ledger, Guests, Rec)>,
    // by thing: the newest invite list
    invites: BTreeMap<String, (Invites, Rec)>,
    // by thing: the highest invite list version ever taken, kept after the
    // list goes with its placement and on disk, never lowered, so an old
    // list (guests since revoked) is stale when the server is placed again
    invite_marks: Marks<String>,
    // by (owner, name): the newest
    placements: BTreeMap<(String, String), (book::Placement, Signed)>,
    // by (owner, name): the highest count ever taken, kept after the
    // placement runs out and on disk, never lowered, so an older placement
    // said again (after a move or a tombstone ran out) is still stale
    marks: Marks<(String, String)>,
    // by (account, device): the newest that stands
    net_keys: BTreeMap<(Key, Key), (NetKey, Rec)>,
    // by (account, device): the highest number ever taken, kept after the
    // record ends and on disk, in a file of its own: a release that knows no
    // such record writes the others and leaves it
    net_marks: Marks<(Key, Key)>,
    // records refused as early that may be held (MOST_EARLY): tried again
    // after each take, since the one that sent them never sends them again
    early: Vec<Early>,
}

struct Early {
    from: Sender,
    of: Of,
    rec: Vec<u8>,
    // when it was held (EARLY_FOR)
    at: u64,
}

// What an early record waits for, checked as far as it could be when held:
// a chain valid by its own keys, for its account; an access page the users
// Worker placed, for its record; an invite list whose signature checked, for
// its server and signer
#[derive(Clone)]
enum Of {
    Chain(Account),
    Invites { list: Invites, owner: Key, device: Key, rec: Rec },
    Access { id: Key, from: u64, rec: Rec },
    // signed by its device, for the chain that lists it
    NetKey { key: NetKey, rec: Rec },
}

impl Of {
    fn same(&self, other: &Of) -> bool {
        match (self, other) {
            (Of::Chain(a), Of::Chain(b)) => a.owner == b.owner,
            // by signer too: a list from a key nobody knows yet takes no room
            // from the owner's own
            (Of::Invites { list: a, device: x, .. }, Of::Invites { list: b, device: y, .. }) => a.thing == b.thing && x == y,
            (Of::Access { id: a, from: x, .. }, Of::Access { id: b, from: y, .. }) => a == b && x == y,
            (Of::NetKey { key: a, .. }, Of::NetKey { key: b, .. }) => (a.account, a.device) == (b.account, b.device),
            _ => false,
        }
    }
}

/// What a device's networks have, by all the facts
pub type Joins = Box<dyn Fn(&crate::records::Facts, Joining) -> bool + Send + Sync>;

/// What `Joins` is asked about
#[derive(Clone, Copy)]
pub enum Joining<'a> {
    /// a hosted thing
    Thing(&'a crate::records::Hosted),
    /// an organisation's own network
    Org(&'a Org),
}

/// What a node keeps: checked records only, on disk beside it.
pub struct Keeper {
    signers: Signers,
    // None for a key that is malformed or weak (small order): nothing it
    // would sign is taken
    controller: Option<VerifyingKey>,
    names: Option<VerifyingKey>,
    held: RwLock<Held>,
    // devices in the homes of the boxes this node goes by (home.rs): apart
    // from the records, which are passed on
    homes: Mutex<(crate::home::For, crate::home::Kept)>,
    homes_unread: std::sync::atomic::AtomicBool,
    file: Option<PathBuf>,
    saving: Mutex<()>,
    // what the disk keeps did not all read, and is not written over until it
    // does or is known to be damaged
    owed: std::sync::atomic::AtomicBool,
    // `join_only`
    joins: std::sync::OnceLock<Joins>,
    /// how many times what is held changed
    pub changes: std::sync::atomic::AtomicU64,
}

#[derive(Serialize, Deserialize, Default)]
struct OnDisk {
    // each record's JSON, as it travels
    records: Vec<String>,
    // the placements' high-water marks: "owner/name" -> count
    #[serde(default)]
    marks: BTreeMap<String, u64>,
    // the invite lists' high-water marks: thing -> version
    #[serde(default)]
    invite_marks: BTreeMap<String, u64>,
    // a hash of the rest; none in a file of an earlier release, which passes
    // over it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sum: Option<String>,
}

impl OnDisk {
    fn hash(&mut self) -> String {
        use sha2::Digest;
        self.sum = None;
        hex::encode(sha2::Sha256::digest(serde_json::to_vec(self).unwrap_or_default()))
    }

    // none if it is damaged
    fn read(b: &[u8]) -> Option<OnDisk> {
        let mut d = serde_json::from_slice::<OnDisk>(b).ok()?;
        let said = d.sum.take();
        (said.is_none() || said == Some(d.hash())).then_some(d)
    }
}

// the marks alone, kept twice beside the records: an older signed record is
// told from a new one by them, and nobody can give them again
type KeptMarks = (BTreeMap<String, u64>, BTreeMap<String, u64>);

fn marks_file(records: &std::path::Path) -> PathBuf {
    records.with_extension("marks")
}

// the network keys' marks: "account/device" -> number
type KeptNetMarks = BTreeMap<String, u64>;

fn net_marks_file(records: &std::path::Path) -> PathBuf {
    records.with_extension("netkeys")
}

// a signer's key, unless malformed or of small order (`is_weak`): such a key
// would let signatures nobody made verify
fn strong(k: &Key) -> Option<VerifyingKey> {
    VerifyingKey::from_bytes(k).ok().filter(|v| !v.is_weak())
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// Holds an early record from `from`, within MOST_EARLY and its bytes: a
// newer one from the same sender for the same thing replaces its own; a
// sender at its share drops its own oldest; a thing with its copies, or all
// held full, holds nothing more. False when it is not held.
fn hold(early: &mut Vec<Early>, from: Sender, of: Of, rec: &[u8], now: u64) -> bool {
    let bytes = |e: &[Early]| e.iter().map(|x| x.rec.len()).sum::<usize>();
    let mine = |e: &[Early]| e.iter().filter(|x| x.from == from).map(|x| x.rec.len()).sum::<usize>();
    // each sender's own copy: one sender cannot stand in for another's and
    // then push its own out
    if early.iter().any(|e| e.from == from && e.rec == rec) {
        return true;
    }
    if rec.len() > MOST_EARLY_BYTES_PER_SENDER {
        return false;
    }
    if let Some(at) = early.iter().position(|e| e.from == from && e.of.same(&of)) {
        early.remove(at);
    } else if early.iter().filter(|e| e.of.same(&of)).count() >= MOST_EARLY_COPIES {
        return false;
    }
    // the sender's own oldest make room for it, never another's
    while early.iter().filter(|e| e.from == from).count() >= MOST_EARLY_PER_SENDER || mine(early) + rec.len() > MOST_EARLY_BYTES_PER_SENDER {
        let Some(oldest) = early.iter().position(|e| e.from == from) else { break };
        early.remove(oldest);
    }
    if early.len() >= MOST_EARLY || bytes(early) + rec.len() > MOST_EARLY_BYTES {
        return false;
    }
    early.push(Early { from, of, rec: rec.to_vec(), at: now });
    true
}

impl Keeper {
    /// Keeps nothing yet; `file` is read (every record checked again) and
    /// written as records are taken.
    pub fn new(signers: Signers, file: Option<PathBuf>) -> Keeper {
        Keeper::open(signers, file, now())
    }

    /// The same, with the records on disk checked at `at`.
    pub fn open(signers: Signers, file: Option<PathBuf>, at: u64) -> Keeper {
        let k = Keeper {
            controller: strong(&signers.controller),
            joins: Default::default(),
            names: strong(&signers.names),
            held: RwLock::new(Held {
                log: Log {
                    records: vec![],
                    st: State::new(signers.owner),
                    head: [0; 32],
                    signed: None,
                    want: None,
                    pending: vec![],
                    pst: State::new(signers.owner),
                    phead: [0; 32],
                    forked: None,
                },
                chains: BTreeMap::new(),
                access: BTreeMap::new(),
                unread: BTreeSet::new(),
                guests: None,
                invites: BTreeMap::new(),
                invite_marks: Marks::default(),
                placements: BTreeMap::new(),
                marks: Marks::default(),
                net_keys: BTreeMap::new(),
                net_marks: Marks::default(),
                early: Vec::new(),
            }),
            homes: Default::default(),
            homes_unread: Default::default(),
            signers,
            file: None,
            saving: Mutex::new(()),
            owed: Default::default(),
            changes: Default::default(),
        };
        let Some(path) = file else { return k };
        let k = Keeper { file: Some(path), ..k };
        k.read_homes();
        if let Err(e) = k.take_kept(at) {
            // every record comes again, signed, from the boxes; what cannot
            // is left as it is until it reads (`save`)
            eprintln!("network: kept records not read: {e}");
            k.owed.store(true, SeqCst);
        }
        k
    }

    /// The same, but an error when anything kept is damaged, unread or half
    /// written, though older records would do: for a service with nobody
    /// there, to which an older chain could bring back a removed device.
    /// Nothing is changed on the disk then
    pub fn open_whole(signers: Signers, file: PathBuf, at: u64) -> std::io::Result<Keeper> {
        let damaged = || std::io::Error::from(std::io::ErrorKind::InvalidData);
        let last = {
            let mut n = file.clone().into_os_string();
            n.push(".last");
            PathBuf::from(n)
        };
        match kept::read(&file)? {
            Some(b) => drop(OnDisk::read(&b).filter(|_| serde_json::from_slice::<OnDisk>(&b).is_ok_and(|d| d.sum.is_some())).ok_or_else(damaged)?),
            None if last.exists() => return Err(damaged()),
            None => {}
        }
        let k = Keeper::open(signers, Some(file), at);
        if k.owed.load(SeqCst) { Err(damaged()) } else { Ok(k) }
    }

    // What the disk keeps, now or later than others came. The marks first:
    // they are joined to those held and never taken out, so each record, from
    // the disk as from anybody, is judged by the highest number seen
    // (marks.rs). Then the records, each checked again. All that reads is
    // taken, whatever does not
    fn take_kept(&self, at: u64) -> std::io::Result<()> {
        let Some(path) = &self.file else { return Ok(()) };
        let records = kept::read_or_last(path, OnDisk::read);
        let marks = kept::read_twice(&marks_file(path), |b| serde_json::from_slice::<KeptMarks>(b).ok());
        self.join_marks(marks.as_ref().ok().cloned().flatten().unwrap_or_default());
        let net_marks = kept::read_twice(&net_marks_file(path), |b| serde_json::from_slice::<KeptNetMarks>(b).ok());
        self.join_net_marks(net_marks.as_ref().ok().cloned().flatten().unwrap_or_default());
        self.changes.fetch_add(1, SeqCst);
        let held = match records {
            Ok(Some((d, last))) => {
                if last {
                    eprintln!("network: the kept records are damaged; those before their last change stand");
                }
                self.join_marks((d.marks, d.invite_marks));
                self.check_in(&d.records.into_iter().map(String::into_bytes).collect::<Vec<_>>(), at, LOCAL);
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(e) => {
                // damaged, and nothing before it: each record proves itself,
                // so those that do are taken; the marks in it do not
                let bytes = if e.kind() == std::io::ErrorKind::InvalidData { kept::read(path).ok().flatten() } else { None };
                if let Some(d) = bytes.and_then(|b| serde_json::from_slice::<OnDisk>(&b).ok()) {
                    self.check_in(&d.records.into_iter().map(String::into_bytes).collect::<Vec<_>>(), at, LOCAL);
                }
                Err(e)
            }
        };
        held.and(marks.map(|_| ())).and(net_marks.map(|_| ()))
    }

    fn join_net_marks(&self, marks: KeptNetMarks) {
        let mut h = self.held.write().unwrap_or_else(|e| e.into_inner());
        h.net_marks.join(marks.into_iter().filter_map(|(k, n)| k.split_once('/').and_then(|(a, d)| Some(((unhex(a)?, unhex(d)?), n)))));
        let Held { net_marks, net_keys, .. } = &mut *h;
        net_keys.retain(|k, (n, _)| !net_marks.outdates(k, n.number));
    }

    fn join_marks(&self, (marks, invites): KeptMarks) {
        let mut h = self.held.write().unwrap_or_else(|e| e.into_inner());
        let named = marks.into_iter().filter_map(|(k, n)| k.split_once('/').map(|(o, name)| ((o.to_string(), name.to_string()), n)));
        h.marks.join(named);
        h.invite_marks.join(invites);
        let Held { marks, invite_marks, placements, invites, .. } = &mut *h;
        placements.retain(|k, (p, _)| !marks.outdates(k, p.seq));
        invites.retain(|t, (list, _)| !invite_marks.outdates(t, list.version));
    }

    /// How many early records wait (`MOST_EARLY` at most).
    pub fn early_held(&self) -> usize {
        self.held().early.len()
    }

    /// How many early records from `from` wait.
    pub fn early_held_from(&self, from: &Sender) -> usize {
        self.held().early.iter().filter(|e| e.from == *from).count()
    }


    fn held(&self) -> std::sync::RwLockReadGuard<'_, Held> {
        self.held.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes what came: each record checked, kept when it is newer. Returns
    /// the ones kept (as they came), and why each other was refused.
    pub fn take(&self, recs: &[Vec<u8>], now: u64) -> (Vec<Vec<u8>>, Vec<Refused>) {
        let (kept, refused, _) = self.take_from(recs, now, LOCAL);
        (kept, refused)
    }

    /// The same, from `from`: an early record is held for it (MOST_EARLY).
    /// The last is whether one came early that is not held (a log or access
    /// page past what is held, or no room): its sender is to be asked for
    /// everything again.
    pub fn take_from(&self, recs: &[Vec<u8>], now: u64, from: Sender) -> (Vec<Vec<u8>>, Vec<Refused>, bool) {
        let (out, changed) = self.check_in(recs, now, from);
        if changed {
            // on the disk before anybody is told to act on it, so that a
            // restart brings back nothing it undid
            self.save();
            self.changes.fetch_add(1, SeqCst);
        }
        out
    }

    #[allow(clippy::type_complexity)]
    fn check_in(&self, recs: &[Vec<u8>], now: u64, from: Sender) -> ((Vec<Vec<u8>>, Vec<Refused>, bool), bool) {
        let mut parsed: Vec<(usize, Option<Rec>)> = recs.iter().map(|b| Rec::decode(b)).enumerate().collect();
        parsed.sort_by_key(|(i, r)| (r.as_ref().map(|r| r.rank()).unwrap_or(9), *i));
        let mut kept = vec![];
        let mut refused = vec![];
        let mut again = false;
        let (mut log_moved, mut placed, mut chained, mut accessed) = (false, false, false, false);
        let (evicted, stopped);
        {
            let mut h = self.held.write().unwrap_or_else(|e| e.into_inner());
            let unread = h.unread.len();
            for (i, r) in parsed {
                let Some(r) = r else {
                    refused.push(Refused::Malformed);
                    continue;
                };
                // what an early record may wait for: a head or a log page can
                // count an account, a placement can place a server, a chain or
                // an access record can say who may sign its invite list
                let chains = matches!(r, Rec::Chain { .. });
                let accesses = matches!(r, Rec::Access { .. });
                let moves = matches!(r, Rec::Head { .. } | Rec::Log { .. });
                let places = matches!(r, Rec::Placement(_));
                let mut of = None;
                match self.one(&mut h, r, now, &mut of) {
                    Ok(()) => {
                        kept.push(recs[i].clone());
                        log_moved |= moves;
                        placed |= places;
                        chained |= chains;
                        accessed |= accesses;
                    }
                    Err(Refused::Early) => {
                        refused.push(Refused::Early);
                        // only what was checked as far as it can be before
                        // what it needs: anything else is asked again
                        if !of.is_some_and(|of| hold(&mut h.early, from, of, &recs[i], now)) {
                            again = true;
                        }
                    }
                    Err(e) => refused.push(e),
                }
            }
            // what waited for what this batch kept, looked up by what it is
            // for and never checked again; nothing else is looked at
            h.early.retain(|e| now.saturating_sub(e.at) < EARLY_FOR);
            if log_moved || placed || chained || accessed {
                let counted: BTreeSet<Key> = if log_moved { h.log.st.signin.accounts.iter().map(|w| w.storage).collect() } else { BTreeSet::new() };
                // chains, then access records, then the lists they let in
                for turn in 0..3 {
                    let ready: Vec<usize> = (0..h.early.len())
                        .filter(|&i| match &h.early[i].of {
                            Of::Chain(a) => turn == 0 && counted.contains(&a.owner),
                            Of::Access { .. } => turn == 1 && log_moved,
                            Of::Invites { list, .. } => turn == 2 && placed_server(&h, &list.thing, now),
                            Of::NetKey { key, .. } => turn == 1 && listed(&h, &key.account, &key.device),
                        })
                        .collect();
                    for i in ready.into_iter().rev() {
                        let e = h.early.remove(i);
                        let r = match e.of.clone() {
                            Of::Chain(a) => self.keep_chain(&mut h, a),
                            Of::Access { rec, .. } => self.one(&mut h, rec, now, &mut None),
                            Of::Invites { list, owner, device, rec } => self.keep_invites(&mut h, list, owner, device, rec, now),
                            Of::NetKey { rec, .. } => self.one(&mut h, rec, now, &mut None),
                        };
                        match r {
                            // another sender's copy of what is kept now goes out once
                            Ok(()) if !kept.contains(&e.rec) => kept.push(e.rec),
                            Ok(()) => {}
                            Err(Refused::Early) => h.early.push(e),
                            Err(_) => {}
                        }
                    }
                }
            }
            // a removed member's numbers go: the log names them removed for
            // good, and from then on no list they signed is taken and no
            // placement of theirs gives anything, whatever its number
            if log_moved {
                let Held { log, marks, invite_marks, net_marks, .. } = &mut *h;
                for k in &log.st.names.removed {
                    net_marks.forget(&(*k, [0; 32]), |(a, _)| a == k);
                    let (owner, first) = (hex::encode(k), commonty_accounts_guests::game_thing(k, ""));
                    marks.forget(&(owner.clone(), String::new()), |(o, _)| *o == owner);
                    invite_marks.forget(&first, |t| t.starts_with(&first));
                }
            }
            // a list whose server is no longer placed (a tombstone, run out) goes
            stopped = h.unread.len() > unread;
            let before = h.invites.len();
            let gone: Vec<String> = h.invites.keys().filter(|t| !placed_server(&h, t, now)).cloned().collect();
            for t in gone {
                h.invites.remove(&t);
            }
            // a network key goes with its device's place in the chain, and
            // at its end
            let over: Vec<(Key, Key)> =
                h.net_keys.iter().filter(|(k, (n, _))| n.until <= now || ((chained || log_moved) && !listed(&h, &k.0, &k.1))).map(|(k, _)| *k).collect();
            for k in &over {
                h.net_keys.remove(k);
            }
            evicted = h.invites.len() != before || !over.is_empty();
        }
        let changed = !kept.is_empty() || evicted || stopped;
        ((kept, refused, again), changed)
    }

    // An account chain valid by its own keys: kept when the log counts its
    // account at the root the chain has, early before
    fn keep_chain(&self, h: &mut Held, a: Account) -> Result<(), Refused> {
        // only an account the log holds, at the root it holds
        let Some(w) = h.log.st.signin.accounts.iter().find(|w| w.storage == a.owner) else {
            return Err(Refused::Early);
        };
        if a.root() != w.root {
            // handed over from the root the log holds: the recovery key was
            // replaced and the log here is behind. Kept once it says so
            let ahead = (0..a.links.len()).any(|i| a.root_at(i) == w.root);
            return Err(if ahead { Refused::Early } else { Refused::Forged });
        }
        match h.chains.get(&a.owner) {
            // the chain held already is nothing new: kept, it would be
            // passed on again, and back, without end
            Some(held) if held.head() == a.head() || !a.replaces_valid(held) => Err(Refused::Stale),
            Some(_) => {
                h.chains.insert(a.owner, a);
                Ok(())
            }
            None if h.chains.len() >= MOST_CHAINS => Err(Refused::Stale),
            None => {
                h.chains.insert(a.owner, a);
                Ok(())
            }
        }
    }

    // An invite list whose signature checked: kept when its signer speaks for
    // the owner and the server is placed, early before the placement
    fn keep_invites(&self, h: &mut Held, list: Invites, owner: Key, device: Key, rec: Rec, now: u64) -> Result<(), Refused> {
        // signed by a device the owner's newest chain lists, or one of an
        // account that manages the owning organisation
        if !self.speaks_for(h, &owner, &device) {
            // forged only when what is held can say so: otherwise the chain
            // or the access record that lets the signer in is still to come
            return Err(if judged(h, &owner, &device) { Refused::Forged } else { Refused::Early });
        }
        // only for a game server the controller has placed now: a list for
        // anything else waits for its placement
        if !placed_server(h, &list.thing, now) {
            return Err(Refused::Early);
        }
        if !h.invite_marks.passes(&list.thing, list.version, h.invites.get(&list.thing).map(|(l, _)| (l.version, false))) {
            return Err(Refused::Stale);
        }
        let first = commonty_accounts_guests::game_thing(&owner, "");
        if !h.invite_marks.room(&list.thing, &first, |t| t.starts_with(&first), MOST_NAMES_PER_OWNER) {
            return Err(Refused::Stale);
        }
        match h.invites.get(&list.thing) {
            Some((held, _)) if held.version >= list.version => return Err(Refused::Stale),
            // each owner's servers have their own room: one owner filling
            // theirs keeps nobody else's out
            None if h.invites.keys().filter(|t| commonty_accounts_guests::thing_owner(t) == Some(owner)).count() >= MOST_LISTS_PER_OWNER => {
                return Err(Refused::Stale)
            }
            _ => {}
        }
        h.invite_marks.raise(list.thing.clone(), list.version);
        h.invites.insert(list.thing.clone(), (list, rec));
        Ok(())
    }

    // A network key whose signatures checked: kept when the account's newest
    // chain lists its device, early before
    fn keep_net_key(&self, h: &mut Held, n: NetKey, rec: Rec) -> Result<(), Refused> {
        let of = (n.account, n.device);
        if !h.net_marks.passes(&of, n.number, h.net_keys.get(&of).map(|(held, _)| (held.number, false))) {
            return Err(Refused::Stale);
        }
        if !listed(h, &n.account, &n.device) {
            return Err(Refused::Early);
        }
        // a key with any other place here is not one for the networks alone
        if let Some(k) = &n.key {
            let known = h.chains.values().any(|a| a.root() == k.0 || a.member(&k.0).is_some())
                || h.placements.values().any(|(p, _)| p.carrier == k.hex())
                || h.net_keys.iter().any(|((_, d), (held, _))| *d != n.device && held.key == n.key);
            if known {
                return Err(Refused::Forged);
            }
        }
        if !h.net_marks.room(&of, &(n.account, [0; 32]), |(a, _)| *a == n.account, MOST_NAMES_PER_OWNER) {
            return Err(Refused::Stale);
        }
        h.net_marks.raise(of, n.number);
        h.net_keys.insert(of, (n, rec));
        Ok(())
    }

    // One record checked and kept. An early chain or invite list says what it
    // waits for in `of`, checked as far as it could be
    fn one(&self, h: &mut Held, r: Rec, now: u64, of: &mut Option<Of>) -> Result<(), Refused> {
        match r {
            Rec::Head { head } => {
                let Some(names) = &self.names else { return Err(Refused::Stale) };
                if !head.valid(&self.signers.owner, &names.to_bytes()) {
                    return Err(Refused::Forged);
                }
                let l = &mut h.log;
                if l.forked.is_some() {
                    return Err(Refused::Forged);
                }
                if head.parts(&l.records) || [&l.signed, &l.want].into_iter().flatten().any(|s| heads_part(s, &head)) {
                    l.forked = Some(format!("the users service signed two heads at record {}", head.count));
                    return Err(Refused::Forged);
                }
                if head.on(&l.records) {
                    if l.signed.as_ref().is_some_and(|s| s.count >= head.count) {
                        return Err(Refused::Stale);
                    }
                    l.signed = Some(head);
                    return Ok(());
                }
                if l.want.as_ref().is_some_and(|w| w.count >= head.count) {
                    return Err(Refused::Stale);
                }
                l.want = Some(head);
                self.commit(l);
                Ok(())
            }
            Rec::Log { from, records } => {
                if records.is_empty() || records.len() > PAGE {
                    return Err(Refused::Malformed);
                }
                if h.log.forked.is_some() {
                    return Err(Refused::Forged);
                }
                let have = h.log.records.len() as u64;
                if from > have + h.log.pending.len() as u64 {
                    return Err(Refused::Early);
                }
                let end = from + records.len() as u64;
                // what overlaps the checked log must be it, byte for byte
                let overlap = (have.min(end).saturating_sub(from)) as usize;
                if records[..overlap] != h.log.records[from as usize..from as usize + overlap] {
                    return Err(Refused::Forged);
                }
                if end <= have {
                    return Err(Refused::Stale);
                }
                let new = &records[overlap..];
                if self.names.is_none() {
                    // no names key to order by: each record taken as it checks
                    let mut st = h.log.st.clone();
                    let mut head = h.log.head;
                    check_more(self.signers.owner, &self.signers.admins, &mut st, &mut head, have, new).map_err(|_| Refused::Forged)?;
                    h.log.records.extend_from_slice(new);
                    h.log.st = st;
                    h.log.head = head;
                    return Ok(());
                }
                // past the checked log: waiting for a signed head to reach.
                // Another record where one waits replaces it and what follows
                // (whichever reaches the head is taken); a copy is sent again
                let l = &mut h.log;
                let at = (from.max(have) - have) as usize;
                if l.pending.len() >= at + new.len() && l.pending[at..at + new.len()] == *new {
                    return Err(Refused::Stale);
                }
                if at + new.len() > MOST_PENDING {
                    return Err(Refused::Early);
                }
                // checked on from the records before it: those waiting, or
                // the log when it replaces some
                let (mut st, mut head) = if at == l.pending.len() {
                    (l.pst.clone(), l.phead)
                } else {
                    let (mut st, mut head) = (l.st.clone(), l.head);
                    check_more(self.signers.owner, &self.signers.admins, &mut st, &mut head, have, &l.pending[..at]).map_err(|_| Refused::Forged)?;
                    (st, head)
                };
                check_more(self.signers.owner, &self.signers.admins, &mut st, &mut head, have + at as u64, new).map_err(|_| Refused::Forged)?;
                l.pending.truncate(at);
                l.pending.extend_from_slice(new);
                l.pst = st;
                l.phead = head;
                self.commit(l);
                Ok(())
            }
            Rec::Chain { chain } => {
                let b = base64::engine::general_purpose::STANDARD.decode(chain).map_err(|_| Refused::Malformed)?;
                let a = Account::decode(&b).map_err(|_| Refused::Malformed)?;
                if !a.valid() {
                    return Err(Refused::Forged);
                }
                let r = self.keep_chain(h, a.clone());
                if r == Err(Refused::Early) {
                    *of = Some(Of::Chain(a));
                }
                r
            }
            Rec::Access { id, from, changes } => {
                let id = unhex(&id).ok_or(Refused::Malformed)?;
                if changes.is_empty() || changes.len() > PAGE {
                    return Err(Refused::Malformed);
                }
                let names = self.names.ok_or(Refused::Forged)?;
                let mut c = match h.access.get(&id) {
                    Some(c) => c.clone(),
                    None if h.access.len() >= MOST_RECORDS => return Err(Refused::Stale),
                    None => Checker::new(&self.signers.owner, None, &id).attested_by(Some(names.to_bytes())),
                };
                let have = c.changes.len() as u64;
                if from > have {
                    return Err(Refused::Early);
                }
                let end = from + changes.len() as u64;
                let overlap = (have.min(end) - from) as usize;
                let same = changes[..overlap]
                    .iter()
                    .zip(&c.changes[from as usize..])
                    .all(|(a, b)| serde_json::to_value(a).ok() == serde_json::to_value(b).ok());
                if !same {
                    return Err(Refused::Forged);
                }
                if end <= have {
                    return Err(Refused::Stale);
                }
                let log_len = h.log.records.len() as u64;
                if changes[overlap..].iter().any(|s| s.names_at > log_len) {
                    // held only as the Worker's own: each change placed by it,
                    // one after another
                    let mut prev = [0u8; 32];
                    if let Some(last) = from.checked_sub(1).and_then(|i| c.changes.get(i as usize)) {
                        hex::decode_to_slice(&last.hash, &mut prev).map_err(|_| Refused::Forged)?;
                    }
                    for (i, s) in changes.iter().enumerate() {
                        if s.change.index != from + i as u64 || !placed_by(&self.signers.owner, &id, &prev, s, &names.to_bytes()) {
                            return Err(Refused::Forged);
                        }
                        hex::decode_to_slice(&s.hash, &mut prev).map_err(|_| Refused::Forged)?;
                    }
                    *of = Some(Of::Access { id, from, rec: Rec::Access { id: hex::encode(id), from, changes } });
                    return Err(Refused::Early);
                }
                for s in &changes[overlap..] {
                    if c.feed(&h.log.records, s, now).is_err() {
                        // not where only this machine's clock is behind
                        if s.change.at <= now.saturating_add(AT_SLACK) && c.placed_next(s) {
                            h.unread.insert(id);
                        }
                        return Err(Refused::Forged);
                    }
                }
                h.access.insert(id, c);
                h.unread.remove(&id);
                Ok(())
            }
            Rec::Guests { body, sig } => {
                let names = self.names.ok_or(Refused::Forged)?;
                let mut s = [0u8; 64];
                hex::decode_to_slice(&sig, &mut s).map_err(|_| Refused::Malformed)?;
                let mut m = GUESTS.to_vec();
                m.extend_from_slice(body.as_bytes());
                names.verify_strict(&m, &Signature::from_bytes(&s)).map_err(|_| Refused::Forged)?;
                let ledger: Ledger = serde_json::from_str(&body).map_err(|_| Refused::Malformed)?;
                let g = ledger.guests().ok_or(Refused::Malformed)?;
                if h.guests.as_ref().is_some_and(|(l, _, _)| l.version >= ledger.version) {
                    return Err(Refused::Stale);
                }
                h.guests = Some((ledger, g, Rec::Guests { body, sig }));
                Ok(())
            }
            Rec::Invites { body, by, sig } => {
                let device = unhex(&by).ok_or(Refused::Malformed)?;
                let mut s = [0u8; 64];
                hex::decode_to_slice(&sig, &mut s).map_err(|_| Refused::Malformed)?;
                let vk = strong(&device).ok_or(Refused::Forged)?;
                let mut m = INVITES.to_vec();
                m.extend_from_slice(body.as_bytes());
                vk.verify_strict(&m, &Signature::from_bytes(&s)).map_err(|_| Refused::Forged)?;
                let list: Invites = serde_json::from_str(&body).map_err(|_| Refused::Malformed)?;
                if list.managers.len() + list.invited.len() > MOST_INVITED || list.server().is_none() {
                    return Err(Refused::Malformed);
                }
                let owner = commonty_accounts_guests::thing_owner(&list.thing).ok_or(Refused::Malformed)?;
                let rec = Rec::Invites { body, by, sig };
                let r = self.keep_invites(h, list.clone(), owner, device, rec.clone(), now);
                if r == Err(Refused::Early) {
                    *of = Some(Of::Invites { list, owner, device, rec });
                }
                r
            }
            Rec::NetKey { body, sig, own } => {
                let key = netkey::check(&body, &sig, own.as_deref(), now)?;
                let rec = Rec::NetKey { body, sig, own };
                let r = self.keep_net_key(h, key.clone(), rec.clone());
                if r == Err(Refused::Early) {
                    *of = Some(Of::NetKey { key, rec });
                }
                r
            }
            Rec::Placement(s) => {
                // the controller's, and not run out
                let controller = self.controller.as_ref().ok_or(Refused::Forged)?;
                let p = book::verify(controller, &s, now).ok_or(Refused::Forged)?;
                let k = (p.owner.clone(), p.name.clone());
                // the controller's count orders them: a move or a tombstone
                // replaces what came before, however long that was to last.
                // The same count is the same decision said again: taken
                // only when it lasts longer than the one held
                if !h.marks.passes(&k, p.seq, h.placements.get(&k).map(|(held, _)| (held.seq, held.until < p.until))) {
                    return Err(Refused::Stale);
                }
                if !h.marks.room(&k, &(p.owner.clone(), String::new()), |(o, _)| *o == p.owner, MOST_NAMES_PER_OWNER) {
                    return Err(Refused::Stale);
                }
                h.marks.raise(k.clone(), p.seq);
                h.placements.insert(k, (p, s));
                Ok(())
            }
        }
    }

    // whether a device speaks for an invite list's owner: a live person whose
    // newest chain (at the log's root) lists it, or, for an organisation, a
    // live member whose rung there is Manage
    fn speaks_for(&self, h: &Held, owner: &Key, device: &Key) -> bool {
        let lists = |account: &Key| listed(h, account, device);
        if lists(owner) {
            return true;
        }
        counted(h).filter(|ch| &ch.create.whose == owner && !ch.access.closed).any(|ch| {
            !log::is_removed(&h.log.st.names, owner)
                && h.log.st.signin.accounts.iter().any(|w| {
                    access::allows(&ch.access, &w.account, &access::Where::Everything, access::Rung::Manage) && lists(&w.account)
                })
        })
    }

    // the records waiting, taken when they reach the head wanted: checked on
    // from the log, the last at the head's hash and time
    fn commit(&self, l: &mut Log) {
        let Some(want) = l.want.clone() else { return };
        let have = l.records.len();
        let Some(n) = (want.count as usize).checked_sub(have) else { return };
        if n == 0 || l.pending.len() < n {
            return;
        }
        let new = &l.pending[..n];
        if !new.last().is_some_and(|r| r.hash == want.hash && r.at == want.at) {
            // what waits does not reach the head: not the Worker's
            l.pending.clear();
            l.pst = l.st.clone();
            l.phead = l.head;
            return;
        }
        let mut st = l.st.clone();
        let mut head = l.head;
        if check_more(self.signers.owner, &self.signers.admins, &mut st, &mut head, have as u64, new).is_err() {
            l.pending.clear();
            l.pst = l.st.clone();
            l.phead = l.head;
            return;
        }
        l.records.extend_from_slice(new);
        l.pending.drain(..n);
        l.st = st;
        l.head = head;
        l.signed = l.want.take();
        if l.pending.is_empty() {
            l.pst = l.st.clone();
            l.phead = l.head;
        }
    }

    /// The newest head the Worker signed that the log held reaches.
    pub fn signed_head(&self) -> Option<SignedHead> {
        self.held().log.signed.clone()
    }

    /// Proof the users Worker signed two histories, in words.
    pub fn forked(&self) -> Option<String> {
        self.held().log.forked.clone()
    }

    /// The log held from `from` on, and the signed head it reaches.
    pub fn log_after(&self, from: u64) -> Option<(Vec<Record>, SignedHead)> {
        let h = self.held();
        let s = h.log.signed.clone()?;
        Some((h.log.records.get(from as usize..).unwrap_or_default().to_vec(), s))
    }

    fn save(&self) {
        let Some(path) = &self.file else { return };
        let _g = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = self.write_files(path) {
            eprintln!("network: records not kept: {e}");
        }
    }

    fn write_files(&self, path: &std::path::Path) -> std::io::Result<()> {
        if self.owed.load(SeqCst) {
            match self.take_kept(now()) {
                // damaged past help: kept beside, and begun anew from what
                // the boxes sent
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                    if let Some(b) = kept::read(path)? {
                        kept::set_aside(path, &b)?;
                    }
                    kept::give_up_damaged(&marks_file(path), |b| serde_json::from_slice::<KeptMarks>(b).ok())?;
                    kept::give_up_damaged(&net_marks_file(path), |b| serde_json::from_slice::<KeptNetMarks>(b).ok())?;
                }
                other => other?,
            }
            self.owed.store(false, SeqCst);
        }
        let (marks, invite_marks): KeptMarks = {
            let h = self.held();
            (h.marks.iter().map(|((o, n), s)| (format!("{o}/{n}"), *s)).collect(), h.invite_marks.iter().map(|(t, v)| (t.clone(), *v)).collect())
        };
        // the marks first: a record is never on the disk without its mark
        let bytes = serde_json::to_vec(&(&marks, &invite_marks))?;
        let marks_at = marks_file(path);
        if kept::read_twice(&marks_at, |b| Some(b.to_vec()))?.as_ref() != Some(&bytes) {
            kept::write_twice(&marks_at, &bytes)?;
        }
        let net_marks: KeptNetMarks = self.held().net_marks.iter().map(|((a, d), n)| (format!("{}/{}", hex::encode(a), hex::encode(d)), *n)).collect();
        let (bytes, at) = (serde_json::to_vec(&net_marks)?, net_marks_file(path));
        let was = kept::read_twice(&at, |b| Some(b.to_vec()))?;
        if was.as_ref() != Some(&bytes) && (was.is_some() || !net_marks.is_empty()) {
            kept::write_twice(&at, &bytes)?;
        }
        let mut d = OnDisk { records: self.all().into_iter().filter_map(|r| String::from_utf8(r).ok()).collect(), marks, invite_marks, sum: None };
        d.sum = Some(d.hash());
        kept::write_keeping_last(path, &serde_json::to_vec(&d)?)
    }

    /// Everything held, as records again: what a box sends another box, in
    /// the order a keeper takes them.
    pub fn all(&self) -> Vec<Vec<u8>> {
        let h = self.held();
        let mut out = log_pages(&h.log.records);
        out.extend(h.log.signed.iter().map(|head| Rec::Head { head: head.clone() }.encode()));
        out.extend(h.chains.values().map(chain_rec));
        for (id, c) in &h.access {
            out.extend(access_pages(id, &c.changes));
        }
        if let Some((_, _, r)) = &h.guests {
            out.push(r.encode());
        }
        // placements first: a list stands only for a server placed
        out.extend(h.placements.values().map(|(_, s)| Rec::Placement(s.clone()).encode()));
        out.extend(h.invites.values().map(|(_, r)| r.encode()));
        out.extend(h.net_keys.values().map(|(_, r)| r.encode()));
        out
    }

    /// The accounts whose newest chain (at the log's root) lists this device.
    pub fn accounts_of(&self, device: &Key) -> Vec<Key> {
        accounts_in(&self.held(), device)
    }

    /// The live account whose storage space this is, as the log says
    pub fn account_at(&self, space: &Key) -> Option<Key> {
        let h = self.held();
        h.log.st.signin.accounts.iter().find(|w| w.storage == *space).map(|w| w.account).filter(|k| live(&h.log.st.names, k))
    }

    /// Whether the guests ledger held grants `thing` to a guest whose newest
    /// chain (at the log's root) lists `device`, the grant made by a member
    /// the log still holds: what a relay asks of a guest's key. None while
    /// no ledger is held.
    pub fn guest_reaches(&self, device: &Key, thing: &str) -> Option<bool> {
        let h = self.held();
        let (_, g, _) = h.guests.as_ref()?;
        let names = &h.log.st.names;
        let kind = |k: &Key, guest: bool| {
            !log::is_removed(names, k)
                && log::account_of(&names.accounts, k).is_some_and(|i| if guest { log::is_guest_account(&names.accounts[i]) } else { log::is_person(&names.accounts[i]) })
        };
        let accounts = accounts_in(&h, device);
        Some(g.grants.iter().any(|x| x.thing == thing && accounts.contains(&x.guest) && kind(&x.guest, true) && kind(&x.by, false)))
    }

    /// What one device may be sent: nothing unless a live member's or
    /// guest's newest chain lists it; then the log (every member reads it), and of
    /// the rest only what makes up the networks its account is on: the chains
    /// of the people on them, the placements of what runs on them, the access
    /// records of the organisations it belongs to, the guests ledger when
    /// it is on a game server's network, and its account's network keys.
    pub fn for_device(&self, device: &Key, now: u64) -> Vec<Vec<u8>> {
        self.sent(&self.accounts_of(device), device, &crate::records::networks(&self.facts(now)), true)
    }

    /// The same for a network key, or for the device it belongs to, of the
    /// networks such a key is on alone: its owner's and people's game
    /// servers', nothing of an organisation.
    pub fn for_networks(&self, key: &Key, now: u64) -> Vec<Vec<u8>> {
        let mut f = self.facts(now);
        let (accounts, device) = match f.net_keys.iter().find(|(_, k)| k.0 == *key).map(|((_, d), _)| *d) {
            Some(d) => (f.net_keys.iter().filter(|(_, k)| k.0 == *key).map(|((a, _), _)| *a).collect(), d),
            None => (self.accounts_of(key), *key),
        };
        f.orgs.clear();
        self.sent(&accounts, &device, &crate::records::networks(&f), false)
    }

    /// The accounts a network key, or a device's own key, is on the networks
    /// for now
    pub fn accounts_on_networks(&self, key: &Key, now: u64) -> Vec<Key> {
        let by: Vec<Key> = self.held().net_keys.iter().filter(|(_, (n, _))| n.until > now && n.key.is_some_and(|k| k.0 == *key)).map(|((a, _), _)| *a).collect();
        if by.is_empty() {
            self.accounts_of(key)
        } else {
            by
        }
    }

    /// Whether a network key's record, checked, is one of the account whose
    /// storage space this is and no newer one is known: what a relay asks
    pub fn net_key_stands(&self, space: &Key, n: &NetKey) -> bool {
        if self.account_at(space) != Some(n.account) {
            return false;
        }
        let h = self.held();
        let of = (n.account, n.device);
        !h.net_marks.outdates(&of, n.number) && h.net_keys.get(&of).is_none_or(|(held, _)| held.number < n.number || held == n)
    }

    /// A device's network key record held, and what it says
    pub fn net_key_of(&self, account: &Key, device: &Key) -> Option<(NetKey, Rec)> {
        self.held().net_keys.get(&(*account, *device)).cloned()
    }

    /// What a device's own keeper took of its own while its clock ran ahead,
    /// put away once the clock is right: it would else refuse what the device
    /// signs from now on, for as long. Of itself alone; whether anything was
    pub fn right_the_clock(&self, account: &Key, device: &Key, now: u64) -> bool {
        let of = (*account, *device);
        let mut h = self.held.write().unwrap_or_else(|e| e.into_inner());
        if !h.net_marks.outdates(&of, now.saturating_add(crate::netkey::AHEAD)) {
            return false;
        }
        h.net_keys.remove(&of);
        h.net_marks.forget(&of, |k| *k == of)
    }

    /// Whether a device ever signed such a record, by its mark: one whose
    /// record has ended knows them still
    pub fn knows_net_keys(&self, account: &Key, device: &Key) -> bool {
        self.held().net_marks.iter().any(|(k, _)| *k == (*account, *device))
    }

    /// An account's newest chain, as its bytes
    pub fn chain_bytes(&self, account: &Key) -> Option<Vec<u8>> {
        let h = self.held();
        let w = &h.log.st.signin.accounts[signin::find(&h.log.st.signin, account)?];
        h.chains.get(&w.storage).map(|a| a.encode())
    }

    /// An account's newest chain, as a record
    pub fn chain_of(&self, account: &Key) -> Option<Vec<u8>> {
        let h = self.held();
        let w = &h.log.st.signin.accounts[signin::find(&h.log.st.signin, account)?];
        h.chains.get(&w.storage).map(chain_rec)
    }

    fn sent(&self, accounts: &[Key], device: &Key, nets: &[crate::rules::Network], orgs: bool) -> Vec<Vec<u8>> {
        let me = Some(NodeKey(*device));
        let mine: Vec<&crate::rules::Network> = nets.iter().filter(|n| n.nodes.iter().any(|x| x.device == me)).collect();
        if accounts.is_empty() {
            return vec![];
        }
        let h = self.held();
        let mut out = log_pages(&h.log.records);
        out.extend(h.log.signed.iter().map(|head| Rec::Head { head: head.clone() }.encode()));
        let devices: std::collections::HashSet<NodeKey> = mine.iter().flat_map(|n| n.nodes.iter().filter_map(|x| x.device)).collect();
        for (storage, a) in &h.chains {
            let ours = h.log.st.signin.accounts.iter().any(|w| &w.storage == storage && accounts.contains(&w.account));
            if ours || a.devices().iter().any(|d| devices.contains(&NodeKey(d.sign))) {
                out.push(chain_rec(a));
            }
        }
        // whose things this device hears of: its accounts and their organisations
        let mut owners: Vec<String> = accounts.iter().map(hex::encode).collect();
        for (id, c) in h.access.iter().filter(|_| orgs) {
            if let Ok(ch) = c.chain() {
                if accounts.iter().any(|k| access::belongs(&ch.access, k)) {
                    out.extend(access_pages(id, &c.changes));
                    owners.push(hex::encode(ch.create.whose));
                }
            }
        }
        let game = mine.iter().any(|n| n.kind == crate::rules::Kind::Game);
        let guest = accounts.iter().any(|k| log::account_of(&h.log.st.names.accounts, k).is_some_and(|i| log::is_guest_account(&h.log.st.names.accounts[i])));
        if let (true, Some((_, _, r))) = (game || guest, &h.guests) {
            out.push(r.encode());
        }
        for (p, s) in h.placements.values() {
            let on = mine.iter().any(|n| n.nodes.iter().any(|x| x.hosted && x.name == p.name && hex::encode(x.carrier.0) == p.carrier));
            // a tombstone of one of its own things, or its organisations':
            // what it held of that thing goes at once
            if on || (p.gone && owners.contains(&p.owner)) {
                out.push(Rec::Placement(s.clone()).encode());
            }
        }
        for (list, r) in h.invites.values() {
            if mine.iter().any(|n| n.kind == crate::rules::Kind::Game && n.id == crate::addr::NetId::of("game", list.thing.as_bytes())) {
                out.push(r.encode());
            }
        }
        // its own account's: nobody else's is of use to it
        out.extend(h.net_keys.iter().filter(|((a, _), _)| accounts.contains(a)).map(|(_, (_, r))| r.encode()));
        out
    }

    /// The facts the networks come from, as held now.
    pub fn facts(&self, now: u64) -> Facts {
        let placements: Vec<Signed> = self.held().placements.values().map(|(_, s)| s.clone()).collect();
        let mut f = match &self.controller {
            Some(c) => book::facts(self, c, &placements, now),
            None => book::facts(self, &strong(&ed25519_dalek::SigningKey::from_bytes(&[1; 32]).verifying_key().to_bytes()).expect("a strong key"), &[], now),
        };
        f.homes = self.home_lists().into_iter().map(|(by, l, _)| (by, l)).collect();
        f.net_keys = self.held().net_keys.iter().filter(|(_, (n, _))| n.until > now).filter_map(|(of, (n, _))| Some((*of, n.key?))).collect();
        f
    }

    fn homes(&self) -> std::sync::MutexGuard<'_, (crate::home::For, crate::home::Kept)> {
        self.homes.lock().unwrap_or_else(|e| e.into_inner())
    }

    // beside the records, in a file of their own. One damaged in both its
    // copies is begun anew: the owner's devices hold the list and give it
    // again. One that cannot be read now is left as it is and nothing is
    // taken until it reads: it holds the marks an older list is known by
    fn homes_file(&self) -> Option<PathBuf> {
        self.file.as_ref().map(|f| f.with_extension("homes"))
    }

    fn read_homes(&self) {
        let Some(f) = self.homes_file() else { return };
        let unread = match kept::read_or_last(&f, |b| serde_json::from_slice(b).ok()) {
            Ok(k) => {
                self.homes().1 = k.map(|(k, _)| k).unwrap_or_default();
                false
            }
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                let aside = kept::give_up_damaged_last(&f);
                eprintln!("network: the devices at home are damaged, begun anew: {aside:?}");
                aside.is_err()
            }
            Err(e) => {
                eprintln!("network: the devices at home are not read: {e}");
                true
            }
        };
        self.homes_unread.store(unread, SeqCst);
    }

    /// Whose lists of devices at home this node goes by from now on; one of
    /// anybody else's (a box that changed hands) is let go
    pub fn homes_for(&self, whose: crate::home::For) {
        let mut h = self.homes();
        if h.0 == whose {
            return;
        }
        h.0 = whose;
        self.changes.fetch_add(1, SeqCst);
    }

    /// The lists held that this node goes by: each with the device key that
    /// signed it and as it was signed
    pub fn home_lists(&self) -> Vec<(Key, crate::home::List, crate::home::Signed)> {
        let h = self.homes();
        h.1.lists.values().filter_map(|s| s.open().map(|(by, l)| (by, l, s.clone()))).filter(|(_, l, _)| h.0.takes(l)).collect()
    }

    /// Whether `device` speaks for `account` now: in its newest chain held
    pub fn lists(&self, account: &Key, device: &Key) -> bool {
        self.accounts_of(device).contains(account)
    }

    /// The highest version taken of a box's list
    pub fn home_mark(&self, on: &NodeKey) -> u64 {
        self.homes().1.marks.get(&on.hex()).copied().unwrap_or(0)
    }

    /// Takes a list of devices at home: signed by a device its account lists
    /// now, about a box this node goes by, newer than any taken before and
    /// not from past `now`
    pub fn take_home(&self, s: &crate::home::Signed, now: u64) -> Result<(), Refused> {
        if self.homes_unread.load(SeqCst) {
            self.read_homes();
            if self.homes_unread.load(SeqCst) {
                return Err(Refused::Early);
            }
        }
        let (by, list) = s.open().ok_or(Refused::Forged)?;
        let (account, on) = (list.account().ok_or(Refused::Malformed)?, list.on().ok_or(Refused::Malformed)?);
        if !live(&self.held().log.st.names, &account) || !self.devices(&account).iter().any(|(_, k)| k.0 == by) {
            return Err(Refused::Forged);
        }
        if list.version > now.saturating_add(crate::home::AHEAD) {
            return Err(Refused::Early);
        }
        let mut h = self.homes();
        if !h.0.takes(&list) {
            return Err(Refused::Forged);
        }
        if h.1.marks.get(&on.hex()).is_some_and(|m| *m >= list.version) {
            return Err(Refused::Stale);
        }
        let mut next = h.1.clone();
        next.marks.insert(on.hex(), list.version);
        next.lists.insert(on.hex(), s.clone());
        // on the disk before it counts: a switch turned off stays off
        if let Some(f) = self.homes_file() {
            let bytes = serde_json::to_vec(&next).map_err(|_| Refused::Malformed)?;
            if let Err(e) = kept::write_keeping_last(&f, &bytes) {
                eprintln!("network: the devices at home not kept: {e}");
                return Err(Refused::Early);
            }
        }
        h.1 = next;
        self.changes.fetch_add(1, SeqCst);
        Ok(())
    }

    /// The networks of the facts, without what `join_only` leaves out.
    pub fn networks(&self, now: u64) -> Vec<crate::rules::Network> {
        let mut f = self.facts(now);
        if let Some(joins) = self.joins.get() {
            let hosted = std::mem::take(&mut f.hosted);
            f.hosted = hosted.into_iter().filter(|h| joins(&f, Joining::Thing(h))).collect();
            // (the organisation stays a fact: its game servers are networks of their own)
            let out: BTreeSet<_> = f.orgs.iter().filter(|o| !joins(&f, Joining::Org(o))).map(|o| crate::addr::NetId::of("org", &o.key)).collect();
            return crate::records::networks(&f).into_iter().filter(|n| !out.contains(&n.id)).collect();
        }
        crate::records::networks(&f)
    }

    /// From now on `networks` has only the hosted things and organisations'
    /// networks `joins` says yes to (a member's device, privnet.rs); said once. A box has them all.
    pub fn join_only(&self, joins: Joins) {
        let _ = self.joins.set(joins);
        self.rule_changed();
    }

    /// What `join_only`'s rule says changed: the networks are made anew.
    pub fn rule_changed(&self) {
        self.changes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// How long the log held is, and how many records of each other kind.
    pub fn counts(&self) -> (usize, usize, usize, bool, usize) {
        let h = self.held();
        (h.log.records.len(), h.chains.len(), h.access.len(), h.guests.is_some(), h.placements.len())
    }

    /// The invite lists held.
    pub fn invite_lists(&self) -> usize {
        self.held().invites.len()
    }

    /// The log held, for a node that checks it elsewhere too.
    pub fn log(&self) -> Vec<Record> {
        self.held().log.records.clone()
    }
}

// whether what is held can say a device does not speak for an owner: the
// device is in a chain held, and for an organisation its access record is
// held too
fn judged(h: &Held, owner: &Key, device: &Key) -> bool {
    let listed = h.log.st.signin.accounts.iter().any(|w| h.chains.get(&w.storage).is_some_and(|a| a.root() == w.root && a.member(device).is_some()));
    let names = &h.log.st.names;
    let person = log::account_of(&names.accounts, owner).is_some_and(|i| log::is_person(&names.accounts[i]));
    listed && (person || counted(h).any(|c| &c.create.whose == owner))
}

// the access records that say who has what: every one read to its end
fn counted(h: &Held) -> impl Iterator<Item = Chain> + '_ {
    h.access.iter().filter(|(id, _)| !h.unread.contains(*id)).filter_map(|(_, c)| c.chain().ok())
}

// whether the controller's placement held for this game server stands now
fn placed_server(h: &Held, thing: &str, now: u64) -> bool {
    h.placements.values().any(|(p, _)| p.kind == "game-server" && p.thing == thing && !p.gone && p.until > now)
}

// a person or a guest the log holds now: not removed, not an organisation
fn accounts_in(h: &Held, device: &Key) -> Vec<Key> {
    h.log
        .st
        .signin
        .accounts
        .iter()
        .filter(|w| h.chains.get(&w.storage).is_some_and(|a| a.root() == w.root && a.member(device).is_some()))
        .map(|w| w.account)
        .filter(|k| live(&h.log.st.names, k))
        .collect()
}

fn live(names: &log::Names, k: &Key) -> bool {
    !log::is_removed(names, k) && log::account_of(&names.accounts, k).is_some_and(|i| log::is_person(&names.accounts[i]) || log::is_guest_account(&names.accounts[i]))
}

// whether the account is live and its newest chain (at the log's root) lists
// the device
fn listed(h: &Held, account: &Key, device: &Key) -> bool {
    live(&h.log.st.names, account)
        && signin::find(&h.log.st.signin, account).is_some_and(|i| {
            let w = &h.log.st.signin.accounts[i];
            h.chains.get(&w.storage).is_some_and(|a| a.root() == w.root && a.member(device).is_some())
        })
}

fn chain_rec(a: &Account) -> Vec<u8> {
    Rec::Chain { chain: base64::engine::general_purpose::STANDARD.encode(a.encode()) }.encode()
}

/// The users log as records, a page each.
pub fn log_pages(records: &[Record]) -> Vec<Vec<u8>> {
    records
        .chunks(PAGE)
        .enumerate()
        .map(|(i, c)| Rec::Log { from: (i * PAGE) as u64, records: c.to_vec() }.encode())
        .collect()
}

/// The users log as records, a page each, and the head the Worker signed
/// for it: what a keeper with the names key takes the log by.
pub fn log_records(records: &[Record], head: Option<SignedHead>) -> Vec<Vec<u8>> {
    let mut out = log_pages(records);
    out.extend(head.map(|head| Rec::Head { head }.encode()));
    out
}

/// An access record's changes as records, a page each.
pub fn access_pages(id: &Key, changes: &[Stored]) -> Vec<Vec<u8>> {
    changes
        .chunks(PAGE)
        .enumerate()
        .map(|(i, c)| Rec::Access { id: hex::encode(id), from: (i * PAGE) as u64, changes: c.to_vec() }.encode())
        .collect()
}

/// An account chain as a record.
pub fn chain_record(a: &Account) -> Vec<u8> {
    chain_rec(a)
}

impl commonty_accounts_worker::service::LogCopy for Keeper {
    fn log_after(&self, from: u64) -> Option<(Vec<Record>, SignedHead)> {
        Keeper::log_after(self, from)
    }
    fn forked(&self) -> bool {
        Keeper::forked(self).is_some()
    }
}

impl Records for Keeper {
    fn people(&self) -> Vec<(Key, String, bool)> {
        let h = self.held();
        let names = &h.log.st.names;
        names
            .accounts
            .iter()
            .filter(|a| !log::is_removed(names, &a.key))
            .filter_map(|a| {
                let name = String::from_utf8_lossy(a.name.bytes()).into_owned();
                if log::is_person(a) {
                    Some((a.key, name, false))
                } else if log::is_guest_account(a) {
                    Some((a.key, name, true))
                } else {
                    None
                }
            })
            .collect()
    }

    fn devices(&self, account: &Key) -> Vec<(String, NodeKey)> {
        let h = self.held();
        let Some(i) = signin::find(&h.log.st.signin, account) else { return vec![] };
        let w = &h.log.st.signin.accounts[i];
        match h.chains.get(&w.storage) {
            Some(a) if a.root() == w.root => a.devices().iter().map(|d| (d.name.clone(), NodeKey(d.sign))).collect(),
            _ => vec![],
        }
    }

    fn orgs(&self) -> Vec<Org> {
        let h = self.held();
        counted(&h)
            .filter(|ch| ch.create.kind != AccessKind::Personal)
            .filter_map(|ch| {
                let i = log::account_of(&h.log.st.names.accounts, &ch.create.whose)?;
                let a = &h.log.st.names.accounts[i];
                if log::is_removed(&h.log.st.names, &a.key) {
                    return None;
                }
                let log::Kind::Organisation(founder) = a.kind else { return None };
                Some(Org { key: ch.create.whose, founder, record: commonty_accounts_worker::orgs::record_id(&self.signers.owner, &ch.create.whose), name: String::from_utf8_lossy(a.name.bytes()).into_owned(), access: ch.access })
            })
            .collect()
    }

    fn servers(&self) -> Vec<Server> {
        let h = self.held();
        h.invites.values().filter(|(l, _)| placed_server(&h, &l.thing, now())).filter_map(|(l, _)| l.server()).collect()
    }

    fn guests(&self) -> Guests {
        self.held().guests.as_ref().map(|(_, g, _)| g.clone()).unwrap_or_default()
    }
}

/// The feed carries a keeper's records: a box's hub hands it what comes, and
/// asks it what each device may have.
impl commonty_feed::hub::Carry for Keeper {
    fn take(&self, recs: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        Keeper::take(self, &recs, now()).0
    }

    fn take_from(&self, recs: Vec<Vec<u8>>, from: &Key) -> (Vec<Vec<u8>>, bool) {
        let (kept, _, again) = Keeper::take_from(self, &recs, now(), *from);
        (kept, again)
    }

    fn all(&self) -> Vec<Vec<u8>> {
        Keeper::all(self)
    }

    fn for_device(&self, device: &Key) -> Vec<Vec<u8>> {
        Keeper::for_device(self, device, now())
    }

    // who may have what moves with the log
    fn epoch(&self) -> u64 {
        self.counts().0 as u64
    }

    // an account chain stored on this box (`o/<owner>/account`)
    fn stored(&self, name: &str, body: &[u8]) -> Vec<Vec<u8>> {
        let chain = name.strip_prefix("o/").and_then(|r| r.strip_suffix("/account")).is_some_and(|o| o.len() == 64 && unhex(o).is_some());
        match Account::decode(body) {
            Ok(a) if chain => vec![chain_rec(&a)],
            _ => vec![],
        }
    }
}
