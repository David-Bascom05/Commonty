//! What a box serves: the deployment each site's newest signed record names,
//! and nothing else. Every chunk is checked against its hash before it is
//! sent, so an honest box never serves altered bytes. A hostile box is not
//! stopped by this: a browser does not check (docs/design/sites.md, Threats).
//!
//! A request reads one deployment from start to end, so a switch is never
//! seen half done. A box that cannot ask anyone goes on serving what it has.

use crate::limits::{Counts, WINDOW};
use crate::pass::{not_running, Passed};
use crate::record::{Deployment, Live, Record, Server, Signed};
use crate::rules::name_of;
use commonty_buckets::http::answering;
use commonty_buckets::public::{file, Answer, Body, Chunks, File, Request};
use commonty_compute_core::sites;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// The longest the edge keeps a file without asking again, in seconds: past
/// it a site suspended or taken down is gone there too, within the minute
/// (docs/design/sites.md, Suspended). It asks by the file's hash, so what did
/// not change is not sent again. Browsers keep it as long as it says.
pub const EDGE: u64 = 20;

/// Days of visits kept.
pub const VISIT_DAYS: u64 = 30;

#[derive(Debug, PartialEq, Eq)]
pub enum Taken {
    Yes,
    /// A deployment it shows visitors was not brought, or is not one of the
    /// site's. What was live stays live.
    Missing(String),
    /// Not the member's, not whole, or older than what is held.
    No,
}

struct Site {
    /// The account it belongs to.
    owner: [u8; 32],
    /// The account's devices that may sign for it now.
    keys: Vec<[u8; 32]>,
    /// No record below this number is taken again.
    seen: u64,
    live: Option<Live>,
    held: HashMap<String, Arc<Deployment>>,
}

/// The sites a box was given, under one domain.
pub struct Sites {
    domain: String,
    sites: RwLock<HashMap<String, Site>>,
    /// Members' own domains: the site each shows, and the name its visitors
    /// are sent on to instead.
    names: RwLock<BTreeMap<String, (String, Option<String>)>>,
    /// Pages browsers opened, by site and day since 1970: how many, never
    /// by whom.
    visits: Mutex<HashMap<String, BTreeMap<u64, u64>>>,
    /// Suspended sites, and files by a chunk's hash.
    down: RwLock<(BTreeSet<String>, BTreeSet<String>)>,
    counts: Mutex<Counts>,
}

fn read<T>(l: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(PoisonError::into_inner)
}

fn write<T>(l: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(PoisonError::into_inner)
}

fn plain(status: u16) -> Answer {
    let headers = [("x-content-type-options", "nosniff"), ("referrer-policy", "strict-origin-when-cross-origin"), ("origin-agent-cluster", "?1")];
    Answer {
        status,
        headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
        body: Body::Bytes(Vec::new()),
    }
}

fn set(a: &mut Answer, name: &str, value: String) {
    a.headers.retain(|(n, _)| n != name);
    a.headers.push((name.into(), value));
}

/// How long the edge is told to keep a file whose `cache-control` is `cache`,
/// in seconds. None: that says it well enough itself. One without an age
/// leaves it to the edge, and a stale answer is as good as a longer age.
pub(crate) fn at_the_edge(cache: &str) -> Option<u64> {
    let has = |what: &str| cache.split(',').any(|p| p.split('=').next().is_some_and(|n| n.trim().to_ascii_lowercase().starts_with(what)));
    let of = |name: &str| cache.split(',').find_map(|p| p.trim().split_once('=').filter(|(n, _)| n.trim().eq_ignore_ascii_case(name))?.1.trim().trim_matches('"').parse().ok());
    let age: Option<u64> = of("s-maxage").or_else(|| of("max-age"));
    let well = has("no-store") || has("private") || (age.is_some_and(|a| a <= EDGE) && !has("stale-"));
    (!well).then(|| age.unwrap_or(0).min(EDGE))
}

pub fn says(status: u16, what: &str) -> Answer {
    let mut a = plain(status);
    set(&mut a, "content-type", "text/plain; charset=utf-8".into());
    set(&mut a, "cache-control", "no-store".into());
    a.body = Body::Bytes(format!("{what}\n").into_bytes());
    a
}

enum Found {
    /// A file's name, the status it is answered with, and whether it never
    /// changes.
    File(String, u16, bool),
    Moved(String),
    /// For the site's server to answer.
    Server,
    Nothing,
}

