// A repository's site (docs/design/sites.md): where it is set up, each build
// kept as a deployment, and what a person put live. Signed records beside the
// repository's (signed.rs); a deployment's list and its bytes are two objects
// kept as Git LFS objects are. What is live is worked out from the records
// (commonty_sites::record::Live::of), so a build only ever adds its own.

use crate::area::Area;
use crate::record::Key;
use crate::repo::{area, locate, Fresh};
use crate::signed::{self, Record};
use crate::storage::Storage;
use commonty_sites::build::{ARTIFACT, SERVER_ARTIFACT, SERVER_FILE};
use commonty_sites::bundle::{Bundle, Writer};
use commonty_sites::host::{bring, Host};
use commonty_sites::pack::Pack;
use commonty_sites::record::{site_ok, Build, Choice, Deployment, Live, Record as _, Server, Signed, Start};
use commonty_sites::rules::Rules;
use commonty_sites::way::Way;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

const MOST_OUT: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub owner: Key,
    pub repo: String,
    /// `name--member`
    pub label: String,
    /// The branch whose pushes go live.
    pub branch: String,
    pub rules: Rules,
    /// Pull requests' previews have public addresses. Otherwise boxes are
    /// never told of them: they are for the member's devices to open.
    pub open_previews: bool,
    /// My hardware only, for its visitors too.
    pub mine_only: bool,
    /// Boxes taken out for an answer the member never signed: none of them
    /// holds the site until the member lets them again.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub out: BTreeSet<Key>,
    pub choice: Choice,
    /// How its server is started; None for a site of files alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<Start>,
    /// Starts at the time it was set up, so a site made again under the same
    /// name is later than all its boxes saw before.
    pub seq: u64,
    pub deleted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    pub oid: String,
    pub size: u64,
}

/// One build, kept to be shown or gone back to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deployed {
    pub owner: Key,
    pub repo: String,
    /// The signed deployment's own id.
    pub id: String,
    pub commit: String,
    pub branch: String,
    pub pull: Option<u32>,
    pub turn: u64,
    pub built: u64,
    pub files: u64,
    pub bytes: u64,
    /// The signed deployment, then its files' bytes; none once deleted.
    pub kept: Option<(Kept, Kept)>,
    pub seq: u64,
}

fn hex_ok(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Record for Site {
    const DIR: &'static str = "sites";
    fn owner(&self) -> Key {
        self.owner
    }
    fn repo(&self) -> &str {
        &self.repo
    }
    fn name(&self) -> String {
        "site".into()
    }
    fn seq(&self) -> u64 {
        self.seq
    }
    fn objects(&self) -> Vec<(String, u64)> {
        vec![]
    }
    fn renamed(&self, to: &str) -> Self {
        Site { repo: to.into(), ..self.clone() }
    }
    fn shape_ok(&self) -> bool {
        site_ok(&self.label)
            && commonty_git_core::name::ref_ok(format!("refs/heads/{}", self.branch).as_bytes())
            && self.rules.ok()
            && self.server.as_ref().is_none_or(Start::ok)
            && self.out.len() <= MOST_OUT
            && self.choice.production.as_ref().is_none_or(|p| hex_ok(p, 64))
            && self.seq > 0
    }
}

impl Record for Deployed {
    const DIR: &'static str = "deployments";
    fn owner(&self) -> Key {
        self.owner
    }
    fn repo(&self) -> &str {
        &self.repo
    }
    fn name(&self) -> String {
        self.id.clone()
    }
    fn seq(&self) -> u64 {
        self.seq
    }
    fn objects(&self) -> Vec<(String, u64)> {
        self.kept.iter().flat_map(|(d, b)| [d, b]).map(|k| (k.oid.clone(), k.size)).collect()
    }
    fn renamed(&self, to: &str) -> Self {
        Deployed { repo: to.into(), ..self.clone() }
    }
    fn shape_ok(&self) -> bool {
        hex_ok(&self.id, 64) && hex_ok(&self.commit, 40) && self.branch.len() <= 1024 && self.seq > 0 && self.objects().iter().all(|(o, _)| hex_ok(o, 64))
    }
}

/// A site as its records say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Now {
    pub site: Site,
    pub live: Live,
    /// Kept ones, newest push first.
    pub deployments: Vec<Deployed>,
}

