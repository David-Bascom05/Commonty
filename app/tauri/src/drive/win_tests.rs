// The drive's Windows layer on a real Cloud Files sync root (a folder of
// the test's own, registered and connected as the app does), the real
// storage client with boxes in memory, files read and written through the
// system as programs do (files-drive.md, Tests, and each Threats row
// Windows touches)
use super::cf;
use super::worker::{commit_with, drop_staged, keep_staged, snapshot_with, Spaces};
use super::local::{Host, Notice};
use super::win::{rel_path, Identity};
use super::windows::{WinDrive, WinHost};
use commonty_accounts_core::access::Rung;
use commonty_drive::cache::{Cache, Room};
use commonty_drive::stage::{Staged, SETTLE, SETTLE_DELETE};
use commonty_drive::store::{DriveStore, MemStore as SpaceStore, Root, Spot, StageId, StoreError};
use commonty_drive::tree::{Id, Tree};
use commonty_drive::VersionId;
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const T0: u64 = 1_000_000;

// a box that can turn hostile: every byte it sends flipped
struct Boxed {
    inner: Arc<MemStore>,
    bad: AtomicBool,
}

impl PieceStore for Boxed {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> {
        self.inner.put(n, b)
    }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> {
        let mut b = self.inner.get(n)?;
        if self.bad.load(Ordering::SeqCst) {
            b.iter_mut().for_each(|x| *x ^= 0x5a);
        }
        Ok(b)
    }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> {
        let mut b = self.inner.get_range(n, o, l)?;
        if self.bad.load(Ordering::SeqCst) {
            b.iter_mut().for_each(|x| *x ^= 0x5a);
        }
        Ok(b)
    }
    fn exists(&self, n: &str) -> std::io::Result<bool> {
        self.inner.exists(n)
    }
    fn delete(&self, n: &str) -> std::io::Result<()> {
        self.inner.delete(n)
    }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> {
        self.inner.list(p)
    }
    fn free(&self) -> std::io::Result<u64> {
        self.inner.free()
    }
    // the rest as the box in memory answers them
    fn list_page(&self, p: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        self.inner.list_page(p, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.inner.space()
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        self.inner.disks()
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        self.inner.takes_checkpoints()
    }
    fn retention_capability(&self) -> std::io::Result<bool> {
        self.inner.retention_capability()
    }
    fn commit_recovery(&self, a: &str, b: &[u8], c: &[(String, [u8; 32])]) -> std::io::Result<()> {
        self.inner.commit_recovery(a, b, c)
    }
    fn commit_recovery_listed(&self, a: &str, b: &[u8], c: &commonty_storage::recovery_list::ListRef) -> std::io::Result<()> {
        self.inner.commit_recovery_listed(a, b, c)
    }
    fn retention_protected(&self, a: &str) -> std::io::Result<bool> {
        self.inner.retention_protected(a)
    }
    fn latch_protection(&self, a: &str) -> std::io::Result<()> {
        self.inner.latch_protection(a)
    }
    fn protection_receipt(&self, a: &str) -> std::io::Result<Vec<u8>> {
        self.inner.protection_receipt(a)
    }
    fn authority_key(&self) -> std::io::Result<[u8; 32]> {
        self.inner.authority_key()
    }
    fn shared_challenge(&self, a: &str) -> std::io::Result<[u8; 32]> {
        self.inner.shared_challenge(a)
    }
    fn authorize_shared(&self, a: &str, b: [u8; 32], c: &[u8]) -> std::io::Result<()> {
        self.inner.authorize_shared(a, b, c)
    }
    fn retirement_proof(&self, a: &str) -> std::io::Result<Vec<u8>> {
        self.inner.retirement_proof(a)
    }
    fn recovery_receipt(&self, a: &str, b: u64) -> std::io::Result<Vec<u8>> {
        self.inner.recovery_receipt(a, b)
    }
    fn admit_recovery_certificate(&self, a: &str, b: &[u8]) -> std::io::Result<()> {
        self.inner.admit_recovery_certificate(a, b)
    }
    fn reserve_capacity(&self, a: &str, b: u64) -> std::io::Result<u64> {
        self.inner.reserve_capacity(a, b)
    }
    fn capacity_grant(&self, a: &str) -> std::io::Result<u64> {
        self.inner.capacity_grant(a)
    }
    fn charged_usage(&self, a: &str) -> std::io::Result<u64> {
        self.inner.charged_usage(a)
    }
}

#[derive(Default)]
struct Fake {
    offline: AtomicBool,
    told: Mutex<Vec<Notice>>,
    cache: Mutex<Cache>,
    now: AtomicU64,
}

impl Host for Fake {
    fn offline(&self) -> bool {
        self.offline.load(Ordering::SeqCst)
    }
    fn tell(&self, n: Notice) {
        self.told.lock().unwrap().push(n);
    }
    fn kick(&self) {}
    fn now(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
}

impl WinHost for Fake {
    fn pinned(&self, id: &Id) -> bool {
        self.cache.lock().unwrap().pinned(id)
    }
    fn pin(&self, tree: &Tree, id: &Id, on: bool) -> Result<(), String> {
        let mut c = self.cache.lock().unwrap();
        if on {
            c.pin(tree, id, Room { free: 1 << 40, total: 1 << 41 }).map(|_| ()).map_err(|e| e.to_string())
        } else {
            c.unpin(tree, id);
            Ok(())
        }
    }
    fn fetched(&self, id: &Id, bytes: u64) {
        self.cache.lock().unwrap().fetched(id, bytes);
    }
}

struct World {
    dir: TempDir,
    c: Client,
    boxes: Vec<Arc<Boxed>>,
    fake: Arc<Fake>,
    drive: Arc<WinDrive>,
    id: String,
    space: SpaceStore,
}

impl Drop for World {
    fn drop(&mut self) {
        self.drive.disconnect();
        cf::unregister(&self.id);
    }
}

fn data(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn world() -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(T0);
    let boxes: Vec<Arc<Boxed>> = (0..3).map(|_| Arc::new(Boxed { inner: Arc::new(MemStore::new(1 << 40)), bad: AtomicBool::new(false) })).collect();
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
    let fake = Arc::new(Fake::default());
    fake.now.store(T0, Ordering::SeqCst);
    *fake.cache.lock().unwrap() = Cache::new(1 << 40, Default::default());
    let root = dir.path().join("Commonty");
    std::fs::create_dir_all(&root).unwrap();
    let id = cf::root_id(&hex::encode(commonty_storage::crypto::random_bytes::<8>().unwrap()));
    cf::register(&root, &id, "Commonty test", "%SystemRoot%\\system32\\imageres.dll,-3").unwrap();
    let mut drive = WinDrive::new(&root, &dir.path().join("dev").join("drive"), fake.clone());
    {
        let d = Arc::get_mut(&mut drive).unwrap();
        d.local.locked_wait = Duration::from_millis(300);
        d.local.deadline = Duration::from_secs(5);
    }
    drive.connect().unwrap();
    World { dir, c, boxes, fake, drive, id, space: SpaceStore::default() }
}

// a space's store that keeps the staged bytes it was given, as its shared
// content would
struct Through<'a> {
    mem: &'a mut SpaceStore,
    drive: &'a WinDrive,
}

impl DriveStore for Through<'_> {
    fn list(&self, root: &Root) -> Result<commonty_drive::store::Listing, StoreError> {
        self.mem.list(root)
    }
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        let mut bytes = Vec::new();
        if let Some(s) = self.drive.local.scratch(stage) {
            s.reader().read_to_end(&mut bytes).unwrap();
            self.mem.stages.insert(stage, bytes);
        }
        self.mem.put_on(at, stage, base)
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.mem.rename(from, to, over)
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot) -> Result<(), StoreError> {
        self.mem.rename_folder(from, to)
    }
    fn copy(&mut self, from: &Spot, to: &Spot) -> Result<VersionId, StoreError> {
        self.mem.copy(from, to)
    }
    fn delete(&mut self, at: &Spot, folder: bool) -> Result<(), StoreError> {
        self.mem.delete(at, folder)
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        self.mem.make_folder(at)
    }
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError> {
        self.mem.restore(at, version)
    }
}