/// `/about` is `about`, `about.html`, or the folder `about/`, in that order.
fn find(d: &Deployment, path: &str) -> Found {
    let Some((name, folder)) = name_of(path) else { return Found::Nothing };
    let has = |n: &str| d.files.contains_key(n);
    if name.is_empty() || folder {
        let index = if name.is_empty() { "index.html".into() } else { format!("{name}/index.html") };
        if has(&index) {
            return Found::File(index, 200, false);
        }
    }
    let page = format!("{name}.html");
    if !folder {
        if has(&name) {
            let ever = d.rules.never_changes(&name);
            return Found::File(name, 200, ever);
        }
        if has(&format!("{name}/index.html")) && !has(&page) {
            // so that the page's relative links lead where they should
            return Found::Moved(format!("{path}/"));
        }
    }
    if has(&page) {
        return Found::File(page, 200, false);
    }
    // a missing script must not be answered with a page
    let routed = !name.rsplit('/').next().unwrap_or("").contains('.');
    if let Some(f) = d.rules.fallback.as_ref().filter(|f| routed && has(f)) {
        return Found::File(f.clone(), 200, false);
    }
    if d.server.is_some() {
        return Found::Server;
    }
    if has("404.html") { Found::File("404.html".into(), 404, false) } else { Found::Nothing }
}

struct Shown {
    label: String,
    /// The deployment's.
    id: String,
    deployment: Arc<Deployment>,
    preview: bool,
}

/// Its chunks' keys as `label/id/key`, so that who reads them knows whose
/// and which deployment's bytes they are in.
fn kept_in(mut d: Deployment, at: &str) -> Deployment {
    let server = d.server.as_mut().map(|s| &mut s.archive);
    for c in d.files.values_mut().chain(d.gzip.values_mut()).chain(server).flat_map(|f| &mut f.chunks) {
        c.key = format!("{at}/{}", c.key);
    }
    d
}

/// Whether the visitor's side reads gzip. A part of a file is always a part
/// of the plain one.
fn takes_gzip(req: &Request) -> bool {
    let all = req.header("accept-encoding").unwrap_or("");
    let named = all.split(',').any(|e| {
        let (n, q) = e.split_once(';').unwrap_or((e, ""));
        let off = q.trim().strip_prefix("q=").is_some_and(|q| q.trim().parse::<f32>().is_ok_and(|q| q <= 0.0));
        n.trim().eq_ignore_ascii_case("gzip") && !off
    });
    named && req.header("range").is_none()
}

impl Sites {
    pub fn new(domain: &str) -> Sites {
        Sites { domain: domain.to_ascii_lowercase(), sites: RwLock::default(), names: RwLock::default(), down: RwLock::default(), visits: Mutex::default(), counts: Mutex::default() }
    }

    /// `label` is `owner`'s, and what this box serves there carries a
    /// signature of one of `keys`. Said again with other keys (a device added
    /// or lost) it goes on serving; for another owner it starts empty.
    pub fn add(&self, label: &str, owner: [u8; 32], keys: Vec<[u8; 32]>) {
        let mut sites = write(&self.sites);
        match sites.get_mut(label).filter(|s| s.owner == owner) {
            Some(site) => site.keys = keys,
            None => {
                let site = Site { owner, keys, seen: 0, live: None, held: HashMap::new() };
                sites.insert(label.into(), site);
            }
        }
    }

    /// The record in `signed` and the key it is by, when that is one of the
    /// site's now.
    fn open<R: Record>(&self, label: &str, signed: &Signed) -> Option<(R, [u8; 32])> {
        // checked outside the lock: it may be a large record
        let keys = read(&self.sites).get(label)?.keys.clone();
        keys.into_iter().find_map(|k| Some((signed.open::<R>(label, &k)?, k)))
    }

