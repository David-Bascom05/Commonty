use crate::wire::{hex, names_body, now, Answer, Key, Op, Request, Status, MOST_FRAME};
use commonty_storage::account::{Account, ACCOUNT, ACCOUNT_HEAD};
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore, Scoped};
use commonty_storage::codec::Writer;
use commonty_storage::keys::Signers;
use commonty_storage::piece;
use commonty_storage::repair::Receipt;
use commonty_storage::spot;
use commonty_storage::stripe::{
    OTHER_PIECE,
    keep_name, parse_stripe_name, piece_name, stripe_name, unhex, Keep, Stripe,
};
use commonty_storage_core::order::Hash;
use commonty_storage_core::ratio::valid_ratio;
use ed25519_dalek::SigningKey;
use std::collections::{HashMap, HashSet, BTreeMap};
use std::fs;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// how far a request's clock may be from the box's, and how long its nonce is kept
pub const SKEW: u64 = 120;
// a Stale answer to a request signed before the box started: this, then the
// second it started
pub const STARTED: &str = "signed before this box started at ";
// Requests taken are remembered while they could be repeated, so there is room
// for so many at once: this many for the members, as many for the fleet's own
// boxes, a sixteenth for everyone else (about 15 MB in all when full). Within
// the first two nobody holds more than is still free, so one alone gets half,
// but each always gets 1/128, however full it is: a member that asks without
// end locks out neither the others nor repair, nor repair a member
// (2026-12-23). Both are few and known, so that too is bounded
const REQUEST_ROOM: usize = 1 << 17;

// Whose room a request takes: a member's, whichever of their devices sent it
// (a share a device would be as many shares as a member adds devices), a box's
// of the fleet or its Worker's, or the one all others share
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Party {
    Fleet(Key),
    Member(Key),
    Other,
}

struct ReplayCache {
    room: usize,
    // who sent it and its nonce, hashed
    seen: HashSet<[u8; 16]>,
    // by the last second it could be repeated in
    expires: BTreeMap<(u64, Party), Vec<[u8; 16]>>,
    held: HashMap<Party, usize>,
    // by Party's kind
    pools: [usize; 3],
}
impl ReplayCache {
    fn new(room: usize) -> ReplayCache {
        ReplayCache { room, seen: HashSet::new(), expires: BTreeMap::new(), held: HashMap::new(), pools: [0; 3] }
    }

    // `parties`: whose room it may take, one or several (PieceServer::parties);
    // refused only when none of them has any left
    fn admit(&mut self, parties: &[Party], from: &Key, nonce: &[u8; 16], signed: u64, now: u64) -> Result<(), &'static str> {
        while self.expires.first_key_value().is_some_and(|((expiry, _), _)| *expiry < now) {
            let Some(((_, of), ids)) = self.expires.pop_first() else { break };
            for id in &ids {
                self.seen.remove(id);
            }
            self.pools[of.pool()] -= ids.len();
            if let Some(n) = self.held.get_mut(&of) {
                *n -= ids.len();
                if *n == 0 {
                    self.held.remove(&of);
                }
            }
        }
        let mut h = blake3::Hasher::new();
        h.update(from);
        h.update(nonce);
        let mut id = [0; 16];
        id.copy_from_slice(&h.finalize().as_bytes()[..16]);
        if self.seen.contains(&id) {
            return Err("repeated request");
        }
        let held = |p: &Party| self.held.get(p).copied().unwrap_or(0);
        let fits = |p: &Party| {
            let pool = self.pools[p.pool()];
            match p {
                Party::Other => pool < self.room / 16,
                _ => held(p) < self.room.saturating_sub(pool).max(self.room / 128),
            }
        };
        let Some(party) = parties.iter().copied().filter(|p| fits(p)).min_by_key(|p| held(p)) else {
            return Err("request admission capacity exhausted");
        };
        let held = held(&party);
        self.seen.insert(id);
        self.expires.entry((signed.saturating_add(SKEW), party)).or_default().push(id);
        self.held.insert(party, held + 1);
        self.pools[party.pool()] += 1;
        Ok(())
    }
}
impl Party {
    fn pool(self) -> usize {
        match self {
            Party::Fleet(_) => 0,
            Party::Member(_) => 1,
            Party::Other => 2,
        }
    }
}
// pieces sent ahead of their stripe record wait this long for it
pub const STAGED_FOR: u64 = 86_400;
pub(crate) const STAGED: &str = "incoming/";
const JOIN_KEYS: &str = "joinkeys/";
const MOST_JOIN: usize = 64 * 1024;
const MOST_JOINS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    // the owner's devices: everything
    Owner,
    // other boxes: read pieces and records, send rebuilt pieces and newer
    // records the owner signed; never delete
    Peer,
    // the Worker: read records, answer spot checks
    Checker,
    // any other key: a new device asking to join, and reading the answer
    Stranger,
    // a phone's add key, for a name of its own drop alone and only to put or
    // to ask after a part (adders.rs); a stranger for everything else
    Adder,
    // a recovery contact's device, while it is open: to read the pieces and
    // stripe records the person's lists name (contacts.rs); a stranger for
    // everything else
    Contact,
}

// A stripe in an owner's space, at one box (every disk of it answers here)
type Arriving = (Key, Key, Hash, u32, u32);
// how long a rebuilt piece may be unknown to the other boxes: a round of
// theirs, and the time the one that sent it takes to finish its own
const UNHEARD_FOR: u64 = 20 * 60;
// the piece last taken of a stripe: which, from which box, until when it keeps
// another out; how many were let in and how many of those are written or
// failed, and onto which disks
#[derive(Clone)]
struct Taken {
    index: u32,
    from: Key,
    until: u64,
    let_in: u64,
    ended: u64,
    // a piece refused for it was said in the box's log
    said: bool,
    disks: Vec<Arc<DirStore>>,
}
type Arrived = std::collections::BTreeMap<Arriving, Taken>;
static ARRIVED: Mutex<Arrived> = Mutex::new(Arrived::new());

// Whether piece `index` from box `from` may come to `disk`: not beside another
// piece of its stripe that another box sent just now. Noted before the piece
// is written, so of two that come together one is refused. What came and was
// let go since is in nobody's way. Its receipt changes nothing: the other box
// may have picked this one before it heard. So a copy that stays until one of
// the owner's devices syncs can hold up a second loss for 20 minutes: accepted,
// nothing is deleted by it
fn arrives(arrived: &Mutex<Arrived>, set: Arriving, index: u32, from: Key, disk: &Arc<DirStore>, t: u64, unheard_for: u64) -> bool {
    let theirs = |n: &Taken| n.index != index && n.from != from;
    let note = |all: &mut Arrived| {
        let n = all.entry(set).or_insert_with(|| Taken { index, from, until: 0, let_in: 0, ended: 0, said: false, disks: vec![] });
        (n.index, n.from, n.until, n.let_in, n.said) = (index, from, t.saturating_add(unheard_for), n.let_in + 1, false);
        if !n.disks.iter().any(|d| Arc::ptr_eq(d, disk)) {
            n.disks.push(disk.clone());
        }
        true
    };
    let mut all = arrived.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|_, n| t < n.until);
    let Some(was) = all.get(&set).filter(|n| theirs(n)).cloned() else { return note(&mut all) };
    // the disks are asked with nothing held
    drop(all);
    let kept = was.let_in != was.ended || was.disks.iter().any(|d| holds_another(d, &set, index));
    let mut all = arrived.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(n) = all.get_mut(&set).filter(|n| theirs(n) && (kept || (n.until, n.let_in) != (was.until, was.let_in))) {
        // once, not each round: the box that sends it may not say it was refused
        if !std::mem::replace(&mut n.said, true) {
            eprintln!("piece {index} of stripe {} from box {} not taken: piece {} of it came from box {}, for {} s more", hex(&set.2), hex(&from), n.index, hex(&n.from), n.until.saturating_sub(t));
        }
        return false;
    }
    !kept && note(&mut all)
}

// Whether the disk has a piece of the stripe other than `index`, waiting for
// its record or filed; looked for in this order, as `file_staged` moves it. A
// disk that cannot say has one
fn holds_another(disk: &DirStore, (_, owner, bundle, k, m): &Arriving, index: u32) -> bool {
    (0..k + m).filter(|i| *i != index).any(|i| {
        let name = format!("{}{}", owner_prefix(owner), piece_name(bundle, *k, *m, i));
        [staged_name(&name), name].iter().any(|n| disk.exists(n).unwrap_or(true))
    })
}

// a piece that was let in is written, or was not taken after all
fn arrived(set: &Arriving) {
    if let Some(n) = ARRIVED.lock().unwrap_or_else(|e| e.into_inner()).get_mut(set) {
        n.ended += 1;
    }
}

// A box keeps any owner's encrypted pieces and signed records, each owner's
// under its own prefix ("o/<owner>/", boxes::owner_prefix). It is set up with
// no owner: it learns an owner's key from the owner's account record, which
// proves itself, and takes in an owner's space only what that owner's root
// or devices signed. It serves every current member of the users log it
// reads (`roots`), and the `owners` its own sealed settings list besides;
// never one it saw removed (docs/design/storage.md, Placement).
pub struct PieceServer {
    pub store: Arc<DirStore>,
    key: SigningKey,
    me: Key,
    // the owners its sealed settings list, served besides the log's members
    owners: Vec<Key>,
    // owners an admin removed (removed.rs): served nothing, whatever else says
    removed: Arc<crate::removed::Removed>,
    roots: Option<Arc<crate::removed::RootGate>>,
    shared: Option<Arc<crate::shared::SharedGate>>,
    // the TVs owners let in (tv.rs)
    tvs: Option<Arc<crate::tv::TvGate>>,
    // the fleet's public files (public.rs)
    public: Option<Arc<crate::public::PublicGate>>,
    // per owner, who signs for it: its root, and the devices its account lists now
    signers: Mutex<HashMap<Key, Signers>>,
    // the hash of each owner's chain this box stored after checking it
    checked: Mutex<HashMap<Key, [u8; 32]>>,
    roles: HashMap<Key, Role>,
    // the boxes the storage Worker signed: peers too, while it lists them
    listed: Option<Arc<crate::listed::Listed>>,
    // the copies this box places and holds (copies.rs), once they run
    pub copies: std::sync::OnceLock<Arc<crate::copies::Copies>>,
    adders: crate::adders::Adders,
    // members' inboxes for what other people send them (people.rs)
    pub people: std::sync::OnceLock<Arc<crate::people::Inboxes>>,
    // recovery contacts (contacts.rs)
    pub contacts: std::sync::OnceLock<Arc<crate::contacts::Contacts>>,
    nonces: Mutex<ReplayCache>,
    // held from looking at what is under a name to putting it (`one_put`), so
    // two puts of it cannot both find it free; by the name, so others do not
    // wait. One at a time: two names may share a lock
    name_puts: [Mutex<()>; 32],
    // the nonces seen before this server started are gone: nothing signed
    // at or before its first second is taken
    started: std::sync::atomic::AtomicU64,
    staged_limit: u64,
    // UNHEARD_FOR, as fast as silence counts (BoxConfig::time_scale)
    unheard_for: u64,
    // since when each piece in `incoming/` has waited: when it was seen
    // first, and how old it was then
    staged: Mutex<HashMap<String, (Instant, Duration)>>,
    // the key repair receipts are signed with (the storage Worker's)
    arbiter: Option<Key>,
    // the box's name and its TPM key's signature over this key (tpm.rs)
    binding: Option<(String, u64, String)>,
    // which of the box's data disks this serves (disks.rs)
    disk: u64,
    // every disk of the box, for the Disks question (disks.rs); None: this one
    pub(crate) all_disks: Option<crate::disks::Report>,
    // the live change feed, told of each change stored (docs/design/feed.md)
    feed: std::sync::OnceLock<Arc<commonty_feed::Hub>>,
    // the box's checked copy of the users log (the network keeper's), served
    // to anyone as the users Worker serves it (`USERS_LOG`)
    users_log: std::sync::OnceLock<Arc<dyn commonty_accounts_worker::service::LogCopy>>,
    // one records change at a time
    records: Mutex<()>,
    // pages of it served this minute: in all, and by each asking key
    log_reads: Mutex<(u64, u64, HashMap<Key, u64>)>,
}