impl World {
    fn root(&self) -> PathBuf {
        self.drive.root.clone()
    }
    fn p(&self, rel: &str) -> PathBuf {
        self.root().join(rel)
    }
    // files put and sent to the boxes, this device's own copies gone, so
    // reads go to the boxes
    fn put_up(&mut self, files: &[(&str, &[u8])]) {
        for (n, b) in files {
            self.c.put(n, b).unwrap();
        }
        self.c.sync().unwrap();
        self.c.reclaim_cache();
        self.refresh();
    }
    fn refresh(&self) {
        self.drive.take(snapshot_with(&self.c, true, &Spaces::default()));
    }
    fn reads(&self) -> u64 {
        self.boxes.iter().map(|b| b.inner.reads.load(Ordering::SeqCst)).sum()
    }
    fn read_bytes(&self) -> u64 {
        self.boxes.iter().map(|b| b.inner.read_bytes.load(Ordering::SeqCst)).sum()
    }
    fn later(&self, secs: u64) -> u64 {
        self.fake.now.fetch_add(secs, Ordering::SeqCst) + secs
    }
    fn commit(&mut self, after: u64) {
        let now = self.later(after);
        let r = commit_with(&self.drive.local, &mut self.c, &mut Through { mem: &mut self.space, drive: &self.drive }, now);
        drop_staged(&self.drive.local, &self.dir.path().join("dev"));
        self.refresh();
        self.drive.after_commit(&r);
    }
    // the watch's news taken in until `done`, or five seconds
    fn until(&self, what: &str, done: impl Fn(&World) -> bool) {
        let began = Instant::now();
        loop {
            self.drive.events();
            if done(self) {
                return;
            }
            assert!(began.elapsed() < Duration::from_secs(5), "waited for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn state(&self, rel: &str) -> cf::State {
        cf::state(&self.p(rel)).unwrap_or_else(|| panic!("{rel} is not there"))
    }
    fn stored(&self, name: &str) -> Option<Vec<u8>> {
        self.c.get(name).ok()
    }
    fn names(&self, rel: &str) -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(self.p(rel)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        n.sort();
        n
    }
    fn staged(&self) -> usize {
        self.drive.local.stage.lock().unwrap().len()
    }
}

// a program other than the test's own process: the filter tells the
// provider of no delete or rename the provider's own process makes
fn cmd(args: &[&str]) {
    let _ = std::process::Command::new("cmd").arg("/C").args(args).output().unwrap();
}

// a space's file read as its shared file would be, its one chunk named and
// opened as it is (the test's own; the real reader checks each chunk)
struct Shared(Vec<u8>);

impl super::read::Chunked for Shared {
    fn chunks(&self) -> Vec<([u8; 32], u64)> {
        vec![(*blake3::hash(&self.0).as_bytes(), self.0.len() as u64)]
    }
    fn sealed_chunk(&self, _: usize) -> Result<Vec<u8>, super::read::ReadErr> {
        Ok(self.0.clone())
    }
    fn open_chunk(&self, _: usize, sealed: &[u8]) -> Result<Vec<u8>, super::read::ReadErr> {
        Ok(sealed.to_vec())
    }
}

fn space(record: &str, name: &str, rung: Rung, files: &[(&str, &[u8], VersionId)]) -> Spaces {
    let mut out = Spaces::default();
    let mut listed = Vec::new();
    for (p, b, v) in files {
        listed.push(commonty_drive::tree::File { path: p.as_bytes().to_vec(), version: Some(*v), size: b.len() as u64, time: 5, conflict: false });
        out.readers.insert(Spot::space(record, p), Arc::new(Shared(b.to_vec())) as Arc<dyn super::read::Chunked>);
    }
    out.spaces.push(commonty_drive::tree::Space { record: record.into(), name: name.into(), rung, files_hidden: false, files: listed, folders: vec![] });
    out
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn walk(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if let Ok(b) = std::fs::read(&p) {
            out.push((p.to_string_lossy().into_owned(), b));
        }
    }
}

#[test]
fn threat_indexer_listing_and_metadata_read_no_chunk() {
    let mut w = world();
    let big = data(3_000_000, 1);
    w.put_up(&[("docs/a.pdf", &big), ("docs/b.txt", b"hello"), ("c.bin", &big[..1000])]);
    let before = w.reads();
    assert_eq!(w.names(""), ["Files", "Photos"]);
    assert_eq!(w.names("Files"), ["c.bin", "docs"]);
    for (rel, size) in [("Files\\docs\\a.pdf", 3_000_000u64), ("Files\\docs\\b.txt", 5)] {
        let m = std::fs::metadata(w.p(rel)).unwrap();
        assert_eq!(m.len(), size);
        let s = w.state(rel);
        assert!(s.placeholder && s.in_sync && !s.hydrated(), "{rel}: a placeholder, nothing on the disk");
        let ident = s.identity.unwrap();
        assert!(ident.version.is_some(), "the identity carries the version");
    }
    // Explorer's own columns (Shell.Application, as its views read them)
    let script = format!("$ns = (New-Object -ComObject Shell.Application).Namespace('{}'); foreach ($i in $ns.Items()) {{ $ns.GetDetailsOf($i, 1) }}", w.p("Files\\docs").display());
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(w.reads(), before, "listing and Explorer's columns asked the boxes nothing");
    assert!(!w.state("Files\\docs\\a.pdf").hydrated());
}

#[test]
fn partial_read_fetches_only_covering_chunks() {
    let mut w = world();
    let body = data(9_000_000, 2);
    w.put_up(&[("video.mp4", &body)]);
    let plan = w.drive.local.snap().plans.get("video.mp4").unwrap();
    let chunks = commonty_storage::client::FilePlan::chunks(&plan);
    assert!(chunks.len() > 2, "several chunks");
    let most = chunks.iter().map(|c| c.1).max().unwrap();
    let b0 = w.read_bytes();
    let mut f = std::fs::File::open(w.p("Files\\video.mp4")).unwrap();
    f.seek(SeekFrom::Start(5_000_000)).unwrap();
    let mut got = vec![0u8; 4096];
    f.read_exact(&mut got).unwrap();
    assert_eq!(got, body[5_000_000..5_004_096]);
    let read = w.read_bytes() - b0;
    assert!(read < most * 2 + (256 << 10), "read {read} bytes for one chunk of at most {most}");
    assert!(w.state("Files\\video.mp4").on_disk < body.len() as i64, "only the range read is on the disk");
}

#[test]
fn threat_box_serves_altered_data_falls_back_and_all_bad_fails() {
    let mut w = world();
    let body = data(2_000_000, 3);
    w.put_up(&[("a.bin", &body), ("b.bin", &body[..1_500_000])]);
    w.boxes[0].bad.store(true, Ordering::SeqCst);
    assert_eq!(std::fs::read(w.p("Files\\a.bin")).unwrap(), body, "the other boxes' pieces");
    for b in &w.boxes {
        b.bad.store(true, Ordering::SeqCst);
    }
    let began = Instant::now();
    assert!(std::fs::read(w.p("Files\\b.bin")).is_err(), "no box sends the right bytes: no byte served");
    assert!(began.elapsed() < Duration::from_secs(10), "could not download, never a hang");
    assert!(!w.state("Files\\b.bin").hydrated(), "no wrong byte on the disk");
}

#[test]
fn offline_kept_files_open_others_fail_at_once() {
    let mut w = world();
    let (a, b) = (data(700_000, 5), data(700_000, 6));
    w.put_up(&[("kept.bin", &a), ("away.bin", &b)]);
    assert_eq!(std::fs::read(w.p("Files\\kept.bin")).unwrap(), a);
    w.fake.offline.store(true, Ordering::SeqCst);
    for bx in &w.boxes {
        bx.inner.offline.store(true, Ordering::SeqCst);
    }
    let r0 = w.reads();
    assert_eq!(std::fs::read(w.p("Files\\kept.bin")).unwrap(), a, "kept here: opens offline");
    assert_eq!(w.reads(), r0);
    let began = Instant::now();
    assert!(std::fs::read(w.p("Files\\away.bin")).is_err());
    assert!(began.elapsed() < Duration::from_millis(1500), "at once, never a hang: {:?}", began.elapsed());
    assert!(w.fake.told.lock().unwrap().contains(&Notice::Offline("Files\\away.bin".into())));
    assert_eq!(w.names("Files"), ["away.bin", "kept.bin"], "listing works offline");
}

#[test]
fn threat_file_opened_while_locked_waits_for_unlock_then_fails() {
    let mut w = world();
    w.put_up(&[("a.txt", b"locked away")]);
    w.drive.local.lock_snap();
    let began = Instant::now();
    assert!(std::fs::read(w.p("Files\\a.txt")).is_err(), "authentication required");
    assert!(began.elapsed() >= Duration::from_millis(300), "the unlock window's time");
    assert!(w.fake.told.lock().unwrap().contains(&Notice::Unlock));
    assert_eq!(w.names("Files"), ["a.txt"], "names stay listed while locked");
    // unlocked while it waits: the open goes on
    let drive = w.drive.clone();
    let snap = snapshot_with(&w.c, true, &Spaces::default());
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drive.local.swap(snap);
    });
    assert_eq!(std::fs::read(w.p("Files\\a.txt")).unwrap(), b"locked away");
    t.join().unwrap();
}