    /// Serves what `signed` names from the next request on. `fetch` brings the
    /// deployments not held yet, by id.
    pub fn switch(&self, label: &str, signed: &Signed, fetch: &mut dyn FnMut(&str) -> Option<Signed>) -> Taken {
        let Some((live, key)) = self.open::<Live>(label, signed) else { return Taken::No };
        let old = |s: &Site| live.number < s.seen || (live.number == s.seen && s.live.as_ref() != Some(&live));
        let lacks: Vec<String> = {
            let sites = read(&self.sites);
            let Some(site) = sites.get(label).filter(|s| !old(s)) else { return Taken::No };
            live.recent.iter().chain(live.previews.values()).filter(|d| !site.held.contains_key(*d)).cloned().collect()
        };
        // read and checked outside the lock: visitors go on being answered
        let mut new = HashMap::new();
        for id in lacks {
            let got = fetch(&id).filter(|s| s.id() == id).and_then(|s| self.open::<Deployment>(label, &s));
            match got {
                Some((d, _)) => {
                    new.insert(id.clone(), Arc::new(kept_in(d, &format!("{label}/{id}"))));
                }
                None if live.production.as_ref() == Some(&id) || live.previews.values().any(|p| *p == id) => return Taken::Missing(id),
                // one only to go back to
                None => {}
            }
        }
        let mut sites = write(&self.sites);
        let Some(site) = sites.get_mut(label).filter(|s| s.keys.contains(&key) && !old(s)) else { return Taken::No };
        site.held.extend(new);
        site.held.retain(|d, _| live.names(d));
        site.seen = live.number;
        site.live = Some(live);
        Taken::Yes
    }

    /// Drops every site not named: what this box is no longer given.
    pub fn keep_only(&self, labels: &HashSet<String>) {
        write(&self.sites).retain(|l, _| labels.contains(l));
        self.visits.lock().unwrap_or_else(PoisonError::into_inner).retain(|l, _| labels.contains(l));
    }

    /// The users Worker said the site is gone as of record `number`: it is
    /// dropped, not only unserved.
    pub fn withdraw(&self, label: &str, number: u64) {
        if let Some(site) = write(&self.sites).get_mut(label).filter(|s| number >= s.seen) {
            site.seen = number;
            site.live = None;
            site.held.clear();
        }
    }

    /// What admins suspended, whole: sites by label, their previews too, and
    /// files by a chunk's hash. What is no longer in it is served again.
    pub fn suspend(&self, sites: BTreeSet<String>, files: BTreeSet<String>) {
        *write(&self.down) = (sites, files);
    }

    /// One more page opened of `label`, on `day`. The last `VISIT_DAYS` are kept.
    fn visited(&self, label: &str, day: u64) {
        let mut all = self.visits.lock().unwrap_or_else(PoisonError::into_inner);
        let days = all.entry(label.into()).or_default();
        *days.entry(day).or_default() += 1;
        days.retain(|d, _| *d + VISIT_DAYS > day);
    }

