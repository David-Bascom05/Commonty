//! The box's side. It keeps nothing of its own: at each look it reads what
//! members' devices put in their spaces, checks whose it is, and serves it
//! from there. A label is served only for the account its username is.

use crate::{asked, deployment, part, service, PART, SITES};
use commonty_accounts::transport::{safe_url, Http};
use commonty_accounts::Users;
use commonty_buckets::public::{Chunk, Chunks};
use commonty_compute_core::sites::parse;
use commonty_site_names::{Signed as Named, Word};
use commonty_sites::bundle::starts;
use commonty_sites::record::{site_ok, Live, Signed};
use commonty_sites::serve::{router, Sites, Taken};
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::public::suspended_at;
use commonty_storage_net::copies::{copy_id, Placement};
use commonty_storage_net::front::Door;
use commonty_storage_net::service::signers_in;
use commonty_storage_net::site_list::{self, Here, Site};
use commonty_storage_net::site_visits::{self, All};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

type Key = [u8; 32];

/// One member's sites on a box, and the most their lists of files take in
/// its memory.
pub const MOST_SITES: usize = 100;
pub const MOST_LISTS: usize = 64 << 20;
/// The same of all members together.
const MOST_ALL: usize = 512 << 20;
/// What a look reads of one member's space. The box's store answers one or two
/// at a time and everything on the box asks it, so nobody's rubbish may keep
/// it busy; a member with more waits for the next looks.
const A_LOOK: u64 = 64 << 20;
/// What one question counts for, however short its answer.
const A_READ: u64 = 64 << 10;
/// Names asked of the store at once, the most it gives, and how often a look
/// asks for one member's: a hundred sites with all they keep have fewer.
const A_PAGE: usize = 1_024;
const MOST_PAGES: usize = 16;
/// Looks until a record that was no good is read again.
const AGAIN: u64 = 12;
const VISITS_EVERY: Duration = Duration::from_secs(60);
/// More than any placement is.
const PLACED: u64 = 64 << 10;

/// Reads for visitors at once, and how long one waits for its turn. The store
/// keeps this program a small queue.
const AT_ONCE: usize = 4;
const TURN: Duration = Duration::from_secs(20);

/// The turns to read.
struct Turns {
    left: Mutex<usize>,
    given_back: Condvar,
}

struct Turn<'a>(&'a Turns);

impl Turns {
    fn wait(&self) -> Option<Turn<'_>> {
        let left = self.left.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut left, _) = self.given_back.wait_timeout_while(left, TURN, |n| *n == 0).unwrap_or_else(PoisonError::into_inner);
        *left = left.checked_sub(1)?;
        Some(Turn(self))
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.left.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.0.given_back.notify_one();
    }
}
/// Words on domains read of one site.
const MOST_NAMES: usize = 16;

struct Held {
    owner: Key,
    len: usize,
}

pub struct Shown {
    data: Arc<dyn PieceStore>,
    pub sites: Arc<Sites>,
    /// Deployments by label and id: whose space their bytes are in.
    held: RwLock<HashMap<(String, String), Held>>,
    /// The live record taken last, by label, and whose the label is.
    last: Mutex<HashMap<String, (Key, String)>>,
    /// Live records that were no good, by name in their member's space: what
    /// they were judged with, and at which look.
    bad: Mutex<HashMap<(Key, String), (u64, u64)>>,
    looks: AtomicU64,
    turns: Turns,
    /// Who may suspend: the fleet's admins, as SSH public keys.
    admins: Vec<String>,
    /// The version of the list of what is suspended, once one look read it.
    suspended: Mutex<Option<u64>>,
    /// Whose word a domain is served by. None: no domains.
    controller: Option<Key>,
    /// Only the fleet's owner has sites, and only on boxes of theirs.
    owner_only: bool,
    /// The words of the last look, with the member each lay with.
    words: Mutex<Vec<(Key, Word)>>,
}

/// What is left of a member's share of a look.
struct Share(u64);