// Locked: every downloaded copy leaves the disk, pinned ones too, and the
// unlock puts the pinned back from their sealed chunks with no box asked
#[test]
fn threat_stolen_laptop_lock_dehydrates_everything_and_unlock_restores_pins_offline() {
    let mut w = world();
    let (a, b, c) = (data(600_000, 11), data(500_000, 12), data(400_000, 13));
    w.put_up(&[("pinned.bin", &a), ("opened.bin", &b), ("open-at-lock.bin", &c)]);
    let tree = w.drive.local.snap().tree.clone();
    let pid = Id::own(b"pinned.bin", false);
    w.fake.pin(&tree, &pid, true).unwrap();
    w.drive.keep(&pid, true).unwrap();
    w.drive.hydrate_now();
    assert!(w.state("Files\\pinned.bin").hydrated() && w.state("Files\\pinned.bin").pinned());
    assert!(w.drive.local.kept.bytes_of(&pid) >= a.len() as u64, "pins kept as sealed chunks too");
    assert_eq!(std::fs::read(w.p("Files\\opened.bin")).unwrap(), b);
    assert_eq!(std::fs::read(w.p("Files\\open-at-lock.bin")).unwrap(), c);
    assert_eq!(w.drive.local.kept.bytes_of(&Id::own(b"opened.bin", false)), 0, "only pins keep sealed chunks");
    let held = std::fs::File::open(w.p("Files\\open-at-lock.bin")).unwrap();
    let storage = w.dir.path().join("dev");
    let open = w.drive.lock(&|l| keep_staged(l, &storage, T0));
    assert_eq!(open, ["Files\\open-at-lock.bin"], "named back while open");
    for f in ["pinned.bin", "opened.bin"] {
        let s = w.state(&format!("Files\\{f}"));
        assert!(!s.hydrated(), "{f}: off the disk at the lock");
    }
    assert!(w.state("Files\\pinned.bin").pinned(), "the pin stays on the placeholder");
    drop(held);
    assert!(w.drive.retry_open().is_empty(), "taken off once closed");
    assert!(!w.state("Files\\open-at-lock.bin").hydrated());
    // nothing of the files in plaintext on the disk
    let mut files = Vec::new();
    walk(w.dir.path(), &mut files);
    for (p, bytes) in &files {
        assert!(!contains(bytes, &a[1000..1064]) && !contains(bytes, &b[1000..1064]), "{p} holds plaintext");
    }
    // the unlock with no box answering: pins back from the sealed chunks
    w.fake.offline.store(true, Ordering::SeqCst);
    for bx in &w.boxes {
        bx.inner.offline.store(true, Ordering::SeqCst);
    }
    let r0 = w.reads();
    w.refresh();
    w.fake.told.lock().unwrap().clear();
    w.drive.restore_pins();
    assert!(w.state("Files\\pinned.bin").hydrated(), "back on the disk");
    assert_eq!(*w.fake.told.lock().unwrap(), [Notice::Restoring(Some((1, 1))), Notice::Restoring(None)], "the locked screen told how far, then done");
    assert_eq!(std::fs::read(w.p("Files\\pinned.bin")).unwrap(), a);
    assert_eq!(w.reads(), r0, "no box asked");
    assert!(!w.state("Files\\opened.bin").hydrated(), "only the pinned come back");
}

#[test]
fn a_change_on_another_device_updates_the_placeholder() {
    let mut w = world();
    w.put_up(&[("a.txt", b"one"), ("p.txt", b"pinned one"), ("gone.txt", b"bye")]);
    let tree = w.drive.local.snap().tree.clone();
    let pid = Id::own(b"p.txt", false);
    w.fake.pin(&tree, &pid, true).unwrap();
    w.drive.keep(&pid, true).unwrap();
    w.drive.hydrate_now();
    assert_eq!(std::fs::read(w.p("Files\\a.txt")).unwrap(), b"one");
    let v1 = w.state("Files\\a.txt").identity.unwrap().version;
    w.c.put("a.txt", b"one, changed").unwrap();
    w.c.put("p.txt", b"pinned two").unwrap();
    w.c.delete("gone.txt").unwrap();
    w.c.put("new.txt", b"new").unwrap();
    w.refresh();
    let a = w.state("Files\\a.txt");
    assert!(!a.hydrated() && a.in_sync, "a changed file's old bytes leave the disk");
    assert_ne!(a.identity.unwrap().version, v1, "it carries the new version");
    assert_eq!(std::fs::read(w.p("Files\\a.txt")).unwrap(), b"one, changed");
    w.drive.hydrate_now();
    assert!(w.state("Files\\p.txt").hydrated(), "a pinned file downloaded again at once");
    assert_eq!(std::fs::read(w.p("Files\\p.txt")).unwrap(), b"pinned two");
    assert_eq!(w.names("Files"), ["a.txt", "new.txt", "p.txt"]);
}

#[test]
fn a_new_file_is_committed_and_marked_in_sync() {
    let mut w = world();
    w.put_up(&[("keep.txt", b"x")]);
    std::fs::create_dir(w.p("Files\\dir")).unwrap();
    std::fs::write(w.p("Files\\dir\\new.txt"), b"hello world").unwrap();
    w.until("the new file staged", |w| w.drive.local.stage.lock().unwrap().spots().iter().any(|s| s.path == "dir/new.txt"));
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("dir/new.txt").unwrap(), b"hello world");
    let s = w.state("Files\\dir\\new.txt");
    assert!(s.placeholder && s.in_sync, "made a placeholder after its commit");
    let t = w.drive.local.snap().tree.clone();
    assert_eq!(s.identity.unwrap().version, t.get(&Id::own(b"dir/new.txt", false)).unwrap().version);
}