    pub fn visits(&self) -> HashMap<String, BTreeMap<u64, u64>> {
        self.visits.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Goes on counting from what was kept before a restart.
    pub fn count_on(&self, kept: HashMap<String, BTreeMap<u64, u64>>) {
        *self.visits.lock().unwrap_or_else(PoisonError::into_inner) = kept;
    }

    /// The domains of members' own there are now: each with the site it shows
    /// and, if it only leads there, the name it leads to.
    pub fn name(&self, names: BTreeMap<String, (String, Option<String>)>) {
        *write(&self.names) = names;
    }

    /// The domain a site is best known by, if it has one.
    fn known_as(&self, label: &str) -> Option<String> {
        read(&self.names).iter().find(|(_, (l, to))| l == label && to.is_none()).map(|(n, _)| n.clone())
    }

    /// The sites that have something live here and are not suspended.
    pub fn live(&self) -> Vec<String> {
        let (down, sites) = (read(&self.down), read(&self.sites));
        let live = |s: &Site| s.live.as_ref().is_some_and(|l| l.production.is_some());
        sites.iter().filter(|(l, s)| live(s) && !down.0.contains(*l)).map(|(l, _)| l.clone()).collect()
    }

    /// What the site's own address may show, what is live first: the earlier
    /// ones a box that was away may still show.
    pub fn may_show(&self, label: &str) -> Vec<Arc<Deployment>> {
        let sites = read(&self.sites);
        let Some(site) = sites.get(label) else { return vec![] };
        let Some(live) = &site.live else { return vec![] };
        let Some(first) = &live.production else { return vec![] };
        let ids = std::iter::once(first).chain(live.recent.iter().filter(|id| *id != first));
        ids.filter_map(|id| site.held.get(id).cloned()).collect()
    }

    /// The deployments with a server that some address shows now, but for what
    /// is suspended.
    pub fn servers(&self) -> HashSet<String> {
        self.with_server(|_| true).into_iter().map(|(id, _)| id).collect()
    }

    /// The server of one of those.
    pub fn server(&self, deployment: &str) -> Option<Server> {
        self.with_server(|id| id == deployment).pop().map(|(_, s)| s)
    }

    fn with_server(&self, asked: impl Fn(&str) -> bool) -> Vec<(String, Server)> {
        let (down, sites) = (read(&self.down), read(&self.sites));
        let up = sites.iter().filter(|(l, _)| !down.0.contains(*l)).filter_map(|(_, s)| Some((s, s.live.as_ref()?)));
        let shown = up.flat_map(|(s, live)| live.production.iter().chain(live.previews.values()).map(move |id| (s, id)));
        let of = |(s, id): (&Site, &String)| s.held.get(id)?.server.clone().map(|server| (id.clone(), server));
        shown.filter(|(_, id)| asked(id)).filter_map(of).filter(|(_, s)| !s.archive.chunks.iter().any(|c| down.1.contains(&c.hash))).collect()
    }

    /// The deployment a host name shows.
    fn shown(&self, host: &str) -> Option<Shown> {
        let host = host.to_ascii_lowercase();
        let host = host.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map_or(host.as_str(), |(h, _)| h);
        let host = host.strip_suffix('.').unwrap_or(host);
        let (label, preview) = match host.strip_suffix(&self.domain).and_then(|h| h.strip_suffix('.')) {
            Some(label) => sites::parse(label).map(|at| (sites::label(at.name, at.member), at.preview))?,
            None => (read(&self.names).get(host)?.0.clone(), None),
        };
        let sites = read(&self.sites);
        let site = sites.get(&label)?;
        let live = site.live.as_ref()?;
        let id = match preview {
            Some(n) => live.previews.get(&n)?,
            None => live.production.as_ref()?,
        };
        let deployment = site.held.get(id)?.clone();
        Some(Shown { label, id: id.clone(), deployment, preview: preview.is_some() })
    }

    /// The kept deployment that still has the script or style a page opened
    /// before a switch asks for: only files named by their hash, which are
    /// never another version's.
    fn earlier(&self, label: &str, path: &str) -> Option<Arc<Deployment>> {
        let (name, _) = name_of(path)?;
        let sites = read(&self.sites);
        let site = sites.get(label)?;
        let kept = site.live.as_ref()?.recent.iter().filter_map(|id| site.held.get(id));
        kept.into_iter().find(|d| d.rules.never_changes(&name) && d.files.contains_key(&name)).cloned()
    }

    /// The answer, as a box without servers gives it.
    pub fn serve(&self, req: &Request) -> Answer {
        self.answer(req).unwrap_or_else(|_| not_running())
    }

    /// The server a request is for, if no file or redirect answers it.
    pub fn passes(&self, req: &Request) -> Option<Passed> {
        self.answer(req).err()
    }

    /// Counts a request, and `bytes` of what answers it; None once the visitor
    /// or the site has had its share of the moment.
    pub fn take(&self, label: &str, req: &Request, bytes: u64, time: u64) -> Option<IpAddr> {
        let who = visitor(req);
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).take(label, who, bytes, time).then_some(who)
    }