// a piece name back to its parts: "pieces/ab/<hex>.<k>-<m>.<i>", of a stripe
// there can be: whoever sends a piece picks the numbers in its name
pub fn parse_piece_name(name: &str) -> Option<(Hash, u32, u32, u32)> {
    let rest = name.strip_prefix("pieces/")?;
    let (_, file) = rest.split_once('/')?;
    let (h, tail) = file.split_once('.')?;
    let (ratio, index) = tail.split_once('.')?;
    let (k, m) = ratio.split_once('-')?;
    let (bundle, k, m, index) = (
        unhex(h)?,
        k.parse().ok()?,
        m.parse().ok()?,
        index.parse().ok()?,
    );
    let can_be = valid_ratio(k as u64, m as u64) && index < k + m;
    (can_be && piece_name(&bundle, k, m, index) == name).then_some((bundle, k, m, index))
}

// the fingerprint a whole piece file carries, if its blocks match its header
pub fn own_fingerprint(file: &[u8]) -> Option<(Hash, piece::Header)> {
    let len = piece::announced_len(file.get(..piece::fixed_size())?).ok()?;
    let head = file.get(..piece::header_size_for(len))?;
    let fp = *blake3::hash(head).as_bytes();
    let (h, _) = piece::verify(file, &fp).ok()?;
    Some((fp, h))
}

// whether `held`, what is under `inner`, is a sound piece of that name and not
// `body`. A piece that no longer matches its own header can be replaced
fn other_piece(held: io::Result<Vec<u8>>, inner: &str, body: &[u8]) -> bool {
    let Some(named) = parse_piece_name(inner) else { return false };
    held.is_ok_and(|held| held != body && own_fingerprint(&held).is_some_and(|(_, h)| (h.bundle, h.k, h.m, h.index) == named))
}

// What a read found: None only when the disk says there is nothing
fn read_or_none(read: io::Result<Vec<u8>>) -> io::Result<Option<Vec<u8>>> {
    match read {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        r => r.map(Some),
    }
}

// `held`, what is under `inner`, and the record `body`, when both are whole
// stripe records and name other content. Who holds the pieces may change, and
// who signed; a record that no longer matches its own signature can be replaced
fn other_record(held: &io::Result<Vec<u8>>, inner: &str, body: &[u8]) -> Option<(Stripe, Stripe)> {
    let (named, held) = (parse_stripe_name(inner)?, held.as_ref().ok()?);
    let (held, new) = (Stripe::decode(held).ok()?, Stripe::decode(body).ok()?);
    let itself = Signers { owner: held.signer, root: None, devices: vec![held.signer], left: Default::default() };
    let other = (held.bundle, held.k, held.m) == named && held.valid(&itself) && held.content_commitment() != new.content_commitment();
    other.then_some((held, new))
}

fn staged_name(name: &str) -> String {
    format!("{STAGED}{}", name.replace('/', "_"))
}

// a box's own name for a blob: plain segments of letters, digits, '.', '-'
// and '_', none of them "." or "..", no empty ones, nothing leading or
// trailing; a list prefix is the same with a trailing '/', or nothing
fn segment_ok(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

pub fn name_ok(name: &str) -> bool {
    name.len() <= crate::wire::MOST_NAME && name.split('/').all(segment_ok)
}

pub fn prefix_ok(prefix: &str) -> bool {
    prefix.is_empty() || prefix.strip_suffix('/').is_some_and(name_ok)
}

fn shape_ok(req: &Request) -> bool {
    match req.op {
        Op::Free | Op::Binding | Op::Disks | Op::Reach | Op::Home | Op::RetentionAuthority | Op::RetentionCapability => req.name.is_empty(),
        Op::List | Op::ListPage => prefix_ok(&req.name),
        _ => name_ok(&req.name),
    }
}

fn top(name: &str) -> &str {
    name.split('/').next().unwrap_or("")
}

/// The name a box serves its copy of the users log at (Op::Get, `a` the
/// first record), to anyone
pub const USERS_LOG: &str = "users-log";
// records a page of it, as the users Worker's pages
const LOG_PAGE: u64 = 500;
// pages served a minute: in all, to one asking key, and keys asking at once
const LOG_READS_ALL: u64 = 600;
const LOG_READS_EACH: u64 = 60;
const LOG_READERS: usize = 256;

// what a recovery commit may pin, in the owner's space: pieces, stripe
// records, and the commit's own metadata chunks
fn dependency_ok(name: &str) -> bool {
    name_ok(name) && (matches!(top(name), "pieces" | "stripes")
        || name.strip_prefix(commonty_storage::recovery::METADATA_PREFIX)
            .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))))
}

fn reserved(name: &str) -> bool {
    matches!(top(name), "tmp" | "incoming" | "joinkeys")
        || name == "commonty-box"
        || name == crate::removed::FILE
}

fn io_answer(e: io::Error) -> Answer {
    match e.kind() {
        io::ErrorKind::NotFound => Answer::status(Status::NotFound, "no such blob"),
        io::ErrorKind::InvalidInput => Answer::status(Status::Bad, &e.to_string()),
        // the store's own no; the system's is a disk that is not as it should be
        io::ErrorKind::PermissionDenied if e.raw_os_error().is_none() => Answer::status(Status::Refused, &e.to_string()),
        _ => Answer::status(Status::Failed, &e.to_string()),
    }
}

impl PieceServer {
    pub fn new(
        store: Arc<DirStore>,
        key: SigningKey,
        owners: &[Key],
        peers: &[Key],
        checkers: &[Key],
        staged_limit: u64,
    ) -> PieceServer {
        let mut roles = HashMap::new();
        for p in peers {
            roles.insert(*p, Role::Peer);
        }
        for c in checkers {
            roles.insert(*c, Role::Checker);
        }
        let adders = crate::adders::Adders::new(store.clone());
        PieceServer {
            store,
            me: key.verifying_key().to_bytes(),
            key,
            owners: owners.to_vec(),
            removed: Arc::new(crate::removed::Removed::none()),
            roots: None,
            shared: None,
            tvs: None,
            public: None,
            signers: Mutex::new(HashMap::new()),
            checked: Mutex::new(HashMap::new()),
            roles,
            listed: None,
            copies: std::sync::OnceLock::new(),
            people: std::sync::OnceLock::new(),
            contacts: std::sync::OnceLock::new(),
            name_puts: Default::default(),
            nonces: Mutex::new(ReplayCache::new(REQUEST_ROOM)),
            adders,
            started: std::sync::atomic::AtomicU64::new(now()),
            staged_limit,
            unheard_for: UNHEARD_FOR,
            staged: Mutex::new(HashMap::new()),
            arbiter: None,
            binding: None,
            disk: 0,
            all_disks: None,
            feed: std::sync::OnceLock::new(),
            users_log: std::sync::OnceLock::new(),
            records: Mutex::default(),
            log_reads: Mutex::new((0, 0, HashMap::new())),
        }
    }

    // as if started at `at` (a box whose clock is ahead of its readers')
    pub fn restarted_at(&self, at: u64) {
        self.started.store(at, std::sync::atomic::Ordering::Relaxed);
    }

    // the feed this server tells of what it stores; set once
    pub fn set_feed(&self, hub: Arc<commonty_feed::Hub>) {
        let _ = self.feed.set(hub);
    }

    /// The box's copy of the users log, served to anyone (`USERS_LOG`)
    pub fn set_users_log(&self, log: Arc<dyn commonty_accounts_worker::service::LogCopy>) {
        let _ = self.users_log.set(log);
    }

    // A page of the users log from record `from` (docs/design/accounts.md,
    // Names: copies): exactly what the users Worker publishes at
    // GET /v1/log, up to the newest head it signed that this box holds, so a
    // device the Worker cannot reach (or one not in any account yet, about
    // to recover) reads it here. Public, as at the Worker; rationed per
    // asking key and in all, and at most LOG_PAGE records a page.
    fn users_log_page(&self, from: u64, by: &Key) -> Answer {
        let Some(log) = self.users_log.get() else {
            return Answer::status(Status::NotFound, "this box keeps no users log");
        };
        if log.forked() {
            return Answer::status(Status::Refused, "the users log this box holds shows two histories");
        }
        {
            let minute = now() / 60;
            let mut r = self.log_reads.lock().unwrap_or_else(|e| e.into_inner());
            if r.0 != minute {
                *r = (minute, 0, HashMap::new());
            }
            let mine = r.2.get(by).copied().unwrap_or(0);
            if r.1 >= LOG_READS_ALL || mine >= LOG_READS_EACH || (r.2.len() >= LOG_READERS && mine == 0) {
                return Answer::status(Status::Stale, "the users log is read too often here: try again in a minute");
            }
            r.1 += 1;
            *r.2.entry(*by).or_insert(0) += 1;
        }
        let Some((records, head)) = log.log_after(from) else {
            return Answer::status(Status::NotFound, "no signed users log here yet");
        };
        let upto = head.count.saturating_sub(from).min(LOG_PAGE) as usize;
        let page = &records[..upto.min(records.len())];
        let body = serde_json::json!({
            "count": head.count,
            "head": head.hash,
            "entries": page,
            "signed": head,
        });
        Answer::ok(serde_json::to_vec(&body).unwrap_or_default())
    }

    // The feed's read rule (docs/design/feed.md, Following): a device may
    // follow an owner's space as it may read it, by the newest account link
    // this box holds and the account's policy
    pub fn may_read(&self, owner: &Key, device: &Key) -> bool {
        if !self.serves(owner) || !self.owner_signs(owner, device) {
            return false;
        }
        match &self.roots {
            Some(g) => g.allows(owner, commonty_accounts_core::policy::Purpose::ReadExisting, now()),
            None => true,
        }
    }

    // the shared content gate, for the feed's rule on shared spaces
    pub fn shared_gate(&self) -> Option<&Arc<crate::shared::SharedGate>> {
        self.shared.as_ref()
    }

    // the server of one of the box's data disks, routed to by DiskServers
    pub fn on_disk(mut self, disk: u64) -> PieceServer {
        self.disk = disk;
        self
    }

    pub fn with_binding(mut self, name: &str, at: u64, tpm_sig: &str) -> PieceServer {
        self.binding = Some((name.to_string(), at, tpm_sig.to_string()));
        self
    }

    pub fn with_time_scale(mut self, scale: u64) -> PieceServer {
        self.unheard_for = UNHEARD_FOR / scale.max(1);
        self
    }

    pub fn with_listed(mut self, listed: Arc<crate::listed::Listed>) -> PieceServer {
        self.listed = Some(listed);
        self
    }

    // a box its settings name, or one the Worker's signed list holds now
    fn peer_role(&self, key: &Key) -> Option<Role> {
        match self.roles.get(key) {
            Some(r) => Some(*r),
            None => self.listed.as_ref().is_some_and(|l| l.has(key) && *key != self.me).then_some(Role::Peer),
        }
    }

    pub fn with_arbiter(mut self, key: Key) -> PieceServer {
        self.arbiter = Some(key);
        self
    }

    // chains taken only at the root the users log holds, and its current
    // members the owners served
    pub fn with_roots(mut self, roots: Arc<crate::removed::RootGate>) -> PieceServer {
        self.roots = Some(roots);
        self
    }

    // the fleet's public files, their records checked against these admin keys
    pub fn with_public(mut self, admins: Vec<String>) -> PieceServer {
        self.public = Some(Arc::new(crate::public::PublicGate::new(admins)));
        self
    }

    // this box's own `public/` area, written by its fetch of the release's
    // public files under the gate's rules, as a peer's writes are
    pub fn public_store(&self) -> Option<Arc<dyn PieceStore>> {
        let gate = self.public.clone()?;
        Some(Arc::new(crate::public::Gated { gate, store: self.store.clone() }))
    }

    pub fn with_shared(mut self, shared: Arc<crate::shared::SharedGate>) -> PieceServer {
        self.shared = Some(shared);
        self
    }

    pub fn with_tvs(mut self, tvs: Arc<crate::tv::TvGate>) -> PieceServer {
        self.tvs = Some(tvs);
        self
    }

    // the owner's pass for this key as a TV, when it is none of their devices
    fn tv_of(&self, owner: &Key, from: &Key) -> Option<&Arc<crate::tv::TvGate>> {
        self.tvs.as_ref().filter(|g| self.serves(owner) && g.known(self.store.as_ref(), owner, from))
    }

    pub fn with_removed(mut self, removed: Arc<crate::removed::Removed>) -> PieceServer {
        self.removed = removed;
        self
    }

    // an owner on the box's own list or a current member of the users log,
    // never one seen removed: the one test of whom this box serves
    pub fn serves(&self, owner: &Key) -> bool {
        if self.removed.has(owner) {
            return false;
        }
        self.owners.contains(owner) || self.roots.as_ref().is_some_and(|g| g.member(owner, now()))
    }

    // the users log read again when the table is old: each repair round
    pub fn refresh_members(&self) {
        if let Some(g) = &self.roots {
            g.refresh(now());
        }
    }