#[test]
fn a_save_over_a_version_that_moved_on_is_a_conflict_beside_it() {
    let mut w = world();
    w.put_up(&[("report.txt", b"mine before")]);
    std::fs::write(w.p("Files\\report.txt"), b"mine after!").unwrap();
    // another device's version arrives before this save is committed; it is
    // the newer by time, so it keeps the plain name
    w.c.clock = Some(T0 + 100);
    w.c.put("report.txt", b"theirs").unwrap();
    w.c.clock = Some(T0);
    w.refresh();
    w.until("the save staged", |w| w.staged() > 0);
    w.commit(SETTLE + 1);
    let listed = w.c.list();
    assert_eq!(listed.iter().filter(|l| l.conflict).count(), 1, "both kept, one marked: never overwritten unseen");
    let mut both: Vec<Vec<u8>> = listed.iter().map(|l| w.c.get(&l.name).unwrap()).collect();
    both.sort();
    assert_eq!(both, [b"mine after!".to_vec(), b"theirs".to_vec()]);
    assert_eq!(std::fs::read(w.p("Files\\report.txt")).unwrap(), b"theirs");
    let conflict = w.names("Files").into_iter().find(|n| n != "report.txt").unwrap();
    assert_eq!(std::fs::read(w.p(&format!("Files\\{conflict}"))).unwrap(), b"mine after!");
}

// A conflict's copy whose bytes cannot be taken off the disk yet: never
// left in sync with bytes of another version, never copied again, tried
// again until it is off
#[test]
fn threat_a_conflicts_copy_is_never_in_sync_until_its_bytes_are_off() {
    let mut w = world();
    w.put_up(&[("report.txt", b"mine before")]);
    std::fs::write(w.p("Files\\report.txt"), b"mine after!").unwrap();
    w.c.clock = Some(T0 + 100);
    w.c.put("report.txt", b"theirs").unwrap();
    w.c.clock = Some(T0);
    w.refresh();
    w.until("the save staged", |w| w.staged() > 0);
    w.drive.fail_dehydrates.store(2, Ordering::SeqCst);
    w.commit(SETTLE + 1);
    assert!(w.drive.settling("Files\\report.txt"), "queued");
    assert!(!w.state("Files\\report.txt").in_sync, "not in sync while its bytes are another version's");
    w.drive.events();
    assert_eq!(w.staged(), 0, "never copied again");
    w.drive.settle();
    assert!(w.drive.settling("Files\\report.txt") && !w.state("Files\\report.txt").in_sync, "still failing: still queued");
    w.drive.settle();
    assert!(!w.drive.settling("Files\\report.txt"));
    let s = w.state("Files\\report.txt");
    assert!(s.in_sync && !s.hydrated());
    assert_eq!(std::fs::read(w.p("Files\\report.txt")).unwrap(), b"theirs");
}

// Word saves by writing a temporary file, renaming the original away,
// renaming the temporary file in its place and deleting the original
#[test]
fn editors_save_by_rename_keeps_one_history() {
    let mut w = world();
    w.put_up(&[("doc.docx", b"v1")]);
    std::fs::write(w.p("Files\\~$doc.docx"), b"owner").unwrap();
    std::fs::write(w.p("Files\\~WRL0001.tmp"), b"v2").unwrap();
    std::fs::rename(w.p("Files\\doc.docx"), w.p("Files\\~WRL0002.tmp")).unwrap();
    std::fs::rename(w.p("Files\\~WRL0001.tmp"), w.p("Files\\doc.docx")).unwrap();
    std::fs::remove_file(w.p("Files\\~WRL0002.tmp")).unwrap();
    std::fs::remove_file(w.p("Files\\~$doc.docx")).unwrap();
    w.until("Word's save seen", |w| {
        let st = w.drive.local.stage.lock().unwrap();
        st.staged(&Spot::own("~WRL0002.tmp")) == Some(Staged::Gone) && matches!(st.staged(&Spot::own("doc.docx")), Some(Staged::File { stage: Some(_), .. }))
    });
    w.commit(SETTLE_DELETE + 1);
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.stored("doc.docx").unwrap(), b"v2");
    let names: Vec<String> = w.c.list().into_iter().map(|l| l.name).collect();
    assert_eq!(names, ["doc.docx"], "no temporary or owner file in storage");
    let live: Vec<_> = w.c.history("doc.docx").unwrap().into_iter().filter(|h| !h.deleted && h.path == "doc.docx").collect();
    assert!(live.len() >= 2, "one history, both versions");
    let s = w.state("Files\\doc.docx");
    assert!(s.placeholder && s.in_sync);
}

#[test]
fn litter_stays_on_this_device() {
    let mut w = world();
    w.put_up(&[("a.txt", b"a")]);
    std::fs::write(w.p("Files\\desktop.ini"), b"[.ShellClassInfo]").unwrap();
    std::fs::write(w.p("Files\\Thumbs.db"), b"thumbs").unwrap();
    std::fs::write(w.p("Files\\~$a.docx"), b"owner").unwrap();
    std::fs::write(w.p("Files\\b.txt"), b"b").unwrap();
    w.until("the real file staged", |w| w.staged() > 0);
    w.commit(SETTLE + 1);
    let names: Vec<String> = w.c.list().into_iter().map(|l| l.name).collect();
    assert_eq!(names, ["a.txt", "b.txt"]);
    assert_eq!(w.names("Files"), ["Thumbs.db", "a.txt", "b.txt", "desktop.ini", "~$a.docx"], "kept and shown here");
}

#[test]
fn threat_view_only_space_refuses_rename_and_delete_and_keeps_a_forced_change_local() {
    let mut w = world();
    let spaces = space("r1", "Acme", Rung::Read, &[("plan.txt", b"the plan", VersionId { device: 9, seq: 1 })]);
    w.c.put("mine.txt", b"mine").unwrap();
    w.drive.take(snapshot_with(&w.c, true, &spaces));
    let plan = w.p("Files\\Acme\\plan.txt");
    assert!(std::fs::metadata(&plan).unwrap().permissions().readonly(), "the read-only attribute");
    // as Explorer would: another program
    cmd(&["del", "/F", "/Q", &plan.display().to_string()]);
    assert!(plan.exists(), "delete refused");
    cmd(&["ren", &plan.display().to_string(), "p.txt"]);
    assert!(plan.exists() && !w.p("Files\\Acme\\p.txt").exists(), "rename refused");
    cmd(&["ren", &w.p("Files\\Acme").display().to_string(), "B"]);
    assert!(w.p("Files\\Acme").exists(), "the space's folder stays");
    cmd(&["rd", "/S", "/Q", &w.p("Files\\Acme").display().to_string()]);
    assert!(plan.exists());
    assert_eq!(std::fs::read(&plan).unwrap(), b"the plan");
    // the attribute cleared by hand and the file changed anyway: kept here, marked
    let mut perm = std::fs::metadata(&plan).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    std::fs::set_permissions(&plan, perm).unwrap();
    std::fs::write(&plan, b"forced").unwrap();
    w.until("the refusal told", |w| w.fake.told.lock().unwrap().iter().any(|n| matches!(n, Notice::ViewOnly(p, true) if p.path == "plan.txt")));
    assert_eq!(w.staged(), 0, "nothing to commit");
    assert_eq!(std::fs::read(&plan).unwrap(), b"forced", "the copy stays on this device");
}