impl Share {
    fn get(&mut self, space: &Scoped, name: &str, most: u64) -> Option<Vec<u8>> {
        self.0 = self.0.checked_sub(A_READ)?;
        let got = space.get_range(name, 0, most).ok()?;
        self.0 = self.0.saturating_sub((got.len() as u64).saturating_sub(A_READ));
        Some(got)
    }
}

fn judged_with(keys: &[Key], all: &[String], label: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    (keys, newest(all, label, "d")).hash(&mut h);
    h.finish()
}

fn space(data: &Arc<dyn PieceStore>, owner: &Key) -> Scoped {
    Scoped::new(data.clone(), owner)
}

// the names in `dir` of a site, newest first
fn newest<'a>(all: &'a [String], label: &str, dir: &str) -> Vec<&'a String> {
    let at = format!("{SITES}{label}/{dir}/");
    let mut found: Vec<&String> = all.iter().filter(|n| n.starts_with(&at)).collect();
    found.sort_by(|a, b| b.cmp(a));
    found
}

/// Whether `label` is one `name` may have a site at: nobody else's, however it
/// is spelled.
fn theirs(label: &str, name: &str) -> bool {
    site_ok(label) && parse(label).is_some_and(|a| a.member == name)
}

/// The names of `member`'s sites, sorted, without their bundles' parts, and
/// whether that is all of them. What is no name of a site's costs a question,
/// not one for each: past where a page ended in such, the rest is not read.
fn names(space: &Scoped, member: &str) -> std::io::Result<(Vec<String>, bool)> {
    let (mut all, mut after) = (Vec::new(), String::new());
    for _ in 0..MOST_PAGES {
        let page = space.list_page(SITES, &after, A_PAGE)?;
        let whole = page.len() < A_PAGE;
        let part = |n: &str| n.strip_prefix(SITES).and_then(|n| n.split_once('/')).map(|(l, rest)| (l.to_string(), rest.starts_with("b/")));
        if let Some(last) = page.last() {
            after = match part(last) {
                // `0` comes right after `/`
                Some((label, _)) if !theirs(&label, member) => format!("{SITES}{label}0"),
                Some((label, true)) => format!("{SITES}{label}/b0"),
                _ => last.clone(),
            };
        }
        all.extend(page.into_iter().filter(|n| part(n).is_some_and(|(l, bundle)| !bundle && theirs(&l, member))));
        if whole {
            return Ok((all, true));
        }
    }
    Ok((all, false))
}

impl Shown {
    pub fn new(data: Arc<dyn PieceStore>, domain: &str, admins: Vec<String>, controller: Option<Key>) -> Shown {
        Shown { data, sites: Arc::new(Sites::new(domain)), held: RwLock::default(), last: Mutex::default(), bad: Mutex::default(), looks: AtomicU64::new(0), admins, suspended: Mutex::default(), controller, owner_only: false, words: Mutex::default(), turns: Turns { left: Mutex::new(AT_ONCE), given_back: Condvar::new() } }
    }

    /// Sites under Commonty's own domain (docs/design/sites.md, Under
    /// commonty.org for now): the caller looks at the owner's space alone, and
    /// a site is shown only where its placement keeps to the owner's boxes.
    pub fn owner_only(mut self, on: bool) -> Shown {
        self.owner_only = on;
        self
    }

    /// Takes what admins suspended, as this box's store has it now. One that
    /// cannot be read leaves the last one standing; false: none was ever read.
    pub fn suspend(&self) -> bool {
        let mut known = self.suspended.lock().unwrap_or_else(PoisonError::into_inner);
        match suspended_at(self.data.as_ref(), &self.admins) {
            Ok(found) => {
                let list = found.map(|f| f.1).unwrap_or_default();
                // a list lost from the store lifts nothing
                if known.is_none_or(|k| list.version > k) {
                    *known = Some(list.version);
                    self.sites.suspend(list.sites, list.files);
                }
            }
            Err(e) => eprintln!("commonty-site-box: what is suspended: {e}"),
        }
        known.is_some()
    }