fn read(a: &mut dyn Area, c: &(Key, commonty_storage::keys::Signers), repo: &str) -> (Option<Site>, BTreeMap<String, Deployed>) {
    let site = signed::newest::<Site>(a, &c.0, repo, &c.1).remove("site");
    (site, signed::newest::<Deployed>(a, &c.0, repo, &c.1))
}

fn work_out(site: Site, all: BTreeMap<String, Deployed>) -> Now {
    // every change adds to one record's number, so the sum only goes up;
    // deleted ones are kept to count
    let number = all.values().fold(site.seq, |n, d| n.saturating_add(d.seq));
    let mut deployments: Vec<Deployed> = all.into_values().filter(|d| d.kept.is_some()).collect();
    deployments.sort_by(|a, b| (b.turn, &b.id).cmp(&(a.turn, &a.id)));
    let shown = deployments.iter().filter(|d| d.pull.is_none() || site.open_previews);
    let live = Live::of(&site.label, number, &site.choice, &builds(shown));
    Now { live, site, deployments }
}

fn builds<'a>(all: impl Iterator<Item = &'a Deployed>) -> Vec<Build> {
    all.map(|d| Build { id: d.id.clone(), turn: d.turn, pull: d.pull }).collect()
}

/// The repository's site, None when it has none.
pub fn now(c: &mut dyn Storage, repo: &str) -> Result<Option<Now>, String> {
    let who = (c.owner(), c.signers());
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let (site, all) = read(area(c, repo, public).as_mut(), &who, repo);
    Ok(site.filter(|s| !s.deleted).map(|s| work_out(s, all)))
}

fn need(c: &mut dyn Storage, repo: &str) -> Result<Now, String> {
    now(c, repo)?.ok_or_else(|| format!("{repo} has no site"))
}

// where the repository is, once writing there is allowed
fn writable(c: &mut dyn Storage, repo: &str, fresh: &Fresh) -> Result<bool, String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    Ok(public)
}

fn write<R: Record>(c: &mut dyn Storage, repo: &str, public: bool, r: &R) -> Result<(), String> {
    if !r.shape_ok() {
        return Err("not a site: a plain name, a branch, and rules a site may have".into());
    }
    let key = c.device_key();
    signed::put(area(c, repo, public).as_mut(), r, key.as_ref())
}

/// Sets the site up, or changes what it is. A new one's previews are only for
/// members until [`open_previews`].
pub fn set_up(c: &mut dyn Storage, repo: &str, label: &str, branch: &str, rules: Rules, fresh: &Fresh) -> Result<Site, String> {
    let public = writable(c, repo, fresh)?;
    let who = (c.owner(), c.signers());
    let before = read(area(c, repo, public).as_mut(), &who, repo).0;
    let old = before.as_ref().filter(|s| !s.deleted);
    let site = Site {
        owner: who.0,
        repo: repo.into(),
        label: label.into(),
        branch: branch.into(),
        rules,
        open_previews: old.is_some_and(|s| s.open_previews),
        mine_only: old.is_some_and(|s| s.mine_only),
        out: old.map(|s| s.out.clone()).unwrap_or_default(),
        choice: old.map(|s| s.choice.clone()).unwrap_or_default(),
        server: old.and_then(|s| s.server.clone()),
        seq: before.map_or(0, |s| s.seq + 1).max(crate::repo::now()),
        deleted: false,
    };
    write(c, repo, public, &site)?;
    Ok(site)
}

/// Whether anyone with a preview's address sees it.
pub fn open_previews(c: &mut dyn Storage, repo: &str, open: bool, fresh: &Fresh) -> Result<(), String> {
    let at = need(c, repo)?;
    let public = writable(c, repo, fresh)?;
    write(c, repo, public, &Site { open_previews: open, seq: at.site.seq + 1, ..at.site })
}

/// How the site's server is started, or that it has none, from the next build
/// on.
pub fn serve_with(c: &mut dyn Storage, repo: &str, start: Option<Start>, fresh: &Fresh) -> Result<(), String> {
    let at = need(c, repo)?;
    let public = writable(c, repo, fresh)?;
    write(c, repo, public, &Site { server: start, seq: at.site.seq + 1, ..at.site })
}

/// Whether only the member's own boxes hold the site and answer for it.
pub fn mine_only(c: &mut dyn Storage, repo: &str, only: bool, fresh: &Fresh) -> Result<(), String> {
    let at = need(c, repo)?;
    let public = writable(c, repo, fresh)?;
    write(c, repo, public, &Site { mine_only: only, seq: at.site.seq + 1, ..at.site })
}