    // the owners served, as known now (the log is not read for it)
    fn served(&self) -> Vec<Key> {
        let mut all = self.owners.clone();
        if let Some(g) = &self.roots {
            all.extend(g.members());
        }
        all.sort();
        all.dedup();
        all.into_iter().filter(|o| !self.removed.has(o)).collect()
    }

    // `from` is a device (or the root) of an owner this box serves
    // A name for a box's home counts only signed by a device of the fleet's
    // owner (the owners this box's own sealed settings list): homes are
    // automatic, and one member's word never moves everyone's pieces
    pub fn fleet_named_ok(&self, n: &commonty_storage::locate::Named) -> bool {
        // an owner this box still serves (never one removed), by its signers
        // now (a revoked device, or a root rotated away, signs nothing)
        self.owners.iter().filter(|o| self.serves(o)).any(|o| n.valid(&self.signers_now(o)))
    }

    fn signs_for_any(&self, from: &Key) -> bool {
        self.served().iter().any(|o| self.serves(o) && self.owner_signs(o, from))
    }

    // Whose room a request takes, by who signed it; asking in another's space
    // takes nothing of theirs. An account's list of devices is its owner's
    // word alone, and may name somebody else's device: so with no space named
    // it is every account that lists it, and a member who lists another's
    // device and uses up the room cuts nobody off
    fn parties(&self, req: &Request) -> Vec<Party> {
        if self.peer_role(&req.from).is_some() {
            return vec![Party::Fleet(req.from)];
        }
        let signs = |o: &Key| self.serves(o) && self.owner_signs(o, &req.from);
        if let Some(o) = owner_parts(&req.name).map(|(o, _)| o).filter(|o| signs(o)) {
            return vec![Party::Member(o)];
        }
        // a TV has room of its own: what it uses up is neither its owner's nor
        // everyone else's
        if owner_parts(&req.name).is_some_and(|(o, _)| self.tv_of(&o, &req.from).is_some()) {
            return vec![Party::Member(req.from)];
        }
        let lists: Vec<Party> = self.served().into_iter().filter(|o| signs(o)).map(Party::Member).collect();
        if lists.is_empty() { vec![Party::Other] } else { lists }
    }

    // tests: room for this many requests at once instead (REQUEST_ROOM)
    pub fn with_request_room(self, room: usize) -> PieceServer {
        *self.nonces.lock().unwrap_or_else(|e| e.into_inner()) = ReplayCache::new(room);
        self
    }

    // tests: uploads measured against a disk this full, not the machine's
    #[doc(hidden)]
    pub fn uploads_on_a_disk_of(mut self, free: u64, total: u64) -> PieceServer {
        self.adders.on_a_disk_of(free, total);
        self
    }

    pub fn key(&self) -> Key {
        self.me
    }

    // what this box's records make of a key, for the transport: another box
    // by its settings, or a device of an owner it serves by that owner's
    // account, or a TV one let in; None for anyone else (the Worker never
    // connects)
    pub fn knows(&self, key: &Key) -> Option<commonty_transport::Kind> {
        if self.peer_role(key) == Some(Role::Peer) {
            return Some(commonty_transport::Kind::Box);
        }
        if self.signs_for_any(key) {
            return Some(commonty_transport::Kind::Device);
        }
        if self.served().iter().any(|o| self.tv_of(o, key).is_some()) {
            return Some(commonty_transport::Kind::Tv);
        }
        self.adds_for_any(key).then_some(commonty_transport::Kind::Adder)
    }

    /// A phone's add key, good now in the space of an owner this box serves
    pub fn adds_for_any(&self, key: &Key) -> bool {
        self.served().iter().any(|o| self.serves(o) && self.adders.stands(o, key, now()))
    }

    // one frame in, one signed answer out, whatever arrives
    pub fn handle(&self, frame: &[u8]) -> Vec<u8> {
        if frame.len() > MOST_FRAME {
            return Answer::status(Status::Bad, "too large").seal(&self.key, &[0; 32]);
        }
        let (req, id) = match Request::open(frame) {
            Ok(r) => r,
            Err(e) => return Answer::status(Status::Bad, &e.to_string()).seal(&self.key, &[0; 32]),
        };
        self.seal_bounded(self.answer(&req), &id)
    }

    fn seal_bounded(&self, answer: Answer, id: &[u8; 32]) -> Vec<u8> {
        if answer.body.len() > MOST_FRAME - 4096 {
            Answer::status(Status::Bad, "response exceeds wire limit; use paginated reads").seal(&self.key, id)
        } else { answer.seal(&self.key, id) }
    }

    // The same, and the box of the list that signed it when the request was
    // for this box, fresh (never a replay) and from a box in the Peer role:
    // only then does where it came from say where that box is (observe.rs)
    pub fn handle_seen(&self, frame: &[u8]) -> (Vec<u8>, Option<Key>) {
        if frame.len() > MOST_FRAME {
            return (Answer::status(Status::Bad, "too large").seal(&self.key, &[0; 32]), None);
        }
        match Request::open(frame) {
            Ok((req, id)) => self.answer_opened_seen(&req, &id),
            Err(e) => (Answer::status(Status::Bad, &e.to_string()).seal(&self.key, &[0; 32]), None),
        }
    }

    // a request already opened, for this server's disk
    pub fn answer_opened(&self, req: &Request, id: &[u8; 32]) -> Vec<u8> {
        self.seal_bounded(self.answer(req), id)
    }

    pub fn answer_opened_seen(&self, req: &Request, id: &[u8; 32]) -> (Vec<u8>, Option<Key>) {
        let mut seen = false;
        let a = self.answer_with(req, &mut seen);
        (a.seal(&self.key, id), seen.then_some(req.from))
    }

    pub fn space(&self) -> std::io::Result<(u64, u64)> {
        self.store.space()
    }

    pub fn disk(&self) -> u64 {
        self.disk
    }

    // None when the request is fresh; else why not. A request signed at or
    // before the second this server started is refused with that second
    // (STARTED): its nonce could have been taken before the restart. A
    // reader whose clock is behind the box's signs again just after it
    // (remote.rs), so a skew within SKEW costs one round trip, not a refusal.
    fn fresh(&self, req: &Request) -> Option<String> {
        self.fresh_by(req, now)
    }

    // The clock is read once, with the seen nonces held: read before, a
    // request could wait for them past the second its nonce was forgotten in
    // and be taken again
    fn fresh_by(&self, req: &Request, clock: impl Fn() -> u64) -> Option<String> {
        let parties = self.parties(req);
        let mut seen = self.nonces.lock().unwrap_or_else(|e| e.into_inner());
        let t = clock();
        if req.time.abs_diff(t) > SKEW {
            return Some(format!("stale request: signed {}, the box's clock {t}", req.time));
        }
        let started = self.started.load(std::sync::atomic::Ordering::Relaxed);
        if req.time <= started {
            return Some(format!("{STARTED}{started}"));
        }
        seen.admit(&parties, &req.from, &req.nonce, req.time, t).err().map(str::to_owned)
    }

    // who signs for `owner` here, by the account kept in its space; kept in
    // memory only for owners this box serves, so the cache stays that small
    pub fn signers(&self, owner: &Key) -> Signers {
        if !self.serves(owner) {
            return Signers::root(*owner);
        }
        if let Some(s) = self.signers.lock().unwrap_or_else(|e| e.into_inner()).get(owner) {
            return s.clone();
        }
        // read and checked outside the lock the other owners' requests wait
        // on; a newer one a put stored meanwhile stays
        let space = Scoped::new(self.store.clone(), owner);
        // a disk that did not answer says nothing of the account: nobody
        // signs this time, and it is read again the next
        let Ok(found) = crate::service::signers_read(&space, owner) else {
            return Signers { owner: *owner, root: None, devices: vec![], left: Default::default() };
        };
        let mut all = self.signers.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(*owner).or_insert(found).clone()
    }