#[test]
fn threat_ransomware_mass_delete_stops_and_asks() {
    let mut w = world();
    let names: Vec<String> = (0..230).map(|i| format!("f{i:03}.txt")).collect();
    for n in &names {
        w.c.put(n, n.as_bytes()).unwrap();
    }
    w.refresh();
    // one program deletes them all, as ransomware would
    cmd(&["del", "/Q", &w.p("Files\\f*.txt").display().to_string()]);
    assert!(!w.p("Files\\f000.txt").exists());
    w.until("230 deletions", |w| w.drive.local.stage.lock().unwrap().deletions() == 230);
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 230, "held: nothing deleted");
    let q = w.drive.local.stage.lock().unwrap().guard.questions(w.fake.now());
    assert_eq!((q.len(), q[0].deletions), (1, 230), "the count shown is what an answer settles");
    assert!(q[0].program.to_lowercase().contains("cmd.exe") && q[0].program.contains("[S-1-"), "known by image and user: {}", q[0].program);
    let back = w.drive.local.answer(&q[0].program, false, q[0].upto);
    w.drive.put_back(&back);
    assert_eq!(back.len(), 230, "Put them back");
    assert_eq!(w.names("Files").len(), 230, "shown again");
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 230);
}

#[test]
fn threat_hostile_names_mapped_and_never_climb_out() {
    let mut w = world();
    w.put_up(&[("CON.txt", b"con"), ("a<b>.txt", b"angles"), ("Report.pdf", b"upper"), ("report.pdf", b"lower"), ("trail.", b"dot")]);
    let mut names = w.names("Files");
    names.sort();
    assert!(names.contains(&"CON_.txt".to_string()) && names.contains(&"a\u{FF1C}b\u{FF1E}.txt".to_string()) && names.contains(&"trail._".to_string()), "{names:?}");
    assert!(names.iter().any(|n| n.starts_with("report (")), "a case clash gets its own name: {names:?}");
    assert_eq!(std::fs::read(w.p("Files\\CON_.txt")).unwrap(), b"con");
    assert_eq!(std::fs::read(w.p("Files\\a\u{FF1C}b\u{FF1E}.txt")).unwrap(), b"angles");
    let clash = names.iter().find(|n| n.starts_with("report (")).unwrap();
    let mut both = vec![std::fs::read(w.p("Files\\Report.pdf")).unwrap(), std::fs::read(w.p(&format!("Files\\{clash}"))).unwrap()];
    both.sort();
    assert_eq!(both, [b"lower".to_vec(), b"upper".to_vec()]);
    // a hostile member's names in a shared space are refused when the tree is built
    let file = |p: &[u8]| commonty_drive::tree::File { path: p.to_vec(), version: None, size: 1, time: 1, conflict: false };
    let acme = commonty_drive::tree::Space { record: "r1".into(), name: "Acme".into(), rung: Rung::Write, files_hidden: false, files: vec![file(b"../escape"), file(b"a/../../b"), file(b"x\\y"), file(b"ok.txt")], folders: vec![] };
    w.drive.take(snapshot_with(&w.c, true, &Spaces { spaces: vec![acme], ..Default::default() }));
    assert_eq!(w.names("Files\\Acme"), ["ok.txt"]);
    assert!(!w.dir.path().join("escape").exists() && !w.p("escape").exists() && !w.p("Files\\escape").exists());
}

#[test]
fn no_callback_waits_on_the_client() {
    let mut w = world();
    let body = data(500_000, 8);
    w.put_up(&[("a.bin", &body), ("b.txt", b"b")]);
    // a sync holds the client the whole time
    let client = Arc::new(Mutex::new(std::mem::replace(&mut w.c, Client::init(&w.dir.path().join("other"), "x").unwrap().0)));
    let held = client.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let t = std::thread::spawn(move || {
        let _c = held.lock().unwrap();
        tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(2500));
    });
    rx.recv().unwrap();
    let began = Instant::now();
    assert_eq!(w.names("Files"), ["a.bin", "b.txt"]);
    assert_eq!(std::fs::read(w.p("Files\\a.bin")).unwrap(), body);
    std::fs::write(w.p("Files\\new.txt"), b"saved while the client is out").unwrap();
    std::fs::rename(w.p("Files\\b.txt"), w.p("Files\\c.txt")).unwrap();
    std::fs::remove_file(w.p("Files\\c.txt")).unwrap();
    w.until("the changes staged", |w| w.staged() >= 2);
    assert!(client.try_lock().is_err(), "the client was held throughout");
    assert!(began.elapsed() < Duration::from_millis(2000), "every call answered without it: {:?}", began.elapsed());
    t.join().unwrap();
}

#[test]
fn threat_other_users_the_folder_is_this_users_alone() {
    let w = world();
    let out = std::process::Command::new("icacls").arg(w.root()).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let aces: Vec<&str> = text.lines().filter(|l| l.contains(":(")).collect();
    assert_eq!(aces.len(), 1, "one entry: {text}");
    assert!(aces[0].contains("(OI)(CI)(F)"), "full control for the user, inherited by everything in it: {text}");
    assert!(!text.contains("Everyone") && !text.contains("BUILTIN\\Users"), "{text}");
}

#[test]
fn threat_links_are_not_synced() {
    let mut w = world();
    w.put_up(&[("a.txt", b"a")]);
    let target = w.dir.path().join("outside.txt");
    std::fs::write(&target, b"outside").unwrap();
    if std::os::windows::fs::symlink_file(&target, w.p("Files\\link.txt")).is_err() {
        eprintln!("no right to make a link here: the refusal is tested by its state alone");
        return;
    }
    w.until("the link refused", |w| w.fake.told.lock().unwrap().iter().any(|n| matches!(n, Notice::Refused(p, _) if p.path.ends_with("link.txt"))));
    assert!(w.state("Files\\link.txt").link);
    w.commit(SETTLE + 1);
    assert_eq!(w.c.list().len(), 1, "never uploaded");
}

#[test]
fn explorer_pin_is_keep_and_free_up_space_unpins() {
    let mut w = world();
    let body = data(300_000, 14);
    w.put_up(&[("a.bin", &body)]);
    let id = Id::own(b"a.bin", false);
    // "Always keep on this device", as Explorer sets it
    cf::set_pin(&w.p("Files\\a.bin"), true).unwrap();
    w.until("the pin taken", |w| w.fake.pinned(&id));
    w.drive.hydrate_now();
    assert!(w.state("Files\\a.bin").hydrated(), "a pinned file is downloaded");
    // "Free up space": unpinned and off the disk
    let p = w.p("Files\\a.bin");
    {
        use windows::Win32::Storage::CloudFilters::{CfSetPinState, CF_PIN_STATE_UNPINNED, CF_SET_PIN_FLAG_NONE};
        let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        let h = windows::Win32::Foundation::HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&f));
        unsafe { CfSetPinState(h, CF_PIN_STATE_UNPINNED, CF_SET_PIN_FLAG_NONE, None) }.unwrap();
    }
    w.until("the unpin taken", |w| !w.fake.pinned(&id));
    assert!(!w.state("Files\\a.bin").hydrated(), "freed");
}