/// Takes boxes out: they hold the site no more.
pub fn take_out(c: &mut dyn Storage, repo: &str, boxes: &[Key], fresh: &Fresh) -> Result<(), String> {
    let at = need(c, repo)?;
    let mut out = at.site.out.clone();
    out.extend(boxes);
    if out == at.site.out {
        return Ok(());
    }
    let public = writable(c, repo, fresh)?;
    write(c, repo, public, &Site { out, seq: at.site.seq + 1, ..at.site })
}

/// Lets every box that was taken out hold the site again.
pub fn let_back(c: &mut dyn Storage, repo: &str, fresh: &Fresh) -> Result<(), String> {
    let at = need(c, repo)?;
    let public = writable(c, repo, fresh)?;
    write(c, repo, public, &Site { out: BTreeSet::new(), seq: at.site.seq + 1, ..at.site })
}

/// What the run that made a build says of it.
pub struct Built<'a> {
    pub commit: &'a str,
    pub branch: &'a str,
    pub pull: Option<u32>,
    pub turn: u64,
    pub now: u64,
    /// On a box of the owner's own, or on this device. Any other box could
    /// have changed the files, and nothing would show it once they are signed.
    pub at_home: bool,
    /// Jobs before it in its run that were not: their files may be in it.
    pub after: BTreeSet<String>,
    /// Built again without a push: kept only if it is not as the newest.
    pub again: bool,
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(c: &dyn Storage, what: &str) -> Result<Scratch, String> {
        let dir = c.dir().join("site-tmp");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Scratch(dir.join(format!("{}-{what}", crate::record::hex(&random()?)))))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn random() -> Result<[u8; 16], String> {
    let mut b = [0; 16];
    getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
    Ok(b)
}

/// The files a run left for the site, packed into `bundle`. None when the
/// run left none.
fn pack(archive: &mut dyn Read, way: Way, now: u64, bundle: &Path) -> Result<Option<Pack>, String> {
    let mut file = std::io::BufWriter::new(std::fs::File::create(bundle).map_err(|e| e.to_string())?);
    // no two bundles are the same object, nor one of the repository's own
    // files: deleting this one deletes nothing else
    std::io::Write::write_all(&mut file, &random()?).map_err(|e| e.to_string())?;
    let mut to = Writer::after(16, file);
    let mut pack = Pack::new(way);
    let mut archive = tar::Archive::new(archive);
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path_bytes().into_owned();
        let path = path.strip_prefix(b"./").unwrap_or(&path);
        if path == format!("{SERVER_ARTIFACT}/{SERVER_FILE}").as_bytes() {
            if !entry.header().entry_type().is_file() {
                return Err("the server is a link or a device, not a file".into());
            }
            pack.add_server(&mut entry, now, &mut |b| to.put(b))?;
            continue;
        }
        let Some(name) = path.strip_prefix(ARTIFACT.as_bytes()).and_then(|p| p.strip_prefix(b"/")) else { continue };
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            continue;
        }
        let name = String::from_utf8(name.to_vec()).map_err(|_| "a file name is not UTF-8")?;
        if !kind.is_file() {
            return Err(format!("{name:?} is a link or a device, not a file"));
        }
        pack.add(&name, &mut entry, now, &mut |b| to.put(b))?;
    }
    to.finish()?;
    Ok(Some(pack).filter(|p| !p.files.is_empty() || p.server.is_some()))
}