    // who signs for `owner` now: its signers, the root left out once the
    // users log has moved on from it (records as requests)
    pub fn signers_now(&self, owner: &Key) -> Signers {
        let mut s = self.signers(owner);
        if let (Some(root), Some(g)) = (s.root, &self.roots) {
            if !s.devices.contains(&root) {
                // a record check never waits on the log: it goes by the table
                // known, read again meanwhile; with none fresh the root is not
                // taken until it lands
                let now = crate::wire::now();
                if !g.fresh(now) {
                    let (g, owner) = (g.clone(), *owner);
                    static REFRESH: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
                    if let Some(permit) = REFRESH.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(1))).clone().try_acquire_owned().ok().filter(|_| g.refresh_due(now)) {
                        std::thread::spawn(move || {
                            let _permit = permit;
                            let _ = g.check(&owner, &root, now);
                        });
                    }
                    s.root = None;
                } else if g.refuses_cached(owner, &root) {
                    s.root = None;
                }
            }
        }
        s
    }

    // `from` signs for `owner`: a device its account lists, or its root while
    // the users log has not moved on from it (an unreadable log changes
    // nothing: the hand-over reaching the box settles it)
    fn owner_signs(&self, owner: &Key, from: &Key) -> bool {
        let s = self.signers(owner);
        if !s.accepts(from) {
            return false;
        }
        if s.root != Some(*from) || s.devices.contains(from) {
            return true;
        }
        match &self.roots {
            Some(g) => !g.refuses(owner, from, crate::wire::now()),
            None => true,
        }
    }

    // how many owners' signers are kept in memory: never more than it serves
    pub fn cached_owners(&self) -> usize {
        self.signers.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    // In an owner's space, its root and the devices its account lists are
    // the owner; a revoked device is a stranger from the moment the box takes
    // the link. Outside any space (how full the box is, who it is) a device
    // of any owner it serves is one.
    fn role(&self, from: &Key, owner: Option<&Key>) -> Role {
        let owns = match owner {
            Some(o) => self.owner_signs(o, from),
            None => self.signs_for_any(from),
        };
        if owns {
            return Role::Owner;
        }
        self.peer_role(from).unwrap_or(Role::Stranger)
    }

    // the owner a TV acts for, as they stand now: nobody it no longer serves,
    // nor one whose account may not do this
    fn tv_maker(&self, owner: &Key, op: Op) -> commonty_accounts_limited::rules::Maker<'static> {
        use commonty_accounts_core::policy::Purpose;
        let purpose = if op == Op::Put { Purpose::ContentWrite } else { Purpose::ReadExisting };
        let may = self.serves(owner) && self.roots.as_ref().is_none_or(|g| g.allows(owner, purpose, now()));
        if may { commonty_accounts_limited::rules::Maker::Own } else { commonty_accounts_limited::rules::Maker::Gone }
    }

    fn answer(&self, req: &Request) -> Answer {
        self.answer_with(req, &mut false)
    }

    fn answer_with(&self, req: &Request, seen: &mut bool) -> Answer {
        let a = self.answer_now(req, seen);
        if a.status == Status::Ok && matches!(req.op, Op::Put | Op::Delete) {
            if let Some(feed) = self.feed.get() {
                feed.stored_by(&req.name, &req.body, &req.from);
                // a newer chain: every follower looked at again at once
                if owner_parts(&req.name).is_some_and(|(_, inner)| inner == ACCOUNT) {
                    feed.recheck();
                }
            }
        }
        a
    }

    // `seen` set once the request is known to be for this box, fresh, and
    // from a box of the list (Role::Peer), and never on any other path
    fn answer_now(&self, req: &Request, seen: &mut bool) -> Answer {
        if req.to != self.me {
            return Answer::status(Status::Refused, "meant for another box");
        }
        if req.disk != self.disk {
            return Answer::status(Status::NotFound, "no such disk");
        }
        if req.name.starts_with("s/") {
            if !shape_ok(req) {
                return Answer::status(Status::Stale, "invalid shared request");
            }
            if let Some(why) = self.fresh(req) {
                return Answer::status(Status::Stale, &why);
            }
            return match &self.shared {
                Some(gate) => gate.answer(req, self.store.as_ref(), now()),
                None => Answer::status(Status::Refused, "shared content authorization is not configured"),
            };
        }
        // the fleet's public files: their own rules, never the owners' (public.rs)
        if top(&req.name) == "public" {
            if !shape_ok(req) {
                return Answer::status(Status::Stale, "invalid public request");
            }
            if let Some(why) = self.fresh(req) {
                return Answer::status(Status::Stale, &why);
            }
            return match &self.public {
                Some(gate) => gate.answer(req, self.role(&req.from, None), self.store.as_ref()),
                None => Answer::status(Status::Refused, "public files are not set up on this box"),
            };
        }
        let space = owner_parts(&req.name);
        let owner = space.map(|(o, _)| o);
        let inner = space.map_or(req.name.as_str(), |(_, i)| i);
        // an owner this box does not serve is refused before anything is
        // looked up for it
        if owner.is_some_and(|o| !self.serves(&o)) {
            return Answer::status(Status::Refused, "not an owner this box serves");
        }
        // the users log, public as at the users Worker
        if req.op == Op::Get && req.name == USERS_LOG {
            return self.users_log_page(req.a, &req.from);
        }
        let join = join_parts(&req.name).is_some();
        let role = if join {
            Role::Stranger
        } else {
            match (self.role(&req.from, owner.as_ref()), owner.as_ref()) {
                (Role::Stranger, Some(o)) if adds(req, inner) && self.adders.stands(o, &req.from, now()) => Role::Adder,
                (Role::Stranger, Some(o)) if self.contacts.get().is_some_and(|c| c.reads(o, req.op, inner, &req.from, now())) => Role::Contact,
                (r, _) => r,
            }
        };
        let account_put = req.op == Op::Put && owner.is_some() && inner == ACCOUNT;
        if let (Role::Stranger, Some(o), false) = (role, owner, account_put) {
            if let Some(gate) = self.tv_of(&o, &req.from) {
                if !shape_ok(req) {
                    return Answer::status(Status::Bad, "not a usable name");
                }
                if let Some(why) = self.fresh(req) {
                    return Answer::status(Status::Stale, &why);
                }
                return gate.answer(req, &o, inner, self.store.as_ref(), self.tv_maker(&o, req.op), now());
            }
        }
        // a stranger may only touch join requests, and offer an owner's
        // account (it proves itself): refused before its nonce is kept
        if role == Role::Stranger
            && !matches!(req.op,Op::Binding|Op::RetentionAuthority|Op::RetentionCapability|Op::People|Op::Contact)
            && join_parts(&req.name).is_none()
            && !account_put
        {
            return Answer::status(Status::Refused, "not a key this box knows");
        }
        if let Some(why) = self.fresh(req) {
            return Answer::status(Status::Stale, &why);
        }
        *seen = role == Role::Peer;
        if let Some(l) = self.listed.as_ref().filter(|l| l.has(&req.from)) {
            l.heard_from(&req.from);
        }
        if !shape_ok(req) {
            return Answer::status(Status::Bad, "not a usable name");
        }
        // a box's notes to itself (commonty_storage::repair::deliver)
        let own_note = req.op == Op::Put && [commonty_storage::repair::NOTES, commonty_storage::repair::EMPTIED].iter().any(|n| top(inner) == top(n));
        if reserved(&req.name) || own_note {
            return Answer::status(Status::Bad, "reserved name");
        }
        if let (Some(owner), Some(gate)) = (owner.as_ref(), self.roots.as_ref()) {
            use commonty_accounts_core::policy::Purpose;
            let purpose = if inner == ACCOUNT || inner == ACCOUNT_HEAD {
                Purpose::CredentialMaintenance
            } else {
                match req.op {
                    Op::Get | Op::Range | Op::Exists | Op::List | Op::ListPage | Op::Spot
                        | Op::RetentionCapability | Op::ProtectionState | Op::RetentionAuthority | Op::RecoveryReceipt | Op::CapacityGrant | Op::ChargedUsage | Op::RetirementProof | Op::ProtectionReceipt => Purpose::ReadExisting,
                    Op::Put if role == Role::Peer => Purpose::InternalRepair,
                    Op::Delete => Purpose::ManageContent,
                    Op::Free | Op::Binding | Op::Disks | Op::Reach | Op::Home => Purpose::CredentialMaintenance,
                    // each ask looks at the log itself (contacts.rs)
                    Op::Contact => Purpose::ReadExisting,
                    Op::Put | Op::Place | Op::People | Op::RecoveryCommit | Op::RecoveryCommitListed | Op::ProtectionLatch | Op::RecoveryCertificate | Op::ReserveCapacity | Op::SharedChallenge | Op::SharedAuthorization => Purpose::ContentWrite,
                }
            };
            if !gate.allows(owner, purpose, now()) {
                return Answer::status(Status::Refused, "account policy does not permit this operation");
            }
            if purpose == Purpose::InternalRepair && !gate.allows(owner, Purpose::ContentWrite, now())
                && !self.existing_repair(owner, inner, &req.body) {
                return Answer::status(Status::Refused, "export repair needs an existing content admission");
            }
        }
        // everything but join requests lives in an owner's space, of an
        // owner this box serves
        let outside = !matches!(req.op, Op::Free | Op::Binding | Op::Disks | Op::Reach | Op::Home | Op::RetentionAuthority | Op::RetentionCapability) && !join;
        if outside && owner.is_none_or(|o| !self.serves(&o)) {
            return Answer::status(Status::Refused, "not an owner this box serves");
        }
        // the account changes only by put_account, and is never deleted; its
        // head the box keeps for itself
        let kept = owner.is_some()
            && ((inner == ACCOUNT && req.op == Op::Delete)
                || (inner == ACCOUNT_HEAD && req.op != Op::Get));
        if kept {
            return Answer::status(
                Status::Refused,
                "the account is changed by a newer one only",
            );
        }
        if let (true, Some(o)) = (account_put, owner) {
            return self.put_account(&o, &req.name, &req.body);
        }
        if join {
            let answerer = self.signs_for_any(&req.from);
            return self.join(req, answerer);
        }
        // an item for this owner, from anyone with a stamp, a pass or a link
        // of theirs: written to the inbox, and nothing else is answered
        if req.op == Op::People {
            return match (owner, self.people.get()) {
                (Some(o), Some(p)) if inner == crate::people::INBOX => p.answer(&o, req, now()),
                _ => Answer::status(Status::Bad, "this box keeps no such inbox"),
            };
        }
        if req.op == Op::Contact {
            return match (owner, self.contacts.get()) {
                (Some(o), Some(c)) if inner == crate::contacts::NAME => c.answer(&o, role == Role::Owner, req, now()),
                _ => Answer::status(Status::Bad, "this box keeps nothing for a contact"),
            };
        }
        if !allowed(role, req.op, inner, &req.name) {
            return Answer::status(Status::Refused, "not allowed");
        }
        // a phone's uploads, and its grant (adders.rs)
        if let Some(o) = &owner {
            if role == Role::Adder {
                return self.adders.answer(o, req, now());
            }
            if let Some(a) = self.adders.owners(o, inner, req) {
                return a;
            }
        }
        // where the fleet's boxes answer, as each signed it, sealed to the
        // asker's one-time key: to the boxes of the list and members'
        // devices, never the Worker (docs/design/addresses.md, Reach records)
        if req.op == Op::Reach {
            let mut book = self.listed.as_ref().map(|l| l.book()).unwrap_or_default();
            // a device hears only names its own owner's devices signed
            if role == Role::Owner {
                let mine: Vec<Signers> = self.served().iter().filter(|o| self.owner_signs(o, &req.from)).map(|o| self.signers_now(o)).collect();
                book.named.retain(|n| mine.iter().any(|s| n.valid(s)));
            }
            return match crate::reach::sealed_answer(&book, &req.body) {
                Some(sealed) => Answer::ok(sealed),
                None => Answer::status(Status::Bad, "the body is the asker's one-time key"),
            };
        }
        // an owner's device names a box's home: signed by that device, which
        // an owner this box serves lists; into the book the boxes hand out
        if req.op == Op::Home {
            let named = serde_json::from_slice::<serde_json::Value>(&req.body).ok().and_then(|v| crate::reach::named_from(&v));
            let Some(n) = named.filter(|n| n.signer == req.from) else {
                return Answer::status(Status::Bad, "the body is a home name this device signed");
            };
            if !crate::reach::named_ok(&n, now()) {
                return Answer::status(Status::Bad, "a name dated ahead, not one opaque label, or not signed");
            }
            if !self.fleet_named_ok(&n) {
                return Answer::status(Status::Refused, "only the fleet owner's devices name homes");
            }
            if let Some(l) = &self.listed {
                l.take_statements(Vec::new(), vec![n]);
            }
            return Answer::ok(Vec::new());
        }
        // a member's device places one of its services here (copies.rs):
        // signed by a device of the owner whose space the request names
        if req.op == Op::Place {
            let (Some(o), Some(copies)) = (owner, self.copies.get()) else {
                return Answer::status(Status::Refused, "this box holds no copies");
            };
            if inner != "copies" || !self.owner_signs(&o, &req.from) {
                return Answer::status(Status::Refused, "only the owner's devices place its services");
            }
            let v: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
            let Some(p) = crate::copies::Placement::from_json(&v["placement"]) else {
                return Answer::status(Status::Bad, "the body is a signed placement");
            };
            let tokens: Vec<String> = v["tokens"].as_array().into_iter().flatten().take(64).filter_map(|t| t.as_str().map(String::from)).collect();
            let answer = copies.take(p, tokens, &self.signers_now(&o));
            return Answer::ok(serde_json::to_vec(&answer.to_json()).unwrap_or_default());
        }
        if req.op == Op::Binding {
            return match &self.binding {
                Some((name, at, sig)) => Answer::ok(format!("{name}\n{at}\n{sig}").into_bytes()),
                None => Answer::status(Status::NotFound, "this box has no TPM binding"),
            };
        }
        let s = &self.store;
        let r = match req.op {
            Op::SharedChallenge | Op::SharedAuthorization => Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied,"shared authority operation outside shared namespace")),
            Op::RetirementProof=>s.retirement_proof(&req.name),
            Op::ReserveCapacity | Op::CapacityGrant | Op::ChargedUsage => {
                if inner!="recovery/policy" {return Answer::status(Status::Bad,"invalid capacity namespace");}
                let namespace=&req.name[..req.name.len()-inner.len()];
                match req.op {
                    Op::ReserveCapacity=>s.reserve_capacity(namespace,req.a),
                    Op::CapacityGrant=>s.capacity_grant(namespace),
                    _=>s.charged_usage(namespace),
                }.map(|v|v.to_le_bytes().to_vec())
            }
            Op::RetentionAuthority => s.authority_key().map(|k|k.to_vec()),
            Op::RecoveryReceipt => s.recovery_receipt(&req.name,req.a),
            Op::RecoveryCertificate => {
                let certificate:commonty_storage::recovery_certificate::Certificate=match serde_json::from_slice(&req.body) {
                    Ok(c)=>c,Err(_)=>return Answer::status(Status::Bad,"invalid admission certificate"),
                };
                if Some(certificate.owner)!=owner {return Answer::status(Status::Refused,"certificate belongs to another owner");}
                s.admit_recovery_certificate(&req.name,&req.body).map(|_|vec![])
            }
            Op::RetentionCapability => s.retention_capability().map(|b| vec![b as u8]),
            Op::ProtectionState | Op::ProtectionLatch | Op::ProtectionReceipt => {
                if inner != "recovery/policy" { return Answer::status(Status::Bad, "invalid policy name"); }
                let namespace = &req.name[..req.name.len() - inner.len()];
                if req.op==Op::ProtectionReceipt {s.protection_receipt(namespace)} else if req.op == Op::ProtectionState {
                    s.retention_protected(namespace).map(|b| vec![b as u8])
                } else { s.latch_protection(namespace).map(|_| vec![]) }
            }
            Op::RecoveryCommit => {
                if !inner.starts_with(commonty_storage::recovery::PREFIX) {
                    return Answer::status(Status::Bad, "invalid recovery commit name");
                }
                let namespace = &req.name[..req.name.len() - inner.len()];
                let parse = (|| -> Result<_, commonty_storage::Error> {
                    let mut r = commonty_storage::codec::Reader::new(&req.body);
                    let bytes = r.bytes()?.to_vec();
                    let n = r.count(40)?;
                    let mut dependencies = Vec::with_capacity(n);
                    for _ in 0..n {
                        let name = r.string()?;
                        if !dependency_ok(&name) {
                            return Err(commonty_storage::Error::Corrupt("invalid recovery dependency"));
                        }
                        dependencies.push((format!("{namespace}{name}"), r.hash()?));
                    }
                    if !r.done() { return Err(commonty_storage::Error::Corrupt("trailing recovery data")); }
                    Ok((bytes, dependencies))
                })();
                let (bytes, dependencies) = match parse {
                    Ok(v) => v, Err(e) => return Answer::status(Status::Bad, &e.to_string()),
                };
                match commonty_storage::recovery::Envelope::parse(&bytes) {
                    Ok((_, account)) if Some(account.owner) == owner => {},
                    _ => return Answer::status(Status::Refused, "recovery commit is not authenticated for this owner"),
                }
                s.commit_recovery(&req.name, &bytes, &dependencies).map(|_| vec![])
            }
            Op::RecoveryCommitListed => {
                if !inner.starts_with(commonty_storage::recovery::PREFIX) {
                    return Answer::status(Status::Bad, "invalid recovery commit name");
                }
                let namespace = &req.name[..req.name.len() - inner.len()];
                let parse = (|| -> Result<_, commonty_storage::Error> {
                    let mut r = commonty_storage::codec::Reader::new(&req.body);
                    let bytes = r.bytes()?.to_vec();
                    let list: commonty_storage::recovery_list::ListRef = serde_json::from_slice(r.bytes()?)
                        .map_err(|_| commonty_storage::Error::Corrupt("recovery pin list index"))?;
                    if !r.done() { return Err(commonty_storage::Error::Corrupt("trailing recovery data")); }
                    Ok((bytes, list))
                })();
                let (bytes, list) = match parse {
                    Ok(v) => v, Err(e) => return Answer::status(Status::Bad, &e.to_string()),
                };
                match commonty_storage::recovery::Envelope::parse(&bytes) {
                    Ok((_, account)) if Some(account.owner) == owner => {},
                    _ => return Answer::status(Status::Refused, "recovery commit is not authenticated for this owner"),
                }
                // the same names as an inline list may carry, a chunk at a time
                let checked = commonty_storage::recovery_list::each_pin(s.as_ref(), namespace, &list, &mut |(name, _)| {
                    if dependency_ok(&name) { Ok(()) } else { Err(commonty_storage::Error::Corrupt("invalid recovery dependency")) }
                });
                match checked {
                    Ok(()) => s.commit_recovery_listed(&req.name, &bytes, &list).map(|_| vec![]),
                    Err(commonty_storage::Error::Io(e)) => Err(e),
                    Err(e) => return Answer::status(Status::Bad, &e.to_string()),
                }
            }
            Op::Get => crate::resource::get(s.as_ref(), &req.name),
            Op::Range => s.get_range(&req.name, req.a, req.b.min(MOST_FRAME as u64 / 2)),
            Op::Exists => s.exists(&req.name).map(|b| vec![b as u8]),
            // free bytes, then the total: older callers read only the first
            // and what it can do (boxes::FEATURE_*)
            Op::Free => s
                .space()
                .map(|(f, t)| [f.to_le_bytes(), t.to_le_bytes(), (commonty_storage::boxes::FEATURE_CHECKPOINTS | commonty_storage::boxes::FEATURE_RECORDS | commonty_storage::boxes::FEATURE_KINDS).to_le_bytes()].concat()),
            // a box serving one disk (DiskServers answers for several): it
            // as its number, free, total and up
            // after every check above, as any request: the box's disks
            Op::Disks => match &self.all_disks {
                Some(report) => Ok(crate::disks::disks_body(&report())),
                None => s
                    .space()
                    .map(|(f, t)| crate::disks::disks_body(&[(self.disk, f, t, true)])),
            },
            Op::List => {
                // Legacy clients get an explicit refusal instead of a truncated
                // inventory that might authorize an incorrect repair decision.
                let page = match s.list_page(&req.name, "", 1024) { Ok(p) => p, Err(e) => return io_answer(e) };
                if page.len() == 1024 { return Answer::status(Status::Bad, "inventory requires ListPage"); }
                Ok(names_body(&page.into_iter().filter(|n| !reserved(n)).collect::<Vec<_>>()))
            }
            Op::ListPage => {
                let after = match std::str::from_utf8(&req.body) {
                    Ok(v) if v.len() <= crate::wire::MOST_NAME && (v.is_empty() || (v.starts_with(&req.name) && name_ok(v))) => v,
                    _ => return Answer::status(Status::Bad, "invalid inventory cursor"),
                };
                if req.a == 0 || req.a > 1024 { return Answer::status(Status::Bad, "invalid inventory page size"); }
                (|| -> io::Result<Vec<u8>> {
                    let mut names = Vec::new();
                    let mut cursor = after.to_owned();
                    while names.len() < req.a as usize {
                        let page = s.list_page(&req.name, &cursor, req.a as usize - names.len())?;
                        let Some(last) = page.last() else { break; };
                        if last <= &cursor { return Err(io::Error::new(io::ErrorKind::InvalidData, "nonprogressing inventory")); }
                        cursor = last.clone();
                        names.extend(page.into_iter().filter(|n| !reserved(n)));
                    }
                    Ok(names_body(&names))
                })()
            }
            // records are written once and dropped, never changed or lost at once
            Op::Put if role == Role::Owner && crate::records::holds(inner) => return self.put_record(&req.name, inner, &req.body),
            Op::Delete if crate::records::holds(inner) => {
                let _one = self.records.lock().unwrap_or_else(|e| e.into_inner());
                crate::records::drop_one(s.as_ref(), &req.name[..req.name.len() - inner.len()], inner, now()).map(|_| vec![])
            }
            Op::Delete => s.delete(&req.name).map(|_| vec![]),
            Op::Put if role == Role::Owner && top(inner) == "keep" => {
                return self.put_keep(owner, &req.name, inner, &req.body)
            }
            // one name, one content: a device whose folder is older than
            // the box may not put other bytes over a sound piece, nor a
            // record of other content over the one here. Said as
            // Refused with a text of its own: a status this version adds
            // would not open for a client that does not know it
            Op::Put if role == Role::Owner => {
                let record = parse_stripe_name(inner).is_some();
                let one = (record || parse_piece_name(inner).is_some()).then(|| self.one_put(&req.name));
                let held = match s.get(&req.name) {
                    Err(e) if one.is_some() && e.kind() != io::ErrorKind::NotFound => return io_answer(e),
                    held => held,
                };
                match if record { self.keeps_record(owner.as_ref(), &held, inner, &req.body) } else { Ok(other_piece(held, inner, &req.body)) } {
                    Ok(false) => {}
                    Ok(true) => return Answer::status(Status::Refused, OTHER_PIECE),
                    Err(e) => return io_answer(e),
                }
                s.put(&req.name, &req.body).map(|_| vec![])
            }
            Op::Put => return self.put_from_box(req.from, owner, &req.name, inner, &req.body),
            Op::Spot => return self.spot(owner, inner, req.a, req.b),
            Op::Binding | Op::Reach | Op::Home | Op::Place | Op::People | Op::Contact => return Answer::status(Status::Bad, "answered above"),
        };
        match r {
            Ok(body) => Answer::ok(body),
            Err(e) => io_answer(e),
        }
    }

    // A new device has no key the box knows: it may leave one small join
    // request, read the answer an owner's device leaves beside it, and clear
    // both away; each request belongs to the key that left it. A request is
    // named by a tag from the join code's secret, so only a device that was
    // shown the code finds it: the box lists none. A device of an owner this
    // box serves (`answerer`) may read a request it names and answer it,
    // once; it may not delete it, nor answer it again.
    fn join(&self, req: &Request, answerer: bool) -> Answer {
        let Some((id, kind)) = join_kind(&req.name) else {
            return Answer::status(Status::Refused, "not allowed");
        };
        let mine = format!("{JOIN_KEYS}{id}");
        let request = format!("join/{id}");
        let owner = self.store.get(&mine).ok();
        let owned = owner.as_deref() == Some(&req.from[..]);
        let theirs = matches!(kind, JoinPart::Answer | JoinPart::Boxes);
        let r = match req.op {
            Op::Put if theirs && !answerer => {
                return Answer::status(Status::Refused, "answers are the owner's")
            }
            // the approving device's answer and boxes, once each, to a request here
            Op::Put if theirs => {
                if !self.store.exists(&request).unwrap_or(false) {
                    return Answer::status(Status::NotFound, "no such join request");
                }
                if self.store.exists(&req.name).unwrap_or(true) {
                    return Answer::status(Status::Refused, "already answered");
                }
                if req.body.len() > MOST_JOIN {
                    return Answer::status(Status::Refused, "too large for a join answer");
                }
                self.store.put(&req.name, &req.body).map(|_| vec![])
            }
            // the new device's co-signature of its way, beside its own request
            Op::Put if kind == JoinPart::Way => {
                if !owned {
                    return Answer::status(Status::Refused, "another device's request");
                }
                if req.body.len() > MOST_JOIN {
                    return Answer::status(Status::Refused, "too large for a join request");
                }
                self.store.put(&req.name, &req.body).map(|_| vec![])
            }
            Op::Put => {
                if owner.is_some() && !owned {
                    return Answer::status(Status::Refused, "another device's request");
                }
                if req.body.len() > MOST_JOIN {
                    return Answer::status(Status::Refused, "too large for a join request");
                }
                let pending = self.store.list("join/").map(|l| l.iter().filter(|n| !n.contains('.')).count()).unwrap_or(0);
                if owner.is_none() && pending >= MOST_JOINS {
                    return Answer::status(Status::Refused, "too many join requests waiting");
                }
                self.store
                    .put(&mine, &req.from)
                    .and_then(|_| self.store.put(&req.name, &req.body))
                    .map(|_| vec![])
            }
            Op::Delete if !owned => {
                return Answer::status(Status::Refused, "another device's request")
            }
            Op::Delete => {
                // clearing the request clears all beside it and who owned it
                let r = self.store.delete(&req.name);
                if kind == JoinPart::Request {
                    for part in ["answer", "boxes", "way"] {
                        let _ = self.store.delete(&format!("{request}.{part}"));
                    }
                    let _ = self.store.delete(&mine);
                }
                r.map(|_| vec![])
            }
            // the request and its way: its maker, and the owner's device approving it
            Op::Get | Op::Range | Op::Exists if !theirs && !answerer && !owned => {
                return Answer::status(Status::Refused, "not allowed")
            }
            Op::Get => crate::resource::get(self.store.as_ref(), &req.name),
            Op::Range => self
                .store
                .get_range(&req.name, req.a, req.b.min(MOST_JOIN as u64)),
            Op::Exists => self.store.exists(&req.name).map(|b| vec![b as u8]),
            _ => return Answer::status(Status::Refused, "not allowed"),
        };
        match r {
            Ok(body) => Answer::ok(body),
            Err(e) => io_answer(e),
        }
    }

    // An owner's account, from anyone: it must be that owner's (every link
    // signed as core::account::chain_ok says, the first by the owner key its
    // space is named for) and extend the one kept here, so an old one put
    // back cannot bring back a revoked device.
    fn put_account(&self, owner: &Key, name: &str, body: &[u8]) -> Answer {
        // the chain held here again: nothing to check or do
        if self.store.get(name).ok().as_deref() == Some(body) {
            return Answer::ok(vec![]);
        }
        let Ok(new) = Account::decode(body) else {
            return Answer::status(Status::Refused, "not an account");
        };
        if new.owner != *owner || !new.valid() {
            return Answer::status(Status::Refused, "not that owner's account");
        }
        // every check runs before the lock: no request holds the other
        // owners' requests up for its checks; under the lock the chain and
        // head here must still be the ones checked
        let head_name = format!("{}{ACCOUNT_HEAD}", owner_prefix(owner));
        let held_bytes = self.store.get(name).ok();
        let head = self.store.get(&head_name).ok();
        // the chain held was checked when it was stored: checked again only
        // when this box has not seen those bytes pass (a restart, a copy)
        let held_hash = held_bytes.as_deref().map(|b| *blake3::hash(b).as_bytes());
        let known = held_hash.is_some()
            && self.checked.lock().unwrap_or_else(|e| e.into_inner()).get(owner) == held_hash.as_ref();
        let held = held_bytes
            .as_deref()
            .and_then(|b| Account::decode(b).ok())
            .filter(|a| a.owner == *owner && (known || a.valid()));
        // the chain held, while it is the head the box remembers; the head
        // alone otherwise, and then only its exact extension
        // a chain from a checkpoint this box cannot line up with the one held:
        // only when the users log holds that checkpoint's root
        let holds = |r: &Key| self.roots.as_ref().is_some_and(|g| g.check(owner, r, crate::wire::now()) == crate::removed::RootSays::Holds);
        let anchor = new.base().and_then(|c| [new.root(), c.root].into_iter().find(|r| holds(r)));
        let taken = match (&held, &head) {
            (Some(old), Some(h)) if old.is_head(h) => new.replaces_anchored(old, anchor.as_ref()),
            (Some(old), None) => new.replaces_anchored(old, anchor.as_ref()),
            (_, Some(h)) => new.reaches(h),
            (None, None) => true,
        };
        // and only at the root the users log holds for this account: an old
        // key's own history, or a branch the race would take back, has
        // another root and is refused
        if taken {
            use crate::removed::RootSays;
            let says = match &self.roots {
                Some(g) => g.check(owner, &new.root(), crate::wire::now()),
                None => RootSays::Absent,
            };
            let refused = match says {
                RootSays::Holds => None,
                // no word from a users log: the first root only, never a hand-over
                RootSays::Absent if new.root() == *owner => None,
                RootSays::Absent => Some("a hand-over is taken only at the root a users log holds"),
                RootSays::Not => Some("not the root the users log holds for this account"),
                // the log unreadable: what is held stays, and only an extension
                // at the root held that adds no one (a revoke) is taken, unless
                // the last table read says the log moved on from that root
                RootSays::Unread
                    if held.as_ref().is_some_and(|old| {
                        // a true extension of what is held, at its root, keeping
                        // each device as it was (its signing and sealing keys)
                        new.extends(old)
                            && old.root() == new.root()
                            && new.devices().iter().all(|d| old.devices().iter().any(|o| o.sign == d.sign && o.seal == d.seal))
                    }) && !self.roots.as_ref().is_some_and(|g| g.refuses(owner, &new.root(), crate::wire::now())) =>
                {
                    None
                }
                RootSays::Unread => Some("the users log cannot be read now: try again"),
            };
            if let Some(why) = refused {
                return Answer::status(Status::Refused, why);
            }
        }
        let mut all = self.signers.lock().unwrap_or_else(|e| e.into_inner());
        if self.store.get(name).ok() != held_bytes || self.store.get(&head_name).ok() != head {
            return Answer::status(Status::Refused, "the account here changed meanwhile: try again");
        }
        if !taken {
            return Answer::status(Status::Refused, "not newer than the account here");
        }
        // kept from its newest checkpoint on: the links before it are no
        // longer read (docs/design/storage.md, Checkpoints)
        let new = new.compacted();
        let body = &new.encode();
        if let Err(e) = self
            .store
            .put(name, body)
            .and_then(|_| self.store.put(&head_name, &new.head()))
        {
            return io_answer(e);
        }
        all.insert(*owner, new.signers());
        self.checked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(*owner, *blake3::hash(body).as_bytes());
        Answer::ok(vec![])
    }

    // Whether the stripe record held stays, `body` naming other content. One
    // that counts now takes the place of a removed signer's, which nobody
    // reads, unless a piece of it is here. A signer the account here never
    // named may be a device this box has not heard of yet: its record stays
    fn keeps_record(&self, owner: Option<&Key>, held: &io::Result<Vec<u8>>, inner: &str, body: &[u8]) -> io::Result<bool> {
        let Some((held, new)) = other_record(held, inner, body) else { return Ok(false) };
        match owner {
            Some(o) if new.valid(&self.signers_now(o)) && self.signed_before(o, &held.signer) => self.holds_piece_of(o, &held, &new),
            _ => Ok(true),
        }
    }

    // Whether a piece here is one `held` names and `new` does not: what it was
    // written for, and may not have been signed again yet. A damaged one counts
    fn holds_piece_of(&self, owner: &Key, held: &Stripe, new: &Stripe) -> io::Result<bool> {
        for (i, (theirs, ours)) in held.fingerprints.iter().zip(&new.fingerprints).enumerate() {
            let name = format!("{}{}", owner_prefix(owner), piece_name(&held.bundle, held.k, held.m, i as u32));
            if theirs != ours && read_or_none(self.store.get(&name))?.is_some_and(|p| own_fingerprint(&p).is_none_or(|(fp, _)| fp == *theirs)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // `key` was a device or the root of `owner`, by the account here, and is
    // neither now
    fn signed_before(&self, owner: &Key, key: &Key) -> bool {
        let Ok(bytes) = self.store.get(&format!("{}{ACCOUNT}", owner_prefix(owner))) else { return false };
        let Some(a) = Account::decode(&bytes).ok().filter(|a| a.owner == *owner && a.valid()) else { return false };
        let ever = a.owner == *key
            || a.links.iter().any(|l| {
                l.devices.iter().any(|d| d.sign == *key)
                    || l.hand_over.as_ref().is_some_and(|h| h.root == *key)
                    || l.checkpoint.as_ref().is_some_and(|c| c.devices.contains(key) || c.roots.contains(key))
            });
        ever && !a.signers().accepts(key)
    }

    fn one_put(&self, name: &str) -> std::sync::MutexGuard<'_, ()> {
        let at = blake3::hash(name.as_bytes()).as_bytes()[0] as usize % self.name_puts.len();
        self.name_puts[at].lock().unwrap_or_else(|e| e.into_inner())
    }

    fn record(&self, owner: &Key, bundle: &Hash, k: u32, m: u32) -> Option<Stripe> {
        let name = format!("{}{}", owner_prefix(owner), stripe_name(bundle, k, m));
        let bytes = self.store.get(&name).ok()?;
        let signers = self.signers_now(owner);
        Stripe::decode(&bytes).ok().filter(|s| s.valid(&signers))
    }

    // Another box sends what the owner signed, or nothing. A rebuilt piece
    // arrives before the record naming its new home: it waits aside until a
    // record whose fingerprint it matches comes, and is then filed.
    fn existing_repair(&self, owner: &Key, inner: &str, body: &[u8]) -> bool {
        if let Some((bundle, k, m, index)) = parse_piece_name(inner) {
            return self.record(owner, &bundle, k, m).is_some_and(|st|
                own_fingerprint(body).is_some_and(|(fp, _)| st.fingerprints.get(index as usize) == Some(&fp)));
        }
        if let Some((bundle, k, m)) = parse_stripe_name(inner) {
            return self.record(owner, &bundle, k, m).is_some_and(|old|
                Stripe::decode(body).is_ok_and(|new| old.content_commitment() == new.content_commitment()));
        }
        if let Some((bundle, k, m, piece)) = commonty_storage::repair::parse_receipt_name(inner) {
            return Receipt::decode(body).is_ok_and(|r| self.receipt_fits(owner, &r, &bundle, k, m, piece));
        }
        false
    }

    fn put_from_box(&self, from: Key, owner: Option<Key>, name: &str, inner: &str, body: &[u8]) -> Answer {
        let Some(owner) = owner else {
            return Answer::status(Status::Refused, "not in an owner's space");
        };
        if let Some((bundle, k, m, index)) = parse_piece_name(inner) {
            let Some((fp, h)) = own_fingerprint(body) else {
                return Answer::status(Status::Refused, "not a whole piece");
            };
            if (h.bundle, h.k, h.m, h.index) != (bundle, k, m, index) {
                return Answer::status(Status::Refused, "piece filed under another name");
            }
            // of two boxes that send two pieces of a stripe, the second waits
            // until it may have heard of the first. A box told no picks again
            // in its next round
            let set = (self.me, owner, bundle, k, m);
            let fits = |st: &Stripe| st.fingerprints.get(index as usize) == Some(&fp);
            let held = self.record(&owner, &bundle, k, m);
            if held.as_ref().is_none_or(fits) && !arrives(&ARRIVED, set, index, from, &self.store, now(), self.unheard_for) {
                return Answer::status(Status::Refused, "this box takes another piece of that stripe");
            }
            let r = match held {
                Some(st) if fits(&st) => {
                    let _one = self.one_put(name);
                    self.store.put(name, body)
                }
                Some(_) => return Answer::status(Status::Refused, "not the owner's piece"),
                None => {
                    if self.staged_bytes().saturating_add(body.len() as u64) > self.staged_limit {
                        arrived(&set);
                        return Answer::status(Status::Refused, "too much waiting for records");
                    }
                    let staged = staged_name(name);
                    // before it is written, so no round takes it for an old one
                    self.staged.lock().unwrap_or_else(|e| e.into_inner()).insert(staged.clone(), (Instant::now(), Duration::ZERO));
                    self.store.put(&staged, body)
                }
            };
            arrived(&set);
            return match r {
                Ok(()) => Answer::ok(vec![]),
                Err(e) => io_answer(e),
            };
        }
        if let Some(named) = parse_stripe_name(inner) {
            let Ok(st) = Stripe::decode(body) else {
                return Answer::status(Status::Refused, "not a stripe record");
            };
            if !st.valid(&self.signers_now(&owner)) || (st.bundle, st.k, st.m) != named {
                return Answer::status(Status::Refused, "not signed by the owner");
            }
            let one = self.one_put(name);
            let held = match self.store.get(name) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return io_answer(e),
                held => held,
            };
            match self.keeps_record(Some(&owner), &held, inner, body) {
                Ok(false) => {}
                Ok(true) => return Answer::status(Status::Refused, OTHER_PIECE),
                Err(e) => return io_answer(e),
            }
            // the number and the holders of a record of other content say
            // nothing of this one's
            let old = held.ok().and_then(|b| Stripe::decode(&b).ok()).filter(|o| o.content_commitment() == st.content_commitment());
            if old.as_ref().is_some_and(|o| o.rev > st.rev) {
                return Answer::status(Status::Refused, "an older record");
            }
            if let Err(e) = self.store.put(name, body) {
                return io_answer(e);
            }
            // `file_staged` takes the lock of each piece it files
            drop(one);
            // what the sender found: this box's next round asks for the rest
            for place in old.iter().flat_map(|o| commonty_storage::repair::emptied(o, &st)) {
                let _ = self.store.put(&format!("{}{}", owner_prefix(&owner), commonty_storage::repair::emptied_name(place)), b"1");
            }
            self.file_staged(&owner, &st);
            return Answer::ok(vec![]);
        }
        if inner.starts_with("receipts/") {
            return self.put_receipt(name, inner, body);
        }
        Answer::status(
            Status::Refused,
            "boxes send pieces, records and receipts only",
        )
    }

    // a receipt the arbiter signed, filed under its own name, never replaced
    // by an older one
    // the owner's keep record, never over a newer one: an old record put back
    // cannot bring back an old decision
    // one records put at a time: the look and the write are one
    fn put_record(&self, name: &str, inner: &str, body: &[u8]) -> Answer {
        let _one = self.records.lock().unwrap_or_else(|e| e.into_inner());
        match crate::records::put(self.store.as_ref(), name, inner, body) {
            Ok(crate::records::Put::Stored) => Answer::ok(vec![]),
            Ok(crate::records::Put::Held) => Answer::status(Status::Refused, "written once: something else is there"),
            Ok(crate::records::Put::Unsigned) => Answer::status(Status::Refused, "not a signed records object"),
            Err(e) => io_answer(e),
        }
    }

    fn put_keep(&self, owner: Option<Key>, name: &str, inner: &str, body: &[u8]) -> Answer {
        let Some(owner) = owner else {
            return Answer::status(Status::Refused, "not in an owner's space");
        };
        let Ok(kp) = Keep::decode(body) else {
            return Answer::status(Status::Refused, "not a keep record");
        };
        if keep_name(&kp.bundle, kp.k, kp.m) != inner || !kp.valid(&self.signers_now(&owner)) {
            return Answer::status(Status::Refused, "not signed by the owner");
        }
        let _one = self.one_put(name);
        if let Ok(old) = self.store.get(name) {
            if Keep::decode(&old).is_ok_and(|o| o.rev > kp.rev) {
                return Answer::status(Status::Refused, "an older keep record");
            }
        }
        match self.store.put(name, body) {
            Ok(()) => Answer::ok(vec![]),
            Err(e) => io_answer(e),
        }
    }

    // the stripe record's name and the piece whose id is `id`, by the
    // receipts in `owner`'s space: a rebuilt piece always has one beside it
    fn piece_of_id(&self, owner: &Key, id: &[u8; 32]) -> Option<(String, u64)> {
        let space = Scoped::new(self.store.clone(), owner);
        space.list("receipts/").ok()?.into_iter().find_map(|name| {
            let (bundle, k, m, piece) = commonty_storage::repair::parse_receipt_name(&name)?;
            let r = Receipt::decode(&space.get(&name).ok()?).ok()?;
            let named = self.record(owner, &bundle, k, m)?.fingerprints.get(piece as usize).is_some_and(|fp| commonty_storage::repair::piece_id(fp) == *id);
            (named && self.receipt_fits(owner, &r, &bundle, k, m, piece)).then(|| (stripe_name(&bundle, k, m), piece))
        })
    }

    // the receipt is of piece `piece` of that stripe in `owner`'s space, by
    // the id of its fingerprint in the owner's signed record
    fn receipt_fits(&self, owner: &Key, r: &Receipt, bundle: &[u8; 32], k: u32, m: u32, piece: u64) -> bool {
        self.record(owner, bundle, k, m)
            .and_then(|st| commonty_storage::repair::Lease::of(*owner, &st, piece))
            .is_some_and(|l| r.matches(&l))
    }

    fn put_receipt(&self, name: &str, inner: &str, body: &[u8]) -> Answer {
        let Some(key) = self.arbiter else {
            return Answer::status(Status::Refused, "this box knows no arbiter");
        };
        let Ok(r) = Receipt::decode(body) else {
            return Answer::status(Status::Refused, "not a receipt");
        };
        let Some((bundle, k, m, piece)) = commonty_storage::repair::parse_receipt_name(inner) else {
            return Answer::status(Status::Refused, "not a receipt's name");
        };
        if !r.signed_by(&key) {
            return Answer::status(Status::Refused, "not signed by the arbiter");
        }
        if r.stripe.is_some_and(|p| (p.bundle, p.k, p.m, p.piece) != (bundle, k, m, piece)) {
            return Answer::status(Status::Refused, "the receipt of another piece");
        }
        // the receipt names the piece by its id alone: it must be the id of
        // the piece its name says, when the record of that stripe is here
        if let Some(owner) = owner_parts(name).map(|(o, _)| o) {
            if self.record(&owner, &bundle, k, m).is_some() && !self.receipt_fits(&owner, &r, &bundle, k, m, piece) {
                return Answer::status(Status::Refused, "the receipt of another piece");
            }
        }
        let _one = self.one_put(name);
        if let Ok(old) = self.store.get(name) {
            // the two kinds of receipt count apart (repair.rs, Receipt)
            if Receipt::decode(&old).is_ok_and(|o| o.stripe.is_some() == r.stripe.is_some() && o.gen > r.gen) {
                return Answer::status(Status::Refused, "an older receipt");
            }
        }
        match self.store.put(name, body) {
            Ok(()) => Answer::ok(vec![]),
            Err(e) => io_answer(e),
        }
    }

    fn file_staged(&self, owner: &Key, st: &Stripe) {
        for i in 0..st.n() {
            let name = format!(
                "{}{}",
                owner_prefix(owner),
                piece_name(&st.bundle, st.k, st.m, i)
            );
            let staged = staged_name(&name);
            let Ok(bytes) = self.store.get(&staged) else {
                continue;
            };
            let _one = self.one_put(&name);
            if own_fingerprint(&bytes)
                .is_some_and(|(fp, _)| st.fingerprints.get(i as usize) == Some(&fp))
                && self.store.put(&name, &bytes).is_err()
            {
                continue;
            }
            let _ = self.store.delete(&staged);
        }
    }

    fn staged_bytes(&self) -> u64 {
        self.store.list(STAGED).unwrap_or_default().iter()
            .filter_map(|name| self.store.get(name).ok())
            .map(|bytes| bytes.len() as u64).sum()
    }

    // public pieces no record keeps any more (public.rs)
    pub fn sweep_public(&self) -> usize {
        self.public.as_ref().map_or(0, |g| g.sweep(&self.store, crate::wire::now()))
    }

    pub fn sweep_public_checked(&self) -> io::Result<usize> {
        self.public.as_ref().map_or(Ok(0), |g| g.sweep_checked(&self.store, crate::wire::now()))
    }

    // Pieces that waited a day for a record that never came stop counting
    // against the limit; whoever rebuilt one sends it again. Their bytes are
    // kept as long as any removed bytes are (retention).
    pub fn expire_staged(&self) -> usize {
        self.expire_staged_after(Duration::from_secs(STAGED_FOR))
    }

    fn expire_staged_after(&self, wait: Duration) -> usize {
        let mut since = self.staged.lock().unwrap_or_else(|e| e.into_inner());
        let names = self.store.list(STAGED).unwrap_or_default();
        let listed: HashSet<&str> = names.iter().map(String::as_str).collect();
        since.retain(|name, _| listed.contains(name.as_str()));
        let mut gone = 0;
        for name in &names {
            // one from before this server started is as old as its file; a
            // file that cannot be asked starts its day now
            let (seen, already) = *since.entry(name.clone()).or_insert_with(|| {
                let written = std::fs::metadata(self.store.root().join(name)).and_then(|m| m.modified());
                let already = written.ok().and_then(|at| at.elapsed().ok()).unwrap_or_default();
                (Instant::now(), already)
            });
            if already + seen.elapsed() >= wait && self.store.delete(name).is_ok() {
                since.remove(name);
                gone += 1;
            }
        }
        gone
    }

    fn spot(&self, owner: Option<Key>, inner: &str, index: u64, leaf: u64) -> Answer {
        // the Worker's check names a rebuilt piece by its id alone
        // (docs/design/addresses.md, Repair): the receipt beside it says
        // which piece of which stripe it is, here and nowhere else
        if let (Some(o), Some(id)) = (owner, inner.strip_prefix("ids/").and_then(unhex)) {
            return match self.piece_of_id(&o, &id) {
                Some((name, piece)) => self.spot(owner, &name, piece, leaf),
                None => Answer::status(Status::NotFound, "no such piece"),
            };
        }
        let (Some(owner), Some((bundle, k, m))) = (owner, parse_stripe_name(inner)) else {
            return Answer::status(Status::Bad, "not a stripe record name");
        };
        let Some(st) = self.record(&owner, &bundle, k, m) else {
            return Answer::status(Status::NotFound, "no such record");
        };
        let Ok(index) = u32::try_from(index) else {
            return Answer::status(Status::Bad, "no such piece");
        };
        let space = Scoped::new(self.store.clone(), &owner);
        match spot::answer(&space, &st, index, leaf) {
            Some(a) => Answer::ok(spot_body(&a)),
            None => Answer::status(Status::NotFound, "no such piece or block"),
        }
    }
}

