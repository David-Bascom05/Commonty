// The drive's Linux layer, its handlers called as the kernel would call
// them, on the real storage client with boxes in memory (files-drive.md,
// Tests, and each Threats row Linux touches)
use super::bookmarks::{self, Places};
use super::fs::{chrono_like, Backend, Fs, Key, Notice, Res, Snap, KEEP};
use super::linux::{cache_turn as turn_cache, commit_with, drop_staged, invalidations, keep_staged, refused_notice, snapshot, snapshot_with, tell_waiting, Spaces};
use super::read::{Chunked, ReadErr};
use commonty_drive::store::{DriveStore, MemStore as SpaceStore, Root, Spot};
use super::scratch::Scratch;
use commonty_accounts_core::access::Rung;
use commonty_drive::cache::{Cache, Room};
use commonty_drive::names::System;
use commonty_drive::stage::{SETTLE, SETTLE_DELETE};
use commonty_drive::store::StageId;
use commonty_drive::tree::{self, File, Id, Sources, Space, Tree};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use fuser::{Errno, FileType};
use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const T0: u64 = 1_000_000;
const WRITE: i32 = 1;
const TRUNC: i32 = 0o1000;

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

impl Backend for Fake {
    fn offline(&self) -> bool {
        self.offline.load(Ordering::SeqCst)
    }
    fn tell(&self, n: Notice) {
        self.told.lock().unwrap().push(n);
    }
    fn kick(&self) {}
    fn pinned(&self, id: &Id) -> bool {
        self.cache.lock().unwrap().pinned(id)
    }
    fn pin(&self, tree: &Tree, id: &Id, on: bool) -> Res<()> {
        let mut c = self.cache.lock().unwrap();
        if on {
            c.pin(tree, id, Room { free: 1 << 40, total: 1 << 41 }).map(|_| ()).map_err(|_| Errno::ENOSPC)
        } else {
            c.unpin(tree, id);
            Ok(())
        }
    }
    fn opened(&self, id: &Id, kept: u64) {
        self.cache.lock().unwrap().opened(id, kept);
    }
    fn fetched(&self, id: &Id, kept: u64) {
        self.cache.lock().unwrap().fetched(id, kept);
    }
    fn closed(&self, id: &Id) {
        self.cache.lock().unwrap().closed(id);
    }
    fn now(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
}

struct World {
    dir: TempDir,
    c: Client,
    boxes: Vec<Arc<Boxed>>,
    fake: Arc<Fake>,
    fs: Arc<Fs>,
    // a space's storage, as its shared content would keep it
    space: SpaceStore,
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
    let mut fs = Fs::new(&dir.path().join("dev").join("drive"), fake.clone());
    fs.locked_wait = Duration::from_millis(300);
    fs.deadline = Duration::from_secs(5);
    World { dir, c, boxes, fake, fs: Arc::new(fs), space: SpaceStore::default() }
}

impl World {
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
    fn refresh(&self) -> Vec<(u64, Option<String>)> {
        let old = self.fs.swap(snapshot(&self.c, true));
        invalidations(&self.fs, &old.tree, &self.fs.snap().tree)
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
        commit_with(&self.fs, &mut self.c, &mut Through { mem: &mut self.space, fs: &self.fs }, now);
        drop_staged(&self.fs, &self.dir.path().join("dev"));
        self.refresh();
    }
    fn ino(&self, path: &[&str]) -> u64 {
        let mut at = 1;
        for p in path {
            at = self.fs.lookup(at, OsStr::new(p)).unwrap_or_else(|e| panic!("{p}: {e:?}")).ino.0;
        }
        at
    }
    fn names(&self, ino: u64) -> Vec<String> {
        self.fs.readdir(ino).unwrap().into_iter().skip(2).map(|e| e.2).collect()
    }
    fn read_all(&self, path: &[&str]) -> Res<Vec<u8>> {
        let (fh, _) = self.fs.open(self.ino(path), 0, 0)?;
        let mut out = Vec::new();
        loop {
            let b = self.fs.read(fh, out.len() as u64, 128 << 10)?;
            if b.is_empty() {
                break;
            }
            out.extend_from_slice(&b);
        }
        self.fs.release(fh)?;
        Ok(out)
    }
    fn write_new(&self, dir: &[&str], name: &str, bytes: &[u8]) -> u64 {
        let (_, fh) = self.fs.create(self.ino(dir), OsStr::new(name), 0).unwrap();
        self.fs.write(fh, 0, bytes).unwrap();
        self.fs.release(fh).unwrap();
        fh
    }
    fn stored(&self, name: &str) -> Option<Vec<u8>> {
        self.c.get(name).ok()
    }
}

fn walk(dir: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if let Ok(b) = std::fs::read(&p) {
            out.push((p.to_string_lossy().into_owned(), b));
        }
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn threat_indexer_listing_and_metadata_read_no_chunk() {
    let mut w = world();
    let big = data(3_000_000, 1);
    w.put_up(&[("docs/a.pdf", &big), ("docs/b.txt", b"hello"), ("c.bin", &big[..1000])]);
    let before = w.reads();
    let files = w.ino(&["Files"]);
    assert_eq!(w.names(1), ["Files", "Photos"]);
    assert_eq!(w.names(files), ["c.bin", "docs"]);
    let docs = w.ino(&["Files", "docs"]);
    for (name, size) in [("a.pdf", 3_000_000u64), ("b.txt", 5)] {
        let a = w.fs.lookup(docs, OsStr::new(name)).unwrap();
        assert_eq!(a.size, size);
        assert_eq!(a.kind, FileType::RegularFile);
        assert_eq!(w.fs.getattr(a.ino.0).unwrap().size, size);
        assert!(w.fs.listxattr(a.ino.0).unwrap().starts_with(KEEP.as_bytes()));
        assert_eq!(w.fs.getxattr(a.ino.0, OsStr::new(KEEP)).unwrap(), b"0");
    }
    assert_eq!(w.reads(), before, "listing and metadata asked the boxes nothing");
}

#[test]
fn partial_read_fetches_only_covering_chunks() {
    let mut w = world();
    let body = data(9_000_000, 2);
    w.put_up(&[("video.mp4", &body)]);
    let ino = w.ino(&["Files", "video.mp4"]);
    let (fh, _) = w.fs.open(ino, 0, 0).unwrap();
    let plan = w.fs.snap().plans.get("video.mp4").unwrap();
    let chunks = plan.chunks();
    assert!(chunks.len() > 2, "several chunks");
    let most = chunks.iter().map(|c| c.1).max().unwrap();
    let b0 = w.read_bytes();
    let got = w.fs.read(fh, 5_000_000, 4096).unwrap();
    assert_eq!(got, body[5_000_000..5_004_096]);
    let read = w.read_bytes() - b0;
    assert!(read < most * 2 + (256 << 10), "read {read} bytes for one chunk of at most {most}");
    w.fs.release(fh).unwrap();
}

#[test]
fn threat_box_serves_altered_data_falls_back_and_all_bad_fails() {
    let mut w = world();
    let body = data(2_000_000, 3);
    w.put_up(&[("a.bin", &body), ("b.bin", &body[..1_500_000])]);
    w.boxes[0].bad.store(true, Ordering::SeqCst);
    assert_eq!(w.read_all(&["Files", "a.bin"]).unwrap(), body, "the other boxes' pieces");
    for b in &w.boxes {
        b.bad.store(true, Ordering::SeqCst);
    }
    let ino = w.ino(&["Files", "b.bin"]);
    let (fh, _) = w.fs.open(ino, 0, 0).unwrap();
    assert_eq!(w.fs.read(fh, 0, 4096), Err(Errno::EIO), "no box sends the right bytes: no byte served");
}

#[test]
fn threat_kept_chunks_changed_on_disk_are_never_served() {
    let mut w = world();
    let body = data(1_200_000, 4);
    w.put_up(&[("a.bin", &body)]);
    assert_eq!(w.read_all(&["Files", "a.bin"]).unwrap(), body);
    // the kept chunks themselves (never a write still on its way in), once
    // the read-ahead has written what it fetched
    let chunks = w.dir.path().join("dev").join("drive").join("chunks");
    let kept_chunks = || {
        w.fs.kept.quiet();
        std::fs::read_dir(&chunks).unwrap().flatten().filter(|e| e.file_type().unwrap().is_file()).map(|e| (e.path(), std::fs::read(e.path()).unwrap())).collect::<Vec<_>>()
    };
    let kept = kept_chunks();
    assert!(!kept.is_empty());
    for (p, mut b) in kept {
        b[40] ^= 1;
        std::fs::write(p, b).unwrap();
    }
    // a changed chunk is fetched again from the boxes
    assert_eq!(w.read_all(&["Files", "a.bin"]).unwrap(), body);
    for (p, mut b) in kept_chunks() {
        b[40] ^= 1;
        std::fs::write(p, b).unwrap();
    }
    w.fake.offline.store(true, Ordering::SeqCst);
    assert_eq!(w.read_all(&["Files", "a.bin"]), Err(Errno::EIO), "changed and no box: an error, never its bytes");
}

#[test]
fn offline_kept_files_open_others_fail_at_once() {
    let mut w = world();
    let (a, b) = (data(700_000, 5), data(700_000, 6));
    w.put_up(&[("kept.bin", &a), ("away.bin", &b)]);
    assert_eq!(w.read_all(&["Files", "kept.bin"]).unwrap(), a);
    w.fake.offline.store(true, Ordering::SeqCst);
    for bx in &w.boxes {
        bx.inner.offline.store(true, Ordering::SeqCst);
    }
    let r0 = w.reads();
    assert_eq!(w.read_all(&["Files", "kept.bin"]).unwrap(), a, "kept here: opens offline");
    assert_eq!(w.reads(), r0);
    let began = Instant::now();
    assert_eq!(w.read_all(&["Files", "away.bin"]), Err(Errno::EIO));
    assert!(began.elapsed() < Duration::from_millis(500), "at once, never a hang");
    assert!(w.fake.told.lock().unwrap().contains(&Notice::Offline("away.bin".into())));
    assert_eq!(w.names(w.ino(&["Files"])), ["away.bin", "kept.bin"], "listing works offline");
}

#[test]
fn threat_file_opened_while_locked_waits_for_unlock_then_eacces() {
    let mut w = world();
    let body = data(300_000, 7);
    w.put_up(&[("a.bin", &body)]);
    assert_eq!(w.read_all(&["Files", "a.bin"]).unwrap(), body);
    w.fs.locked();
    assert_eq!(w.names(w.ino(&["Files"])), ["a.bin"], "names stay listed while locked");
    let ino = w.ino(&["Files", "a.bin"]);
    let began = Instant::now();
    assert_eq!(w.fs.open(ino, 0, 0).map(|_| ()), Err(Errno::EACCES), "kept or not, nothing opens locked");
    assert!(began.elapsed() >= Duration::from_millis(300));
    assert!(w.fake.told.lock().unwrap().contains(&Notice::Unlock), "the unlock window shows");
    // unlocked while it waits: the open goes on
    let fs = w.fs.clone();
    let snap = snapshot(&w.c, true);
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        fs.swap(snap);
    });
    let (fh, _) = w.fs.open(ino, 0, 0).unwrap();
    t.join().unwrap();
    assert_eq!(w.fs.read(fh, 0, 10).unwrap(), body[..10]);
    // a handle open at the lock reads nothing until the unlock
    w.fs.locked();
    assert_eq!(w.fs.read(fh, 0, 10), Err(Errno::EACCES));
}

#[test]
fn after_a_restart_nothing_said_until_the_first_unlock() {
    // no name is known yet: never an empty top, never a Files that is missing
    let w = world();
    assert_eq!(w.fs.readdir(1).err(), Some(Errno::EACCES));
    assert_eq!(w.fs.lookup(1, OsStr::new("Files")).map(|_| ()), Err(Errno::EACCES));
}

#[test]
fn a_change_on_another_device_invalidates_only_what_changed() {
    let mut w = world();
    w.put_up(&[("a.txt", b"one"), ("b.txt", b"two"), ("gone.txt", b"bye")]);
    let files = w.ino(&["Files"]);
    let a = w.ino(&["Files", "a.txt"]);
    w.ino(&["Files", "b.txt"]);
    w.ino(&["Files", "gone.txt"]);
    w.c.put("a.txt", b"one, changed").unwrap();
    w.c.delete("gone.txt").unwrap();
    w.c.put("new.txt", b"new").unwrap();
    let mut inv = w.refresh();
    inv.sort();
    let mut want = vec![(a, None), (files, Some("gone.txt".to_string())), (files, Some("new.txt".to_string()))];
    want.sort();
    // b.txt is not told; the Files folder's own times may be
    inv.retain(|x| *x != (files, None));
    assert_eq!(inv, want);
    assert_eq!(w.read_all(&["Files", "a.txt"]).unwrap(), b"one, changed");
}

#[test]
fn page_cache_kept_while_the_version_is_unchanged() {
    let mut w = world();
    w.put_up(&[("a.txt", b"one")]);
    let ino = w.ino(&["Files", "a.txt"]);
    let (f1, keep1) = w.fs.open(ino, 0, 0).unwrap();
    let (f2, keep2) = w.fs.open(ino, 0, 0).unwrap();
    assert!(!keep1 && keep2);
    w.fs.release(f1).unwrap();
    w.fs.release(f2).unwrap();
    w.c.put("a.txt", b"two").unwrap();
    w.refresh();
    let (f3, keep3) = w.fs.open(ino, 0, 0).unwrap();
    assert!(!keep3, "a new version drops the cached pages");
    w.fs.release(f3).unwrap();
}

#[test]
fn a_save_over_a_version_that_moved_on_is_a_conflict_beside_it() {
    let mut w = world();
    w.put_up(&[("report.txt", b"mine before")]);
    let ino = w.ino(&["Files", "report.txt"]);
    let (fh, _) = w.fs.open(ino, WRITE, 0).unwrap();
    // another device's version arrives while it is open
    w.c.put("report.txt", b"theirs").unwrap();
    w.refresh();
    w.fs.write(fh, 0, b"mine after!").unwrap();
    w.fs.release(fh).unwrap();
    w.commit(SETTLE + 1);
    // both kept, one marked as the conflict: never overwritten unseen
    let listed = w.c.list();
    assert_eq!(listed.iter().filter(|l| l.conflict).count(), 1);
    let mut both: Vec<Vec<u8>> = listed.iter().map(|l| w.c.get(&l.name).unwrap()).collect();
    both.sort();
    assert_eq!(both, [b"mine after!".to_vec(), b"theirs".to_vec()]);
}

