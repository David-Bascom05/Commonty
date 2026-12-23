//! A commit pinning 200,000 bundles' pieces on one box. Sent inline, its pin
//! list (24 MB here, more with stripe records) is far past the authority's
//! 1 MiB request header and near the 30 MiB frame; sent as chunks, every
//! message stays small and the commit is admitted over the real wire. One
//! test: the allocator is global.
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore, Scoped};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage::recovery_certificate::Receipt;
use commonty_storage::stripe::piece_name;
use commonty_storage::{recovery, recovery_list};
use commonty_storage_net::config::owner_signer;
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::server::PieceServer;
use ed25519_dalek::SigningKey;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering as O};
use std::sync::Arc;

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 { let p = unsafe { System.alloc(l) }; if !p.is_null() { let n = LIVE.fetch_add(l.size(), O::Relaxed) + l.size(); PEAK.fetch_max(n, O::Relaxed); } p }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) { unsafe { System.dealloc(p, l) }; LIVE.fetch_sub(l.size(), O::Relaxed); }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, n) };
        if !q.is_null() { if n >= l.size() { let c = LIVE.fetch_add(n - l.size(), O::Relaxed) + n - l.size(); PEAK.fetch_max(c, O::Relaxed); } else { LIVE.fetch_sub(l.size() - n, O::Relaxed); } }
        q
    }
}
#[global_allocator]
static ALLOC: Counting = Counting;

const BUNDLES: u32 = 200_000;