// "join/<32 hex>" or "join/<32 hex>.answer": the request's tag, and which
pub fn join_parts(name: &str) -> Option<(&str, bool)> {
    join_kind(name).map(|(id, k)| (id, k != JoinPart::Request && k != JoinPart::Way))
}

// What a join name holds: the new device's request, and its co-signature of
// the way the users Worker adds (`.way`), both its own; the approving
// device's answer, and the boxes it seals to the new device (`.boxes`), both
// an owner's device's. The same as the users Worker's mailbox keeps, so a
// device is added with the Worker out of reach (accounts.md, Names: copies);
// each is checked by whoever reads it (MACs with the code's secret, sealed
// to the new device, the way's signature checked by the Worker)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinPart {
    Request,
    Way,
    Answer,
    Boxes,
}

pub fn join_kind(name: &str) -> Option<(&str, JoinPart)> {
    let rest = name.strip_prefix("join/")?;
    let (id, kind) = if let Some(id) = rest.strip_suffix(".answer") {
        (id, JoinPart::Answer)
    } else if let Some(id) = rest.strip_suffix(".boxes") {
        (id, JoinPart::Boxes)
    } else if let Some(id) = rest.strip_suffix(".way") {
        (id, JoinPart::Way)
    } else {
        (rest, JoinPart::Request)
    };
    let ok = id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    ok.then_some((id, kind))
}

