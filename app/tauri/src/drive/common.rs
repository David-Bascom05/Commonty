//! The drive's worker steps every system's layer takes the same way
//! (files-drive.md, Changes both ways, Spaces and permissions): the spaces
//! read and their files committed through their own content, the staged
//! changes committed through the client lent between the sync's steps,
//! saves kept sealed across a quit, the cache's turn and the pinned files
//! fetched. Linux (`linux.rs`) and Windows (`windows.rs`) call these.
use super::local::{lock, Local, Notice, Snap};
use super::read::{self, Chunked, Env, Source};
use crate::device::Device;
use commonty_accounts_worker::content::Namespace;
use commonty_drive::client::Own;
use commonty_drive::names::System;
use commonty_drive::stage::{Batch, Op, Report};
use commonty_drive::space::{SharedFiles, SpaceStore, Spaces as SpacesOpen, NO_FILE};
use commonty_drive::store::{DriveStore, Root, Spot, StageId};
use commonty_drive::tree::{self, Id, Kind, Sources};
use commonty_drive::VersionId;
use commonty_storage::client::Client;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

// the window told, as an event on it (no permission needed to listen); a
// file opened while locked shows the unlock window
pub(crate) fn tell(app: &AppHandle, n: Notice) {
    let detail = match &n {
        Notice::Unlock => json!({ "unlock": true }),
        Notice::Offline(name) => json!({ "offline": name }),
        Notice::Refused(name, why) => json!({ "refused": name, "why": why }),
        Notice::Question(q) => json!({ "question": { "program": q.program, "deletions": q.deletions, "rewrites": q.rewrites } }),
        Notice::StillOpen(names) => json!({ "stillOpen": names }),
        Notice::PlainLeft(names) => json!({ "plainLeft": names }),
    };
    if let Some(w) = app.get_webview_window("main") {
        if n == Notice::Unlock {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-drive', {{ detail: {detail} }}));"));
    }
}

/// The spaces the person belongs to, as last read on the worker: each
/// one's Files listing and rung, a reader for each file, and the shared
/// namespace each file is in
#[derive(Default)]
pub(crate) struct Spaces {
    pub spaces: Vec<tree::Space>,
    pub readers: HashMap<Spot, Arc<dyn Chunked>>,
    pub things: HashMap<Spot, String>,
}

/// The tree as the drive shows it and each own file's plan, from the
/// client in hand: the catalog alone
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn snapshot(c: &Client, unlocked: bool) -> Snap {
    snapshot_with(c, unlocked, &Spaces::default())
}

/// The same with the spaces as last read
pub(crate) fn snapshot_with(c: &Client, unlocked: bool, spaces: &Spaces) -> Snap {
    snapshot_on(c, unlocked, spaces, System::here())
}

/// The same with the names of `sys`
pub(crate) fn snapshot_on(c: &Client, unlocked: bool, spaces: &Spaces, sys: System) -> Snap {
    let files = c.list().into_iter().map(commonty_drive::client::file).collect();
    let folders = c.folders().into_iter().map(String::into_bytes).collect();
    // the Photos folder's files come with their own step
    let tree = tree::build(&Sources { files, folders, spaces: spaces.spaces.clone(), ..Default::default() }, sys);
    let (plans, shared) = if unlocked {
        let names: Vec<String> = tree.nodes().filter(|n| n.kind == Kind::File).filter_map(|n| match &n.home {
            tree::Home::Own(p) => String::from_utf8(p.clone()).ok(),
            _ => None,
        }).collect();
        (c.plans_of(names.iter().map(String::as_str)), spaces.readers.clone())
    } else {
        Default::default()
    };
    Snap { tree: Arc::new(tree), plans, unlocked, shared }
}

// a shared namespace opened, as the drive's space store asks it
struct ContentFiles<'a, 'b>(&'a mut commonty_accounts_keys::content::Content<'b>);

impl SharedFiles for ContentFiles<'_, '_> {
    fn head(&self, name: &str) -> Result<Option<[u8; 32]>, String> {
        match self.0.range_file(name) {
            Ok(f) => Ok(Some(f.version())),
            Err(e) if e == NO_FILE => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        self.0.get(name)
    }
    fn put(&mut self, name: &str, from: &mut dyn std::io::Read, time: u64) -> Result<(), String> {
        self.0.put_reader(name, from, time)
    }
    fn remove(&mut self, name: &str) -> Result<(), String> {
        self.0.remove(name)
    }
    fn commit(&mut self) -> Result<(), String> {
        self.0.commit().map(|_| ())
    }
}

/// The device's spaces for the drive's space store: each namespace opened
/// through the app's shared-content session, the client taken by each call
pub(crate) struct DeviceSpaces<'a>(pub &'a Device);

impl SpacesOpen for DeviceSpaces<'_> {
    fn open(&self, record: &str, thing: &str, writing: bool, run: &mut dyn FnMut(&mut dyn SharedFiles) -> Result<(), String>) -> Result<(), String> {
        let ns = Namespace { record: record.into(), service: "files".into(), thing: thing.into() };
        self.0.with_shared(ns, writing, |c| run(&mut ContentFiles(c)))
    }
    fn new_thing(&self) -> Result<String, String> {
        Ok(hex::encode(commonty_storage::crypto::random_bytes::<32>().map_err(|e| e.to_string())?))
    }
    fn own_get(&self, path: &str) -> Result<Vec<u8>, String> {
        self.0.with_client(|c| c.get(path).map_err(|e| e.to_string()))
    }
    fn own_put(&self, path: &str, bytes: &[u8]) -> Result<VersionId, String> {
        self.0.with_client_mut(|c| c.put_on(path, bytes, None).map_err(|e| e.to_string()))
    }
    fn own_delete(&self, path: &str, folder: bool) -> Result<(), String> {
        self.0.with_client_mut(|c| if folder { c.delete_folder(path).map(|_| ()) } else { c.delete(path) }.map_err(|e| e.to_string()))
    }
    fn now(&self) -> u64 {
        crate::device::now()
    }
}