#[test]
fn writes_commit_once_closed_and_quiet() {
    let mut w = world();
    w.put_up(&[("keep.txt", b"x")]);
    let (_, fh) = w.fs.create(w.ino(&["Files"]), OsStr::new("new.txt"), 0).unwrap();
    w.fs.write(fh, 0, b"hello ").unwrap();
    assert_eq!(w.names(w.ino(&["Files"])), ["keep.txt", "new.txt"], "a new file lists at once");
    // open past the settle: never committed half written
    w.commit(SETTLE + 1);
    assert!(w.stored("new.txt").is_none());
    w.fs.write(fh, 6, b"world").unwrap();
    assert_eq!(w.fs.getattr(w.ino(&["Files", "new.txt"])).unwrap().size, 11);
    w.fs.release(fh).unwrap();
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("new.txt").unwrap(), b"hello world");
    assert_eq!(w.read_all(&["Files", "new.txt"]).unwrap(), b"hello world");
    // truncate, rename, mkdir, rmdir
    let ino = w.ino(&["Files", "new.txt"]);
    w.fs.set_size(ino, 5, None, 0).unwrap();
    w.fs.mkdir(w.ino(&["Files"]), OsStr::new("dir"), 0).unwrap();
    w.fs.rename(w.ino(&["Files"]), OsStr::new("new.txt"), w.ino(&["Files", "dir"]), OsStr::new("moved.txt"), false, false, 0).unwrap();
    assert_eq!(w.fs.lookup(w.ino(&["Files", "dir"]), OsStr::new("moved.txt")).unwrap().ino.0, ino, "a rename keeps the inode");
    w.commit(SETTLE + 1);
    assert!(w.stored("new.txt").is_none());
    assert_eq!(w.stored("dir/moved.txt").unwrap(), b"hello");
    let hist = w.c.history("dir/moved.txt").unwrap();
    assert!(hist.iter().any(|h| h.path == "new.txt"), "history follows the rename");
    w.fs.mkdir(w.ino(&["Files"]), OsStr::new("empty"), 0).unwrap();
    assert_eq!(w.fs.rmdir(w.ino(&["Files"]), OsStr::new("dir"), 0), Err(Errno::ENOTEMPTY));
    w.fs.rmdir(w.ino(&["Files"]), OsStr::new("empty"), 0).unwrap();
}

#[test]
fn editors_save_by_rename_keeps_one_history() {
    let mut w = world();
    w.put_up(&[("notes.txt", b"v1"), ("report.odt", b"odt v1")]);
    let files = w.ino(&["Files"]);
    // vim: swap file, the original renamed to a backup, written anew, backup gone
    let swp = w.write_new(&["Files"], ".notes.txt.swp", b"swap");
    let _ = swp;
    w.fs.rename(files, OsStr::new("notes.txt"), files, OsStr::new("notes.txt~"), false, false, 0).unwrap();
    w.write_new(&["Files"], "notes.txt", b"v2");
    w.fs.unlink(files, OsStr::new("notes.txt~"), 0).unwrap();
    w.fs.unlink(files, OsStr::new(".notes.txt.swp"), 0).unwrap();
    // LibreOffice: a lock file, a temporary file renamed over the original
    w.write_new(&["Files"], ".~lock.report.odt#", b"lock");
    w.write_new(&["Files"], "lu12345.tmp", b"odt v2");
    w.fs.rename(files, OsStr::new("lu12345.tmp"), files, OsStr::new("report.odt"), false, false, 0).unwrap();
    w.fs.unlink(files, OsStr::new(".~lock.report.odt#"), 0).unwrap();
    w.commit(SETTLE_DELETE + 1);
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.stored("notes.txt").unwrap(), b"v2");
    assert_eq!(w.stored("report.odt").unwrap(), b"odt v2");
    let names: Vec<String> = w.c.list().into_iter().map(|l| l.name).collect();
    assert_eq!(names, ["notes.txt", "report.odt"], "no backup, temporary or lock file in storage");
    for f in ["notes.txt", "report.odt"] {
        let live: Vec<_> = w.c.history(f).unwrap().into_iter().filter(|h| !h.deleted && h.path == f).collect();
        assert!(live.len() >= 2, "{f}: one history, both versions");
    }
}

#[test]
fn litter_stays_on_this_device() {
    let mut w = world();
    w.put_up(&[("a.txt", b"a")]);
    w.write_new(&["Files"], ".~lock.a.txt#", b"lock");
    w.write_new(&["Files"], "a.txt.swp", b"swap");
    w.write_new(&["Files"], "Thumbs.db", b"thumbs");
    w.commit(SETTLE + 1);
    assert_eq!(w.c.list().len(), 1);
    assert_eq!(w.names(w.ino(&["Files"])), [".~lock.a.txt#", "Thumbs.db", "a.txt", "a.txt.swp"], "kept and shown here");
}

fn space_tree() -> Tree {
    let file = |p: &str| File { path: p.as_bytes().to_vec(), version: None, size: 3, time: 5, conflict: false };
    let space = Space { record: "r1".into(), name: "Acme".into(), rung: Rung::Read, files_hidden: false, files: vec![file("plan.txt"), file("dir/x.txt")], folders: vec![] };
    tree::build(&Sources { files: vec![file("mine.txt")], spaces: vec![space], ..Default::default() }, System::Linux)
}

#[test]
fn threat_view_only_space_refuses_every_write() {
    let w = world();
    w.fs.swap(Snap { tree: Arc::new(space_tree()), unlocked: true, ..Default::default() });
    let acme = w.ino(&["Files", "Acme"]);
    let plan = w.ino(&["Files", "Acme", "plan.txt"]);
    let dir = w.ino(&["Files", "Acme", "dir"]);
    assert_eq!(w.fs.getattr(acme).unwrap().perm, 0o555);
    assert_eq!(w.fs.getattr(dir).unwrap().perm, 0o555);
    assert_eq!(w.fs.getattr(plan).unwrap().perm, 0o444);
    let erofs = Err(Errno::EROFS);
    assert_eq!(w.fs.create(acme, OsStr::new("new.txt"), 0).map(|_| ()), erofs);
    assert_eq!(w.fs.mkdir(acme, OsStr::new("new"), 0).map(|_| ()), erofs);
    assert_eq!(w.fs.open(plan, WRITE, 0).map(|_| ()), erofs);
    assert_eq!(w.fs.open(plan, TRUNC | WRITE, 0).map(|_| ()), erofs);
    assert_eq!(w.fs.set_size(plan, 0, None, 0).map(|_| ()), erofs);
    assert_eq!(w.fs.unlink(acme, OsStr::new("plan.txt"), 0), erofs);
    assert_eq!(w.fs.rmdir(dir, OsStr::new("x.txt"), 0), Err(Errno::ENOTDIR));
    assert_eq!(w.fs.unlink(dir, OsStr::new("x.txt"), 0), erofs);
    assert_eq!(w.fs.rename(acme, OsStr::new("plan.txt"), acme, OsStr::new("p.txt"), false, false, 0), erofs);
    assert_eq!(w.fs.access(plan, 2), erofs);
    assert!(w.fs.access(plan, 4).is_ok());
    // the space's own folder stays where it is
    assert_eq!(w.fs.rename(w.ino(&["Files"]), OsStr::new("Acme"), w.ino(&["Files"]), OsStr::new("B"), false, false, 0), Err(Errno::EPERM));
    assert!(lock_stage_empty(&w.fs), "nothing recorded to commit");
}

fn lock_stage_empty(fs: &Fs) -> bool {
    fs.stage.lock().unwrap().is_empty()
}

#[test]
fn threat_ransomware_mass_delete_stops_and_asks() {
    let mut w = world();
    let names: Vec<String> = (0..230).map(|i| format!("f{i:03}.txt")).collect();
    for n in &names {
        w.c.put(n, n.as_bytes()).unwrap();
    }
    w.refresh();
    let files = w.ino(&["Files"]);
    for n in &names {
        w.fs.unlink(files, OsStr::new(n), 4_000_000).unwrap();
    }
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 230, "held: nothing deleted");
    let q = w.fs.stage.lock().unwrap().guard.questions(w.fake.now());
    assert_eq!(q.len(), 1);
    assert!(q[0].deletions > 200);
    let back = w.fs.answer(&q[0].program, false, q[0].upto);
    assert_eq!(back.len(), 230, "Put them back");
    assert_eq!(w.names(files).len(), 230, "shown again");
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 230);
}

// A process names itself (comm) as it likes: renamed after an allowed
// program, or a new name for each deletion, it is still the one program
// the guard counts and holds
#[test]
fn threat_ransomware_renaming_itself_is_still_held() {
    let mut w = world();
    let names: Vec<String> = (0..230).map(|i| format!("r{i:03}.txt")).collect();
    for n in &names {
        w.c.put(n, n.as_bytes()).unwrap();
    }
    w.refresh();
    let me = std::process::id();
    let before = super::fs::program(me);
    let comm = std::fs::read_to_string("/proc/self/comm").unwrap();
    let files = w.ino(&["Files"]);
    for (i, n) in names.iter().enumerate() {
        std::fs::write("/proc/self/comm", ["rsync", "nautilus", "dolphin", &format!("x{i}")][i % 4]).unwrap();
        w.fs.unlink(files, OsStr::new(n), me).unwrap();
    }
    let after = super::fs::program(me);
    std::fs::write("/proc/self/comm", comm.trim()).unwrap();
    assert_eq!(before, after, "the executable, never the name it gives itself");
    assert!(!after.contains("rsync") && !after.contains("nautilus"));
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 230, "held: nothing deleted");
    let q = w.fs.stage.lock().unwrap().guard.questions(w.fake.now());
    assert_eq!(q.len(), 1, "one program, whatever it called itself");
    assert_eq!(q[0].program, before);
}

// Callers the drive cannot identify (gone, or not to be looked at) are
// counted together, so a new process for each batch starts no count
// afresh, and "Delete them" lets only their held deletions go: the next
// ones are held again, never allowed on
#[test]
fn threat_ransomware_unidentified_callers_are_never_allowed_on() {
    let (a, b) = (4_000_000, 4_000_001);
    let (ka, kb) = (super::fs::program(a), super::fs::program(b));
    assert!(ka.starts_with(super::fs::UNKNOWN) && kb.starts_with(super::fs::UNKNOWN));
    assert_eq!(ka, kb, "one count for every caller not identified");
    let mut w = world();
    let names: Vec<String> = (0..450).map(|i| format!("u{i:03}.txt")).collect();
    for n in &names {
        w.c.put(n, n.as_bytes()).unwrap();
    }
    w.refresh();
    let files = w.ino(&["Files"]);
    // a process per batch of ten
    for (i, n) in names[..230].iter().enumerate() {
        w.fs.unlink(files, OsStr::new(n), if (i / 10) % 2 == 0 { a } else { b }).unwrap();
    }
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 450, "held");
    let q = w.fs.stage.lock().unwrap().guard.questions(w.fake.now());
    assert_eq!((q.len(), q[0].deletions), (1, 230), "the count shown is what an answer settles");
    assert!(w.fs.answer(&ka, true, q[0].upto).is_empty());
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 220, "the deletions held went");
    for n in &names[230..] {
        w.fs.unlink(files, OsStr::new(n), a).unwrap();
    }
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 220, "its next ones are held again: no allowance");
}

// Two different programs deleting 120 each: held together, as one
// deleting 240 would be
#[test]
fn threat_ransomware_two_programs_are_counted_together() {
    let mut w = world();
    let names: Vec<String> = (0..240).map(|i| format!("t{i:03}.txt")).collect();
    for n in &names {
        w.c.put(n, n.as_bytes()).unwrap();
    }
    w.refresh();
    let (me, unknown) = (std::process::id(), 4_000_000);
    assert_ne!(super::fs::program(me), super::fs::program(unknown));
    let files = w.ino(&["Files"]);
    for (i, n) in names.iter().enumerate() {
        w.fs.unlink(files, OsStr::new(n), if i % 2 == 0 { me } else { unknown }).unwrap();
    }
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 240, "held: nothing deleted");
    assert_eq!(w.fs.stage.lock().unwrap().guard.questions(w.fake.now()).len(), 2, "each program asked about");
}

#[test]
fn threat_hostile_names_never_climb_out() {
    let w = world();
    let file = |p: &[u8]| File { path: p.to_vec(), version: None, size: 1, time: 1, conflict: false };
    let src = Sources { files: vec![file(b"../escape"), file(b"a/../../b"), file(b"x\\y"), file(b"ok.txt"), file(b"./dot")], ..Default::default() };
    let t = tree::build(&src, System::Linux);
    assert!(t.refused >= 4);
    w.fs.swap(Snap { tree: Arc::new(t), unlocked: true, ..Default::default() });
    assert_eq!(w.names(w.ino(&["Files"])), ["ok.txt"]);
    let files = w.ino(&["Files"]);
    for bad in ["..", ".", "a\\b"] {
        assert!(matches!(w.fs.create(files, OsStr::new(bad), 0).map(|_| ()), Err(Errno::EINVAL) | Err(Errno::EEXIST)), "{bad}");
    }
    use std::os::unix::ffi::OsStrExt;
    assert_eq!(w.fs.create(files, OsStr::from_bytes(b"caf\xe9"), 0).map(|_| ()), Err(Errno::EINVAL));
}

#[test]
fn threat_placeholder_only_from_the_catalog() {
    let mut w = world();
    w.put_up(&[("a/b.txt", b"1"), ("c.txt", b"2")]);
    w.c.make_folder("empty").unwrap();
    w.refresh();
    let mut seen = Vec::new();
    let mut todo = vec![(w.ino(&["Files"]), String::new())];
    while let Some((ino, at)) = todo.pop() {
        for (i, kind, name) in w.fs.readdir(ino).unwrap().into_iter().skip(2) {
            let p = format!("{at}{name}");
            if kind == FileType::Directory {
                todo.push((i, format!("{p}/")));
            }
            seen.push(p);
        }
    }
    seen.sort();
    assert_eq!(seen, ["a", "a/b.txt", "c.txt", "empty"]);
}

#[test]
fn no_callback_waits_on_the_client() {
    let mut w = world();
    let body = data(500_000, 8);
    w.put_up(&[("a.bin", &body), ("b.txt", b"b")]);
    let files = w.ino(&["Files"]);
    let ino = w.ino(&["Files", "a.bin"]);
    // a sync holds the client the whole time
    let client = Arc::new(Mutex::new(std::mem::replace(&mut w.c, Client::init(&w.dir.path().join("other"), "x").unwrap().0)));
    let held = client.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let t = std::thread::spawn(move || {
        let _c = held.lock().unwrap();
        tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
    });
    rx.recv().unwrap();
    let began = Instant::now();
    w.names(files);
    w.fs.getattr(ino).unwrap();
    let (fh, _) = w.fs.open(ino, 0, 0).unwrap();
    assert_eq!(w.fs.read(fh, 0, 1000).unwrap(), body[..1000]);
    w.fs.release(fh).unwrap();
    w.write_new(&["Files"], "new.txt", b"saved while the client is out");
    w.fs.mkdir(files, OsStr::new("d"), 0).unwrap();
    w.fs.rename(files, OsStr::new("b.txt"), files, OsStr::new("c.txt"), false, false, 0).unwrap();
    w.fs.unlink(files, OsStr::new("c.txt"), 0).unwrap();
    assert!(client.try_lock().is_err(), "the client was held throughout");
    assert!(began.elapsed() < Duration::from_millis(1000), "every call answered without it: {:?}", began.elapsed());
    t.join().unwrap();
}