/// Whether a request is what only an add key asks (docs/design/add-key.md)
pub(crate) fn an_upload(req: &Request) -> bool {
    owner_parts(&req.name).is_some_and(|(_, inner)| adds(req, inner))
}

// what an add key may ask at all: to put down a part of its own drop, or
// whether one is there whole
fn adds(req: &Request, inner: &str) -> bool {
    matches!(req.op, Op::Put | Op::Exists) && commonty_storage::adder::its_own(inner, &req.from)
}

// `inner` is the name within an owner's space (the whole name outside one)
fn allowed(role: Role, op: Op, inner: &str, name: &str) -> bool {
    // names here have passed shape_ok: the first segment is the whole story
    let under = |dir: &str| top(inner) == dir && inner.len() > dir.len();
    let data = under("pieces") || under("stripes") || under("receipts");
    match (role, op) {
        (Role::Owner, _) => true,
        (Role::Adder, _) => matches!(op, Op::Put | Op::Exists) && commonty_storage::adder::drop_parts(inner).is_some(),
        // the reach book: boxes of the list; never the Worker, never a stranger
        (Role::Peer, Op::Reach) => true,
        // what it names was looked up as its role was
        (Role::Contact, _) => matches!(op, Op::Get | Op::Range | Op::Exists) && crate::shared::referenced_bundle(inner).is_some(),
        (_, Op::Reach | Op::Home | Op::Place | Op::People | Op::Contact) => false,
        (_, Op::Free | Op::Binding | Op::Disks | Op::RetentionAuthority | Op::RetentionCapability) => true,
        (_, Op::Spot) => under("stripes") || under("ids"),
        // a box reads its siblings' keep records, to refuse an older one of its own
        (Role::Peer, Op::Get | Op::Exists) => data || under("keep") || inner == ACCOUNT,
        (Role::Peer, Op::Range | Op::List | Op::ListPage | Op::Put) => data,
        // the Worker reads keep records too: a piece moved away is not a
        // failure; and the account, to know whose signatures count
        (Role::Checker, Op::Get) => under("stripes") || under("keep") || inner == ACCOUNT,
        (Role::Checker, Op::List | Op::ListPage | Op::Exists) => under("stripes"),
        (Role::Stranger, Op::Put | Op::Delete) => join_parts(name).is_some(),
        (Role::Stranger, Op::Get | Op::Range | Op::Exists) => {
            join_parts(name).is_some_and(|(_, answer)| answer)
        }
        _ => false,
    }
}