/// A file a shared namespace holds: its name, size, time, version and reader
pub(crate) type Found = (String, u64, u64, Option<VersionId>, Arc<dyn Chunked>);

/// One space's namespaces merged into its listing. A name more than one
/// namespace holds is shown by none: neither may read as, or be written
/// through as, the other (the Files screen asks which one, shared_view)
pub(crate) fn merge(record: &str, found: Vec<(String, Vec<Found>)>, out: &mut Spaces) -> Vec<tree::File> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (_, got) in &found {
        for (name, ..) in got {
            *seen.entry(name.clone()).or_default() += 1;
        }
    }
    let mut files = Vec::new();
    for (thing, got) in found {
        for (name, size, time, version, reader) in got {
            if seen[&name] > 1 {
                eprintln!("drive: a name in two of a space's shared folders is not shown");
                continue;
            }
            let spot = Spot::space(record, &name);
            files.push(tree::File { path: name.into_bytes(), version, size, time, conflict: false });
            out.readers.insert(spot.clone(), reader);
            out.things.insert(spot, thing.clone());
        }
    }
    files
}

/// The spaces as last read in this sitting, and when: gone at the lock
/// and when the device is revoked, and read again before any of their
/// readers comes back
#[derive(Default)]
pub(crate) struct HeldSpaces {
    // the spaces, and when they were read (None: to read now)
    held: Mutex<(Arc<Spaces>, Option<Instant>)>,
}

impl HeldSpaces {
    pub fn get(&self) -> Arc<Spaces> {
        lock(&self.held).0.clone()
    }

    /// Never read since the unlock, or not for `every`
    pub fn due(&self, every: Duration) -> bool {
        lock(&self.held).1.is_none_or(|t| t.elapsed() >= every)
    }

    /// Spaces just read, kept if `still` (the sitting they were read in is
    /// the device's still), checked with them held so a lock's `forget`
    /// comes after
    pub fn keep(&self, s: Spaces, still: impl FnOnce() -> bool) -> bool {
        let mut h = lock(&self.held);
        if !still() {
            return false;
        }
        *h = (Arc::new(s), Some(Instant::now()));
        true
    }

    /// Locked or revoked: every reader and its keys go
    pub fn forget(&self) {
        *lock(&self.held) = (Arc::new(Spaces::default()), None);
    }
}

/// The spaces read again: the organisations the person is in, each one's
/// Files listing and a reader for each file. On the worker: it asks the
/// users service and opens each shared namespace
pub(crate) fn read_spaces(device: &Device) -> Result<Spaces, String> {
    use commonty_accounts_core::access::{Rung, Service};
    let orgs = device.org(&commonty_app_core::org::Org::List)?;
    let mut out = Spaces::default();
    for o in orgs.as_array().into_iter().flatten().filter(|o| o["error"].is_null()) {
        let (Some(record), Some(name)) = (o["id"].as_str(), o["title"].as_str()) else { continue };
        let reaches = o["sections"].as_array().is_some_and(|s| s.iter().any(|x| x == "files"));
        if !reaches {
            continue;
        }
        let hidden = o["hidden"].as_array().is_some_and(|s| s.iter().any(|x| x == "files"));
        let rung = if o["filesWrite"] == true { Rung::Write } else { Rung::Read };
        let mut found = Vec::new();
        for ns in device.shared_namespaces(record, Service::Files)? {
            let thing = ns.thing.clone();
            let got = device.with_shared(ns, false, |content| {
                let mut got = Vec::new();
                for e in content.entries() {
                    let reader = content.range_file(&e.name)?;
                    let version = Some(commonty_drive::space::version_id(reader.version()));
                    got.push((e.name, e.size, e.time, version, Arc::new(reader) as Arc<dyn Chunked>));
                }
                Ok(got)
            })?;
            found.push((thing, got));
        }
        let files = merge(record, found, &mut out);
        out.spaces.push(tree::Space { record: record.into(), name: name.into(), rung, files_hidden: hidden, files, folders: vec![] });
    }
    Ok(out)
}