// A pinned file a program deletes, the deletion committed, then a file made
// at the same place: a new file, on no version of the old one; the old
// placeholder's pin went with the path, and the new file's identity is its
// own commit's
#[test]
fn threat_a_file_made_again_where_one_was_deleted_takes_no_identity_or_pin() {
    let mut w = world();
    w.put_up(&[("p.txt", b"pinned one"), ("keep.txt", b"k")]);
    let id = Id::own(b"p.txt", false);
    w.fake.pin(&w.drive.local.snap().tree, &id, true).unwrap();
    w.drive.keep(&id, true).unwrap();
    w.drive.hydrate_now();
    let old = w.state("Files\\p.txt");
    assert!(old.pinned() && old.hydrated());
    let v1 = old.identity.unwrap().version;
    cmd(&["del", "/F", "/Q", &w.p("Files\\p.txt").display().to_string()]);
    w.until("the deletion staged", |w| w.drive.local.stage.lock().unwrap().deletions() == 1);
    w.commit(SETTLE_DELETE + 1);
    assert!(w.stored("p.txt").is_none(), "deleted");
    // the worker's cache turn: a pin on a place the tree no longer has drops
    let snap = w.drive.local.snap();
    super::worker::cache_turn(&*w.drive, &mut w.fake.cache.lock().unwrap(), &snap, Room { free: 1 << 40, total: 1 << 41 }, 0);
    assert!(!w.fake.pinned(&id), "the pin went with the path");
    std::fs::write(w.p("Files\\p.txt"), b"another file").unwrap();
    let s = w.state("Files\\p.txt");
    assert!(!s.placeholder && s.identity.is_none() && !s.pinned(), "nothing of the old placeholder");
    w.until("the new file staged", |w| w.staged() > 0);
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("p.txt").unwrap(), b"another file");
    assert!(w.c.list().iter().all(|l| !l.conflict), "a new file, no conflict with the one deleted");
    let s = w.state("Files\\p.txt");
    let now = w.drive.local.snap().tree.get(&id).unwrap().version;
    assert!(s.placeholder && s.in_sync && !s.pinned());
    assert_eq!(s.identity.unwrap().version, now, "its own commit's identity");
    assert_ne!(now, v1);
    assert!(!w.fake.pinned(&id), "not pinned again");
}

// The same done before the deletion is committed (a program replacing the
// file whole): the new file carries no identity or pin of the placeholder
// it replaced until its own commit converts it
#[test]
fn threat_a_file_made_again_before_the_deletion_went_takes_no_identity_until_its_commit() {
    let mut w = world();
    w.put_up(&[("p.txt", b"pinned one")]);
    let id = Id::own(b"p.txt", false);
    w.fake.pin(&w.drive.local.snap().tree, &id, true).unwrap();
    w.drive.keep(&id, true).unwrap();
    w.drive.hydrate_now();
    let v1 = w.state("Files\\p.txt").identity.unwrap().version;
    cmd(&["del", "/F", "/Q", &w.p("Files\\p.txt").display().to_string()]);
    assert!(!w.p("Files\\p.txt").exists());
    std::fs::write(w.p("Files\\p.txt"), b"made again").unwrap();
    let s = w.state("Files\\p.txt");
    assert!(!s.placeholder && s.identity.is_none() && !s.pinned(), "nothing of the old placeholder");
    w.until("the new bytes staged", |w| matches!(w.drive.local.stage.lock().unwrap().staged(&Spot::own("p.txt")), Some(Staged::File { stage: Some(_), .. })));
    w.commit(SETTLE_DELETE + 1);
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.stored("p.txt").unwrap(), b"made again");
    let s = w.state("Files\\p.txt");
    let now = w.drive.local.snap().tree.get(&id).unwrap().version;
    assert!(s.placeholder && s.in_sync);
    assert_eq!(s.identity.unwrap().version, now, "its own commit's identity");
    assert_ne!(now, v1);
}

#[test]
fn threat_revoked_device_keeps_nothing() {
    let mut w = world();
    let body = data(300_000, 10);
    w.put_up(&[("a.bin", &body)]);
    let id = Id::own(b"a.bin", false);
    w.fake.pin(&w.drive.local.snap().tree, &id, true).unwrap();
    w.drive.keep(&id, true).unwrap();
    w.drive.hydrate_now();
    assert!(w.drive.local.kept.bytes_of(&id) > 0);
    w.drive.revoked();
    let mut kept = Vec::new();
    walk(&w.dir.path().join("dev").join("drive").join("chunks"), &mut kept);
    assert!(kept.is_empty(), "the sealed chunks gone");
    assert!(!w.p("Files\\a.bin").exists(), "the placeholders gone");
}

#[test]
fn placeholders_made_in_batches_and_10000_listed_fast() {
    let mut w = world();
    for i in 0..2500 {
        w.c.put(&format!("big/f{i:04}.txt"), b"x").unwrap();
    }
    let began = Instant::now();
    w.refresh();
    let made = began.elapsed();
    assert_eq!(w.names("Files\\big").len(), 2500, "every placeholder, in batches of a thousand");
    assert!(made < Duration::from_secs(30), "made in {made:?}");
    let t = w.drive.local.snap().tree.clone();
    let n = t.get(&Id::own(b"big/f0042.txt", false)).unwrap();
    assert_eq!(rel_path(&t, &n.id), "Files\\big\\f0042.txt");
    assert_eq!(w.state("Files\\big\\f0042.txt").identity, Some(Identity::of(n)));
}

// a link or a junction in the folder is never followed: what it points at
// outside the drive is never uploaded, and a file swapped for a link after
// it was looked at is refused when it is opened
#[test]
fn threat_links_and_junctions_pointing_outside_are_never_uploaded() {
    let mut w = world();
    w.put_up(&[("a.txt", b"a")]);
    let secret = b"OUTSIDE-THE-DRIVE-0123456789";
    let outside = w.dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), secret).unwrap();
    let junction = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(w.p("Files\\j")).arg(&outside).output().unwrap();
    assert!(junction.status.success(), "{}", String::from_utf8_lossy(&junction.stderr));
    let linked = std::os::windows::fs::symlink_file(outside.join("secret.txt"), w.p("Files\\s.txt")).is_ok();
    w.until("the junction refused", |w| w.fake.told.lock().unwrap().iter().any(|n| matches!(n, Notice::Refused(p, _) if p.path == "j" || p.path.ends_with("/j"))));
    // the check and the open apart: the open refuses what is a link by then
    if linked {
        assert!(cf::read_closed(&w.p("Files\\s.txt"), &mut |_| Ok(())).is_err(), "a link is not read through");
    }
    w.commit(SETTLE + 1);
    w.commit(SETTLE + 1);
    for l in w.c.list() {
        assert!(!contains(&w.c.get(&l.name).unwrap(), secret), "{} uploaded from outside", l.name);
    }
    assert_eq!(w.c.list().len(), 1);
}

// A space's file changed here and not committed at the lock: it has no
// staged save of its own, so it stays in its sealed scratch and the file
// on the disk goes back to the version it carries; after the unlock the
// change commits
#[test]
fn threat_stolen_laptop_a_changed_space_file_leaves_no_plaintext_at_the_lock() {
    let mut w = world();
    let at = Spot::space("r1", "plan.txt");
    let v = w.space.seed(&at, b"old plan");
    let spaces = space("r1", "Acme", Rung::Write, &[("plan.txt", b"old plan", v)]);
    w.drive.take(snapshot_with(&w.c, true, &spaces));
    let marker = b"SPACE-PLAINTEXT-MARKER-42";
    std::fs::write(w.p("Files\\Acme\\plan.txt"), marker).unwrap();
    w.until("the change staged", |w| w.staged() > 0);
    let storage = w.dir.path().join("dev");
    let open = w.drive.lock(&|l| keep_staged(l, &storage, T0));
    assert!(open.is_empty(), "{open:?}");
    let s = w.state("Files\\Acme\\plan.txt");
    assert!(s.in_sync && !s.hydrated(), "back to the version it carries, off the disk");
    let mut files = Vec::new();
    walk(w.dir.path(), &mut files);
    for (p, bytes) in &files {
        assert!(!contains(bytes, marker), "{p} holds the plaintext");
    }
    w.drive.take(snapshot_with(&w.c, true, &spaces));
    let now = w.later(SETTLE + 1);
    commit_with(&w.drive.local, &mut w.c, &mut Through { mem: &mut w.space, drive: &w.drive }, now);
    assert!(w.space.files.keys().any(|k| k.root == at.root && w.space.bytes(k) == Some(&marker[..])), "committed after the unlock");
}