    /// Looks once at the spaces of `members` (username, storage name). A
    /// space that cannot be read now goes on being served as it was. Nothing
    /// is served before it is known what is suspended.
    pub fn look(&self, members: &[(String, Key)]) -> BTreeMap<String, Door> {
        if !self.suspend() {
            return BTreeMap::new();
        }
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        self.looks.fetch_add(1, Ordering::Relaxed);
        let mut doors = BTreeMap::new();
        let mut keep = HashSet::new();
        let mut words = Vec::new();
        let mut before = self.words.lock().unwrap_or_else(PoisonError::into_inner);
        for (name, owner) in members {
            let space = space(&self.data, owner);
            let held = |keep: &mut HashSet<String>| keep.extend(last.iter().filter(|(_, (o, _))| o == owner).map(|(l, _)| l.clone()));
            let Ok((mut all, whole)) = names(&space, name) else {
                held(&mut keep);
                words.extend(before.iter().filter(|(o, _)| o == owner).cloned());
                continue;
            };
            if !whole {
                // what is served goes on being served; new ones past it wait
                held(&mut keep);
                eprintln!("commonty-site-box: {name}: more names under sites/ than a box looks at");
            }
            all.sort_unstable();
            let mut labels: Vec<&str> = all.iter().filter_map(|n| n.strip_prefix(SITES)?.split('/').next()).collect();
            labels.sort_unstable();
            labels.dedup();
            labels.truncate(MOST_SITES);
            if labels.is_empty() {
                continue;
            }
            let signers = signers_in(&space, owner);
            let keys: Vec<Key> = signers.devices.iter().copied().chain(signers.root).collect();
            let mut share = Share(A_LOOK);
            // every site's placement before any site's files: a site with much
            // to read must not leave the next one without its door
            let placed: Vec<Option<Placement>> = labels.iter().map(|label| {
                newest(&all, label, "placed").into_iter().find_map(|n| {
                    let p = Placement::from_json(&serde_json::from_slice(&share.get(&space, n, PLACED)?).ok()?)?;
                    (p.sig_ok() && signers.accepts(&p.signer) && p.owner == *owner && p.service == service(label)).then_some(p)
                })
            }).collect();
            for label in &labels {
                words.extend(self.words(&space, owner, label, &all, &mut share, &before));
            }
            self.bad.lock().unwrap_or_else(PoisonError::into_inner).retain(|(o, n), _| o != owner || all.binary_search(n).is_ok());
            for (label, placed) in labels.into_iter().zip(placed) {
                // another member's box could show anything under this domain
                if self.owner_only && !placed.as_ref().is_some_and(|p| p.mine_only) {
                    continue;
                }
                keep.insert(label.to_string());
                self.sites.add(label, *owner, keys.clone());
                self.newest_live(&space, owner, label, (&all, judged_with(&keys, &all, label)), &mut share, &mut last);
                if let Some(p) = placed {
                    let door = Door {
                        copy: hex::encode(copy_id(owner, &p.service)),
                        boxes: p.boxes.iter().map(hex::encode).collect(),
                        // the doors are the owner's boxes too, so one may ask
                        // another
                        mine_only: p.mine_only && !self.owner_only,
                        here: last.get(label).is_some_and(|(o, _)| o == owner),
                        names: vec![],
                    };
                    doors.insert(label.to_string(), door);
                }
            }
        }
        // of all there are on one name the last word holds, whoever's space
        // it lies in: a domain that changed hands is the later member's
        let mut names: BTreeMap<String, &Word> = BTreeMap::new();
        for (_, w) in &words {
            if names.get(&w.name).is_none_or(|n| n.number < w.number) {
                names.insert(w.name.clone(), w);
            }
        }
        for (name, w) in &names {
            if let Some(d) = doors.get_mut(&w.site) {
                d.names.push(name.clone());
            }
        }
        self.sites.name(names.into_iter().map(|(n, w)| (n, (w.site.clone(), w.to.clone()))).collect());
        *before = words;
        drop(before);
        self.sites.keep_only(&keep);
        last.retain(|l, _| keep.contains(l));
        self.held.write().unwrap_or_else(PoisonError::into_inner).retain(|(l, _), _| keep.contains(l));
        doors
    }