/// Keeps what a finished run made as a deployment, from its archive of
/// artifacts. A push to the site's branch goes live by the records' own rule;
/// nothing a visitor sees changes before [`tell`]. None: nothing to deploy.
pub fn deploy(c: &mut dyn Storage, repo: &str, built: &Built, archive: &mut dyn Read, way: Way, fresh: &Fresh) -> Result<Option<Deployed>, String> {
    let Some(before) = now(c, repo)? else { return Ok(None) };
    if built.pull.is_none() && built.branch != before.site.branch {
        return Ok(None);
    }
    // a run whose results are read twice is one deployment
    let same = |d: &&Deployed| d.turn == built.turn && d.commit == built.commit && d.pull == built.pull;
    if let Some(d) = before.deployments.iter().find(same) {
        return Ok(Some(d.clone()));
    }
    let public = writable(c, repo, fresh)?;
    let bundle = Scratch::new(c, "bundle")?;
    let Some(pack) = pack(archive, way, built.now, &bundle.0)? else { return Ok(None) };
    if !built.at_home {
        return Err("it was built on someone else's box, and sites are built only on your own".into());
    }
    if let Some(job) = built.after.first() {
        return Err(format!("the job {job} before it ran on someone else's box, and what a site is made of comes only from your own"));
    }
    let server = match (before.site.server, pack.server) {
        (Some(start), Some(archive)) => Some(Server { archive, start }),
        (None, None) => None,
        (Some(_), None) => return Err("the build left no server: check the workflow's step that keeps it".into()),
        (None, Some(_)) => return Err("the build left a server, and the site is set up as files alone".into()),
    };
    if server.is_none() && !pack.files.contains_key("index.html") {
        return Err("the build left no index.html: check the site's output folder".into());
    }
    let (files, bytes) = (pack.files.len() as u64, pack.bytes + server.as_ref().map_or(0, |s| s.archive.size));
    let d = Deployment {
        site: before.site.label.clone(),
        commit: built.commit.into(),
        branch: built.branch.into(),
        pull: built.pull,
        built: built.now,
        rules: pack.rules.over(&before.site.rules),
        files: pack.files,
        gzip: pack.gzip,
        server,
    };
    if !d.ok() {
        return Err("the build is not a site a box would serve".into());
    }
    // else a site built each hour would push out all that can be gone back to
    if built.again {
        if let Some(newest) = before.deployments.iter().filter(|n| n.pull.is_none()).max_by_key(|n| n.turn) {
            let held = one(c, repo, &newest.id).map(|(held, _)| held);
            // but for the times, which are each build's own
            let what = |d: &Deployment| -> Vec<_> { d.files.iter().map(|(n, f)| (n.clone(), f.kind.clone(), f.etag.clone())).collect() };
            if held.is_ok_and(|h| what(&h) == what(&d) && h.rules == d.rules) {
                return Ok(Some(newest.clone()));
            }
        }
    }
    let key = c.device_key();
    let signed = d.signed_by(|m| key.sign(m));
    let list = Scratch::new(c, "deployment")?;
    std::fs::write(&list.0, signed.to_file()).map_err(|e| e.to_string())?;
    let mut keep = |path: &Path| crate::ci::put(c, repo, public, path).map(|(oid, size)| Kept { oid, size });
    let kept = (keep(&list.0)?, keep(&bundle.0)?);
    let new = Deployed {
        owner: c.owner(),
        repo: repo.into(),
        id: signed.id(),
        commit: d.commit,
        branch: d.branch,
        pull: d.pull,
        turn: built.turn,
        built: built.now,
        files,
        bytes,
        kept: Some(kept),
        seq: 1,
    };
    write(c, repo, public, &new)?;
    // a page of the site open in the app shows it
    crate::app::tell_moved(repo);
    tidy(c, repo, fresh)?;
    Ok(Some(new))
}

/// Puts a kept deployment live: a rollback with `hold`, after which pushes
/// are built and wait. Without it the next push goes live again.
pub fn put_live(c: &mut dyn Storage, repo: &str, id: &str, hold: bool, fresh: &Fresh) -> Result<Now, String> {
    let at = need(c, repo)?;
    if !at.live.recent.iter().any(|d| d == id) {
        return Err("that deployment is not kept any more, or is a preview".into());
    }
    let turn = at.deployments.iter().filter(|d| d.pull.is_none()).map(|d| d.turn).max().unwrap_or(0);
    let choice = Choice { production: Some(id.into()), turn, held: hold };
    let public = writable(c, repo, fresh)?;
    write(c, repo, public, &Site { choice, seq: at.site.seq + 1, ..at.site })?;
    need(c, repo)
}

/// Deletes a deployment and its files, for one that must not be served again.
pub fn forget(c: &mut dyn Storage, repo: &str, id: &str, fresh: &Fresh) -> Result<(), String> {
    let at = need(c, repo)?;
    if at.live.production.as_deref() == Some(id) {
        return Err("that deployment is live: put another one live first".into());
    }
    let gone: Vec<Deployed> = at.deployments.into_iter().filter(|d| d.id == id).collect();
    if gone.is_empty() {
        return Err("no such deployment".into());
    }
    drop_all(c, repo, gone, fresh)
}