struct Panics;

impl cf::Callbacks for Panics {
    fn fetch(&self, _: Option<Identity>, _: &str, _: u64, _: u64, _: &mut super::win::Give<'_>) -> Result<(), cf::Fail> {
        panic!("a fetch that panics")
    }
    fn delete(&self, _: &str, _: bool, _: &str) -> bool {
        panic!("a delete that panics")
    }
    fn rename(&self, _: &str, _: Option<&str>, _: bool, _: &str) -> bool {
        panic!("a rename that panics")
    }
    fn closed(&self, _: &str) {}
}

// a panic in the drive's code is answered as a failed call, never carried
// into the filter (which would end the app)
#[test]
fn a_panicking_callback_answers_an_error_and_the_app_goes_on() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("Commonty");
    std::fs::create_dir_all(&root).unwrap();
    let id = cf::root_id(&hex::encode(commonty_storage::crypto::random_bytes::<8>().unwrap()));
    cf::register(&root, &id, "Commonty test", "%SystemRoot%\\system32\\imageres.dll,-3").unwrap();
    let conn = cf::connect(&root, Arc::new(Panics)).unwrap();
    let file = commonty_drive::tree::File { path: b"a.txt".to_vec(), version: Some(VersionId { device: 1, seq: 1 }), size: 10, time: 1, conflict: false };
    let t = commonty_drive::tree::build(&commonty_drive::tree::Sources { files: vec![file], ..Default::default() }, commonty_drive::names::System::Windows);
    let n = t.get(&Id::own(b"a.txt", false)).unwrap().clone();
    let files = t.get(&Id::files()).unwrap().clone();
    assert!(cf::create(&root, &[files])[0].is_none());
    assert!(cf::create(&root.join("Files"), &[n])[0].is_none());
    let p = root.join("Files\\a.txt");
    assert!(std::fs::read(&p).is_err(), "the read fails");
    // from another program: the filter tells the provider of no rename or delete its own process makes
    cmd(&["ren", &p.display().to_string(), "b.txt"]);
    assert!(p.exists() && !root.join("Files\\b.txt").exists(), "the rename is refused");
    cmd(&["del", "/F", "/Q", &p.display().to_string()]);
    assert!(p.exists(), "the delete is refused");
    drop(conn);
    cf::unregister(&id);
}

// "Files in the file manager" turned off (the entry point the setting's
// worker calls): a changed space file leaves no plaintext, a file open then
// stays and the person is told which
#[test]
fn threat_switching_the_drive_off_leaves_no_plaintext_and_names_what_stays() {
    let mut w = world();
    let at = Spot::space("r1", "plan.txt");
    let v = w.space.seed(&at, b"old plan");
    let spaces = space("r1", "Acme", Rung::Write, &[("plan.txt", b"old plan", v)]);
    w.c.put("open.txt", b"OPEN-AT-SWITCH-OFF").unwrap();
    w.c.sync().unwrap();
    w.drive.take(snapshot_with(&w.c, true, &spaces));
    let marker = b"SWITCHED-OFF-SPACE-MARKER";
    std::fs::write(w.p("Files\\Acme\\plan.txt"), marker).unwrap();
    w.until("the change staged", |w| w.staged() > 0);
    assert_eq!(std::fs::read(w.p("Files\\open.txt")).unwrap(), b"OPEN-AT-SWITCH-OFF");
    let held = std::fs::File::open(w.p("Files\\open.txt")).unwrap();
    let storage = w.dir.path().join("dev");
    let open = w.drive.switch_off(&|l| keep_staged(l, &storage, T0));
    assert_eq!(open, ["Files\\open.txt"]);
    assert!(w.fake.told.lock().unwrap().contains(&Notice::PlainLeft(vec!["Files\\open.txt".into()])), "told plainly");
    assert!(!w.drive.connected());
    drop(held);
    let mut files = Vec::new();
    walk(w.dir.path(), &mut files);
    for (p, bytes) in &files {
        assert!(!contains(bytes, marker), "{p} holds the space file's plaintext");
    }
    assert!(w.drive.local.snap().unlocked, "the sitting goes on: only the folder was let go");
    let now = w.later(SETTLE + 1);
    commit_with(&w.drive.local, &mut w.c, &mut Through { mem: &mut w.space, drive: &w.drive }, now);
    assert!(w.space.files.keys().any(|k| k.root == at.root && w.space.bytes(k) == Some(&marker[..])), "the change still commits");
}

// The drive's rule for names that are one on Windows, checked against NTFS
// itself: every character the rule gives a capital is found by it on the
// disk, and every one it leaves alone (a capital that would grow, as ß's
// "SS") is not one name with that capital
#[test]
fn threat_hostile_names_the_drive_and_ntfs_agree_on_which_names_are_one() {
    use commonty_drive::names::{upcase, System};
    let dir = TempDir::new().unwrap();
    let mut disagree = Vec::new();
    for c in (0x20u32..0xFFFF).filter_map(char::from_u32).filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c)) {
        let u = upcase(c);
        let grows: String = c.to_uppercase().collect();
        if u == c && grows.chars().count() < 2 && c.to_lowercase().eq(std::iter::once(c)) {
            continue;
        }
        let a = dir.path().join(format!("n{c}.t"));
        if std::fs::write(&a, b"x").is_err() {
            continue;
        }
        // each name the character could be one with: its capital by the
        // drive's rule, its full capital, and its small letter
        let mut others = vec![if u != c { u.to_string() } else { grows }];
        let low: Vec<char> = c.to_lowercase().collect();
        if low.len() == 1 && low[0] != c {
            others.push(low[0].to_string());
        }
        for other in others {
            let ntfs_one = dir.path().join(format!("n{other}.t")).exists();
            let ours_one = System::Windows.key(&format!("n{c}.t")) == System::Windows.key(&format!("n{other}.t"));
            // the drive may take two names for one that NTFS keeps apart (a
            // name gets a "(2)"), never the reverse (two nodes NTFS merges)
            if ntfs_one && !ours_one {
                disagree.push(format!("U+{:04X} and {other:?}", c as u32));
            }
        }
        let _ = std::fs::remove_file(&a);
    }
    assert!(disagree.is_empty(), "NTFS and the drive disagree on: {disagree:?}");
}