    /// The sites up here, for the fleet's admins, whose storage names
    /// `readers` are (docs/design/sites.md, All sites).
    pub fn here(&self, readers: &[Key]) -> Here {
        let visits = self.sites.visits();
        let mut labels: Vec<String> = self.last.lock().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect();
        labels.sort();
        let site = |label: String| {
            let live = self.sites.may_show(&label).into_iter().next()?;
            Some(Site {
                bytes: live.files.values().map(|f| f.size).sum(),
                files: live.files.len() as u64,
                built: live.built,
                visits: visits.get(&label).cloned().unwrap_or_default(),
                label,
            })
        };
        Here { readers: readers.iter().map(hex::encode).collect(), sites: labels.into_iter().filter_map(site).collect() }
    }

    /// How often each site here was opened, for its owner
    /// (docs/design/sites.md, Visits).
    pub fn visits(&self) -> All {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = All::new();
        for (label, days) in self.sites.visits() {
            if let Some((owner, _)) = last.get(&label) {
                all.entry(hex::encode(owner)).or_default().insert(label, days);
            }
        }
        all
    }

    /// Goes on counting from the numbers kept before a restart.
    pub fn count_on(&self, kept: &Path) {
        self.sites.count_on(site_visits::kept(kept).unwrap_or_default().into_values().flatten().collect());
    }

    // the controller's words on domains for this site of this member; one that
    // cannot be read now leaves those of the last look standing
    fn words(&self, space: &Scoped, owner: &Key, label: &str, all: &[String], share: &mut Share, before: &[(Key, Word)]) -> Vec<(Key, Word)> {
        let Some(controller) = &self.controller else { return vec![] };
        let mut words = Vec::new();
        for name in newest(all, label, "names").into_iter().take(MOST_NAMES) {
            let Some(file) = share.get(space, name, PLACED) else {
                words.extend(before.iter().filter(|(o, w)| o == owner && w.site == label).cloned());
                break;
            };
            let word = serde_json::from_slice::<Named>(&file).ok().and_then(|w| w.open(controller));
            words.extend(word.filter(|w| w.site == label && w.owner == hex::encode(owner)).map(|w| (*owner, w)));
        }
        words
    }

    // the newest record that is whole here; one still arriving waits
    fn newest_live(&self, space: &Scoped, owner: &Key, label: &str, (all, with): (&[String], u64), share: &mut Share, last: &mut HashMap<String, (Key, String)>) {
        let look = self.looks.load(Ordering::Relaxed);
        for name in newest(all, label, "live") {
            if last.get(label).is_some_and(|(o, n)| o == owner && n == name) {
                return;
            }
            let at = (*owner, name.clone());
            let was = self.bad.lock().unwrap_or_else(PoisonError::into_inner).get(&at).copied();
            if was.is_some_and(|(w, l)| w == with && look - l < AGAIN) {
                continue;
            }
            // one not read, or not to its end, is not judged
            let Some(file) = share.get(space, name, u64::MAX) else { continue };
            let bad = || {
                self.bad.lock().unwrap_or_else(PoisonError::into_inner).insert(at.clone(), (with, look));
            };
            let Some(signed) = Signed::from_file(&file) else {
                bad();
                continue;
            };
            let mut cut = false;
            let mut fetch = |id: &str| {
                let Some(file) = share.get(space, &deployment(label, id), u64::MAX) else {
                    cut |= all.binary_search(&deployment(label, id)).is_ok();
                    return None;
                };
                let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
                let at = (label.to_string(), id.to_string());
                let theirs: usize = held.iter().filter(|(i, h)| h.owner == *owner && **i != at).map(|(_, h)| h.len).sum();
                let everyones: usize = held.iter().filter(|(i, _)| **i != at).map(|(_, h)| h.len).sum();
                if theirs + file.len() > MOST_LISTS || everyones + file.len() > MOST_ALL {
                    eprintln!("commonty-site-box: {label}: more files than a box keeps for {}", if theirs + file.len() > MOST_LISTS { "one member" } else { "all its members" });
                    return None;
                }
                let d = Signed::from_file(&file).filter(|d| d.id() == id)?;
                held.insert(at, Held { owner: *owner, len: file.len() });
                Some(d)
            };
            let taken = self.sites.switch(label, &signed, &mut fetch);
            if taken != Taken::Yes && !cut {
                bad();
            }
            match taken {
                Taken::Yes => {
                    last.insert(label.into(), (*owner, name.clone()));
                    if let Ok(live) = serde_json::from_slice::<Live>(&signed.bytes) {
                        self.held.write().unwrap_or_else(PoisonError::into_inner).retain(|(l, id), _| l != label || live.names(id));
                    }
                    return;
                }
                Taken::Missing(d) => eprintln!("commonty-site-box: {label}: deployment {d} is not here yet"),
                Taken::No => {}
            }
        }
    }
}