#[test]
fn speed_listing_10000_files_under_100ms() {
    let w = world();
    let files: Vec<File> = (0..10_000).map(|i| File { path: format!("big/f{i:05}.txt").into_bytes(), version: None, size: 10, time: 1, conflict: false }).collect();
    let t = tree::build(&Sources { files, ..Default::default() }, System::Linux);
    w.fs.swap(Snap { tree: Arc::new(t), unlocked: true, ..Default::default() });
    let big = w.ino(&["Files", "big"]);
    let began = Instant::now();
    let list = w.fs.readdir(big).unwrap();
    let took = began.elapsed();
    assert_eq!(list.len(), 10_002);
    assert!(took < Duration::from_millis(100), "{took:?}");
}

#[test]
fn threat_stolen_laptop_and_names_on_disk_nothing_plain() {
    let mut w = world();
    let marker = b"PLAINTEXT-MARKER-0123456789-the-secret-contents";
    let mut body = data(400_000, 9);
    body[1000..1000 + marker.len()].copy_from_slice(marker);
    w.put_up(&[("secret-name-xyz.txt", &body)]);
    assert_eq!(w.read_all(&["Files", "secret-name-xyz.txt"]).unwrap(), body);
    w.fs.kept.quiet();
    // written, closed, and sealed as a staged save, not committed yet
    w.write_new(&["Files"], "another-secret-name.txt", &body);
    keep_staged(&w.fs, &w.dir.path().join("dev"), T0);
    let mut files = Vec::new();
    walk(&w.dir.path().join("dev").join("drive"), &mut files);
    walk(&w.dir.path().join("dev").join("staging"), &mut files);
    assert!(files.len() >= 2);
    for (p, b) in &files {
        assert!(!contains(b, marker), "{p} holds plaintext");
        assert!(!p.contains("secret") && !contains(b, b"secret-name"), "{p} holds a name");
    }
}

#[test]
fn a_new_file_while_locked_is_staged_sealed_and_taken_in_after() {
    let mut w = world();
    w.put_up(&[("a.txt", b"a")]);
    w.fs.locked();
    w.write_new(&["Files"], "while-locked.txt", b"written while locked");
    assert_eq!(w.read_all(&["Files", "while-locked.txt"]), Err(Errno::EACCES), "not read back while locked");
    keep_staged(&w.fs, &w.dir.path().join("dev"), T0);
    let items = commonty_storage::staging::items(&w.dir.path().join("dev")).unwrap();
    assert_eq!(items.len(), 1);
    // an editor puts its file in place: staged again under the new name
    let files = w.ino(&["Files"]);
    w.fs.rename(files, OsStr::new("while-locked.txt"), files, OsStr::new("final.txt"), false, false, 0).unwrap();
    keep_staged(&w.fs, &w.dir.path().join("dev"), T0);
    let items = commonty_storage::staging::items(&w.dir.path().join("dev")).unwrap();
    assert_eq!(items.len(), 1);
    // the app quit before the commit: the staged save is taken in at the unlock
    w.c.take_staged_named(&items).unwrap();
    assert_eq!(w.stored("final.txt").unwrap(), b"written while locked");
    assert!(w.stored("while-locked.txt").is_none());
}

// A stored file written anew and renamed while locked: the unlock's own
// pass takes only what was left from before, and the drive commits its
// save in order with the rename: one file, one history, no conflict
#[test]
fn a_stored_file_changed_and_renamed_while_locked_is_one_history() {
    let mut w = world();
    w.put_up(&[("draft.txt", b"first")]);
    let dev = w.dir.path().join("dev");
    // left by a quit before: taken in by the unlock's pass
    let mut s = commonty_storage::staging::stage(&dev, "before.txt", None, T0).unwrap();
    std::io::Write::write_all(&mut s, b"from before").unwrap();
    let before = s.finish().unwrap();
    let leftovers = Mutex::new(Some(vec![before]));
    w.fs.locked();
    let files = w.ino(&["Files"]);
    let ino = w.ino(&["Files", "draft.txt"]);
    let (fh, _) = w.fs.open(ino, WRITE | TRUNC, 0).unwrap();
    w.fs.write(fh, 0, b"second").unwrap();
    w.fs.release(fh).unwrap();
    w.fs.rename(files, OsStr::new("draft.txt"), files, OsStr::new("final.txt"), false, false, 0).unwrap();
    keep_staged(&w.fs, &dev, T0);
    // the unlock: the inbox, then only the saves from before
    w.c.take_inbox_items().unwrap();
    super::linux::take_leftovers(&leftovers, &w.fs, &mut w.c);
    assert_eq!(w.stored("before.txt").unwrap(), b"from before");
    assert!(w.stored("final.txt").is_none(), "the drive's own save waits for its worker");
    w.fs.swap(snapshot(&w.c, true));
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("final.txt").unwrap(), b"second");
    assert!(w.stored("draft.txt").is_none());
    assert!(w.c.list().iter().all(|l| !l.conflict), "no conflict beside itself");
    let hist = w.c.history("final.txt").unwrap();
    assert!(hist.iter().any(|h| h.path == "draft.txt"), "one history through the rename");
    assert!(commonty_storage::staging::items(&dev).unwrap().is_empty(), "its staged save gone once committed");
}

#[test]
fn keep_on_this_device_by_xattr() {
    let mut w = world();
    w.put_up(&[("a.txt", b"a")]);
    let ino = w.ino(&["Files", "a.txt"]);
    w.fs.setxattr(ino, OsStr::new(KEEP), b"1").unwrap();
    assert_eq!(w.fs.getxattr(ino, OsStr::new(KEEP)).unwrap(), b"1");
    assert!(w.fake.pinned(&Id::own(b"a.txt", false)));
    w.fs.removexattr(ino, OsStr::new(KEEP)).unwrap();
    assert_eq!(w.fs.getxattr(ino, OsStr::new(KEEP)).unwrap(), b"0");
    assert_eq!(w.fs.setxattr(ino, OsStr::new("user.other"), b"1"), Err(Errno::EPERM), "the rest is read only");
    assert_eq!(w.fs.setxattr(ino, OsStr::new(KEEP), b"maybe"), Err(Errno::EINVAL));
}

#[test]
fn links_and_devices_are_refused() {
    let w = world();
    assert_eq!(w.fs.refuse_link(), Errno::EPERM);
}

#[test]
fn threat_other_programs_only_this_user_top_is_0700() {
    let mut w = world();
    w.put_up(&[("a.txt", b"a")]);
    let top = w.fs.getattr(1).unwrap();
    assert_eq!((top.perm, top.kind), (0o700, FileType::Directory));
    use std::os::unix::fs::MetadataExt;
    let me = std::fs::metadata("/proc/self").unwrap();
    assert_eq!((top.uid, top.gid), (me.uid(), me.gid()));
    assert_eq!(w.fs.getattr(w.ino(&["Files"])).unwrap().perm, 0o755);
    let _ = Key::Root;
}

#[test]
fn threat_revoked_device_keeps_nothing() {
    let mut w = world();
    let body = data(300_000, 10);
    w.put_up(&[("a.bin", &body)]);
    w.read_all(&["Files", "a.bin"]).unwrap();
    w.fs.kept.quiet();
    let mut kept = Vec::new();
    walk(&w.dir.path().join("dev").join("drive").join("chunks"), &mut kept);
    assert!(!kept.is_empty());
    w.fs.revoked();
    let mut kept = Vec::new();
    walk(&w.dir.path().join("dev").join("drive").join("chunks"), &mut kept);
    assert!(kept.is_empty());
    // nothing listed: no name is known any more, and none is said to be missing
    assert_eq!(w.fs.readdir(1).err(), Some(Errno::EACCES));
}

#[test]
fn scratch_is_sealed_and_reads_what_was_written() {
    let dir = TempDir::new().unwrap();
    let s = Scratch::new(dir.path(), StageId(7), None, None).unwrap();
    let marker = b"scratch-plaintext-marker";
    s.write(70_000, marker).unwrap();
    assert_eq!(s.size(), 70_000 + marker.len() as u64);
    assert_eq!(s.read(70_000, 100).unwrap(), marker);
    assert_eq!(s.read(0, 10).unwrap(), vec![0; 10], "a gap reads as zeros");
    let mut files = Vec::new();
    walk(dir.path(), &mut files);
    assert!(files.iter().all(|(_, b)| !contains(b, marker)));
    s.truncate(70_004).unwrap();
    s.truncate(80_000).unwrap();
    assert_eq!(s.read(70_000, 30).unwrap(), [&marker[..4], &[0; 26][..]].concat(), "cut, then grown: zeros, never the old bytes");
    let over = Scratch::new(dir.path(), StageId(8), Some(s.clone()), None).unwrap();
    over.write(0, b"abc").unwrap();
    assert_eq!(over.read(70_000, 4).unwrap(), &marker[..4], "unwritten blocks read from below");
    over.settle().unwrap();
    drop(s);
    assert_eq!(over.read(70_000, 4).unwrap(), &marker[..4], "settled: below no longer needed");
    let mut all = Vec::new();
    std::io::Read::read_to_end(&mut over.reader(), &mut all).unwrap();
    assert_eq!(all.len(), 80_000);
    assert_eq!(&all[..3], b"abc");
}

#[test]
fn places_bookmarks_added_once_and_taken_off() {
    let dir = TempDir::new().unwrap();
    let places = Places { gtk: dir.path().join("gtk-3.0/bookmarks"), kde: dir.path().join("user-places.xbel") };
    std::fs::write(&places.kde, "<?xml version=\"1.0\"?>\n<xbel>\n <bookmark href=\"file:///home/u\">\n  <title>Home</title>\n </bookmark>\n</xbel>\n").unwrap();
    std::fs::create_dir_all(dir.path().join("gtk-3.0")).unwrap();
    std::fs::write(&places.gtk, "file:///home/u/Music Music\n").unwrap();
    let folder = std::path::Path::new("/home/u/Commonty");
    bookmarks::add(&places, folder).unwrap();
    bookmarks::add(&places, folder).unwrap();
    let gtk = std::fs::read_to_string(&places.gtk).unwrap();
    assert_eq!(gtk, "file:///home/u/Music Music\nfile:///home/u/Commonty Commonty\n");
    let kde = std::fs::read_to_string(&places.kde).unwrap();
    assert_eq!(kde.matches("file:///home/u/Commonty").count(), 1);
    assert!(kde.contains("<title>Home</title>") && kde.trim_end().ends_with("</xbel>"));
    bookmarks::remove(&places, folder).unwrap();
    assert_eq!(std::fs::read_to_string(&places.gtk).unwrap(), "file:///home/u/Music Music\n");
    let kde = std::fs::read_to_string(&places.kde).unwrap();
    assert!(!kde.contains("Commonty") && kde.contains("<title>Home</title>"));
    // no KDE list of its own is made: KDE's defaults stay
    let none = Places { gtk: dir.path().join("g2"), kde: dir.path().join("none.xbel") };
    bookmarks::add(&none, folder).unwrap();
    assert!(!none.kde.exists());
}

// The person's own bookmarks are never replaced: a line that is not UTF-8
// is kept byte for byte, and a list that cannot be read is left alone
#[test]
fn threat_bookmarks_of_the_person_never_lost() {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("gtk-3.0")).unwrap();
    let places = Places { gtk: dir.path().join("gtk-3.0/bookmarks"), kde: dir.path().join("user-places.xbel") };
    let theirs = b"file:///home/u/M%FCsik M\xfcsik\nfile:///home/u/Docs Docs\n".to_vec();
    std::fs::write(&places.gtk, &theirs).unwrap();
    let folder = std::path::Path::new("/home/u/Commonty");
    bookmarks::add(&places, folder).unwrap();
    let mut want = theirs.clone();
    want.extend_from_slice(b"file:///home/u/Commonty Commonty\n");
    assert_eq!(std::fs::read(&places.gtk).unwrap(), want);
    bookmarks::remove(&places, folder).unwrap();
    assert_eq!(std::fs::read(&places.gtk).unwrap(), theirs);
    // unreadable (here a folder where the list goes): an error, nothing written
    let odd = Places { gtk: dir.path().join("odd"), kde: dir.path().join("none.xbel") };
    std::fs::create_dir_all(&odd.gtk).unwrap();
    assert!(bookmarks::add(&odd, folder).is_err());
    assert!(odd.gtk.is_dir());
}

#[test]
fn photo_dates_as_iso_8601() {
    assert_eq!(chrono_like(0, 0), "1970-01-01T00:00:00+00:00");
    assert_eq!(chrono_like(1_766_225_700, 60), "2025-12-20T11:15:00+01:00");
    assert_eq!(chrono_like(1_766_225_700, -300), "2025-12-20T05:15:00-05:00");
}

// The drive mounted for real where the system has FUSE (this laptop, the
// app workflow's drive-mount job, which requires it); in a build sandbox
// without it there is nothing to mount and it says so
#[test]
fn a_real_mount_serves_the_kernel() {
    let fusermount = ["/run/wrappers/bin/fusermount3", "/usr/bin/fusermount3", "/bin/fusermount3"].into_iter().find(|p| std::path::Path::new(p).exists());
    if !std::path::Path::new("/dev/fuse").exists() || fusermount.is_none() {
        assert!(std::env::var("COMMONTY_DRIVE_MOUNT").as_deref() != Ok("required"), "the real mount is required here, and there is no /dev/fuse or fusermount3");
        eprintln!("no /dev/fuse or fusermount3 here: nothing to mount");
        return;
    }
    let mut w = world();
    let body = data(600_000, 11);
    w.put_up(&[("docs/a.bin", &body), ("b.txt", b"bee")]);
    let at = w.dir.path().join("mnt");
    std::fs::create_dir(&at).unwrap();
    let session = super::fuse::mount(w.fs.clone(), &at).unwrap();
    let top = std::fs::metadata(&at).unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(top.permissions().mode() & 0o777, 0o700);
    let mut names: Vec<String> = std::fs::read_dir(at.join("Files")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["b.txt", "docs"]);
    assert_eq!(std::fs::read(at.join("Files/docs/a.bin")).unwrap(), body);
    std::fs::write(at.join("Files/new.txt"), b"written through the kernel").unwrap();
    assert_eq!(std::fs::read(at.join("Files/new.txt")).unwrap(), b"written through the kernel");
    std::fs::rename(at.join("Files/new.txt"), at.join("Files/docs/moved.txt")).unwrap();
    let e = std::os::unix::fs::symlink("b.txt", at.join("Files/link")).unwrap_err();
    assert_eq!(e.raw_os_error(), Some(1), "links refused");
    assert!(std::fs::write(at.join("new-at-top.txt"), b"x").is_err(), "nothing new at the top");
    // truncated and appended through the kernel, read back whole
    std::fs::write(at.join("Files/docs/moved.txt"), b"short").unwrap();
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(at.join("Files/docs/moved.txt")).unwrap();
        f.write_all(b" and more").unwrap();
    }
    assert_eq!(std::fs::read(at.join("Files/docs/moved.txt")).unwrap(), b"short and more");
    std::fs::create_dir(at.join("Files/made")).unwrap();
    std::fs::remove_file(at.join("Files/b.txt")).unwrap();
    session.umount_and_join().unwrap();
    assert!(std::fs::read_dir(&at).unwrap().next().is_none(), "unmounted: the folder is empty again");
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.stored("docs/moved.txt").unwrap(), b"short and more");
    assert!(w.stored("b.txt").is_none(), "the deletion committed, kept in history");
    assert!(w.c.folders().iter().any(|f| f == "made"));
    // mounted again: what was committed is there
    let session = super::fuse::mount(w.fs.clone(), &at).unwrap();
    assert_eq!(std::fs::read(at.join("Files/docs/moved.txt")).unwrap(), b"short and more");
    session.umount_and_join().unwrap();
}