/// Takes the site down: every deployment goes, and the record says so, for
/// each box to be told ([`gone`]).
pub fn remove(c: &mut dyn Storage, repo: &str, fresh: &Fresh) -> Result<(), String> {
    let at = need(c, repo)?;
    let public = writable(c, repo, fresh)?;
    // the record first: a build that ends meanwhile deploys nothing
    write(c, repo, public, &Site { deleted: true, choice: Choice::default(), seq: at.site.seq + 1, ..at.site })?;
    drop_all(c, repo, at.deployments, fresh)
}

/// The address of a site that was taken down, for the boxes to drop it.
pub fn gone(c: &mut dyn Storage, repo: &str) -> Option<String> {
    let who = (c.owner(), c.signers());
    let (_, public) = locate(c, repo);
    read(area(c, repo, public).as_mut(), &who, repo).0.filter(|s| s.deleted).map(|s| s.label)
}

/// A pull request is closed or merged: its previews go.
pub fn close(c: &mut dyn Storage, repo: &str, pull: u32, fresh: &Fresh) -> Result<(), String> {
    let Some(at) = now(c, repo)? else { return Ok(()) };
    drop_all(c, repo, at.deployments.into_iter().filter(|d| d.pull == Some(pull)).collect(), fresh)
}

// what no address shows and nobody can go back to
fn tidy(c: &mut dyn Storage, repo: &str, fresh: &Fresh) -> Result<(), String> {
    let at = need(c, repo)?;
    // members' own previews are kept as open ones are
    let all = Live::of(&at.site.label, 1, &at.site.choice, &builds(at.deployments.iter()));
    let old = at.deployments.into_iter().filter(|d| !all.names(&d.id)).collect();
    drop_all(c, repo, old, fresh)
}

fn drop_all(c: &mut dyn Storage, repo: &str, gone: Vec<Deployed>, fresh: &Fresh) -> Result<(), String> {
    if gone.is_empty() {
        return Ok(());
    }
    let public = writable(c, repo, fresh)?;
    let key = c.device_key();
    let mut a = area(c, repo, public);
    let mut versions = Vec::new();
    for d in gone {
        signed::put(a.as_mut(), &Deployed { seq: d.seq + 1, kept: None, ..d.clone() }, key.as_ref())?;
        for (oid, _) in d.objects() {
            if public {
                versions.extend(crate::repo::lfs_versions(a.as_mut(), &oid));
            }
            a.lfs_delete(&oid)?;
        }
    }
    a.done()?;
    drop(a);
    // in the clear, exactly those files' retained versions go too (git.md,
    // Purging the public copy)
    if !versions.is_empty() {
        crate::repo::purge_history(c, repo, versions, fresh.seen());
    }
    Ok(())
}

/// Tells `host` what the records say is live, with whatever it lacks.
pub fn tell(c: &mut dyn Storage, repo: &str, host: &dyn Host) -> Result<Live, String> {
    let at = need(c, repo)?;
    let key = c.device_key();
    let signed = at.live.signed_by(|m| key.sign(m));
    let (_, public) = locate(c, repo);
    // kept until the host has them
    let mut held = Vec::new();
    let mut fetch = |id: &str| -> Result<(Signed, PathBuf), String> {
        let d = at.deployments.iter().find(|d| d.id == id);
        let (list, bytes) = d.and_then(|d| d.kept.as_ref()).ok_or("no such deployment")?;
        let (l, b) = (Scratch::new(c, "deployment")?, Scratch::new(c, "bundle")?);
        let mut a = area(c, repo, public);
        a.lfs_get(&list.oid, list.size, &l.0)?;
        a.lfs_get(&bytes.oid, bytes.size, &b.0)?;
        let signed = Signed::from_file(&std::fs::read(&l.0).map_err(|e| e.to_string())?).ok_or("not a deployment")?;
        let path = b.0.clone();
        held.push(b);
        Ok((signed, path))
    };
    bring(host, &at.live, &signed, &mut fetch)?;
    Ok(at.live)
}