// "o/<64 lowercase hex>/<name>": the owner whose space it is, and the name in it
pub fn owner_parts(name: &str) -> Option<(Key, &str)> {
    let rest = name.strip_prefix("o/")?;
    let (h, inner) = rest.split_once('/')?;
    if h.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some((unhex(h)?, inner))
}

// a spot check's answer on the wire: the block, then the path, each step a
// flag and, when set, a hash
pub fn spot_body(a: &spot::Answer) -> Vec<u8> {
    let mut w = Writer::default();
    w.bytes(&a.block);
    w.u64(a.path.len() as u64);
    for p in &a.path {
        match p {
            Some(h) => {
                w.u8(1);
                w.raw(h);
            }
            None => w.u8(0),
        }
    }
    w.buf
}

pub fn spot_answer(body: &[u8]) -> Option<spot::Answer> {
    let mut r = commonty_storage::codec::Reader::new(body);
    let block = r.bytes().ok()?.to_vec();
    let n = r.count(1).ok()?;
    let mut path = Vec::with_capacity(n);
    for _ in 0..n {
        path.push(match r.u8().ok()? {
            1 => Some(r.hash().ok()?),
            _ => None,
        });
    }
    r.done().then_some(spot::Answer { block, path })
}

// A box that kept one owner's blobs at the top: moved into that owner's
// space, once, when it serves exactly one owner. Returns how many moved.
pub fn move_to_owner_space(root: &std::path::Path, owners: &[Key]) -> io::Result<usize> {
    let [owner] = owners else {
        return Ok(0);
    };
    let space = root.join(owner_prefix(owner));
    let mut moved = 0;
    for top in ["pieces", "stripes", "keep", "receipts", "index", ACCOUNT] {
        let from = root.join(top);
        if from.exists() && !space.join(top).exists() {
            fs::create_dir_all(&space)?;
            fs::rename(&from, space.join(top))?;
            moved += 1;
        }
    }
    Ok(moved)
}

#[cfg(test)]
mod staged_tests {
    use super::*;