const ACME: &str = "acacacacacacacacacacacacacacacacacacacacacacacacacacacacacacacac";

// a space's file, as its shared file reads it: one chunk, sealed by a
// stand-in that is never the plain bytes, held to its name when opened
struct Fixed(Vec<u8>);
impl Chunked for Fixed {
    fn chunks(&self) -> Vec<([u8; 32], u64)> {
        vec![(*blake3::hash(&self.0).as_bytes(), self.0.len() as u64)]
    }
    fn sealed_chunk(&self, _i: usize) -> Result<Vec<u8>, ReadErr> {
        Ok(self.0.iter().map(|b| b ^ 0x5a).collect())
    }
    fn open_chunk(&self, _i: usize, sealed: &[u8]) -> Result<Vec<u8>, ReadErr> {
        let plain: Vec<u8> = sealed.iter().map(|b| b ^ 0x5a).collect();
        if blake3::hash(&plain) != blake3::hash(&self.0) {
            return Err(ReadErr::Failed("not this chunk".into()));
        }
        Ok(plain)
    }
}

impl World {
    // a commit with Acme still in the tree afterwards
    fn commit_space(&mut self, after: u64, rung: Rung) {
        let now = self.later(after);
        commit_with(&self.fs, &mut self.c, &mut Through { mem: &mut self.space, fs: &self.fs }, now);
        drop_staged(&self.fs, &self.dir.path().join("dev"));
        self.with_space(Some(rung));
    }

    // the tree with Acme at `rung` (None: the grant taken back), from what
    // its storage holds, each file readable
    fn with_space(&self, rung: Option<Rung>) -> Vec<(u64, Option<String>)> {
        let mut spaces = Spaces::default();
        if let Some(rung) = rung {
            let l = self.space.list(&Root::Space(ACME.into())).unwrap();
            for f in &l.files {
                let spot = Spot::space(ACME, std::str::from_utf8(&f.path).unwrap());
                let bytes = self.space.bytes(&spot).unwrap().to_vec();
                spaces.readers.insert(spot.clone(), Arc::new(Fixed(bytes)) as Arc<dyn Chunked>);
                spaces.things.insert(spot, "t".into());
            }
            spaces.spaces.push(Space { record: ACME.into(), name: "Acme".into(), rung, files_hidden: false, files: l.files, folders: l.folders });
        }
        let old = self.fs.swap(snapshot_with(&self.c, true, &spaces));
        invalidations(&self.fs, &old.tree, &self.fs.snap().tree)
    }
}

#[test]
fn a_space_is_read_and_written_by_its_rung() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
    w.with_space(Some(Rung::Write));
    assert_eq!(w.names(w.ino(&["Files"])), ["Acme", "mine.txt"]);
    assert_eq!(w.read_all(&["Files", "Acme", "plan.txt"]).unwrap(), b"the plan");
    let acme = w.ino(&["Files", "Acme"]);
    assert_eq!(w.fs.getattr(acme).unwrap().perm, 0o755, "Write: writable");
    w.write_new(&["Files", "Acme"], "notes.txt", b"from the drive");
    w.commit_space(SETTLE + 1, Rung::Write);
    assert_eq!(w.space.bytes(&Spot::space(ACME, "notes.txt")), Some(&b"from the drive"[..]), "committed through the space's own storage");
    w.with_space(Some(Rung::Write));
    assert_eq!(w.read_all(&["Files", "Acme", "notes.txt"]).unwrap(), b"from the drive");
    // locked: nothing of a space is read either
    w.fs.locked();
    assert_eq!(w.read_all(&["Files", "Acme", "plan.txt"]), Err(Errno::EACCES));
}

// The edge refuses (a grant narrowed meanwhile): the change stays on this
// device, shown, and marked refused; a space away holds up nothing of the
// person's own
#[test]
fn threat_view_only_member_change_stays_local_and_marked() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
    w.with_space(Some(Rung::Write));
    w.space.refuse.insert(Root::Space(ACME.into()));
    w.write_new(&["Files", "Acme"], "forced.txt", b"kept here");
    let now = w.later(SETTLE + 1);
    let r = commit_with(&w.fs, &mut w.c, &mut Through { mem: &mut w.space, fs: &w.fs }, now);
    assert!(r.refused.iter().any(|(s, _)| s.path == "forced.txt"), "marked");
    assert!(w.space.bytes(&Spot::space(ACME, "forced.txt")).is_none());
    assert_eq!(w.read_all(&["Files", "Acme", "forced.txt"]).unwrap(), b"kept here", "kept on this device");
    // away: the space waits, own files commit
    w.space.refuse.clear();
    w.space.away.insert(Root::Space(ACME.into()));
    w.write_new(&["Files", "Acme"], "later.txt", b"waits");
    w.write_new(&["Files"], "own.txt", b"goes");
    w.commit_space(SETTLE + 1, Rung::Write);
    assert_eq!(w.stored("own.txt").unwrap(), b"goes");
    assert!(w.space.bytes(&Spot::space(ACME, "later.txt")).is_none());
    w.space.away.clear();
    w.commit_space(SETTLE + 1, Rung::Write);
    assert_eq!(w.space.bytes(&Spot::space(ACME, "later.txt")), Some(&b"waits"[..]));
}

// A grant taken back: at the next reading of the spaces the folder goes,
// the kernel is told, and what was kept of its files leaves the device
#[test]
fn threat_grant_taken_back_removes_the_folder_and_what_was_kept() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
    w.with_space(Some(Rung::Read));
    let files = w.ino(&["Files"]);
    w.read_all(&["Files", "Acme", "plan.txt"]).unwrap();
    let id = commonty_drive::tree::Id::space(ACME, b"plan.txt", false);
    assert!(w.fake.cache.lock().unwrap().is_kept(&id));
    let inv = w.with_space(None);
    assert!(inv.contains(&(files, Some("Acme".into()))), "the kernel forgets the folder");
    assert_eq!(w.names(files), ["mine.txt"]);
    let gone = w.fake.cache.lock().unwrap().arrived(&w.fs.snap().tree).drop;
    assert!(gone.contains(&id), "its kept bytes leave the device");
}

// the space's storage taking a staged file's bytes from the drive's scratch
struct Through<'a> {
    mem: &'a mut SpaceStore,
    fs: &'a Fs,
}

impl DriveStore for Through<'_> {
    fn list(&self, root: &Root) -> Result<commonty_drive::store::Listing, commonty_drive::store::StoreError> {
        self.mem.list(root)
    }
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<commonty_drive::VersionId>) -> Result<commonty_drive::VersionId, commonty_drive::store::StoreError> {
        let mut bytes = Vec::new();
        if let Some(s) = self.fs.scratch(stage) {
            std::io::Read::read_to_end(&mut s.reader(), &mut bytes).unwrap();
            self.mem.stages.insert(stage, bytes);
        }
        self.mem.put_on(at, stage, base)
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<commonty_drive::VersionId>) -> Result<commonty_drive::VersionId, commonty_drive::store::StoreError> {
        self.mem.rename(from, to, over)
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot) -> Result<(), commonty_drive::store::StoreError> {
        self.mem.rename_folder(from, to)
    }
    fn copy(&mut self, from: &Spot, to: &Spot) -> Result<commonty_drive::VersionId, commonty_drive::store::StoreError> {
        self.mem.copy(from, to)
    }
    fn delete(&mut self, at: &Spot, folder: bool) -> Result<(), commonty_drive::store::StoreError> {
        self.mem.delete(at, folder)
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), commonty_drive::store::StoreError> {
        self.mem.make_folder(at)
    }
    fn restore(&mut self, at: &Spot, version: commonty_drive::VersionId) -> Result<commonty_drive::VersionId, commonty_drive::store::StoreError> {
        self.mem.restore(at, version)
    }
}

// Two of a space's shared folders holding the same name: neither is shown,
// read or written through as the other
#[test]
fn threat_a_name_in_two_namespaces_overwrites_neither() {
    use super::linux::merge;
    let r = |b: &[u8]| Arc::new(Fixed(b.to_vec())) as Arc<dyn Chunked>;
    let mut out = Spaces::default();
    let files = merge(ACME, vec![
        ("one".into(), vec![("plan.txt".into(), 3, 1, None, r(b"one")), ("a.txt".into(), 1, 1, None, r(b"a"))]),
        ("two".into(), vec![("plan.txt".into(), 3, 1, None, r(b"two")), ("b.txt".into(), 1, 1, None, r(b"b"))]),
    ], &mut out);
    let mut names: Vec<String> = files.iter().map(|f| String::from_utf8(f.path.clone()).unwrap()).collect();
    names.sort();
    assert_eq!(names, ["a.txt", "b.txt"]);
    assert!(!out.readers.contains_key(&Spot::space(ACME, "plan.txt")) && !out.things.contains_key(&Spot::space(ACME, "plan.txt")));
    assert_eq!(out.things[&Spot::space(ACME, "a.txt")], "one");
    assert_eq!(out.things[&Spot::space(ACME, "b.txt")], "two");
}

// The spaces' readers (and their keys) go at the lock and at a revocation,
// and come back only from a reading of this sitting
#[test]
fn threat_space_readers_gone_at_the_lock() {
    use super::linux::HeldSpaces;
    let held = HeldSpaces::default();
    let mut s = Spaces::default();
    s.readers.insert(Spot::space(ACME, "plan.txt"), Arc::new(Fixed(b"x".to_vec())) as Arc<dyn Chunked>);
    assert!(held.keep(s, || true));
    assert!(!held.due(Duration::from_secs(120)));
    held.forget();
    assert!(held.get().readers.is_empty(), "no reader left after the lock");
    assert!(held.due(Duration::from_secs(120)), "read again before any comes back");
    let mut late = Spaces::default();
    late.readers.insert(Spot::space(ACME, "plan.txt"), Arc::new(Fixed(b"x".to_vec())) as Arc<dyn Chunked>);
    assert!(!held.keep(late, || false), "a reading from before the lock is dropped");
    assert!(held.get().readers.is_empty());
}

// A space's file is kept like the person's own: pinned, fetched into the
// sealed chunks, and opened with no box answering; a grant taken back
// takes its pin and its chunks off the device
#[test]
fn a_space_file_is_pinned_kept_and_cleared_with_its_grant() {
    use super::linux::{cache_turn, fetch_pinned};
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan, kept offline");
    w.with_space(Some(Rung::Read));
    let ino = w.ino(&["Files", "Acme", "plan.txt"]);
    w.fs.setxattr(ino, OsStr::new(KEEP), b"1").unwrap();
    let id = commonty_drive::tree::Id::space(ACME, b"plan.txt", false);
    let room = commonty_drive::cache::Room { free: 1 << 40, total: 1 << 41 };
    let snap = w.fs.snap();
    let fetch = cache_turn(&w.fs, &mut w.fake.cache.lock().unwrap(), &snap, room, 0);
    assert_eq!(fetch, std::slice::from_ref(&id));
    let got = fetch_pinned(&w.fs, &snap, &fetch, &|| false);
    assert_eq!(got, [(id.clone(), 22)]);
    w.fake.cache.lock().unwrap().fetched(&id, 22);
    let chunks = w.dir.path().join("dev").join("drive").join("chunks");
    let mut kept = Vec::new();
    walk(&chunks, &mut kept);
    assert!(!kept.is_empty() && kept.iter().all(|(_, b)| !contains(b, b"the plan")), "kept sealed");
    w.fake.offline.store(true, Ordering::SeqCst);
    assert_eq!(w.read_all(&["Files", "Acme", "plan.txt"]).unwrap(), b"the plan, kept offline", "opens offline");
    // the grant taken back
    w.with_space(None);
    let snap = w.fs.snap();
    cache_turn(&w.fs, &mut w.fake.cache.lock().unwrap(), &snap, room, 0);
    assert!(!w.fake.pinned(&id), "its pin goes");
    let mut kept = Vec::new();
    walk(&chunks, &mut kept);
    assert!(kept.is_empty(), "its chunks leave the device");
}

// A save over a space file another member saved since: the new bytes go
// beside it as a conflict, never over it
#[test]
fn a_save_over_a_moved_space_version_is_a_conflict() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"first");
    w.with_space(Some(Rung::Write));
    let ino = w.ino(&["Files", "Acme", "plan.txt"]);
    let (fh, _) = w.fs.open(ino, WRITE, 0).unwrap();
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"another member's");
    w.with_space(Some(Rung::Write));
    w.fs.write(fh, 0, b"mine!").unwrap();
    w.fs.release(fh).unwrap();
    w.commit_space(SETTLE + 1, Rung::Write);
    assert_eq!(w.space.bytes(&Spot::space(ACME, "plan.txt")), Some(&b"another member's"[..]), "never overwritten");
    assert_eq!(w.space.bytes(&Spot::space(ACME, "plan (conflict).txt")), Some(&b"mine!"[..]));
}

// A save on an old version of a space file goes to the first free conflict
// name, never over a conflict already there; only "no such file" counts
// as no file, any other error fails the save
#[test]
fn threat_conflicts_in_a_row_overwrite_nothing() {
    use commonty_drive::space::save_target;
    use commonty_drive::VersionId;
    let v = |n: u64| Some(VersionId { device: 1, seq: n });
    let heads: std::collections::HashMap<&str, Option<VersionId>> =
        [("plan.txt", v(2)), ("plan (conflict).txt", v(3)), ("plan (conflict 2).txt", v(4))].into_iter().collect();
    let head = |n: &str| -> Result<Option<VersionId>, String> { Ok(heads.get(n).cloned().flatten()) };
    assert_eq!(save_target("plan.txt", v(2), &head).unwrap(), "plan.txt", "still the version it began from");
    assert_eq!(save_target("plan.txt", v(1), &head).unwrap(), "plan (conflict 3).txt", "past the conflicts there");
    assert_eq!(save_target("new.txt", None, &head).unwrap(), "new.txt");
    assert_eq!(save_target("plan.txt", None, &head).unwrap(), "plan (conflict 3).txt", "a file appeared meanwhile");
    let broken = |_: &str| -> Result<Option<VersionId>, String> { Err("the boxes did not answer".into()) };
    assert!(save_target("plan.txt", v(2), &broken).is_err(), "an error is never taken for no file");
}