    /// Counts what a server went on to send `who`.
    pub fn sent(&self, label: &str, who: IpAddr, bytes: u64) {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).sent(label, who, bytes);
    }

    /// Counts a page someone opened.
    pub fn opened(&self, label: &str, preview: bool, req: &Request, status: u16, time: u64) {
        if !preview && opened(req, status) {
            self.visited(label, time / 86400);
        }
    }

    fn answer(&self, req: &Request) -> Result<Answer, Passed> {
        let reads = matches!(req.method, "GET" | "HEAD");
        // unknown, not yet here and gone all answer alike
        let Some(Shown { label, id, deployment: mut d, preview }) = self.shown(req.host) else { return Ok(says(404, "There is no site here")) };
        if !reads && d.server.is_none() {
            let mut a = says(405, "This site only has files to read");
            set(&mut a, "allow", "GET, HEAD".into());
            return Ok(a);
        }
        if reads && !preview && !matches!(find(&d, req.path), Found::File(_, 200, _)) {
            d = self.earlier(&label, req.path).unwrap_or(d);
        }
        let down = read(&self.down);
        if down.0.contains(&label) {
            return Ok(says(451, "This site is suspended"));
        }
        let host = req.host.split(':').next().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
        let to = read(&self.names).get(&host).map(|(_, to)| to.clone());
        let query = |to: String| if req.query.is_empty() || to.contains('?') { to } else { format!("{to}?{}", req.query) };
        let moved = |status, to: String| {
            let mut a = says(status, "Moved");
            set(&mut a, "location", query(to));
            a
        };
        // the other name of the two: every page of it is at the first
        if let Some(Some(first)) = &to {
            return Ok(moved(308, format!("https://{first}{}", req.path)));
        }
        let mut answer = if let Some((status, to)) = d.rules.redirect(req.path).filter(|_| reads) {
            moved(status, to)
        } else {
            match if reads { find(&d, req.path) } else { Found::Server } {
                Found::Server => return Err(Passed { label, deployment: id, preview, headers: d.rules.headers(req.path).collect() }),
                Found::Moved(to) => moved(308, to),
                Found::Nothing => says(404, "Nothing here"),
                Found::File(name, status, ever) => {
                    let Some(plain_one) = d.files.get(&name) else { return Ok(says(404, "Nothing here")) };
                    let small = d.gzip.get(&name);
                    let gone = |f: &File| f.chunks.iter().any(|c| down.1.contains(&c.hash));
                    if gone(plain_one) || small.is_some_and(gone) {
                        return Ok(says(451, "Taken down"));
                    }
                    let sent = small.filter(|_| takes_gzip(req));
                    let f = sent.unwrap_or(plain_one);
                    let cache = if ever { "public, max-age=31536000, immutable" } else { "public, max-age=0, must-revalidate" };
                    let mut a = if status == 404 {
                        // the page as it is: no part of it, and never "unchanged"
                        file(f, &Request { headers: &[], ..*req }, "no-store", plain)
                    } else {
                        file(f, req, cache, plain)
                    };
                    if status == 404 {
                        a.status = 404;
                    }
                    // every build stamps every file anew: only the hash says
                    // whether one changed
                    a.headers.retain(|(n, _)| n != "last-modified");
                    // one page at two addresses: search engines keep the domain
                    let page = status == 200 && f.kind.starts_with("text/html") && !preview && to.is_none();
                    if let Some(first) = page.then(|| self.known_as(&label)).flatten() {
                        set(&mut a, "link", format!("<https://{first}{}>; rel=\"canonical\"", req.path));
                    }
                    if small.is_some() {
                        set(&mut a, "vary", "accept-encoding".into());
                    }
                    if sent.is_some() {
                        set(&mut a, "content-encoding", "gzip".into());
                    }
                    a
                }
            }
        };
        for (n, v) in d.rules.headers(req.path) {
            set(&mut answer, &n, v);
        }
        let cache = answer.headers.iter().find(|(n, _)| n == "cache-control").map_or("", |(_, v)| v);
        if let Some(age) = at_the_edge(cache) {
            set(&mut answer, "cloudflare-cdn-cache-control", format!("public, max-age={age}"));
        }
        if preview {
            set(&mut answer, "x-robots-tag", "noindex".into());
        }
        Ok(answer)
    }
}

/// Whether a page came of someone opening it: browsers say so. Programs, a
/// device's own looks at a site among them, do not.
fn opened(req: &Request, status: u16) -> bool {
    let says = |name, what| req.header(name).is_some_and(|v| v.trim().eq_ignore_ascii_case(what));
    req.method == "GET" && matches!(status, 200 | 304) && says("sec-fetch-mode", "navigate") && says("sec-fetch-dest", "document") && req.header("sec-purpose").is_none()
}

/// Whose request it is, as the tunnel says, which reaches this program only
/// through a door on this machine.
pub(crate) fn visitor(req: &Request) -> IpAddr {
    let said = req.header("cf-connecting-ip").and_then(|v| v.trim().parse().ok());
    said.filter(|_| req.address.is_loopback()).unwrap_or(req.address)
}

pub fn too_much() -> Answer {
    let mut a = says(429, "Too much at once: try again in a few seconds");
    set(&mut a, "retry-after", WINDOW.to_string());
    a
}

/// Serve with `into_make_service_with_connect_info::<SocketAddr>()`.
pub fn router(sites: Arc<Sites>, chunks: Arc<dyn Chunks>) -> axum::Router {
    let limited = move |req: &Request, time| {
        let answer = sites.serve(req);
        let Some(Shown { label, preview, .. }) = sites.shown(req.host) else { return answer };
        // what the box reads for it: a chunk is read and checked whole, also
        // for the one byte of it someone asks for
        let bytes = match &answer.body {
            Body::Chunks(c) if req.method == "GET" => c.iter().map(|(c, ..)| c.len).sum(),
            _ => 0,
        };
        if sites.take(&label, req, bytes, time).is_none() {
            return too_much();
        }
        sites.opened(&label, preview, req, answer.status, time);
        answer
    };
    answering(limited, chunks)
}