impl Chunks for Shown {
    fn chunk(&self, chunk: &Chunk) -> Option<Vec<u8>> {
        let mut key = chunk.key.split('/');
        let (label, id) = (key.next()?, key.next()?);
        let owner = {
            let held = self.held.read().unwrap_or_else(PoisonError::into_inner);
            held.get(&(label.into(), id.into()))?.owner
        };
        let space = space(&self.data, &owner);
        let (mut at, end) = (starts(chunk)?, starts(chunk)?.checked_add(chunk.len)?);
        let mut out = Vec::new();
        let _turn = self.turns.wait()?;
        while at < end {
            let within = at % PART;
            let some = space.get_range(&part(label, id, at / PART), within, (end - at).min(PART - within)).ok()?;
            if some.is_empty() {
                return None;
            }
            at += some.len() as u64;
            out.extend(some);
        }
        Some(out)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub listen: SocketAddr,
    /// The domain sites are under.
    pub domain: String,
    /// The domain is Commonty's own, and only the fleet's owner has sites.
    #[serde(default)]
    pub owner_only: bool,
    /// The box's store.
    pub data: PathBuf,
    /// The users Worker, the fleet's key, its names key and its admins.
    pub users_url: String,
    pub users_owner: String,
    pub names_key: String,
    pub admins: Vec<String>,
    /// The controller's key, which signs whose a domain is.
    #[serde(default)]
    pub control_key: Option<String>,
    /// Where the front door reads which boxes hold which site.
    pub doors: PathBuf,
    /// Seconds between looks at the store.
    pub every: u64,
    /// Where the count of visits outlives a restart of the box.
    #[serde(default)]
    pub kept: Option<PathBuf>,
    /// None: a site that has a server is answered for its files alone.
    #[serde(default)]
    pub servers: Option<asked::Servers>,
}

fn key(s: &str) -> Result<Key, String> {
    let mut out = [0; 32];
    hex::decode_to_slice(s, &mut out).map_err(|_| format!("not a key of 64 hex digits: {s}"))?;
    Ok(out)
}

pub(crate) fn write(path: &Path, what: &impl serde::Serialize) -> std::io::Result<()> {
    let new = path.with_extension("new");
    std::fs::write(&new, serde_json::to_vec(what)?)?;
    std::fs::rename(new, path)
}

/// Members by username, and the admins among them, each by storage name.
pub type Known = (Vec<(String, Key)>, Vec<Key>);

/// Whether a site at `domain` would share a name with Commonty's pages, which
/// the users service's address tells: under it, above it or the same.
fn commontys(domain: &str, users_url: &str) -> bool {
    let host = users_url.split("://").nth(1).unwrap_or(users_url).split(['/', ':']).next().unwrap_or("");
    let own = host.split_once('.').map_or(host, |(_, d)| d);
    let under = |a: &str, b: &str| a == b || a.ends_with(&format!(".{b}"));
    under(domain, own) || under(own, domain)
}

/// Every member now who may have a site, by the names log as checked here
pub fn members(users: &Users, owner_only: bool) -> Result<Known, String> {
    let st = users.state()?;
    let named = st.names.accounts.iter().filter(|a| !owner_only || a.key == st.names.owner).filter_map(|a| {
        let name = String::from_utf8_lossy(a.name.bytes()).into_owned();
        let i = commonty_accounts_core::signin::find(&st.signin, &a.key)?;
        (st.member_named(&name) == Some(a.key)).then(|| (name, st.signin.accounts[i].storage))
    });
    let storage = |a: &Key| Some(st.signin.accounts[commonty_accounts_core::signin::find(&st.signin, a)?].storage);
    let admins = st.names.accounts.iter().filter(|a| st.current_admin(&a.key)).filter_map(|a| storage(&a.key)).collect();
    Ok((named.collect(), admins))
}

/// Serves until the listener fails.
pub async fn run(mut c: Config) -> Result<(), String> {
    safe_url(&c.users_url)?;
    if !c.owner_only && commontys(&c.domain, &c.users_url) {
        return Err(format!("sites cannot be under Commonty's own domain ({}) unless only the owner has any (owner_only)", c.domain));
    }
    let users = Users::new(Box::new(Http::new(&c.users_url)), key(&c.users_owner)?, c.admins.clone());
    users.set_names_key(Some(key(&c.names_key)?));
    let data = Arc::new(DirStore::reading(&c.data).map_err(|e| e.to_string())?);
    let shown = Arc::new(Shown::new(data, &c.domain, c.admins.clone(), c.control_key.as_deref().map(key).transpose()?).owner_only(c.owner_only));
    let listener = tokio::net::TcpListener::bind(c.listen).await.map_err(|e| e.to_string())?;
    let every = Duration::from_secs(c.every.max(1));
    // apart from the looks, which may take long: an order holds within seconds
    let suspending = shown.clone();
    std::thread::spawn(move || loop {
        suspending.suspend();
        std::thread::sleep(every);
    });
    let (checking, domain, doors) = (shown.clone(), c.domain.clone(), c.doors.clone());
    std::thread::spawn(move || crate::checks::run(&checking, &domain, &doors));
    let (looking, servers) = (shown.clone(), c.servers.take());
    std::thread::spawn(move || {
        let (mut known, mut told) = ((Vec::new(), Vec::new()), None);
        if let Some(kept) = &c.kept {
            looking.count_on(kept);
        }
        // when the visits were written last, and what
        let mut counted: Option<(Instant, All)> = None;
        let mut listed: Option<(Instant, Here)> = None;
        loop {
            match members(&users, c.owner_only) {
                Ok(m) => known = m,
                // whoever was a member is served on
                Err(e) => eprintln!("commonty-site-box: the names log: {e}"),
            }
            if !known.0.is_empty() {
                let doors = looking.look(&known.0);
                if told.as_ref() != Some(&doors) {
                    match write(&c.doors, &doors) {
                        Ok(()) => told = Some(doors),
                        Err(e) => eprintln!("commonty-site-box: {}: {e}", c.doors.display()),
                    }
                }
                let visits = looking.visits();
                // they come all the time: written once a minute
                if counted.as_ref().is_none_or(|(at, v)| *v != visits && at.elapsed() >= VISITS_EVERY) {
                    for to in [Some(site_visits::file(&c.doors)), c.kept.clone()].into_iter().flatten() {
                        if let Err(e) = write(&to, &visits) {
                            eprintln!("commonty-site-box: {}: {e}", to.display());
                        }
                    }
                    counted = Some((Instant::now(), visits));
                }
                let here = looking.here(&known.1);
                if listed.as_ref().is_none_or(|(at, l)| *l != here && (at.elapsed() >= VISITS_EVERY || l.readers != here.readers)) {
                    if let Err(e) = write(&site_list::file(&c.doors), &here) {
                        eprintln!("commonty-site-box: {}: {e}", site_list::file(&c.doors).display());
                    }
                    listed = Some((Instant::now(), here));
                }
            }
            std::thread::sleep(every);
        }
    });
    let app = match servers {
        Some(s) => asked::router(shown.sites.clone(), shown, s),
        None => router(shown.sites.clone(), shown),
    };
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.map_err(|e| e.to_string())
}
