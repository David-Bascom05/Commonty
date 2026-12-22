//! The walk's drive under load (files-drive.md, Speed: the app's window
//! while 50 files download through the drive): files on boxes held in
//! memory that answer 3 s a chunk, 50 programs reading them through the
//! drive's own handlers at once, in this process beside the window, and
//! the drive's listing timed meanwhile. The walk's step (DriveDownloads)
//! draws frames while they wait.
use super::fs::{Backend, Fs, Notice, Res};
use super::worker::{snapshot_with, Spaces};
use commonty_drive::tree::{Id, Tree};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const FILES: usize = 50;
// two chunks each: still downloading while the frames are timed, and
// quick to put up first
const SIZE: usize = 1_200_000;
const CHUNK_WAIT: Duration = Duration::from_secs(3);

// a box that answers each read 3 s late once the load starts
struct Slow {
    inner: MemStore,
    slow: Arc<AtomicBool>,
}

impl Slow {
    fn wait(&self) {
        if self.slow.load(Ordering::SeqCst) {
            std::thread::sleep(CHUNK_WAIT);
        }
    }
}

impl PieceStore for Slow {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> {
        self.inner.put(n, b)
    }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> {
        self.wait();
        self.inner.get(n)
    }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> {
        self.wait();
        self.inner.get_range(n, o, l)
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

struct Quiet;

impl super::local::Host for Quiet {
    fn offline(&self) -> bool {
        false
    }
    fn tell(&self, _: Notice) {}
    fn kick(&self) {}
    fn now(&self) -> u64 {
        commonty_app_device::device::now()
    }
}

impl Backend for Quiet {
    fn pinned(&self, _: &Id) -> bool {
        false
    }
    fn pin(&self, _: &Tree, _: &Id, _: bool) -> Res<()> {
        Ok(())
    }
    fn opened(&self, _: &Id, _: u64) {}
    fn fetched(&self, _: &Id, _: u64) {}
    fn closed(&self, _: &Id) {}
}

#[derive(Default)]
struct Load {
    fs: Option<Arc<Fs>>,
    error: Option<String>,
}

static LOAD: OnceLock<Mutex<Load>> = OnceLock::new();
static PENDING: AtomicU64 = AtomicU64::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);

fn load() -> std::sync::MutexGuard<'static, Load> {
    LOAD.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn data(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(n + 8);
    while out.len() < n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(n);
    out
}

fn ino(fs: &Fs, path: &[&str]) -> Res<u64> {
    let mut at = 1;
    for p in path {
        at = fs.lookup(at, OsStr::new(p))?.ino.0;
    }
    Ok(at)
}

// the files up on the boxes, the boxes slowed, then each file read through
// the drive from start to end by a program of its own
fn start_load() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("commonty-walk-drive-{}", std::process::id()));
    let (mut c, _) = Client::init(&dir.join("dev"), "walk").map_err(|e| e.to_string())?;
    let slow = Arc::new(AtomicBool::new(false));
    for i in 0..3u64 {
        let b = Arc::new(Slow { inner: MemStore::new(1 << 40), slow: slow.clone() });
        c.attach(100 + i, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b);
    }
    for i in 0..FILES {
        c.put(&format!("load/f{i:02}.bin"), &data(SIZE, i as u64 + 1)).map_err(|e| e.to_string())?;
    }
    c.sync().map_err(|e| e.to_string())?;
    c.reclaim_cache();
    let fs = Arc::new(Fs::new(&dir.join("drive"), Arc::new(Quiet)));
    fs.swap(snapshot_with(&c, true, &Spaces::default()));
    slow.store(true, Ordering::SeqCst);
    PENDING.store(FILES as u64, Ordering::SeqCst);
    for i in 0..FILES {
        let fs = fs.clone();
        std::thread::spawn(move || {
            let name = format!("f{i:02}.bin");
            if let Ok((fh, _)) = ino(&fs, &["Files", "load", &name]).and_then(|ino| fs.open(ino, 0, 0)) {
                let mut at = 0u64;
                while let Ok(b) = fs.read(fh, at, 128 << 10) {
                    if b.is_empty() {
                        break;
                    }
                    at += b.len() as u64;
                }
                let _ = fs.release(fh);
            }
            PENDING.fetch_sub(1, Ordering::SeqCst);
        });
    }
    load().fs = Some(fs);
    Ok(())
}

/// The walk's `drive` command: `walkLoad` starts the load (once),
/// `walkStatus` says whether it is under way, how many programs still wait
/// on the boxes, and how long the drive took to list the folder now
pub(crate) fn walk(action: &Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or("") {
        "walkLoad" => {
            if !STARTED.swap(true, Ordering::SeqCst) {
                std::thread::spawn(|| {
                    if let Err(e) = start_load() {
                        load().error = Some(e);
                    }
                });
            }
            Ok(json!({ "ok": true }))
        }
        "walkStatus" => {
            let l = load();
            if let Some(e) = &l.error {
                return Err(e.clone());
            }
            let Some(fs) = l.fs.clone() else { return Ok(json!({ "ready": false })) };
            drop(l);
            let t = Instant::now();
            let listed = ino(&fs, &["Files", "load"]).and_then(|i| fs.readdir(i)).map_or(0, |e| e.len().saturating_sub(2));
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            Ok(json!({ "ready": true, "pending": PENDING.load(Ordering::SeqCst), "listed": listed, "listMs": ms }))
        }
        _ => Ok(json!({ "ok": true })),
    }
}