/// The budget shared with the other recent caches, what left the tree or
/// the budget taken off the device (a grant taken back: its files' kept
/// chunks, pinned or not), and the pinned files still to fetch, with what
/// left the budget (Windows takes those off the disk too)
pub(crate) fn cache_turn(fs: &Local, c: &mut commonty_drive::cache::Cache, snap: &Snap, room: commonty_drive::cache::Room, others: u64) -> (Vec<Id>, Vec<Id>) {
    c.set_others(others);
    let gone = c.arrived(&snap.tree).drop;
    let out = c.evict(room);
    for id in out.iter().chain(&gone) {
        fs.kept.drop_file(id);
    }
    (c.pins().files.iter().filter(|id| !c.is_kept(id)).cloned().collect(), out)
}

/// Pinned files fetched whole into the sealed chunks, own or a space's:
/// each with what it keeps now
pub(crate) fn fetch_pinned(fs: &Local, snap: &Snap, ids: &[Id], offline: &dyn Fn() -> bool) -> Vec<(Id, u64)> {
    let mut out = Vec::new();
    for id in ids {
        let Some(n) = snap.tree.get(id) else { continue };
        let reader: Option<Arc<dyn Chunked>> = match &n.home {
            tree::Home::Own(p) => std::str::from_utf8(p).ok().and_then(|p| snap.plans.get(p)).map(|p| p as Arc<dyn Chunked>),
            tree::Home::Space { record, path } => std::str::from_utf8(path).ok().and_then(|p| snap.shared.get(&Spot::space(record, p)).cloned()),
            _ => None,
        };
        let Some(reader) = reader else { continue };
        let src = Source::new(reader, id.clone());
        let env = Env { kept: &fs.kept, offline, deadline: Instant::now() + fs.deadline };
        if (0..plan_len(&src)).all(|i| read::chunk(&env, &src, i).is_ok()) {
            out.push((id.clone(), fs.kept.bytes_of(id)));
        }
    }
    out
}

/// Staged saves from before this sitting (a quit, a crash) taken in, once;
/// the drive's own from now on are committed by its worker, never here
pub(crate) fn take_leftovers(leftovers: &Mutex<Option<Vec<String>>>, client: &mut Client) {
    let Some(names) = lock(leftovers).take() else { return };
    if let Err(e) = client.take_staged_named(&names) {
        eprintln!("drive: saves from before not taken in yet: {e}");
        *lock(leftovers) = Some(names);
    }
}

/// The staged changes that have settled committed through the client in
/// hand: the calls taken from the stage and settled after, the stage held
/// only for those two moments, never while storage works
#[cfg(test)]
pub(crate) fn commit_with(fs: &Local, client: &mut Client, spaces: &mut dyn DriveStore, now: u64) -> Report {
    let mut batch = take(fs, now);
    run_own(fs, &mut batch, client);
    run_spaces(&mut batch, spaces);
    lock(&fs.stage).finish(batch, now)
}

/// The settled changes' calls, the stage held only to take them
pub(crate) fn take(fs: &Local, now: u64) -> Batch {
    let tree = fs.snap().tree.clone();
    lock(&fs.stage).take(&tree, now)
}

// a call touching nothing but the person's own files
fn own_only(op: &Op) -> bool {
    op.roots().iter().all(|r| **r == Root::Own)
}

/// The own files' calls, with the client lent
pub(crate) fn run_own(fs: &Local, batch: &mut Batch, client: &mut Client) {
    let staged = |id: StageId| -> std::io::Result<Box<dyn std::io::Read>> {
        fs.scratch(id).map(|s| Box::new(s.reader()) as Box<dyn std::io::Read>).ok_or_else(|| std::io::Error::other("no staged bytes"))
    };
    batch.run_where(&mut Own { client, staged: &staged }, &own_only);
}

/// Every call touching a space, through its own content: a space that
/// cannot be reached or refuses stops only its own calls
pub(crate) fn run_spaces(batch: &mut Batch, spaces: &mut dyn DriveStore) {
    batch.run_where(spaces, &|op| !own_only(op));
}

/// The bytes a scratch holds, for a store to read
pub(crate) fn staged_reader(fs: &Local) -> impl Fn(StageId) -> std::io::Result<Box<dyn std::io::Read>> + '_ {
    move |id| fs.scratch(id).map(|s| Box::new(s.reader()) as Box<dyn std::io::Read>).ok_or_else(|| std::io::Error::other("no staged bytes"))
}