// Kept chunks are kept per whose they are: the same chunk name in two
// spaces is two copies, and a copy that fails its check for one file is
// written over with checked bytes, never deleted from under the others
#[test]
fn threat_kept_chunks_never_shared_across_spaces_nor_deleted_from_under() {
    use super::read::{chunk, kept_name, Env, Kept, Source};
    let dir = TempDir::new().unwrap();
    let kept = Kept::new(dir.path());
    let same = b"the same bytes in two places".to_vec();
    let a = commonty_drive::tree::Id::space("aaaa", b"x.txt", false);
    let b = commonty_drive::tree::Id::space("bbbb", b"x.txt", false);
    let a2 = commonty_drive::tree::Id::space("aaaa", b"y.txt", false);
    let id = *blake3::hash(&same).as_bytes();
    assert_ne!(kept_name(&a, &id), kept_name(&b, &id));
    assert_eq!(kept_name(&a, &id), kept_name(&a2, &id));
    assert_ne!(kept_name(&commonty_drive::tree::Id::own(b"x.txt", false), &id), kept_name(&a, &id));
    let env = Env { kept: &kept, offline: &|| false, deadline: Instant::now() + Duration::from_secs(5) };
    let src = |file: &commonty_drive::tree::Id| Source::new(Arc::new(Fixed(same.clone())), file.clone());
    for f in [&a, &b, &a2] {
        assert_eq!(chunk(&env, &src(f), 0).unwrap(), same);
    }
    let mut files = Vec::new();
    walk(dir.path(), &mut files);
    assert_eq!(files.len(), 2, "one copy a space");
    // a's copy changed on the disk: a reads checked bytes, and the copy a2
    // shares is there for it still, whole
    let at = dir.path().join(hex::encode(kept_name(&a, &id)));
    let mut bytes = std::fs::read(&at).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&at, bytes).unwrap();
    assert_eq!(chunk(&env, &src(&a), 0).unwrap(), same);
    assert!(at.exists());
    let offline = Env { kept: &kept, offline: &|| true, deadline: Instant::now() + Duration::from_secs(5) };
    assert_eq!(chunk(&offline, &src(&a2), 0).unwrap(), same, "healed, kept for the others");
}

// the chunk files the drive keeps on the disk now
fn chunk_files(w: &World) -> usize {
    w.fs.kept.quiet();
    std::fs::read_dir(w.dir.path().join("dev").join("drive").join("chunks")).map_or(0, |d| d.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).count())
}

// "Free up space" takes a file's kept chunks off the disk at once; one open,
// or with a change not committed, keeps them until that ends, and then they
// go at the worker's next turn (files-drive.md, The cache, eviction and pinning)
#[test]
fn free_up_space_takes_kept_chunks_off_now_or_when_closed_and_committed() {
    let mut w = world();
    let (a, b, c) = (data(700_000, 21), data(500_000, 22), data(400_000, 23));
    w.put_up(&[("a.bin", &a), ("b.bin", &b), ("c.bin", &c)]);
    for n in ["a.bin", "b.bin", "c.bin"] {
        w.read_all(&["Files", n]).unwrap();
    }
    let id = |n: &str| Id::own(n.as_bytes(), false);
    let before = chunk_files(&w);
    assert!(w.fs.kept.bytes_of(&id("a.bin")) > 0 && before >= 3);
    // nothing holds it: off the disk now
    assert_eq!(w.fs.free_up(&[id("a.bin")]), [id("a.bin")]);
    assert_eq!(w.fs.kept.bytes_of(&id("a.bin")), 0);
    assert!(chunk_files(&w) < before, "its chunks left the disk");
    w.fake.offline.store(true, Ordering::SeqCst);
    assert_eq!(w.read_all(&["Files", "a.bin"]), Err(Errno::EIO), "no copy left to open offline");
    w.fake.offline.store(false, Ordering::SeqCst);
    // open: kept until it is closed
    let (fh, _) = w.fs.open(w.ino(&["Files", "b.bin"]), 0, 0).unwrap();
    assert!(w.fs.free_up(&[id("b.bin")]).is_empty());
    assert!(w.fs.kept.bytes_of(&id("b.bin")) > 0, "open: still here");
    assert!(w.fs.freed_later(&|_| false).is_empty());
    w.fs.release(fh).unwrap();
    let room = Room { free: 1 << 40, total: 1 << 41 };
    let snap = w.fs.snap();
    turn_cache(&w.fs, &mut w.fake.cache.lock().unwrap(), &snap, room, 0);
    assert_eq!(w.fs.kept.bytes_of(&id("b.bin")), 0, "closed: gone at the next turn");
    assert!(!w.fake.cache.lock().unwrap().is_kept(&id("b.bin")), "and no longer counted");
    // a change not committed: kept until it is
    let (fh, _) = w.fs.open(w.ino(&["Files", "c.bin"]), WRITE, 0).unwrap();
    w.fs.write(fh, 0, b"changed").unwrap();
    w.fs.release(fh).unwrap();
    assert!(w.fs.free_up(&[id("c.bin")]).is_empty());
    assert!(w.fs.freed_later(&|_| false).is_empty(), "not committed yet");
    assert!(w.fs.kept.bytes_of(&id("c.bin")) > 0);
    w.commit(SETTLE + 1);
    assert_eq!(w.fs.freed_later(&|_| false), [id("c.bin")]);
    assert_eq!(w.fs.kept.bytes_of(&id("c.bin")), 0);
    // kept again before it was let go: it stays
    let (fh, _) = w.fs.open(w.ino(&["Files", "b.bin"]), 0, 0).unwrap();
    w.fs.read(fh, 0, 4096).unwrap();
    assert!(w.fs.free_up(&[id("b.bin")]).is_empty());
    w.fs.release(fh).unwrap();
    assert!(w.fs.freed_later(&|_| true).is_empty());
    assert!(w.fs.kept.bytes_of(&id("b.bin")) > 0, "pinned again: kept");
}

// The rows' notes from the Linux layer (drive_notes.rs): a closed change
// waiting to upload, its percent while it goes up, then nothing; a change
// in a view-only space refused at once, and one the edge refused kept here
// marked view only
#[test]
fn rows_say_waiting_syncing_and_view_only() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let mut was = std::collections::HashSet::new();
    w.write_new(&["Files"], "up.bin", &data(600_000, 31));
    tell_waiting(&w.fs, &mut was);
    let at = Spot::own("up.bin");
    assert!(w.fake.told.lock().unwrap().contains(&Notice::Waiting(at.clone(), true)), "waiting to upload");
    w.fake.told.lock().unwrap().clear();
    w.commit(SETTLE + 1);
    let told = std::mem::take(&mut *w.fake.told.lock().unwrap());
    let pcts: Vec<Option<u8>> = told
        .iter()
        .filter_map(|n| match n {
            Notice::Syncing(s, p) if *s == at => Some(*p),
            _ => None,
        })
        .collect();
    assert!(pcts.len() >= 2, "{pcts:?}");
    assert_eq!(pcts[pcts.len() - 2], Some(100), "{pcts:?}");
    assert_eq!(pcts.last(), Some(&None), "done: no longer syncing");
    assert!(pcts.windows(2).all(|p| p[1].is_none() || p[0] <= p[1]), "{pcts:?}");
    assert_eq!(w.stored("up.bin").map(|b| b.len()), Some(600_000));
    tell_waiting(&w.fs, &mut was);
    assert_eq!(*w.fake.told.lock().unwrap(), [Notice::Waiting(at, false)], "up: no longer waiting");
    // a view-only space: refused at once, and said
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
    w.with_space(Some(Rung::Read));
    w.fake.told.lock().unwrap().clear();
    let acme = w.ino(&["Files", "Acme"]);
    assert_eq!(w.fs.create(acme, OsStr::new("x.txt"), 0).err(), Some(Errno::EROFS));
    let plan = w.ino(&["Files", "Acme", "plan.txt"]);
    assert_eq!(w.fs.open(plan, WRITE, 0).err(), Some(Errno::EROFS));
    assert_eq!(w.fs.unlink(acme, OsStr::new("plan.txt"), 0), Err(Errno::EROFS));
    let (x, p) = (Spot::space(ACME, "x.txt"), Spot::space(ACME, "plan.txt"));
    assert_eq!(*w.fake.told.lock().unwrap(), [Notice::ViewOnly(x, false), Notice::ViewOnly(p.clone(), false), Notice::ViewOnly(p, false)]);
    // the edge refusing a change, or the space read only by now: kept here,
    // marked view only; anything else is a sync error
    let ro = commonty_drive::stage::Refused::ReadOnly.to_string();
    let f = Spot::space(ACME, "f.txt");
    assert_eq!(refused_notice(f.clone(), ro.clone()), Notice::ViewOnly(f.clone(), true));
    assert_eq!(refused_notice(f.clone(), "this member may only read".into()), Notice::ViewOnly(f.clone(), true));
    assert_eq!(refused_notice(Spot::own("f.txt"), ro.clone()), Notice::Refused(Spot::own("f.txt"), ro));
    assert_eq!(refused_notice(f.clone(), "too many files".into()), Notice::Refused(f, "too many files".into()));
}

// A pinned file's download says how far it is, then nothing
#[test]
fn a_pinned_download_says_its_percent() {
    use super::linux::fetch_pinned;
    let mut w = world();
    w.put_up(&[("big.bin", &data(3_000_000, 32))]);
    let ino = w.ino(&["Files", "big.bin"]);
    w.fs.setxattr(ino, OsStr::new(KEEP), b"1").unwrap();
    let snap = w.fs.snap();
    let room = Room { free: 1 << 40, total: 1 << 41 };
    let fetch = turn_cache(&w.fs, &mut w.fake.cache.lock().unwrap(), &snap, room, 0);
    w.fake.told.lock().unwrap().clear();
    assert_eq!(fetch_pinned(&w.fs, &snap, &fetch, &|| false).len(), 1);
    let at = Spot::own("big.bin");
    let pcts: Vec<Option<u8>> = w
        .fake
        .told
        .lock()
        .unwrap()
        .iter()
        .filter_map(|n| match n {
            Notice::Syncing(s, p) if *s == at => Some(*p),
            _ => None,
        })
        .collect();
    assert!(pcts.len() >= 3, "{pcts:?}");
    assert_eq!(&pcts[pcts.len() - 2..], [Some(100), None]);
}

// A file written anew over one being written (an editor's save: open with
// O_TRUNC, or a truncate then an open, as the kernel does without atomic
// O_TRUNC), then appended: the new bytes alone, nothing of the old
#[test]
fn truncated_then_appended_reads_the_new_bytes_alone() {
    let mut w = world();
    w.put_up(&[("keep.txt", b"k")]);
    for (n, how) in [(0, 0), (1, 1), (2, 2), (3, 3)] {
        let by_setattr = how == 1;
        let name = format!("f{n}.txt");
        w.write_new(&["Files"], &name, b"written through the kernel");
        let ino = w.ino(&["Files", &name]);
        // a reader still holding the old bytes
        let (old, _) = w.fs.open(ino, 0, 0).unwrap();
        // the kernel's create on a name that is there, without O_EXCL
        let (_, created) = w.fs.create_open(w.ino(&["Files"]), OsStr::new(&name), WRITE, 0).unwrap();
        w.fs.release(created).unwrap();
        assert_eq!(w.fs.create_open(w.ino(&["Files"]), OsStr::new(&name), WRITE | 0o200, 0).map(|_| ()), Err(Errno::EEXIST));
        let fh = if by_setattr {
            w.fs.set_size(ino, 0, None, 0).unwrap();
            w.fs.open(ino, WRITE, 0).unwrap().0
        } else if how == 3 {
            // as the kernel sends O_TRUNC without atomic O_TRUNC: the open,
            // then the size set apart from it, then the open's writes
            let fh = w.fs.open(ino, WRITE, 0).unwrap().0;
            w.fs.set_size(ino, 0, None, 0).unwrap();
            fh
        } else if how == 2 {
            w.fs.create_open(w.ino(&["Files"]), OsStr::new(&name), WRITE | TRUNC, 0).unwrap().1
        } else {
            w.fs.open(ino, WRITE | TRUNC, 0).unwrap().0
        };
        assert_eq!(w.fs.getattr(ino).unwrap().size, 0, "{name}");
        w.fs.write(fh, 0, b"short").unwrap();
        w.fs.release(fh).unwrap();
        let (fh, _) = w.fs.open(ino, WRITE, 0).unwrap();
        w.fs.write(fh, 5, b" and more").unwrap();
        w.fs.release(fh).unwrap();
        assert_eq!(w.fs.getattr(ino).unwrap().size, 14, "{name}");
        assert_eq!(w.read_all(&["Files", &name]).unwrap(), b"short and more", "{name}");
        w.fs.release(old).unwrap();
    }
}

// A move out of a space the person may only view is a copy (files-drive.md,
// Spaces and permissions): the file lands in their own files and the space
// keeps it; a move within that space is still refused at once
#[test]
fn a_move_out_of_a_view_only_space_is_a_copy() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
    w.with_space(Some(Rung::Read));
    let (acme, files) = (w.ino(&["Files", "Acme"]), w.ino(&["Files"]));
    assert_eq!(w.fs.rename(acme, OsStr::new("plan.txt"), acme, OsStr::new("p.txt"), false, false, 0), Err(Errno::EROFS), "within: refused");
    w.fs.rename(acme, OsStr::new("plan.txt"), files, OsStr::new("plan.txt"), false, false, 0).unwrap();
    let plan = w.fs.stage.lock().unwrap().plan(&w.fs.snap().tree, w.later(SETTLE_DELETE + 1));
    assert!(matches!(plan.iter().map(|p| &p.op).collect::<Vec<_>>()[..], [commonty_drive::stage::Op::Copy { from, to, .. }] if *from == Spot::space(ACME, "plan.txt") && *to == Spot::own("plan.txt")), "a copy, and no deletion in the space");
    w.commit_space(1, Rung::Read);
    assert_eq!(w.space.bytes(&Spot::own("plan.txt")), Some(&b"the plan"[..]), "copied into one's own files");
    assert_eq!(w.space.bytes(&Spot::space(ACME, "plan.txt")), Some(&b"the plan"[..]), "the space keeps its file");
    assert_eq!(w.names(acme), ["plan.txt"]);
}