// The client's store, noting the client's peak when the commit request goes
// out; the box's admission (same process) is measured from there.
struct Probe(Scoped);
static CLIENT_PEAK: AtomicUsize = AtomicUsize::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);
impl PieceStore for Probe {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.put(n, b) }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.0.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
    fn free(&self) -> std::io::Result<u64> { self.0.free() }
    fn commit_recovery(&self, n: &str, b: &[u8], d: &[(String, [u8; 32])]) -> std::io::Result<()> { self.0.commit_recovery(n, b, d) }
    fn recovery_receipt(&self, n: &str, e: u64) -> std::io::Result<Vec<u8>> { self.0.recovery_receipt(n, e) }
    fn commit_recovery_listed(&self, n: &str, b: &[u8], l: &recovery_list::ListRef) -> std::io::Result<()> {
        CLIENT_PEAK.store(PEAK.load(O::Relaxed).saturating_sub(BASE.load(O::Relaxed)), O::Relaxed);
        let live = LIVE.load(O::Relaxed);
        BASE.store(live, O::Relaxed);
        PEAK.store(live, O::Relaxed);
        self.0.commit_recovery_listed(n, b, l)
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    fn retention_capability(&self) -> std::io::Result<bool> {
        Ok(false)
    }
    fn retention_protected(&self, _: &str) -> std::io::Result<bool> {
        Ok(false)
    }
    fn capacity_grant(&self, _: &str) -> std::io::Result<u64> {
        Ok(0)
    }
    fn latch_protection(&self, _: &str) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn protection_receipt(&self, _: &str) -> std::io::Result<Vec<u8>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn authority_key(&self) -> std::io::Result<[u8; 32]> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn shared_challenge(&self, _: &str) -> std::io::Result<[u8; 32]> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn authorize_shared(&self, _: &str, _: [u8; 32], _: &[u8]) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn retirement_proof(&self, _: &str) -> std::io::Result<Vec<u8>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn admit_recovery_certificate(&self, _: &str, _: &[u8]) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn reserve_capacity(&self, _: &str, _: u64) -> std::io::Result<u64> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn charged_usage(&self, _: &str) -> std::io::Result<u64> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn two_hundred_thousand_bundle_commit_travels_as_chunks_in_bounded_memory() {
    let dir = tempfile::TempDir::new().unwrap();
    let keys = Keys::generate().unwrap();
    let owner = owner_signer(&keys);
    let prefix = owner_prefix(&keys.owner());
    // The box's authority store. Its pieces are written straight to disk: the
    // test is the commit, not 200,000 uploads.
    let root = dir.path().join("box");
    let disk = Arc::new(DirStore::create_local(&root).unwrap());
    let mut pins = Vec::with_capacity(BUNDLES as usize);
    for i in 0..BUNDLES {
        let bundle = *blake3::hash(&i.to_le_bytes()).as_bytes();
        let name = piece_name(&bundle, 2, 1, 0);
        let path = root.join(format!("{prefix}{name}"));
        if i % 256 == 0 || !path.parent().unwrap().exists() { std::fs::create_dir_all(path.parent().unwrap()).unwrap(); }
        std::fs::write(&path, i.to_le_bytes()).unwrap();
        pins.push((name, *blake3::hash(&i.to_le_bytes()).as_bytes()));
    }
    let inline: usize = pins.iter().map(|(n, _)| n.len() + 40).sum();
    assert!(inline > 8 << 20, "the inline list ({inline} bytes) would not need chunks");
    let box_key = SigningKey::from_bytes(&[33; 32]);
    let server = Arc::new(PieceServer::new(disk, box_key.clone(), &[keys.owner()], &[], &[], 1 << 30));
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    rt.spawn(commonty_storage_net::service::direct_with(listener, server, box_key.clone(), commonty_storage_net::resource::per_server()));
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let remote = RemoteStore::new(box_key.verifying_key().to_bytes(), Arc::new(owner.clone()), vec![Route::Direct(format!("http://{addr}"))]);
    let space = Probe(Scoped::new(Arc::new(remote), &keys.owner()));

    let client = Client::init_keys_with(&dir.path().join("device"), "device", &keys,
        Arc::new(commonty_storage::keys::FileDeviceKey::from_secret([81; 32])), commonty_storage::FleetConfig::TOOL).unwrap();
    let bytes = recovery::Envelope::create(&client.cat, client.ring(), client.account(), client.device_key().as_ref(), false).unwrap();
    let name = recovery::name(&bytes);

    let base = LIVE.load(O::Relaxed);
    BASE.store(base, O::Relaxed);
    PEAK.store(base, O::Relaxed);
    recovery::send_commit(&space, &name, &bytes, &pins).unwrap();
    let sender = CLIENT_PEAK.load(O::Relaxed);
    let admission = PEAK.load(O::Relaxed).saturating_sub(BASE.load(O::Relaxed));
    println!("commit of {} pins ({inline} bytes inline): client peak {sender} bytes, admission peak {admission} bytes", pins.len());
    // The client sorts references (8 bytes a pin) and holds one chunk; every
    // frame holds one chunk. The box's admission keeps the one whole copy, its
    // pin ledger (rows, JSON and index), bounded by the accounting entry cap.
    assert!(sender < 4 << 20, "the client held {sender} bytes sending a {inline}-byte list");
    assert!(admission < 6 * inline, "admission held {admission} bytes for a {inline}-byte list");

    // The receipt pins all of them, as chunks the client recreates exactly:
    // the same objects it already stored.
    let receipt: Receipt = serde_json::from_slice(&space.recovery_receipt(&name, 1).unwrap()).unwrap();
    assert!(receipt.verify() && receipt.dependencies.is_empty());
    let list = receipt.dependency_list.clone().unwrap();
    assert_eq!(list.count, BUNDLES as u64);
    let mut sorted = pins.clone();
    sorted.sort();
    assert_eq!(recovery_list::split(&sorted, &mut |_, _| Ok(())).unwrap(), list);
    for part in &list.chunks { assert!(space.exists(&part.name()).unwrap(), "{}", part.name()); }

    // a pin list whose chunk was altered is refused, never read short
    let mut short = sorted.clone();
    short.truncate(1000);
    let mut forged = recovery_list::split(&short, &mut |n, b| Ok(space.put(n, b)?)).unwrap();
    forged.count += 1;
    let other = recovery::Envelope::create(&client.cat, client.ring(), client.account(), client.device_key().as_ref(), false).unwrap();
    assert!(space.commit_recovery_listed(&recovery::name(&other), &other, &forged).is_err());
}
