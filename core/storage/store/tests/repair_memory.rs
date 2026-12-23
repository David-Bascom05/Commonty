// A box's repair round holds a stripe's pieces at a time, never its whole
// share: over a thousand stripes read in full (a box's first round after a
// start) and rebuilt from the other boxes, what it holds at once stays small.
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::repair::{run_box, FullCheck, Helpers, LocalArbiter, Throttle};
use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
use commonty_storage::{erasure, piece};
use commonty_storage_core::durable::Holder;
use std::alloc::{GlobalAlloc, Layout, System};
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tempfile::TempDir;

struct Counting;

static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let n = NOW.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            PEAK.fetch_max(n, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        NOW.fetch_sub(l.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, size) };
        if !q.is_null() {
            if size > l.size() {
                let n = NOW.fetch_add(size - l.size(), Ordering::Relaxed) + size - l.size();
                PEAK.fetch_max(n, Ordering::Relaxed);
            } else {
                NOW.fetch_sub(l.size() - size, Ordering::Relaxed);
            }
        }
        q
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

// another box as the network gives it: every answer a copy of its own
struct Remote(DirStore);

impl PieceStore for Remote {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.0.put(name, bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.0.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.0.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.0.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.0.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.0.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        Ok(1 << 40)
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
    commonty_storage::no_retention!();
}

const STRIPES: u64 = 1024;
const PIECE: usize = 256 * 1024;
const BOUND: usize = 64 << 20;

fn bytes(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

#[test]
fn a_round_over_a_thousand_stripes_holds_a_stripe_at_a_time() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    // three boxes holding a piece of every stripe, and a fourth with room
    let stores: Vec<Arc<dyn PieceStore>> = (0..4)
        .map(|i| {
            let root = dir.path().join(format!("box{i}"));
            Arc::new(Remote(DirStore::create(&root).unwrap())) as Arc<dyn PieceStore>
        })
        .collect();
    for (i, s) in stores.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), s.clone());
    }
    let signer = c.device_key();
    for n in 0..STRIPES {
        let data = bytes(2 * PIECE, n);
        let bundle = *blake3::hash(&data).as_bytes();
        let (len, pieces) = erasure::split(&data, 2, 1).unwrap();
        let mut st = Stripe {
            bundle,
            k: 2,
            m: 1,
            piece_len: len as u64,
            len: data.len() as u64,
            fingerprints: vec![],
            roots: vec![],
            signer: [0; 32],
            signature: [0; 64],
            rev: 1,
            holders: vec![],
        };
        for (j, p) in pieces.iter().enumerate() {
            let (file, fp) = piece::make(&bundle, j as u32, 2, 1, p);
            st.fingerprints.push(fp);
            st.roots.push(fp);
            st.holders.push(Holder { piece: j as u64, place: j as u64 + 1, gen: 0 });
            // piece 0 is lost from the first box: the others rebuild it
            if j != 0 {
                stores[j].put(&piece_name(&bundle, 2, 1, j as u32), &file).unwrap();
            }
        }
        st.sign(signer.as_ref());
        for s in &stores[..3] {
            s.put(&stripe_name(&bundle, 2, 1), &st.encode()).unwrap();
        }
    }
    let fleet = c.fleet();
    let owner = c.signers();
    let arbiter = LocalArbiter::from_seed([5; 32]);
    let throttle = Throttle::new(0);
    let helpers = Helpers { spots: 0, arbiter: &arbiter, throttle: &throttle, now: 2_000_000, full: FullCheck::ALWAYS, quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered };
    let mut rebuilt = 0;
    let mut stripes = 0;
    for me in 1..3 {
        let base = NOW.load(Ordering::SeqCst);
        PEAK.store(base, Ordering::SeqCst);
        let r = run_box(&fleet, me, &owner, &|_| 0, &helpers);
        let held = PEAK.load(Ordering::SeqCst) - base;
        assert!(held < BOUND, "box {me} held {} MB at once over its round", held >> 20);
        rebuilt += r.rebuilt;
        stripes = stripes.max(r.stripes);
    }
    assert_eq!(stripes as u64, STRIPES);
    assert_eq!(rebuilt as u64, STRIPES, "every lost piece rebuilt");
}