// A file copied into a family space with its boxes not answering (a first
// device's log: the users service busy, a recovery commitment pending, a
// shared file still being protected, 767 tries in a row): over a simulated
// hour the space is asked a few dozen times, never on every turn; the file
// shows as waiting to upload; after the app is closed and opened again and
// unlocked it is in the folder still, and once the boxes answer it commits
// to the space and its staged copy goes (files-drive.md, Changes both ways)
#[test]
fn a_file_put_in_a_space_with_its_boxes_away_waits_and_outlives_a_restart() {
    use super::linux::{due, finish_pass, run_own, run_spaces, take, take_leftovers};
    use commonty_drive::retry::Retry;
    for why in ["the users service refused (503): busy: try again", "recovery commitment is pending verified data placement", "corrupt file: recovery chunk missing"] {
        let mut w = world();
        w.put_up(&[("mine.txt", b"mine")]);
        w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
        w.with_space(Some(Rung::Write));
        w.write_new(&["Files", "Acme"], "family.jpg", b"not sent yet");
        w.space.away.insert(Root::Space(ACME.into()));
        w.space.why_later = Some(why.into());
        let retry = std::sync::Mutex::new(Retry::new());
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        let mut chance = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 1000) as f64 / 1000.0
        };
        // the worker's turns, one a second, for an hour
        let start = T0 + SETTLE + 1;
        let mut passes = 0;
        for sec in 0..3600 {
            let (now, ms) = (start + sec, (start + sec) * 1000);
            let held = retry.lock().unwrap().held(ms);
            if !due(&w.fs, &held, now) {
                continue;
            }
            passes += 1;
            let mut batch = take(&w.fs, now);
            batch.hold(held.iter().cloned());
            run_own(&w.fs, &mut batch, &mut w.c);
            run_spaces(&mut batch, &mut Through { mem: &mut w.space, fs: &w.fs });
            let r = finish_pass(&w.fs, &retry, batch, &held, now, ms, chance());
            assert!(r.committed.is_empty(), "{why}");
        }
        let asked = w.space.calls.len();
        assert!((8..=30).contains(&asked) && passes == asked, "{why}: asked {asked} times in an hour ({passes} passes)");
        let mut was = std::collections::HashSet::new();
        tell_waiting(&w.fs, &mut was);
        assert!(was.contains(&Spot::space(ACME, "family.jpg")), "{why}: shown as waiting");
        // the app closed an hour on: the file is staged, sealed; then
        // opened, locked
        w.fake.now.store(start + 3600, Ordering::SeqCst);
        keep_staged(&w.fs, &w.dir.path().join("dev"), start + 3600);
        let staged = commonty_storage::staging::items(&w.dir.path().join("dev")).unwrap();
        assert_eq!(staged.len(), 1, "{why}");
        let mut fs = Fs::new(&w.dir.path().join("dev").join("drive"), w.fake.clone());
        fs.locked_wait = Duration::from_millis(300);
        w.fs = Arc::new(fs);
        // locked after the restart: the folder is never shown empty
        assert_eq!(w.fs.readdir(1).err(), Some(Errno::EACCES), "{why}: the top not known, not empty");
        assert_eq!(w.fs.lookup(1, OsStr::new("Files")).err(), Some(Errno::EACCES), "{why}: Files not known, not missing");
        // unlocked: one's own saves taken in, the space's back in the folder
        take_leftovers(&std::sync::Mutex::new(Some(staged)), &w.fs, &mut w.c);
        // a worker's clean-up before the space is listed again keeps it
        drop_staged(&w.fs, &w.dir.path().join("dev"));
        assert_eq!(commonty_storage::staging::items(&w.dir.path().join("dev")).unwrap().len(), 1, "{why}: its staged copy kept");
        w.with_space(Some(Rung::Write));
        w.fs.record_restored(start + 3600);
        assert_eq!(w.names(w.ino(&["Files", "Acme"])), ["family.jpg", "plan.txt"], "{why}: there again");
        assert_eq!(w.read_all(&["Files", "Acme", "family.jpg"]).unwrap(), b"not sent yet");
        // the boxes answer: committed to the space, and the staged copy goes
        w.space.away.clear();
        w.commit_space(SETTLE + 1, Rung::Write);
        assert_eq!(w.space.bytes(&Spot::space(ACME, "family.jpg")), Some(&b"not sent yet"[..]), "{why}");
        assert!(commonty_storage::staging::items(&w.dir.path().join("dev")).unwrap().is_empty(), "{why}");
    }
}

// The drive's state after a restart and a staged space save read back
fn restarted_with_a_space_save(w: &mut World, name: &str) -> Vec<String> {
    use super::linux::take_leftovers;
    w.put_up(&[("mine.txt", b"mine")]);
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
    w.with_space(Some(Rung::Write));
    w.write_new(&["Files", "Acme"], name, b"not sent yet");
    keep_staged(&w.fs, &w.dir.path().join("dev"), T0 + 1);
    let staged = commonty_storage::staging::items(&w.dir.path().join("dev")).unwrap();
    let mut fs = Fs::new(&w.dir.path().join("dev").join("drive"), w.fake.clone());
    fs.locked_wait = Duration::from_millis(300);
    w.fs = Arc::new(fs);
    take_leftovers(&std::sync::Mutex::new(Some(staged.clone())), &w.fs, &mut w.c);
    staged
}

// A device removed from a space (or the account) after a restart: what was
// read back of its unsent files goes with everything else, never brought
// back into the folder (files-drive.md, Threats: a revoked device)
#[test]
fn threat_revoked_after_a_restart_brings_nothing_back() {
    let mut w = world();
    restarted_with_a_space_save(&mut w, "family.jpg");
    w.fs.revoked();
    w.with_space(Some(Rung::Write));
    w.fs.record_restored(T0 + 2);
    assert_eq!(w.names(w.ino(&["Files", "Acme"])), ["plan.txt"]);
    assert!(w.fs.ids_in_use().is_empty());
}

// A space now view only after a restart: the unsent file stays on this
// device and the person is told, once; nothing is dropped
#[test]
fn a_space_view_only_after_a_restart_keeps_the_unsent_file_and_says_so() {
    let mut w = world();
    restarted_with_a_space_save(&mut w, "family.jpg");
    w.fake.told.lock().unwrap().clear();
    w.with_space(Some(Rung::Read));
    w.fs.record_restored(T0 + 2);
    w.fs.record_restored(T0 + 3);
    assert_eq!(*w.fake.told.lock().unwrap(), [Notice::ViewOnly(Spot::space(ACME, "family.jpg"), true)]);
    drop_staged(&w.fs, &w.dir.path().join("dev"));
    assert_eq!(commonty_storage::staging::items(&w.dir.path().join("dev")).unwrap().len(), 1, "its bytes kept");
    assert_eq!(w.fs.ids_in_use().len(), 1);
}

// A file written while its space was out of reach, staged, then deleted by
// the person before it went: its staged copy leaves at once (locked or
// offline too), so after a restart nothing comes back and nothing is sent
#[test]
fn a_file_deleted_before_it_went_never_comes_back_after_a_restart() {
    use super::linux::take_leftovers;
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
    w.with_space(Some(Rung::Write));
    w.space.away.insert(Root::Space(ACME.into()));
    w.write_new(&["Files", "Acme"], "oops.jpg", b"not to be shared");
    let dev = w.dir.path().join("dev");
    keep_staged(&w.fs, &dev, T0 + 1);
    assert_eq!(commonty_storage::staging::items(&dev).unwrap().len(), 1);
    w.fs.unlink(w.ino(&["Files", "Acme"]), OsStr::new("oops.jpg"), 0).unwrap();
    // the worker's turn: no commit is due while the space is away
    keep_staged(&w.fs, &dev, T0 + 2);
    drop_staged(&w.fs, &dev);
    let staged = commonty_storage::staging::items(&dev).unwrap();
    assert!(staged.is_empty(), "gone from the staging at once");
    let mut fs = Fs::new(&dev.join("drive"), w.fake.clone());
    fs.locked_wait = Duration::from_millis(300);
    w.fs = Arc::new(fs);
    take_leftovers(&std::sync::Mutex::new(Some(staged)), &w.fs, &mut w.c);
    w.space.away.clear();
    w.with_space(Some(Rung::Write));
    w.fs.record_restored(T0 + 3);
    w.commit_space(SETTLE + 1, Rung::Write);
    assert_eq!(w.names(w.ino(&["Files", "Acme"])), ["plan.txt"], "nothing restored");
    assert!(w.space.bytes(&Spot::space(ACME, "oops.jpg")).is_none(), "nothing sent");
}

// The worker's clean-up landing in the moment a scratch can be seen and its
// caller has not gone on (the hook below runs it there, every round), and
// clean-ups on two other threads meanwhile
fn cleaning_between(fs: &Arc<Fs>, dev: &std::path::Path) -> impl Drop {
    struct Off;
    impl Drop for Off {
        fn drop(&mut self) {
            super::fs::BETWEEN.with(|b| *b.borrow_mut() = None);
        }
    }
    let (fs, dev) = (Arc::downgrade(fs), dev.to_path_buf());
    super::fs::BETWEEN.with(|b| {
        *b.borrow_mut() = Some(Box::new(move || {
            if let Some(fs) = fs.upgrade() {
                drop_staged(&fs, &dev);
            }
        }))
    });
    Off
}

fn cleaners(fs: &Arc<Fs>, dev: &std::path::Path, stop: &Arc<AtomicBool>) -> Vec<std::thread::JoinHandle<()>> {
    (0..2)
        .map(|_| {
            let (fs, dev, stop) = (fs.clone(), dev.to_path_buf(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    drop_staged(&fs, &dev);
                    // a worker's turn, often: never a tight loop on the locks
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
            })
        })
        .collect()
}

// Saves read back after a restart while the worker's clean-up runs: a save
// being read back is never taken before it is recorded as read back, so no
// file that was never sent goes missing
#[test]
fn threat_a_save_read_back_is_never_taken_by_a_cleanup_meanwhile() {
    let w = world();
    let dev = w.dir.path().join("dev");
    let stop = Arc::new(AtomicBool::new(false));
    let others = cleaners(&w.fs, &dev, &stop);
    let _between = cleaning_between(&w.fs, &dev);
    let body = data(64 << 10, 41);
    for i in 0..200 {
        let path = format!("Family/{i}.jpg");
        let mut st = commonty_storage::staging::stage(&dev, &commonty_storage::staging::space_path(ACME, &path), None, T0).unwrap();
        std::io::Write::write_all(&mut st, &body[..1024]).unwrap();
        let item = st.finish().unwrap();
        w.fs.restore(Spot::space(ACME, &path), None, &mut &body[..], item.clone()).unwrap();
        let back = w.fs.ids_in_use().into_iter().find(|id| w.fs.scratch(*id).is_some_and(|s| s.durable().is_some_and(|(n, _)| n == item)));
        assert!(back.is_some(), "round {i}: the save read back was taken");
        assert!(dev.join(commonty_storage::staging::STAGING).join(&item).exists(), "round {i}: its staged copy went");
    }
    stop.store(true, Ordering::SeqCst);
    for c in others {
        c.join().unwrap();
    }
}

// A file being written while the clean-up runs: its bytes are counted from
// its first write, never taken before it is staged
#[test]
fn threat_a_file_being_written_is_never_taken_by_a_cleanup_meanwhile() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let dev = w.dir.path().join("dev");
    let stop = Arc::new(AtomicBool::new(false));
    let others = cleaners(&w.fs, &dev, &stop);
    let _between = cleaning_between(&w.fs, &dev);
    for i in 0..200 {
        let name = format!("new {i}.txt");
        let bytes = format!("written {i}");
        w.write_new(&["Files"], &name, bytes.as_bytes());
        assert_eq!(w.read_all(&["Files", &name]).unwrap(), bytes.as_bytes(), "round {i}");
    }
    stop.store(true, Ordering::SeqCst);
    for c in others {
        c.join().unwrap();
    }
}

// A day of saves (a file written every few minutes, some written over, the
// worker's turns between, commits as they settle): once all are committed
// nothing is left of them on the disk, neither scratches nor staged copies
// (the clean-up on every turn takes what no change needs, drop_staged)
#[test]
fn a_day_of_saves_leaves_nothing_behind() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let dev = w.dir.path().join("dev");
    let files = |dir: &std::path::Path| std::fs::read_dir(dir).map_or(0, |d| d.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).count());
    for i in 0..288 {
        // every five minutes, ten names written in turn
        let name = format!("note {}.txt", i % 10);
        let bytes = format!("save {i}");
        let (_, fh) = w.fs.create(w.ino(&["Files"]), OsStr::new(&format!("tmp {i}")), 0).unwrap();
        w.fs.write(fh, 0, bytes.as_bytes()).unwrap();
        w.fs.release(fh).unwrap();
        w.fs.rename(w.ino(&["Files"]), OsStr::new(&format!("tmp {i}")), w.ino(&["Files"]), OsStr::new(&name), false, false, 0).unwrap();
        keep_staged(&w.fs, &dev, T0 + i * 300);
        drop_staged(&w.fs, &dev);
        if i % 12 == 11 {
            w.commit(SETTLE_DELETE + 1);
        }
    }
    w.commit(SETTLE_DELETE + 1);
    keep_staged(&w.fs, &dev, T0 + 288 * 300);
    drop_staged(&w.fs, &dev);
    assert_eq!(w.stored("note 7.txt").unwrap(), b"save 287");
    assert_eq!(files(&dev.join("drive").join("scratch")), 0, "no scratch left");
    assert!(commonty_storage::staging::items(&dev).unwrap().is_empty(), "no staged copy left");
}

// Durable writes (files-drive.md, Reading and writing without blocking):
// once close or fsync has returned, the bytes survive the app killed,
// whoever holds the file open. A kill runs nothing more of the app (no
// worker turn, no clean-up, no drop); what it wrote stays on the disk, as
// the page cache keeps it. Started again and unlocked, every file reads as
// promised: per byte what its last fsync or close held, or what was written
// after (that may or may not survive, as on any disk)

// the app killed, then started again and unlocked, as the app does
fn killed_and_started_again(w: &mut World) {
    let storage = w.dir.path().join("dev");
    let mut fs = Fs::new(&storage.join("drive"), w.fake.clone());
    fs.locked_wait = Duration::from_millis(300);
    // nothing of the killed process runs again, its drops neither
    std::mem::forget(std::mem::replace(&mut w.fs, Arc::new(fs)));
    let staged = commonty_storage::staging::items(&storage).unwrap();
    super::linux::take_leftovers(&std::sync::Mutex::new(Some(staged)), &w.fs, &mut w.c);
    w.refresh();
    w.fs.record_restored(w.fake.now());
}

// each byte as last synced, or as written since; the length one of the two
fn as_promised(got: &[u8], synced: &[u8], now: &[u8]) -> bool {
    (got.len() == synced.len() || got.len() == now.len())
        && got.iter().enumerate().all(|(i, b)| synced.get(i).is_some_and(|s| s == b) || now.get(i).is_some_and(|n| n == b) || (*b == 0 && i >= synced.len().min(now.len())))
}

// a program's open file, with what it holds and what it last synced
struct Open {
    fh: u64,
    now: Vec<u8>,
    synced: Vec<u8>,
}