/// Each file closed and not committed yet sealed to the account as a
/// staged save (storage's staging.rs), so a quit or a crash loses nothing:
/// taken in at the next unlock. While locked too: it needs no secret
pub(crate) fn keep_staged(fs: &Local, storage: &Path, now: u64) {
    let item = |name: &str| storage.join(commonty_storage::staging::STAGING).join(name);
    let files = lock(&fs.stage).staged_files();
    for (spot, id, base) in files {
        let Some(s) = fs.scratch(id) else { continue };
        let staged = s.durable();
        if staged.as_ref().is_some_and(|(_, p)| *p == spot.path) || s.writers() > 0 || s.waits_on_boxes() {
            continue;
        }
        // renamed since it was staged (an editor's temporary file put in
        // place): staged again under its name, the old one gone
        if let Some((name, _)) = staged {
            let _ = std::fs::remove_file(item(&name));
            s.set_durable(None);
        }
        if spot.root != Root::Own || commonty_drive::stage::litter(spot.name(), false) {
            continue;
        }
        let kept = commonty_storage::staging::stage(storage, &spot.path, base, now).and_then(|mut w| {
            std::io::copy(&mut s.reader(), &mut w)?;
            w.finish()
        });
        match kept {
            Ok(name) => s.set_durable(Some((name, spot.path.clone()))),
            Err(e) => eprintln!("drive: not staged yet: {e}"),
        }
    }
}

/// Scratches committed: they and their staged saves go
pub(crate) fn drop_staged(fs: &Local, storage: &Path) {
    let staged = lock(&fs.stage).stage_ids();
    let going: Vec<_> = lock(&fs.scratches).values().filter(|s| !staged.contains(&s.id) && s.writers() == 0).cloned().collect();
    for s in going {
        if let Some((name, _)) = s.durable() {
            let _ = std::fs::remove_file(storage.join(commonty_storage::staging::STAGING).join(name));
        }
    }
    fs.drop_unused_scratches();
}

fn plan_len(src: &Source) -> usize {
    src.plan.chunks().len()
}

/// One commit turn of the worker: the leftovers from before a restart
/// taken in, the settled changes committed (the own files' with the client
/// lent, a space's through its content), the chunks kept before a restart
/// found once, and the new snapshot for the layer to take, with what was
/// committed
pub(crate) fn commit(fs: &Local, device: &Device, leftovers: &Mutex<Option<Vec<String>>>, found: &AtomicBool, spaces: &HeldSpaces) -> Option<(Snap, Option<Report>)> {
    let now = crate::device::now();
    let has_leftovers = lock(leftovers).as_ref().is_some_and(|l| !l.is_empty());
    let due = !lock(&fs.stage).plan(&fs.snap().tree, now).is_empty();
    if !due && !has_leftovers && found.load(Ordering::SeqCst) {
        return None;
    }
    // nothing waits on the boxes once the client is held
    let waiting = lock(&fs.stage).staged_files().iter().any(|f| fs.scratch(f.1).is_some_and(|s| s.waits_on_boxes()));
    let spaces = spaces.get();
    let mut batch = (due && !waiting).then(|| take(fs, now));
    let done = device.with_client_lent(|client| {
        take_leftovers(leftovers, client);
        if let Some(b) = batch.as_mut() {
            run_own(fs, b, client);
        }
        Ok(())
    });
    let report = batch.map(|mut b| {
        if done.is_ok() {
            let staged = staged_reader(fs);
            let open = DeviceSpaces(device);
            run_spaces(&mut b, &mut SpaceStore { spaces: &open, listing: &spaces.spaces, things: &spaces.things, staged: &staged });
        }
        lock(&fs.stage).finish(b, now)
    });
    let done = device.with_client_lent(|client| Ok((report, snapshot_with(client, true, &spaces))));
    let Ok((report, snap)) = done else { return None };
    if !found.swap(true, Ordering::SeqCst) {
        // the chunks kept before a restart, found by the plans
        for n in snap.tree.nodes().filter(|n| n.kind == Kind::File) {
            if let tree::Home::Own(p) = &n.home {
                if let Some(plan) = std::str::from_utf8(p).ok().and_then(|p| snap.plans.get(p)) {
                    fs.kept.found(&n.id, &*plan);
                    let b = fs.kept.bytes_of(&n.id);
                    if b > 0 {
                        super::held_cache(&device.dir, |c| c.fetched(&n.id, b), false);
                    }
                }
            }
        }
        fs.kept.clear_unknown();
    }
    if let Some(r) = &report {
        for (s, why) in &r.refused {
            fs.host().tell(Notice::Refused(s.path.clone(), why.clone()));
        }
        if let Some(e) = &r.later {
            eprintln!("drive: committing later: {e}");
        }
    }
    Some((snap, report))
}
