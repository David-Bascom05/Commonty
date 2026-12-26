//! The box's side. It keeps nothing of its own: at each look it reads what
//! members' devices put in their spaces, checks whose it is, and serves it
//! from there. A label is served only for the account its username is.

use crate::{deployment, part, service, PART, SITES};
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
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

type Key = [u8; 32];

/// One member's sites on a box, and the most their lists of files take in
/// its memory.
pub const MOST_SITES: usize = 100;
pub const MOST_LISTS: usize = 64 << 20;
/// Words on domains read of one site.
const MOST_NAMES: usize = 16;
const LIST_EVERY: Duration = Duration::from_secs(60);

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
    /// Who may suspend: the fleet's admins, as SSH public keys.
    admins: Vec<String>,
    /// The version of the list of what is suspended, once one look read it.
    suspended: Mutex<Option<u64>>,
    /// Whose word a domain is served by. None: no domains.
    controller: Option<Key>,
    /// The words of the last look, with the member each lay with.
    words: Mutex<Vec<(Key, Word)>>,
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

impl Shown {
    pub fn new(data: Arc<dyn PieceStore>, domain: &str, admins: Vec<String>, controller: Option<Key>) -> Shown {
        Shown { data, sites: Arc::new(Sites::new(domain)), held: RwLock::default(), last: Mutex::default(), admins, suspended: Mutex::default(), controller, words: Mutex::default() }
    }