impl Open {
    fn write(&mut self, w: &World, at: usize, b: &[u8]) {
        w.fs.write(self.fh, at as u64, b).unwrap();
        if self.now.len() < at + b.len() {
            self.now.resize(at + b.len(), 0);
        }
        self.now[at..at + b.len()].copy_from_slice(b);
    }
    fn fsync(&mut self, w: &World) {
        w.fs.fsync(self.fh).unwrap();
        self.synced = self.now.clone();
    }
    // close as the program sees it: the kernel's flush has answered (the
    // release comes later, on its own)
    fn close(&mut self, w: &World) {
        w.fs.flush(self.fh).unwrap();
        self.synced = self.now.clone();
    }
}

fn open_new(w: &World, dir: &[&str], name: &str) -> Open {
    let (_, fh) = w.fs.create(w.ino(dir), OsStr::new(name), 0).unwrap();
    Open { fh, now: vec![], synced: vec![] }
}

fn open_old(w: &World, path: &[&str], was: &[u8]) -> Open {
    let (fh, _) = w.fs.open(w.ino(path), WRITE, 0).unwrap();
    Open { fh, now: was.to_vec(), synced: was.to_vec() }
}

#[test]
fn a_file_fsynced_and_still_open_survives_a_kill() {
    let mut w = world();
    let old = data(300_000, 61);
    w.put_up(&[("big.db", &old)]);
    let mut new = open_new(&w, &["Files"], "notes.db");
    new.write(&w, 0, b"the first page");
    new.fsync(&w);
    new.write(&w, 14, b" and more, not synced");
    let mut big = open_old(&w, &["Files", "big.db"], &old);
    big.write(&w, 70_000, &data(5_000, 62));
    big.fsync(&w);
    killed_and_started_again(&mut w);
    let got = w.read_all(&["Files", "notes.db"]).expect("the new file is there");
    assert!(as_promised(&got, &new.synced, &new.now), "notes.db: {:?}", String::from_utf8_lossy(&got));
    let got = w.read_all(&["Files", "big.db"]).unwrap();
    assert!(as_promised(&got, &big.synced, &big.now), "big.db as synced");
    w.commit(SETTLE + 1);
    assert!(as_promised(&w.stored("notes.db").expect("sent once the boxes answer"), &new.synced, &new.now));
    assert_eq!(w.stored("big.db").unwrap(), big.synced);
}

#[test]
fn a_file_closed_a_moment_ago_survives_a_kill() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let mut f = open_new(&w, &["Files"], "letter.txt");
    f.write(&w, 0, b"Dear Lingyun,");
    f.close(&w);
    // no worker turn, not even the release: the kill comes first
    killed_and_started_again(&mut w);
    assert_eq!(w.read_all(&["Files", "letter.txt"]).expect("there after the kill"), b"Dear Lingyun,");
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("letter.txt").unwrap(), b"Dear Lingyun,");
}

// an editor's save: the new text to a file beside it, synced and closed,
// then renamed over the old one; the kill after each step
#[test]
fn a_file_renamed_over_another_survives_a_kill() {
    for kill_after in 0..2 {
        let mut w = world();
        w.put_up(&[("report.txt", b"the old report")]);
        let mut tmp = open_new(&w, &["Files"], ".report.txt.swp");
        tmp.write(&w, 0, b"the new report");
        tmp.fsync(&w);
        tmp.close(&w);
        if kill_after == 1 {
            let files = w.ino(&["Files"]);
            w.fs.rename(files, OsStr::new(".report.txt.swp"), files, OsStr::new("report.txt"), false, false, 0).unwrap();
        }
        killed_and_started_again(&mut w);
        let report = w.read_all(&["Files", "report.txt"]).unwrap();
        let beside = w.fs.lookup(w.ino(&["Files"]), OsStr::new(".report.txt.swp")).ok().and_then(|_| w.read_all(&["Files", ".report.txt.swp"]).ok());
        // the new text is never lost: in place, or still beside it
        assert!(report == b"the new report" || beside.as_deref() == Some(&b"the new report"[..]), "kill after step {kill_after}: {:?}", String::from_utf8_lossy(&report));
    }
}

// A database written all the time, as SQLite writes one: with a rollback
// journal (pages saved to the journal, synced, the database changed in
// place, synced, the journal emptied), and with a write-ahead log (frames
// appended and synced, then copied into the database at a checkpoint, the
// log cut). The kill after every step; each file as promised after it
fn database_run(wal: bool, kill_after: usize) -> bool {
    let mut w = world();
    let page = |n: u8| vec![n; 4096];
    let old: Vec<u8> = [page(1), page(2), page(3)].concat();
    w.put_up(&[("app.sqlite", &old)]);
    let mut db = open_old(&w, &["Files", "app.sqlite"], &old);
    let side = if wal { "app.sqlite-wal" } else { "app.sqlite-journal" };
    let mut log = open_new(&w, &["Files"], side);
    let mut more = true;
    for step in 0..kill_after {
        match (wal, step) {
            (false, 0) => log.write(&w, 0, &[page(2), page(3)].concat()),
            (false, 1) => log.fsync(&w),
            (false, 2) => db.write(&w, 4096, &[page(7), page(8)].concat()),
            (false, 3) => db.fsync(&w),
            (false, 4) => log.write(&w, 0, &[0u8; 512]),
            (false, 5) => log.fsync(&w),
            (true, 0) => log.write(&w, 0, &[page(7), page(8)].concat()),
            (true, 1) => log.fsync(&w),
            (true, 2) => log.write(&w, 8192, &page(9)),
            (true, 3) => log.fsync(&w),
            (true, 4) => db.write(&w, 4096, &[page(7), page(9)].concat()),
            (true, 5) => db.fsync(&w),
            (true, 6) => {
                w.fs.set_size(w.ino(&["Files", side]), 0, Some(log.fh), 0).unwrap();
                log.now.clear();
                log.fsync(&w);
            }
            _ => more = false,
        }
    }
    killed_and_started_again(&mut w);
    let kind = if wal { "with a write-ahead log" } else { "with a journal" };
    let got = w.read_all(&["Files", "app.sqlite"]).unwrap();
    assert!(as_promised(&got, &db.synced, &db.now), "{kind}, killed after step {kill_after}: the database");
    if !log.synced.is_empty() {
        let got = w.read_all(&["Files", side]).unwrap_or_else(|e| panic!("{kind}, killed after step {kill_after}: {side} gone: {e:?}"));
        assert!(as_promised(&got, &log.synced, &log.now), "{kind}, killed after step {kill_after}: {side}");
    }
    more
}

#[test]
fn a_database_with_a_journal_survives_a_kill_at_every_step() {
    let mut k = 0;
    while database_run(false, k) {
        k += 1;
    }
}

#[test]
fn a_database_with_a_write_ahead_log_survives_a_kill_at_every_step() {
    let mut k = 0;
    while database_run(true, k) {
        k += 1;
    }
}

// A save closed and on its way to the boxes when the app is killed: the
// boxes refuse part way; after the restart the file is there, whole, and
// sent once they answer
#[test]
fn a_file_whose_upload_was_cut_half_way_survives_a_kill() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let body = data(3_000_000, 63);
    let mut f = open_new(&w, &["Files"], "video.mp4");
    f.write(&w, 0, &body);
    f.close(&w);
    w.fs.release(f.fh).unwrap();
    for b in &w.boxes[..2] {
        b.inner.fail_puts.store(true, Ordering::SeqCst);
    }
    let now = w.later(SETTLE + 1);
    commit_with(&w.fs, &mut w.c, &mut Through { mem: &mut w.space, fs: &w.fs }, now);
    killed_and_started_again(&mut w);
    assert_eq!(w.read_all(&["Files", "video.mp4"]).expect("there after the kill"), body);
    for b in &w.boxes {
        b.inner.fail_puts.store(false, Ordering::SeqCst);
    }
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("video.mp4").unwrap(), body);
}

// What durable writes cost (files-drive.md, Durable writes): fsyncs a second
// of a small write each, and 10,000 small files written and closed, through
// the drive and on the plain disk beside it. Run by hand:
// cargo test -p commonty-app --lib -- --ignored measure_durable_costs --nocapture
#[test]
#[ignore]
fn measure_durable_costs() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let plain = w.dir.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let rounds = 500;
    // a small write then fsync, again and again (a database's commits)
    let t = Instant::now();
    let f = std::fs::File::create(plain.join("db")).unwrap();
    for i in 0..rounds {
        std::os::unix::fs::FileExt::write_all_at(&f, &[i as u8; 4096], (i % 16) * 4096).unwrap();
        f.sync_data().unwrap();
    }
    let disk_fsync = rounds as f64 / t.elapsed().as_secs_f64();
    let (_, fh) = w.fs.create(w.ino(&["Files"]), OsStr::new("db"), 0).unwrap();
    let t = Instant::now();
    for i in 0..rounds {
        w.fs.write(fh, (i % 16) * 4096, &[i as u8; 4096]).unwrap();
        w.fs.fsync(fh).unwrap();
    }
    let drive_fsync = rounds as f64 / t.elapsed().as_secs_f64();
    w.fs.release(fh).unwrap();
    let files = 10_000;
    let t = Instant::now();
    drop(f);
    for i in 0..files {
        let mut g = std::fs::File::create(plain.join(format!("f{i}"))).unwrap();
        std::io::Write::write_all(&mut g, &[7u8; 2000]).unwrap();
    }
    let disk_copy = t.elapsed().as_secs_f64();
    let dir = w.ino(&["Files"]);
    let t = Instant::now();
    for i in 0..files {
        let (_, fh) = w.fs.create(dir, OsStr::new(&format!("f{i}")), 0).unwrap();
        w.fs.write(fh, 0, &[7u8; 2000]).unwrap();
        w.fs.flush(fh).unwrap();
        w.fs.release(fh).unwrap();
    }
    let drive_copy = t.elapsed().as_secs_f64();
    println!("durable costs: fsyncs a second, disk {disk_fsync:.0}, drive {drive_fsync:.0}; 10,000 files of 2 KB written and closed, disk {disk_copy:.2} s, drive {drive_copy:.2} s");
}

// A power cut after a close and before the flush that follows it: the
// blocks of the last write did not reach the disk, its record did. The
// record does not match the blocks there, the one before it is taken: the
// file as last flushed, whole, never a mix
#[test]
fn a_power_cut_before_the_flush_after_a_close_gives_the_file_before() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let mut f = open_new(&w, &["Files"], "plan.txt");
    let first = [vec![1u8; 70_000], vec![2u8; 10]].concat();
    f.write(&w, 0, &first);
    f.fsync(&w);
    f.write(&w, 0, &[9u8; 100]);
    f.close(&w);
    // the cut: the last block written never reached the disk
    let dir = w.dir.path().join("dev").join("drive").join("scratch");
    let scratch = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).max_by_key(|p| std::fs::metadata(p).map_or(0, |m| m.len())).unwrap();
    let len = std::fs::metadata(&scratch).unwrap().len();
    let place = 16 + (64 << 10) + commonty_storage::crypto::OVERHEAD as u64;
    std::fs::OpenOptions::new().write(true).open(&scratch).unwrap().set_len(len - place).unwrap();
    killed_and_started_again(&mut w);
    assert_eq!(w.read_all(&["Files", "plan.txt"]).unwrap(), first, "as flushed, never a mix");
}

// One's own file read back after a kill while its stored version cannot be
// read (the boxes' answers fail their checks): never shown or sent with
// holes; meanwhile other files are read, written and sent; once the boxes
// answer it is whole and goes up as it was written
#[test]
fn a_file_read_back_with_its_stored_version_away_waits_and_is_never_sent_with_holes() {
    let mut w = world();
    let old = data(300_000, 71);
    w.put_up(&[("big.db", &old), ("other.txt", b"other")]);
    let mut big = open_old(&w, &["Files", "big.db"], &old);
    big.write(&w, 70_000, &data(5_000, 72));
    big.close(&w);
    for b in &w.boxes {
        b.bad.store(true, Ordering::SeqCst);
    }
    killed_and_started_again(&mut w);
    // meanwhile: a new file written and sent, nothing of big.db
    let mut n = open_new(&w, &["Files"], "new.txt");
    n.write(&w, 0, b"made meanwhile");
    n.close(&w);
    w.fs.release(n.fh).unwrap();
    w.commit(SETTLE + 1);
    // the boxes answer: nothing of big.db was sent meanwhile
    for b in &w.boxes {
        b.bad.store(false, Ordering::SeqCst);
    }
    assert_eq!(w.stored("new.txt").unwrap(), b"made meanwhile");
    assert_eq!(w.stored("big.db").unwrap(), old, "never sent with holes");
    // then whole, back, and sent as written
    super::linux::make_whole(&w.fs, &w.c);
    w.fs.record_restored(w.fake.now());
    assert_eq!(w.read_all(&["Files", "big.db"]).unwrap(), big.now);
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("big.db").unwrap(), big.now);
}

// A save staged and gone up, then a newer version from another device: a
// kill after each step never brings the old save back over the newer one
#[test]
fn a_save_that_went_up_never_comes_back_over_a_newer_one_after_a_kill() {
    for kill_after in 0..4 {
        let mut w = world();
        w.put_up(&[("plan.txt", b"the plan")]);
        let mut f = open_old(&w, &["Files", "plan.txt"], b"the plan");
        f.write(&w, 0, b"our plan");
        f.close(&w);
        w.fs.release(f.fh).unwrap();
        let dev = w.dir.path().join("dev");
        for step in 0..kill_after {
            match step {
                0 => keep_staged(&w.fs, &dev, w.fake.now()),
                1 => w.commit(SETTLE + 1),
                _ => {
                    w.c.put("plan.txt", b"their newer plan").unwrap();
                    w.c.sync().unwrap();
                    w.refresh();
                }
            }
        }
        killed_and_started_again(&mut w);
        w.commit(SETTLE_DELETE + 1);
        if kill_after < 3 {
            w.c.put("plan.txt", b"their newer plan").unwrap();
            w.c.sync().unwrap();
            w.refresh();
            w.commit(SETTLE_DELETE + 1);
        }
        assert_eq!(w.stored("plan.txt").unwrap(), b"their newer plan", "killed after step {kill_after}: the newer one stands");
    }
}