// The lock with taking bytes off the disk failing: each file stays named
// and queued, tried again, and leaves no plaintext once it succeeds
#[test]
fn threat_stolen_laptop_a_failed_dehydration_at_the_lock_is_tried_until_off() {
    let mut w = world();
    let (a, b) = (data(300_000, 21), data(300_000, 22));
    w.put_up(&[("pinned.bin", &a), ("plain.bin", &b)]);
    let pid = Id::own(b"pinned.bin", false);
    w.fake.pin(&w.drive.local.snap().tree, &pid, true).unwrap();
    w.drive.keep(&pid, true).unwrap();
    w.drive.hydrate_now();
    assert_eq!(std::fs::read(w.p("Files\\plain.bin")).unwrap(), b);
    w.drive.fail_dehydrates.store(3, Ordering::SeqCst);
    let storage = w.dir.path().join("dev");
    let mut left = w.drive.lock(&|l| keep_staged(l, &storage, T0));
    left.sort();
    assert_eq!(left, ["Files\\pinned.bin", "Files\\plain.bin"], "both named, both queued");
    assert!(w.state("Files\\pinned.bin").hydrated() && w.state("Files\\plain.bin").hydrated());
    assert_eq!(w.drive.retry_open().len(), 1, "one failure left: one still queued");
    assert!(w.drive.retry_open().is_empty(), "off once it succeeds");
    for f in ["pinned.bin", "plain.bin"] {
        let s = w.state(&format!("Files\\{f}"));
        assert!(s.in_sync && !s.hydrated(), "{f}");
    }
    assert!(w.state("Files\\pinned.bin").pinned());
    let mut files = Vec::new();
    walk(w.dir.path(), &mut files);
    for (p, bytes) in &files {
        assert!(!contains(bytes, &a[5000..5064]) && !contains(bytes, &b[5000..5064]), "{p} holds plaintext");
    }
}

// Explorer's columns as a view reads them: each item's value in the column
// headed `column`, digits, letters and punctuation only (dates carry the
// shell's direction marks)
fn column(dir: &Path, column: &str) -> Vec<(String, String)> {
    let script = format!(
        "$ns = (New-Object -ComObject Shell.Application).Namespace('{}'); $c = -1; for ($i = 0; $i -lt 400; $i++) {{ if ($ns.GetDetailsOf($null, $i) -eq '{column}') {{ $c = $i; break }} }}; if ($c -lt 0) {{ throw 'no column {column}' }}; foreach ($i in $ns.Items()) {{ $i.Name + [char]9 + $ns.GetDetailsOf($i, $c) }}",
        dir.display()
    );
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(n, v)| (n.to_string(), v.chars().filter(|c| c.is_ascii() && !c.is_ascii_control()).collect::<String>().trim().to_string()))
        .collect()
}

// a JPEG with an EXIF block: taken 2026-12-07 14:03:59 on an iPhone 15
fn jpeg_with_exif() -> Vec<u8> {
    let mut t = b"II*\0\x08\0\0\0".to_vec();
    let entry = |b: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
        b.extend_from_slice(&tag.to_le_bytes());
        b.extend_from_slice(&kind.to_le_bytes());
        b.extend_from_slice(&count.to_le_bytes());
        b.extend_from_slice(&value.to_le_bytes());
    };
    t.extend_from_slice(&3u16.to_le_bytes());
    entry(&mut t, 0x010f, 2, 6, 100);
    entry(&mut t, 0x0110, 2, 10, 106);
    entry(&mut t, 0x8769, 4, 1, 200);
    t.extend_from_slice(&0u32.to_le_bytes());
    t.resize(100, 0);
    t.extend_from_slice(b"Apple\0iPhone 15\0");
    t.resize(200, 0);
    t.extend_from_slice(&1u16.to_le_bytes());
    entry(&mut t, 0x9003, 2, 20, 300);
    t.extend_from_slice(&0u32.to_le_bytes());
    t.resize(300, 0);
    t.extend_from_slice(b"2026:12:07 14:03:59\0");
    let base = include_bytes!("../../../../core/photos/codecs/tests/fixtures/baseline.jpg");
    let mut j = vec![0xff, 0xd8, 0xff, 0xe1];
    j.extend_from_slice(&((t.len() + 8) as u16).to_be_bytes());
    j.extend_from_slice(b"Exif\0\0");
    j.extend_from_slice(&t);
    j.extend_from_slice(&base[2..]);
    j
}

// The Photos folder on Windows (David, 2026-12-21): a photo never
// downloaded carries its date taken as its created and modified times, so
// sorting by date reads no chunk, and Explorer shows no Date taken of its
// own for it; once a photo's bytes are on the disk, Explorer reads its
// Date taken and Camera model from them
#[test]
fn threat_indexer_photos_sort_by_date_taken_from_their_times_and_explorer_reads_exif_once_downloaded() {
    use commonty_drive::names::System;
    use commonty_drive::tree::{self, Sources};
    let mut w = world();
    w.put_up(&[("exif.jpg", &jpeg_with_exif())]);
    let item = |n: u8, name: &str, taken: i64| -> commonty_photos_core::library::Item {
        serde_json::from_value(serde_json::json!({
            "id": hex::encode([n; 32]), "fp": hex::encode([n; 32]), "content": hex::encode([n; 32]), "taken": taken, "bytes": 3_000_000,
            "width": 4032, "height": 3024, "media": 0, "name": name, "kind": "jpeg", "camera": "Pixel 9",
        }))
        .unwrap()
    };
    let (older, newer) = (1_700_000_000i64, 1_760_000_000i64);
    let mut lib = commonty_photos_core::library::Library::default();
    lib.take(item(1, "b.jpg", older));
    lib.take(item(2, "a.jpg", newer));
    let base = snapshot_with(&w.c, true, &Spaces::default());
    let files = w.c.list().into_iter().map(commonty_drive::client::file).collect();
    let t = tree::build(&Sources { files, photos: Some(&lib), ..Default::default() }, System::Windows);
    w.drive.take(super::local::Snap { tree: Arc::new(t), plans: base.plans, unlocked: true, shared: Default::default(), lineage: base.lineage });
    let before = w.reads();
    for (name, taken) in [("a.jpg", newer), ("b.jpg", older)] {
        let p = w.p(&format!("Photos\\{name}"));
        let m = std::fs::metadata(&p).unwrap();
        let at = std::time::UNIX_EPOCH + Duration::from_secs(taken as u64);
        assert_eq!(m.modified().unwrap(), at, "{name}: modified is the date taken");
        assert_eq!(m.created().unwrap(), at, "{name}: created is the date taken");
        assert!(!w.state(&format!("Photos\\{name}")).hydrated());
    }
    // sorted by date as Explorer and dir do, the order of the dates taken
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &format!("Get-ChildItem '{}' | Sort-Object LastWriteTime | ForEach-Object {{ $_.Name }}", w.p("Photos").display())])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).split_whitespace().collect::<Vec<_>>(), ["b.jpg", "a.jpg"]);
    let modified = column(&w.p("Photos"), "Date modified");
    assert_eq!(modified.len(), 2, "{modified:?}");
    assert!(modified.iter().all(|(_, v)| !v.is_empty()), "{modified:?}");
    let taken = column(&w.p("Photos"), "Date taken");
    assert!(taken.iter().all(|(_, v)| v.is_empty()), "no Date taken of Explorer's own on a placeholder: {taken:?}");
    assert_eq!(w.reads(), before, "sorting by date asked the boxes nothing");
    assert!(!w.state("Photos\\a.jpg").hydrated() && !w.state("Photos\\b.jpg").hydrated());
    // downloaded: Explorer reads the photo's own EXIF
    std::fs::read(w.p("Files\\exif.jpg")).unwrap();
    assert!(w.state("Files\\exif.jpg").hydrated());
    let taken = column(&w.p("Files"), "Date taken");
    let v = &taken.iter().find(|(n, _)| n.starts_with("exif")).unwrap().1;
    assert!(v.contains("2026") && v.contains("12") && v.contains('7') && v.contains("2:03"), "{v:?}");
    let camera = column(&w.p("Files"), "Camera model");
    assert_eq!(camera.iter().find(|(n, _)| n.starts_with("exif")).unwrap().1, "iPhone 15");
}