/// A kept deployment to look at on this device: its list, and its files'
/// bytes. Their file has no name any more when this
/// returns, so nothing of it stays on the disk.
pub fn one(c: &mut dyn Storage, repo: &str, id: &str) -> Result<(Deployment, Bundle), String> {
    let at = need(c, repo)?;
    let (_, public) = locate(c, repo);
    let d = at.deployments.iter().find(|d| d.id == id);
    let (list, bytes) = d.and_then(|d| d.kept.as_ref()).ok_or("that deployment is not kept any more")?;
    let (l, b) = (Scratch::new(c, "deployment")?, Scratch::new(c, "bundle")?);
    let mut a = area(c, repo, public);
    a.lfs_get(&list.oid, list.size, &l.0)?;
    a.lfs_get(&bytes.oid, bytes.size, &b.0)?;
    let signed = Signed::from_file(&std::fs::read(&l.0).map_err(|e| e.to_string())?).filter(|s| s.id() == id).ok_or("not a deployment")?;
    // held open while its name goes with `b`
    let bundle = Bundle::open(&b.0).map_err(|e| e.to_string())?;
    Ok((serde_json::from_slice(&signed.bytes).map_err(|e| e.to_string())?, bundle))
}

/// The kept deployments the site's address may show, what is live first; none
/// when nothing is live.
fn shown(c: &mut dyn Storage, repo: &str) -> Result<Vec<Deployment>, String> {
    let Some(at) = now(c, repo)? else { return Ok(vec![]) };
    let Some(live) = at.live.production.clone() else { return Ok(vec![]) };
    let (_, public) = locate(c, repo);
    let mut out = Vec::new();
    for id in std::iter::once(&live).chain(at.live.recent.iter().filter(|id| **id != live)) {
        let Some((list, _)) = at.deployments.iter().find(|d| d.id == *id).and_then(|d| d.kept.as_ref()) else { continue };
        let to = Scratch::new(c, "deployment")?;
        area(c, repo, public).lfs_get(&list.oid, list.size, &to.0)?;
        let signed = Signed::from_file(&std::fs::read(&to.0).map_err(|e| e.to_string())?).ok_or("not a deployment")?;
        out.push(serde_json::from_slice(&signed.bytes).map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// An answer the member never signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrong {
    pub path: String,
    /// The boxes it is laid to (checks.rs, `who`), as their answers name them.
    pub by: Vec<String>,
}

/// How often a wrong answer's address is asked again, to hear other boxes.
const AGAIN: usize = 12;
/// The most read of a doubted file in one check: whoever doubts may lie.
const MOST_READ: usize = 32 << 20;

/// Fetches the front page and one other file (by `pick`) from `address`, the
/// site's own, and holds them against what the member signed. A file
/// another box saw answered wrongly (`doubted`) is asked for often enough to
/// meet the box that did it.
pub fn check(c: &mut dyn Storage, repo: &str, address: &str, pick: u64, doubted: Option<&str>, way: Way) -> Result<Option<Wrong>, String> {
    use commonty_sites::checks::{ask, ask_for, verdict, who, Verdict};
    let mut kept = shown(c, repo)?;
    let Some(live) = kept.first() else { return Ok(None) };
    let asked = ask(live, pick);
    let often = doubted.and_then(|f| ask_for(live, f)).into_iter().flat_map(|a| std::iter::repeat_n(a, AGAIN));
    let (once, mut read) = (asked.len(), 0);
    for (n, (at, name)) in asked.into_iter().chain(often).enumerate() {
        if read > MOST_READ {
            break;
        }
        // one nobody reaches says nothing about the boxes
        let Ok(got) = fetch(&format!("{address}{at}"), way.file) else { continue };
        read += if n < once { 0 } else { got.body.len() };
        if verdict(&name, &got, kept.iter()) != Verdict::Wrong {
            continue;
        }
        // another device may have deployed since this one looked
        c.sync()?;
        kept = shown(c, repo)?;
        if kept.is_empty() || verdict(&name, &got, kept.iter()) != Verdict::Wrong {
            continue;
        }
        let mut by = Vec::new();
        if let Some(wrong) = &got.by {
            let again = (0..AGAIN).filter_map(|_| fetch(&format!("{address}{at}"), way.file).ok());
            let right: Vec<_> = again.filter(|g| verdict(&name, g, kept.iter()) == Verdict::Right).filter_map(|g| g.by).collect();
            by = who(wrong, &right);
        }
        return Ok(Some(Wrong { path: at, by }));
    }
    Ok(None)
}

fn fetch(url: &str, most: u64) -> Result<commonty_sites::checks::Got, String> {
    crate::may_reach(url)?;
    commonty_sites::checks::fetch(url, most)
}