// The flush after a close is due at most a second after it (asked of the
// flusher, not timed) and happens when due, in this build as in the
// release's (the bounds are asserted where they are set)
#[test]
fn a_closed_file_is_flushed_within_a_second() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let mut f = open_new(&w, &["Files"], "note.txt");
    f.write(&w, 0, b"kept");
    f.close(&w);
    let closed = Instant::now();
    let due = w.fs.flusher.due();
    let id = w.fs.scratches.lock().unwrap().keys().copied().max().unwrap();
    let s = w.fs.scratch(id).unwrap();
    // already flushed (the flusher was quick), or due within the second
    assert!(s.flushed() || due.is_some_and(|d| d <= closed + Duration::from_secs(1)), "due {:?} after the close", due.map(|d| d.saturating_duration_since(closed)));
    let end = Instant::now() + Duration::from_secs(30);
    while !s.flushed() {
        assert!(Instant::now() < end, "never flushed");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// The app killed while programs write through the mounted drive, again and
// again (files-drive.md, Durable writes): SQLite with a journal and with a
// write-ahead log, git committing and packing, an editor saving by rename.
// After each kill the app starts again, mounts, and what each program was
// told is done is there and whole (PRAGMA integrity_check, git fsck). No
// boxes: everything lives on this device, as on a laptop offline. Run by
// hand where FUSE is (heavy; a hundred kills each):
// cargo test -p commonty-app --lib -- --ignored killed_while_writing --test-threads=1

// The app in a child process: the drive over the device folder in
// DRIVE_CHILD_DIR, mounted at its mnt/, until it is killed
#[test]
fn drive_child() {
    let Ok(dir) = std::env::var("DRIVE_CHILD_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    let dev = dir.join("dev");
    let c = if dev.join("drive").exists() {
        Client::open(&dev).unwrap()
    } else {
        Client::init(&dev, "laptop").unwrap().0
    };
    let fake = Arc::new(Fake::default());
    fake.now.store(T0, Ordering::SeqCst);
    let fs = Arc::new(Fs::new(&dev.join("drive"), fake.clone()));
    // the unlock: what was kept from before back, then the folder known
    let open = |sealed: &[u8]| c.open_small(sealed).map_err(|e| e.to_string());
    fs.read_back_folders(&open);
    let back = fs.reopen_kept(&open);
    eprintln!("the app started: {} files read back from before", back.len());
    for (at, base, s) in back {
        fs.wait_whole(at, base, s);
    }
    super::linux::make_whole(&fs, &c);
    fs.swap(snapshot(&c, true));
    fs.record_restored(T0);
    let mnt = dir.join("mnt");
    let _ = std::fs::create_dir(&mnt);
    let _session = super::fuse::mount(fs, &mnt).unwrap();
    std::fs::write(dir.join("ready"), b"").unwrap();
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

fn killed_while_writing(mode: &str) {
    let fusermount = ["/run/wrappers/bin/fusermount3", "/usr/bin/fusermount3", "/bin/fusermount3"].into_iter().find(|p| std::path::Path::new(p).exists());
    let Some(fusermount) = fusermount.filter(|_| std::path::Path::new("/dev/fuse").exists()) else {
        eprintln!("no /dev/fuse or fusermount3 here: nothing to mount");
        return;
    };
    let rounds: u32 = std::env::var("DRIVE_KILLS").ok().and_then(|n| n.parse().ok()).unwrap_or(100);
    let work = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/drive/killwork.py");
    let dir = TempDir::new().unwrap();
    let log = dir.path().join("acked");
    let mnt = dir.path().join("mnt");
    let files = mnt.join("Files");
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15 ^ mode.len() as u64;
    let mut wait = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        Duration::from_millis(30 + seed % 900)
    };
    let applog = dir.path().join("app.log");
    let start = || {
        let _ = std::fs::remove_file(dir.path().join("ready"));
        let out = std::fs::OpenOptions::new().create(true).append(true).open(&applog).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "drive::fs_tests::drive_child", "--nocapture", "--test-threads=1"])
            .env("DRIVE_CHILD_DIR", dir.path())
            .stdout(std::process::Stdio::null())
            .stderr(out)
            .spawn()
            .unwrap();
        let t = Instant::now();
        while !dir.path().join("ready").exists() {
            assert!(t.elapsed() < Duration::from_secs(60), "the app did not start again");
            std::thread::sleep(Duration::from_millis(20));
        }
        child
    };
    let unmount = || {
        let _ = std::process::Command::new(fusermount).args(["-u", "-z"]).arg(&mnt).status();
    };
    for round in 0..rounds {
        let mut app = start();
        let check = std::process::Command::new("python3").arg(&work).args(["check", mode]).arg(&files).arg(&log).output().unwrap();
        if !check.status.success() {
            let _ = app.kill();
            let _ = app.wait();
            unmount();
            panic!("{mode}, after kill {round}: {}\nthe app said: {}", String::from_utf8_lossy(&check.stderr), std::fs::read_to_string(&applog).unwrap_or_default());
        }
        let mut writer = std::process::Command::new("python3").arg(&work).args(["write", mode]).arg(&files).arg(&log).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(wait());
        // the app killed at once, mid-write; the program loses its folder
        app.kill().unwrap();
        app.wait().unwrap();
        let _ = writer.kill();
        let _ = writer.wait();
        unmount();
    }
    let mut app = start();
    let check = std::process::Command::new("python3").arg(&work).args(["check", mode]).arg(&files).arg(&log).output().unwrap();
    let done = std::fs::read_to_string(&log).map_or(0, |l| l.split_whitespace().count());
    let _ = app.kill();
    let _ = app.wait();
    unmount();
    assert!(check.status.success(), "{mode}, at the end: {}", String::from_utf8_lossy(&check.stderr));
    assert!(done > rounds as usize / 2, "{mode}: only {done} steps acknowledged in {rounds} rounds");
    eprintln!("{mode}: {rounds} kills, {done} steps acknowledged, all there and whole");
}

#[test]
#[ignore]
fn killed_while_writing_sqlite_with_a_journal() {
    killed_while_writing("sqlite-delete");
}

#[test]
#[ignore]
fn killed_while_writing_sqlite_with_a_write_ahead_log() {
    killed_while_writing("sqlite-wal");
}

#[test]
#[ignore]
fn killed_while_writing_git_commits_and_gc() {
    killed_while_writing("git");
}

#[test]
#[ignore]
fn killed_while_writing_an_editor_saving_by_rename() {
    killed_while_writing("editor");
}

// A file opened and written five times (a new scratch over the last each
// time), the app killed: read back as last written, never an older one
#[test]
fn a_file_written_five_times_then_killed_reads_as_last_written() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let mut f = open_new(&w, &["Files"], "log.txt");
    f.write(&w, 0, b"version 1");
    f.close(&w);
    w.fs.release(f.fh).unwrap();
    for k in 2..=5 {
        let (fh, _) = w.fs.open(w.ino(&["Files", "log.txt"]), WRITE | TRUNC, 0).unwrap();
        w.fs.write(fh, 0, format!("version {k}").as_bytes()).unwrap();
        if k % 2 == 0 {
            w.fs.fsync(fh).unwrap();
        }
        w.fs.flush(fh).unwrap();
        w.fs.release(fh).unwrap();
    }
    killed_and_started_again(&mut w);
    assert_eq!(w.read_all(&["Files", "log.txt"]).unwrap(), b"version 5");
}

// A written file moved out of a shared space into one's own files, the app
// killed before and after the move (staged and not): after the restart it
// is in one's own files, never back in the space, and never lost
#[test]
fn a_file_moved_out_of_a_space_never_goes_back_after_a_kill() {
    for (staged, kill_after_move) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut w = world();
        w.put_up(&[("mine.txt", b"mine")]);
        w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
        w.with_space(Some(Rung::Write));
        let mut f = open_new(&w, &["Files", "Acme"], "private.txt");
        f.write(&w, 0, b"for me only");
        f.close(&w);
        w.fs.release(f.fh).unwrap();
        if staged {
            keep_staged(&w.fs, &w.dir.path().join("dev"), w.fake.now());
        }
        if kill_after_move {
            w.fs.rename(w.ino(&["Files", "Acme"]), OsStr::new("private.txt"), w.ino(&["Files"]), OsStr::new("private.txt"), false, false, 0).unwrap();
        }
        killed_and_started_again(&mut w);
        w.with_space(Some(Rung::Write));
        w.fs.record_restored(w.fake.now());
        let in_space = w.names(w.ino(&["Files", "Acme"])).contains(&"private.txt".to_string());
        let in_own = w.names(w.ino(&["Files"])).contains(&"private.txt".to_string());
        if kill_after_move {
            assert!(!in_space && in_own, "staged {staged}: moved out, killed: in one's own files only (space {in_space}, own {in_own})");
            assert_eq!(w.read_all(&["Files", "private.txt"]).unwrap(), b"for me only");
        } else {
            assert!(in_space, "staged {staged}: not moved yet: still in the space");
        }
    }
}

// A folder with several unsent files moved into a space, the app killed
// right after: every file there, under the space, none left behind
#[test]
fn a_folder_of_unsent_files_moved_into_a_space_survives_a_kill() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
    w.with_space(Some(Rung::Write));
    w.fs.mkdir(w.ino(&["Files"]), OsStr::new("trip"), 0).unwrap();
    for n in ["a.jpg", "b.jpg", "c.jpg"] {
        let mut f = open_new(&w, &["Files", "trip"], n);
        f.write(&w, 0, n.as_bytes());
        f.close(&w);
        w.fs.release(f.fh).unwrap();
    }
    w.fs.rename(w.ino(&["Files"]), OsStr::new("trip"), w.ino(&["Files", "Acme"]), OsStr::new("trip"), false, false, 0).unwrap();
    killed_and_started_again(&mut w);
    w.with_space(Some(Rung::Write));
    w.fs.record_restored(w.fake.now());
    for n in ["a.jpg", "b.jpg", "c.jpg"] {
        assert_eq!(w.read_all(&["Files", "Acme", "trip", n]).unwrap(), n.as_bytes(), "{n} in the space");
    }
}

// The account's keys move on between two closes (a device removed): the
// second scratch is kept under a new key sealed to the new generation, which
// the old generation's keys never open
#[test]
fn a_scratch_after_the_keys_move_on_never_opens_with_the_old_ones() {
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let mut f = open_new(&w, &["Files"], "one.txt");
    f.write(&w, 0, b"one");
    f.close(&w);
    let dev = w.dir.path().join("dev");
    let (gen, _) = commonty_storage::inbox::locked_key(&dev).unwrap();
    let fresh: [u8; 32] = commonty_storage::crypto::random_bytes().unwrap();
    std::fs::write(dev.join(commonty_storage::inbox::INBOX_KEY), commonty_storage::inbox::encode_key(gen + 1, &fresh)).unwrap();
    let mut g = open_new(&w, &["Files"], "two.txt");
    g.write(&w, 0, b"two");
    g.close(&w);
    let sealed = |name_bytes: &[u8]| {
        let ids: Vec<StageId> = w.fs.scratches.lock().unwrap().keys().copied().collect();
        ids.into_iter().filter_map(|id| w.fs.scratch(id)).find(|s| s.read(0, 3).ok().as_deref() == Some(name_bytes)).map(|s| {
            let head = std::fs::read(s.file()).unwrap();
            let n = u32::from_le_bytes(head[16..20].try_into().unwrap()) as usize;
            head[20..20 + n].to_vec()
        })
    };
    let (one, two) = (sealed(b"one").unwrap(), sealed(b"two").unwrap());
    assert_ne!(one, two, "a new key once the keys moved on");
    assert!(w.c.open_small(&one).is_ok(), "the first opens with the keys it was sealed to");
    assert!(w.c.open_small(&two).is_err(), "the second never opens with the old generation's keys");
}

// Names changed here and not sent, the app killed at once (files-drive.md,
// Durable writes): a folder made, an empty one too, is there again; a
// folder renamed is under its new name with what was in it; a folder
// deleted never comes back
#[test]
fn folder_changes_survive_a_kill() {
    let mut w = world();
    w.put_up(&[("old/kept.txt", b"kept")]);
    let files = w.ino(&["Files"]);
    w.fs.mkdir(files, OsStr::new("empty"), 0).unwrap();
    w.fs.mkdir(files, OsStr::new("repo"), 0).unwrap();
    let repo = w.ino(&["Files", "repo"]);
    w.fs.mkdir(repo, OsStr::new(".git"), 0).unwrap();
    let git = w.ino(&["Files", "repo", ".git"]);
    for d in ["objects", "refs"] {
        w.fs.mkdir(git, OsStr::new(d), 0).unwrap();
    }
    let mut head = open_new(&w, &["Files", "repo", ".git"], "HEAD");
    head.write(&w, 0, b"ref: refs/heads/main\n");
    head.close(&w);
    w.fs.mkdir(files, OsStr::new("gone"), 0).unwrap();
    w.fs.rmdir(files, OsStr::new("gone"), 0).unwrap();
    w.fs.rename(files, OsStr::new("old"), files, OsStr::new("new"), false, false, 0).unwrap();
    killed_and_started_again(&mut w);
    let names = w.names(w.ino(&["Files"]));
    assert!(names.contains(&"empty".to_string()), "an empty folder made here: {names:?}");
    assert!(!names.contains(&"gone".to_string()), "a folder deleted never comes back");
    assert!(names.contains(&"new".to_string()) && !names.contains(&"old".to_string()), "renamed: {names:?}");
    assert_eq!(w.read_all(&["Files", "new", "kept.txt"]).unwrap(), b"kept");
    assert_eq!(w.names(w.ino(&["Files", "repo", ".git"])), ["HEAD", "objects", "refs"], "git init, then a kill: still a repository");
    // sent: the folders are kept, and the log empties once nothing waits
    w.commit(SETTLE_DELETE + 1);
    w.fs.folders_settled();
    assert!(w.c.folders().iter().any(|f| f == "empty"));
}

// How fast each program's writes go through the mounted drive and on the
// plain disk beside it: steps acknowledged in ten seconds. Run by hand:
// cargo test -p commonty-app --lib -- --ignored measure_programs_through_the_drive --nocapture
#[test]
#[ignore]
fn measure_programs_through_the_drive() {
    let fusermount = ["/run/wrappers/bin/fusermount3", "/usr/bin/fusermount3", "/bin/fusermount3"].into_iter().find(|p| std::path::Path::new(p).exists());
    let Some(fusermount) = fusermount.filter(|_| std::path::Path::new("/dev/fuse").exists()) else { return };
    let work = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/drive/killwork.py");
    let mut w = world();
    w.put_up(&[("mine.txt", b"mine")]);
    let mnt = w.dir.path().join("mnt");
    std::fs::create_dir(&mnt).unwrap();
    let session = super::fuse::mount(w.fs.clone(), &mnt).unwrap();
    let plain = w.dir.path().join("plain");
    for mode in ["sqlite-delete", "sqlite-wal", "git", "editor"] {
        for (place, root) in [("drive", mnt.join("Files").join(mode)), ("disk", plain.join(mode))] {
            std::fs::create_dir_all(&root).unwrap();
            let log = w.dir.path().join(format!("{mode}-{place}.log"));
            let mut p = std::process::Command::new("python3").arg(&work).args(["write", mode]).arg(&root).arg(&log).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
            std::thread::sleep(Duration::from_secs(10));
            let _ = p.kill();
            let _ = p.wait();
            let n = std::fs::read_to_string(&log).map_or(0, |l| l.split_whitespace().count());
            println!("{mode} on the {place}: {n} in 10 s");
        }
    }
    drop(session);
    let _ = std::process::Command::new(fusermount).args(["-u", "-z"]).arg(&mnt).status();
}