    // rebuilt piece `i` of one stripe, sent to `s` by another box before its record
    fn send(s: &PieceServer, i: u32) -> Status {
        send_from(s, [9; 32], i)
    }
    fn send_from(s: &PieceServer, from: Key, i: u32) -> Status {
        let owner = [3; 32];
        let (body, _) = piece::make(&[7; 32], i, 2, 1, &vec![i as u8; 4096]);
        let inner = piece_name(&[7; 32], 2, 1, i);
        s.put_from_box(from, Some(owner), &format!("{}{inner}", owner_prefix(&owner)), &inner, &body).status
    }
    fn server(dir: &std::path::Path) -> PieceServer {
        let store = Arc::new(DirStore::create_local(dir).unwrap());
        // room for one such piece, not two
        PieceServer::new(store, SigningKey::from_bytes(&[8; 32]), &[], &[], &[], 6000)
    }
    fn waiting(s: &PieceServer) -> Vec<String> {
        s.store.list(STAGED).unwrap()
    }
    fn written_days_ago(dir: &std::path::Path, name: &str, days: u64) {
        let file = std::fs::File::options().write(true).open(dir.join(name)).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 86_400)).unwrap();
    }

    // Another piece of the stripe from another box: refused to the last of the
    // 20 minutes, or of the sixtieth of them where silence counts 60 times as
    // fast; said once until the box takes a piece of it again
    #[test]
    fn another_piece_waits_as_long_as_silence_is_counted() {
        for (n, scale, wait) in [(101u8, 1, 1200), (102, 60, 20)] {
            let tmp = tempfile::tempdir().unwrap();
            let store = Arc::new(DirStore::create_local(tmp.path()).unwrap());
            let s = PieceServer::new(store, SigningKey::from_bytes(&[n; 32]), &[], &[], &[], 6000).with_time_scale(scale);
            let set: Arriving = (s.me, [n; 32], [7; 32], 2, 1);
            let all = Mutex::new(Arrived::new());
            let sends = |index: u32, from: u8, t: u64| arrives(&all, set, index, [from; 32], &s.store, t, s.unheard_for);
            let said = || all.lock().unwrap().get(&set).map(|n| n.said);
            assert!(sends(0, 10, 0));
            s.store.put(&format!("{}{}", owner_prefix(&set.1), piece_name(&set.2, 2, 1, 0)), b"x").unwrap();
            all.lock().unwrap().get_mut(&set).unwrap().ended = 1;
            assert_eq!(said(), Some(false));
            assert!(!sends(1, 11, wait - 1) && said() == Some(true), "scale {scale}");
            assert!(sends(1, 11, wait) && said() == Some(false), "scale {scale}");
        }
    }

    // Stale pieces stayed for good (the clean-up did nothing), and once they
    // added up to the limit the box refused every later one.
    #[test]
    fn a_piece_whose_record_never_came_makes_room_after_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let s = server(dir.path());
        assert_eq!(send(&s, 0), Status::Ok);
        assert_eq!(send(&s, 1), Status::Refused);
        assert_eq!(s.expire_staged(), 0, "not yet a day");
        assert_eq!(s.expire_staged_after(Duration::ZERO), 1);
        assert!(waiting(&s).is_empty());
        assert_eq!(send(&s, 1), Status::Ok);
    }

    #[test]
    fn a_piece_of_no_stripe_there_can_be_has_no_name() {
        let parses = |k, m, i| parse_piece_name(&piece_name(&[7; 32], k, m, i)) == Some(([7; 32], k, m, i));
        assert!(parses(1, 0, 0) && parses(2, 1, 2) && parses(254, 1, 254) && parses(255, 0, 254));
        assert!(!parses(0, 1, 0) && !parses(0, 0, 0));
        assert!(!parses(2, 1, 3) && !parses(1, 0, 1) && !parses(2, 1, u32::MAX));
        assert!(!parses(255, 1, 0) && !parses(256, 0, 0) && !parses(1, 255, 0));
        assert!(!parses(u32::MAX, 1, 0) && !parses(1, u32::MAX, 0) && !parses(u32::MAX, u32::MAX, 0));
        // nor does a box take one under such a name
        let dir = tempfile::tempdir().unwrap();
        let s = server(dir.path());
        let owner = [3; 32];
        for (k, m, i) in [(2, u32::MAX - 2, 0), (2, 1, 3), (0, 3, 0)] {
            let inner = piece_name(&[7; 32], k, m, i);
            let (body, _) = piece::make(&[7; 32], i, k, m, &[1; 4096]);
            assert_eq!(s.put_from_box([9; 32], Some(owner), &format!("{}{inner}", owner_prefix(&owner)), &inner, &body).status, Status::Refused);
        }
        assert!(waiting(&s).is_empty());
    }

    // a piece there was no room for keeps no other box's piece out
    #[test]
    fn a_piece_not_taken_holds_up_no_other_box() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DirStore::create_local(dir.path()).unwrap());
        let mut s = PieceServer::new(store, SigningKey::from_bytes(&[11; 32]), &[], &[], &[], 0);
        assert_eq!(send_from(&s, [9; 32], 0), Status::Refused);
        s.staged_limit = 1 << 20;
        assert_eq!(send_from(&s, [10; 32], 1), Status::Ok);
        assert_eq!(send_from(&s, [9; 32], 0), Status::Refused, "now another's is there");
    }

    // after a restart its age is the file's; one sent again counts from then,
    // though the bytes the box kept from before are older
    #[test]
    fn a_waiting_piece_is_timed_across_a_restart_and_from_when_it_was_last_sent() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(send(&server(dir.path()), 0), Status::Ok);
        let restarted = server(dir.path());
        assert_eq!(restarted.expire_staged(), 0);
        let name = waiting(&restarted).remove(0);
        written_days_ago(dir.path(), &name, 2);
        assert_eq!(server(dir.path()).expire_staged(), 1);
        let s = server(dir.path());
        assert_eq!(send(&s, 0), Status::Ok);
        written_days_ago(dir.path(), &name, 2);
        assert_eq!(s.expire_staged(), 0, "it has just arrived");
    }

    // the owner's device puts other bytes under a waiting piece's name while it
    // is filed, the disk busy: the piece its record names stays
    #[test]
    fn a_piece_being_filed_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let key = SigningKey::from_bytes(&[3; 32]);
        let owner = key.verifying_key().to_bytes();
        let store = Arc::new(DirStore::create_local(dir.path()).unwrap());
        let s = PieceServer::new(store, SigningKey::from_bytes(&[8; 32]), &[owner], &[], &[], 1 << 20);
        let name = format!("{}{}", owner_prefix(&owner), piece_name(&[7; 32], 2, 1, 0));
        let [right, other] = [1u8, 2].map(|byte| piece::make(&[7; 32], 0, 2, 1, &[byte; 4096]).0);
        s.store.put(&staged_name(&name), &right).unwrap();
        let st = Stripe {
            bundle: [7; 32],
            k: 2,
            m: 1,
            piece_len: 4096,
            len: 8192,
            fingerprints: vec![own_fingerprint(&right).unwrap().0; 3],
            roots: vec![],
            signer: owner,
            signature: [0; 64],
            rev: 1,
            holders: vec![],
        };
        let marker = fs::File::options().read(true).write(true).open(dir.path().join("commonty-box")).unwrap();
        let busy = commonty_storage::boxes::exclusive_file_lock(marker).unwrap();
        let frame = Request::new(Op::Put, &name, 0, 0, s.key(), other).seal(&key, now() + 1).unwrap();
        let said = std::thread::scope(|scope| {
            scope.spawn(|| s.file_staged(&owner, &st));
            std::thread::sleep(Duration::from_millis(300));
            let put = scope.spawn(|| s.handle(&frame));
            std::thread::sleep(Duration::from_millis(300));
            drop(busy);
            put.join().unwrap()
        });
        assert!(s.store.get(&name).unwrap() == right);
        let id = crate::wire::request_id(&frame).unwrap();
        assert_eq!(Answer::open(&said, &s.key(), &id).unwrap().status, Status::Refused);
        assert!(waiting(&s).is_empty());
    }
}

#[cfg(test)]
mod other_piece_tests {
    use super::*;

    // a sound piece stays; the same bytes again, and a piece that rotted, are taken
    #[test]
    fn only_a_sound_piece_keeps_its_name_from_other_content() {
        let bundle = [7u8; 32];
        let piece = |byte: u8| commonty_storage::pipeline::pieces(&bundle, &[byte; 1000], 2, 1).unwrap().1.remove(0).file;
        let name = commonty_storage::stripe::piece_name(&bundle, 2, 1, 0);
        let (held, other) = (piece(1), piece(2));
        assert!(other_piece(Ok(held.clone()), &name, &other));
        assert!(!other_piece(Ok(held.clone()), &name, &held), "the same piece again");
        let mut rotted = held.clone();
        *rotted.last_mut().unwrap() ^= 1;
        assert!(!other_piece(Ok(rotted), &name, &held), "a rotted piece is replaced");
        assert!(!other_piece(Err(io::ErrorKind::NotFound.into()), &name, &other));
        assert!(!other_piece(Ok(held), "index/0000000000000001", &other), "not a piece");
    }
}

#[cfg(test)]
mod replay_resource_tests {
    use super::*;
    const A: Party = Party::Member([1; 32]);
    const B: Party = Party::Member([2; 32]);
    fn ask(c: &mut ReplayCache, party: Party, n: u32, at: u64) -> Result<(), &'static str> {
        let mut nonce = [0; 16];
        nonce[..4].copy_from_slice(&n.to_le_bytes());
        let from = match party {
            Party::Fleet(k) | Party::Member(k) => k,
            Party::Other => [9; 32],
        };
        c.admit(&[party], &from, &nonce, at, at)
    }
    // how many of `party`'s are taken before one is refused
    fn flood(c: &mut ReplayCache, party: Party, at: u64) -> u32 {
        (0..).find(|n| ask(c, party, *n, at).is_err()).unwrap()
    }

    #[test]
    fn full_cache_refuses_new_work_without_forgetting_live_replays() {
        let mut cache = ReplayCache::new(4);
        assert_eq!(flood(&mut cache, A, 100), 2);
        assert_eq!(cache.admit(&[A], &[1; 32], &[0; 16], 100, 220), Err("repeated request"));
        assert_eq!(cache.seen.len(), 2);
        assert_eq!(ask(&mut cache, A, 7, 221), Ok(()));
        assert_eq!((cache.seen.len(), cache.held[&A], cache.pools), (1, 1, [0, 1, 0]), "the old ones are gone");
    }

    // One member asking without end, or many of them, leave room for whoever
    // comes next; the fleet's boxes and strangers have rooms of their own
    #[test]
    fn threat_nobody_fills_the_room_of_others() {
        let mut c = ReplayCache::new(1 << 10);
        assert_eq!(flood(&mut c, A, 100), 512, "one alone: half");
        assert_eq!(flood(&mut c, B, 100), 256, "the next: half of the rest");
        for n in 10..60 {
            assert!(flood(&mut c, Party::Member([n; 32]), 100) >= 8, "member {n} finds no room");
        }
        assert_eq!(flood(&mut c, Party::Fleet([3; 32]), 100), 512, "repair is not held up by members");
        assert_eq!(flood(&mut c, Party::Other, 100), 64);
        assert_eq!(flood(&mut c, Party::Fleet([4; 32]), 100), 256);
        // all of it comes back
        assert_eq!(ask(&mut c, A, 0, 300), Ok(()));
        assert_eq!((c.seen.len(), c.held.len(), c.expires.len(), c.pools), (1, 1, 1, [0, 1, 0]));
    }

    // Two accounts list one device: neither alone can have it refused
    #[test]
    fn a_device_two_accounts_list_is_refused_only_with_both_full() {
        let mut c = ReplayCache::new(1 << 10);
        flood(&mut c, A, 100);
        for n in 0..200u8 {
            assert_eq!(c.admit(&[A, B], &[5; 32], &[n; 16], 100, 100), Ok(()));
        }
        assert_eq!((c.held[&A], c.held[&B]), (512, 200), "the one with room pays");
        flood(&mut c, B, 100);
        assert!(c.admit(&[A, B], &[5; 32], &[250; 16], 100, 100).is_err());
    }

    // A request waits for the seen nonces while the clock goes on: past the
    // second its nonce is forgotten in, it is old, not new
    #[test]
    fn threat_a_replay_that_waited_for_the_lock_is_not_taken() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DirStore::create_local(dir.path()).unwrap());
        let s = PieceServer::new(store, SigningKey::from_bytes(&[8; 32]), &[], &[], &[], 1 << 20);
        s.started.store(0, Ordering::Relaxed);
        let mut req = Request::new(Op::Binding, "", 0, 0, s.key(), vec![]);
        req.time = 1_000;
        let clock = AtomicU64::new(1_000);
        let read = || clock.load(Ordering::SeqCst);
        assert_eq!(s.fresh_by(&req, read), None);
        clock.store(1_000 + SKEW, Ordering::SeqCst);
        assert_eq!(s.fresh_by(&req, read).as_deref(), Some("repeated request"));
        std::thread::scope(|scope| {
            let mut held = s.nonces.lock().unwrap();
            let replay = scope.spawn(|| s.fresh_by(&req, read));
            // it is waiting by now; the clock jumps, and the nonce is forgotten
            std::thread::sleep(std::time::Duration::from_millis(300));
            let later = 1_001 + SKEW;
            clock.store(later, Ordering::SeqCst);
            held.admit(&[A], &[1; 32], &[7; 16], later, later).unwrap();
            assert_eq!(held.seen.len(), 1);
            drop(held);
            assert!(replay.join().unwrap().is_some_and(|why| why.starts_with("stale request")));
        });
    }
}