    // what admins suspended, as this box's store has it. One that cannot be
    // read leaves the last one standing; false: none was ever read
    fn suspend(&self) -> bool {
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
        let mut doors = BTreeMap::new();
        let mut keep = HashSet::new();
        let mut words = Vec::new();
        let mut before = self.words.lock().unwrap_or_else(PoisonError::into_inner);
        for (name, owner) in members {
            let space = space(&self.data, owner);
            let Ok(all) = space.list(SITES) else {
                keep.extend(last.iter().filter(|(_, (o, _))| o == owner).map(|(l, _)| l.clone()));
                words.extend(before.iter().filter(|(o, _)| o == owner).cloned());
                continue;
            };
            let mut labels: Vec<&str> = all.iter().filter_map(|n| n.strip_prefix(SITES)?.split('/').next()).collect();
            labels.sort_unstable();
            labels.dedup();
            // nobody else's name, however it is spelled
            labels.retain(|l| site_ok(l) && parse(l).is_some_and(|a| a.member == name.as_str()));
            labels.truncate(MOST_SITES);
            if labels.is_empty() {
                continue;
            }
            let signers = signers_in(&space, owner);
            let keys: Vec<Key> = signers.devices.iter().copied().chain(signers.root).collect();
            for label in labels {
                keep.insert(label.to_string());
                self.sites.add(label, *owner, keys.clone());
                let placed = newest(&all, label, "placed").into_iter().find_map(|n| {
                    let p = Placement::from_json(&serde_json::from_slice(&space.get(n).ok()?).ok()?)?;
                    (p.sig_ok() && signers.accepts(&p.signer) && p.owner == *owner && p.service == service(label)).then_some(p)
                });
                self.newest_live(&space, owner, label, &all, &mut last);
                words.extend(self.words(&space, owner, label, &all).into_iter().map(|w| (*owner, w)));
                if let Some(p) = placed {
                    let door = Door {
                        copy: hex::encode(copy_id(owner, &p.service)),
                        boxes: p.boxes.iter().map(hex::encode).collect(),
                        mine_only: p.mine_only,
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

    /// Goes on counting visits from the list kept before a restart.
    pub fn count_on(&self, kept: &Path) {
        let kept = commonty_storage::kept::read(kept).ok().flatten().and_then(|b| serde_json::from_slice::<Here>(&b).ok());
        self.sites.count_on(kept.into_iter().flat_map(|h| h.sites).map(|s| (s.label, s.visits)).collect());
    }

    // the controller's words on domains for this site of this member
    fn words(&self, space: &Scoped, owner: &Key, label: &str, all: &[String]) -> Vec<Word> {
        let Some(controller) = &self.controller else { return vec![] };
        let read = |name: &String| {
            let word = serde_json::from_slice::<Named>(&space.get(name).ok()?).ok()?.open(controller)?;
            (word.site == label && word.owner == hex::encode(owner)).then_some(word)
        };
        newest(all, label, "names").into_iter().take(MOST_NAMES).filter_map(read).collect()
    }

    // the newest record that is whole here; one still arriving waits
    fn newest_live(&self, space: &Scoped, owner: &Key, label: &str, all: &[String], last: &mut HashMap<String, (Key, String)>) {
        for name in newest(all, label, "live") {
            if last.get(label).is_some_and(|(o, n)| o == owner && n == name) {
                return;
            }
            let Some(signed) = space.get(name).ok().and_then(|b| Signed::from_file(&b)) else { continue };
            let mut fetch = |id: &str| {
                let file = space.get(&deployment(label, id)).ok()?;
                let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
                let at = (label.to_string(), id.to_string());
                let theirs: usize = held.iter().filter(|(i, h)| h.owner == *owner && **i != at).map(|(_, h)| h.len).sum();
                if theirs + file.len() > MOST_LISTS {
                    eprintln!("commonty-site-box: {label}: more files than a box keeps for one member");
                    return None;
                }
                let d = Signed::from_file(&file).filter(|d| d.id() == id)?;
                held.insert(at, Held { owner: *owner, len: file.len() });
                Some(d)
            };
            match self.sites.switch(label, &signed, &mut fetch) {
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
type Known = (Vec<(String, Key)>, Vec<Key>);

// every member now, by the names log as checked here
fn members(users: &Users) -> Result<Known, String> {
    let st = users.state()?;
    let named = st.names.accounts.iter().filter_map(|a| {
        let name = String::from_utf8_lossy(a.name.bytes()).into_owned();
        let i = commonty_accounts_core::signin::find(&st.signin, &a.key)?;
        (st.member_named(&name) == Some(a.key)).then(|| (name, st.signin.accounts[i].storage))
    });
    let storage = |a: &Key| Some(st.signin.accounts[commonty_accounts_core::signin::find(&st.signin, a)?].storage);
    let admins = st.names.accounts.iter().filter(|a| st.current_admin(&a.key)).filter_map(|a| storage(&a.key)).collect();
    Ok((named.collect(), admins))
}

/// Serves until the listener fails.
pub async fn run(c: Config) -> Result<(), String> {
    safe_url(&c.users_url)?;
    let users = Users::new(Box::new(Http::new(&c.users_url)), key(&c.users_owner)?, c.admins.clone());
    users.set_names_key(Some(key(&c.names_key)?));
    let data = Arc::new(DirStore::reading(&c.data).map_err(|e| e.to_string())?);
    let shown = Arc::new(Shown::new(data, &c.domain, c.admins.clone(), c.control_key.as_deref().map(key).transpose()?));
    let listener = tokio::net::TcpListener::bind(c.listen).await.map_err(|e| e.to_string())?;
    let (checking, domain, doors) = (shown.clone(), c.domain.clone(), c.doors.clone());
    std::thread::spawn(move || crate::checks::run(&checking, &domain, &doors));
    let looking = shown.clone();
    std::thread::spawn(move || {
        let (mut known, mut told) = ((Vec::new(), Vec::new()), None);
        if let Some(kept) = &c.kept {
            looking.count_on(kept);
        }
        let mut listed: Option<(Instant, Here)> = None;
        loop {
            match members(&users) {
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
                let here = looking.here(&known.1);
                // visits come all the time: written once a minute
                let due = listed.as_ref().is_none_or(|(at, l)| *l != here && (at.elapsed() >= LIST_EVERY || l.readers != here.readers));
                if due {
                    for to in [Some(site_list::file(&c.doors)), c.kept.clone()].into_iter().flatten() {
                        if let Err(e) = write(&to, &here) {
                            eprintln!("commonty-site-box: {}: {e}", to.display());
                        }
                    }
                    listed = Some((Instant::now(), here));
                }
            }
            std::thread::sleep(Duration::from_secs(c.every.max(1)));
        }
    });
    let app = router(shown.sites.clone(), shown);
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.map_err(|e| e.to_string())
}
