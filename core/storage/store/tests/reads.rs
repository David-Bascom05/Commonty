// Reading on the device (docs/design/storage.md, Reading on the device):
// read copies, small state kept on the device, and reads that ask one box.
// Each test is the code side of a threat in that section's table; the Lean
// side is proofs/model/Storage/LocalRead.lean and OneBox.lean.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::{Client, KEEP_FILE_MAX, KEEP_TOTAL_MAX};
use commonty_storage::keys::Keys;
use commonty_storage::stripe::piece_name;
use std::io;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

static ROOTS: std::sync::Mutex<Vec<([u8; 32], Keys)>> = std::sync::Mutex::new(Vec::new());

struct World {
    _dir: TempDir,
    c: Client,
    boxes: Vec<Arc<MemStore>>,
}

fn data(len: usize, seed: u64) -> Vec<u8> {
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

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{}", i % 3), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

fn world(n: usize) -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, rk) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    ROOTS.lock().unwrap().push((c.owner(), Keys::from_recovery(&rk).unwrap()));
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..n).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    World { _dir: dir, c, boxes }
}

// a second device of the same owner with nothing cached: its reads go to
// the boxes until something is kept
fn reader(w: &mut World) -> (TempDir, Client) {
    w.c.flush().unwrap();
    w.c.sync().unwrap();
    let master = {
        let roots = ROOTS.lock().unwrap();
        *roots.iter().find(|(o, _)| *o == w.c.owner()).unwrap().1.master()
    };
    let dir = TempDir::new().unwrap();
    let mut c = Client::create(&dir.path().join("dev"), "reader", Keys::from_master(master)).unwrap();
    c.clock = w.c.clock;
    attach(&mut c, &w.boxes);
    c.sync().unwrap();
    c.keep_prefixes = vec![".commonty/".into()];
    (dir, c)
}

fn reads(w: &World) -> Vec<u64> {
    w.boxes.iter().map(|b| b.reads.load(Ordering::SeqCst)).collect()
}

fn zero(w: &World) {
    for b in &w.boxes {
        b.reads.store(0, Ordering::SeqCst);
    }
}

fn offline(w: &World, on: bool) {
    for b in &w.boxes {
        b.offline.store(on, Ordering::SeqCst);
    }
}

// The model's `view_monotone`/`read_not_older`: a read copy holds exactly the
// client as it was, a later change of the client is not in it, and it can
// never write: it is a snapshot, not a second writer.
#[test]
fn read_copy_is_the_client_as_it_was_and_writes_nothing() {
    let mut w = world(3);
    w.c.put("a", b"one").unwrap();
    w.c.save().unwrap();
    let mut copy = w.c.read_copy();
    assert!(copy.is_copy());
    assert!(w.c.cat.is_shared(), "the copy shares the catalog, it is not copied up front");
    assert_eq!(copy.get("a").unwrap(), b"one");
    w.c.put("a", b"two").unwrap();
    w.c.put("b", b"new").unwrap();
    assert!(!w.c.cat.is_shared(), "the client's change copied the catalog away from the copy");
    assert_eq!(copy.get("a").unwrap(), b"one", "the copy is the client as it was");
    assert!(copy.get("b").is_err());
    assert_eq!(w.c.get("a").unwrap(), b"two");
    assert!(copy.save().is_err(), "a read copy saves nothing");
    assert!(copy.publish().is_err(), "a read copy tells the boxes nothing");
    // a copy made after the change has it: copies only move forward
    let newer = w.c.read_copy();
    assert_eq!(newer.get("a").unwrap(), b"two");
    assert_eq!(newer.get("b").unwrap(), b"new");
}

// Local first: a small state file read once is read again with every box
// away; a file outside the named folders, or too large, is not kept.
#[test]
fn kept_small_files_are_read_from_the_device() {
    let mut w = world(3);
    w.c.put(".commonty/agent/x", b"7").unwrap();
    w.c.put("docs/note.txt", b"a library file").unwrap();
    let big = data(KEEP_FILE_MAX as usize + 1, 3);
    w.c.put(".commonty/big", &big).unwrap();
    let (_d, r) = reader(&mut w);
    let missing = r.kept_missing();
    assert!(missing.contains(&".commonty/agent/x".to_string()), "{missing:?}");
    assert!(!missing.iter().any(|m| m == "docs/note.txt" || m == ".commonty/big"), "{missing:?}");
    assert_eq!(r.get(".commonty/agent/x").unwrap(), b"7");
    assert_eq!(r.get("docs/note.txt").unwrap(), b"a library file");
    assert_eq!(r.get(".commonty/big").unwrap(), big);
    assert!(r.kept_missing().is_empty());
    offline(&w, true);
    zero(&w);
    assert_eq!(r.get(".commonty/agent/x").unwrap(), b"7", "read from the device");
    assert!(r.get("docs/note.txt").is_err(), "a library file is never kept");
    assert!(r.get(".commonty/big").is_err(), "a large file is never kept");
}

// A kept chunk is checked like any chunk from a box: changed bytes are
// refused and read again, never returned.
#[test]
fn kept_chunk_tampered_is_refused() {
    let mut w = world(3);
    w.c.put(".commonty/apps", b"photos,movies").unwrap();
    let (d, r) = reader(&mut w);
    assert_eq!(r.get(".commonty/apps").unwrap(), b"photos,movies");
    let kept: Vec<_> = std::fs::read_dir(d.path().join("dev/keep")).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(kept.len(), 1);
    let mut b = std::fs::read(&kept[0]).unwrap();
    let last = b.len() - 1;
    b[last] ^= 1;
    std::fs::write(&kept[0], &b).unwrap();
    offline(&w, true);
    assert!(r.get(".commonty/apps").is_err(), "a changed kept chunk is never returned");
    offline(&w, false);
    assert_eq!(r.get(".commonty/apps").unwrap(), b"photos,movies", "read again from the boxes");
    offline(&w, true);
    assert_eq!(r.get(".commonty/apps").unwrap(), b"photos,movies", "and kept again");
}

// Kept state is bounded: past KEEP_TOTAL_MAX the least recently read go.
#[test]
fn keep_is_small_state_only() {
    let mut w = world(3);
    let n = (KEEP_TOTAL_MAX / KEEP_FILE_MAX) as usize + 2;
    for i in 0..n {
        w.c.put(&format!(".commonty/s{i}"), &data(KEEP_FILE_MAX as usize - 64, i as u64)).unwrap();
    }
    let (d, r) = reader(&mut w);
    for i in 0..n {
        r.get(&format!(".commonty/s{i}")).unwrap();
    }
    let held: u64 = std::fs::read_dir(d.path().join("dev/keep")).unwrap().map(|e| e.unwrap().metadata().unwrap().len()).sum();
    assert!(held <= KEEP_TOTAL_MAX, "{held} kept");
    assert!(held > 0);
}

// What an app cannot open without is never the one to go, however much else
// was read since; and it is kept also where a bundle's cache had it first.
#[test]
fn what_is_always_kept_never_makes_room() {
    let mut w = world(3);
    w.c.put(".commonty/passwords/items/a.json", b"a made-up entry").unwrap();
    let n = (KEEP_TOTAL_MAX / KEEP_FILE_MAX) as usize + 2;
    for i in 0..n {
        w.c.put(&format!(".commonty/s{i}"), &data(KEEP_FILE_MAX as usize - 64, i as u64)).unwrap();
    }
    let (_d, mut r) = reader(&mut w);
    r.keep_always = vec![".commonty/passwords/items/".into()];
    r.get(".commonty/passwords/items/a.json").unwrap();
    for i in 0..n {
        r.get(&format!(".commonty/s{i}")).unwrap();
    }
    offline(&w, true);
    assert_eq!(r.get(".commonty/passwords/items/a.json").unwrap(), b"a made-up entry");
    offline(&w, false);
    // written here, its bundle still in the cache; then the cache goes
    w.c.keep_always = vec![".commonty/passwords/items/".into()];
    w.c.get(".commonty/passwords/items/a.json").unwrap();
    let cache = w._dir.path().join("dev/cache");
    for f in std::fs::read_dir(&cache).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    offline(&w, true);
    assert_eq!(w.c.get(".commonty/passwords/items/a.json").unwrap(), b"a made-up entry");
}

// Kept on this device and read from there: it is still here once the person
// lets go of that, as an app cannot open without it.
#[test]
fn what_is_always_kept_outlives_kept_on_this_device() {
    let mut w = world(3);
    let name = ".commonty/passwords/items/a.json";
    w.c.put(name, b"a made-up entry").unwrap();
    let (_d, mut r) = reader(&mut w);
    r.keep_always = vec![".commonty/passwords/items/".into()];
    let pieces = r.not_here(name).unwrap();
    assert!(!pieces.is_empty());
    r.keep_only(pieces.iter().map(|p| p.id).collect());
    for p in &pieces {
        r.bring_here(p).unwrap();
    }
    offline(&w, true);
    assert_eq!(r.get(name).unwrap(), b"a made-up entry");
    r.keep_only(Default::default());
    r.let_go_lately(u64::MAX);
    assert_eq!(r.here_bytes(), (0, 0));
    assert_eq!(r.get(name).unwrap(), b"a made-up entry");
}

// One box a piece: a file read on a device with nothing cached asks, for
// each piece it needs, one box (the nearest holder) and no other. The file
// spans the bundle's k data pieces; the parity holder is never asked.
#[test]
fn one_box_read_asks_one_box() {
    let mut w = world(3);
    let file = data(200_000, 9);
    w.c.put("docs/one.bin", &file).unwrap();
    let (_d, r) = reader(&mut w);
    let st = r.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let parity: Vec<u64> = st.holders.iter().filter(|h| h.piece >= st.k as u64).map(|h| h.place).collect();
    zero(&w);
    assert_eq!(r.get("docs/one.bin").unwrap(), file);
    let asked = reads(&w).iter().filter(|n| **n > 0).count();
    assert!(asked as u32 <= st.k, "boxes read: {:?}", reads(&w));
    for p in parity {
        assert_eq!(w.boxes[(p - 100) as usize].reads.load(Ordering::SeqCst), 0, "a parity holder was asked: {:?}", reads(&w));
    }
}

// The box that holds the data piece is away: the read goes to the next box
// and still returns the file (the model's `read_available`).
#[test]
fn one_box_falls_back_to_the_next() {
    let mut w = world(3);
    let file = data(200_000, 10);
    w.c.put("docs/two.bin", &file).unwrap();
    let (_d, r) = reader(&mut w);
    zero(&w);
    assert_eq!(r.get("docs/two.bin").unwrap(), file);
    let first = reads(&w).iter().position(|n| *n > 0).unwrap();
    let (_d2, r2) = reader(&mut w);
    w.boxes[first].offline.store(true, Ordering::SeqCst);
    assert_eq!(r2.get("docs/two.bin").unwrap(), file);
}

// The nearest box sends a changed piece: it is refused against the signed
// fingerprints and the next is asked; the bytes returned are the file's
// (the model's `read_verified`).
#[test]
fn one_box_bad_piece_falls_back() {
    let mut w = world(3);
    let file = data(200_000, 11);
    w.c.put("docs/three.bin", &file).unwrap();
    let (_d, r) = reader(&mut w);
    zero(&w);
    assert_eq!(r.get("docs/three.bin").unwrap(), file);
    let first = reads(&w).iter().position(|n| *n > 0).unwrap();
    let st = r.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let mut changed = 0;
    for p in 0..st.n() {
        if w.boxes[first].tamper(&piece_name(&st.bundle, st.k, st.m, p), 4096) {
            changed += 1;
        }
    }
    assert!(changed > 0);
    let (_d2, r2) = reader(&mut w);
    zero(&w);
    assert_eq!(r2.get("docs/three.bin").unwrap(), file, "only checked bytes come back");
    assert!(reads(&w).iter().enumerate().any(|(i, n)| i != first && *n > 0), "the next box was asked");
}

// Every box away: a read says so, quickly, and never returns wrong bytes.
#[test]
fn no_box_answers_is_an_error() {
    let mut w = world(3);
    w.c.put("docs/four.bin", &data(10_000, 12)).unwrap();
    let (_d, r) = reader(&mut w);
    offline(&w, true);
    let began = std::time::Instant::now();
    assert!(r.get("docs/four.bin").is_err());
    assert!(began.elapsed().as_secs() < 5);
}

// Security review 2026-12-21: a lock revokes a read copy's sitting, and a
// copy still held (a read under way, the refresh after a sync) decrypts
// nothing more: not a cached or kept chunk, not the next chunk of a file
// half read, and it hands out no key or plan. A kept chunk is not thrown
// away for it.
#[test]
fn a_revoked_copy_decrypts_nothing_more() {
    use std::io::Read;
    use std::sync::atomic::AtomicBool;
    let mut w = world(3);
    let big = data(9_000_000, 21);
    w.c.put("docs/big.bin", &big).unwrap();
    w.c.put(".commonty/apps", b"photos").unwrap();
    let (d, mut r) = reader(&mut w);
    let flag = Arc::new(AtomicBool::new(false));
    r.revoked = Some(flag.clone());
    let copy = r.read_copy();
    assert_eq!(copy.get(".commonty/apps").unwrap(), b"photos");
    let mut f = copy.reader("docs/big.bin").unwrap();
    let mut first = vec![0u8; 1000];
    f.read_exact(&mut first).unwrap();
    assert_eq!(first, big[..1000]);
    // locked mid-read
    flag.store(true, Ordering::SeqCst);
    assert!(copy.is_revoked() && r.is_revoked());
    let mut rest = Vec::new();
    assert!(f.read_to_end(&mut rest).is_err(), "the next chunk of a file half read is not opened");
    assert!(copy.get(".commonty/apps").is_err(), "nor a kept one");
    assert!(copy.get("docs/big.bin").is_err());
    assert!(copy.plan("docs/big.bin").is_err());
    assert!(copy.keyed_file("docs/big.bin").is_err());
    assert!(copy.plans(&["docs/"]).is_empty());
    assert_eq!(std::fs::read_dir(d.path().join("dev/keep")).unwrap().count(), 1, "the kept chunk stays for the next sitting");
    // no accessor yields a key, or reaches a box with one
    assert!(copy.ring().gens.is_empty(), "no generation key");
    let dk = copy.device_key();
    assert!(dk.unseal(b"anything sealed").is_err(), "the device key unseals nothing");
    assert_eq!(dk.sign(b"a request"), [0u8; 64], "and signs nothing valid");
    assert_eq!(copy.access().signer.sign(b"a request"), [0u8; 64]);
    assert!(copy.stores().is_empty() && copy.store(100).is_none(), "no box reachable as this device");
}

// The same accessors on a copy that is not revoked hand out the keys: the
// gate is the revocation, nothing else
#[test]
fn an_open_copy_still_has_its_keys() {
    let mut w = world(3);
    w.c.put("a", b"x").unwrap();
    let copy = w.c.read_copy();
    assert!(!copy.ring().gens.is_empty());
    assert_ne!(copy.device_key().sign(b"m"), [0u8; 64]);
    assert!(!copy.stores().is_empty());
}

// A catalog that puts a chunk where its bundle has no bytes: that file is an
// error, not the end of the program
#[test]
fn a_catalog_that_does_not_fit_its_bundle_is_an_error_for_that_file() {
    let mut w = world(3);
    w.c.put("a.bin", &data(300_000, 1)).unwrap();
    w.c.put("b.bin", &data(200_000, 2)).unwrap();
    let (_d, mut r) = reader(&mut w);
    let good = r.cat.chunks.clone();
    let id = r.cat.index.versions.iter().find(|v| v.path == b"a.bin").map(|v| r.cat.manifests[&v.content][0].id).unwrap();
    let loc = good[&id];
    let len = r.cat.bundles[&loc.bundle].len;
    for offset in [len - 1, len, len + 1, 2 * len, 9 * len, u64::MAX - 8] {
        r.cat.chunks.get_mut(&id).unwrap().offset = offset;
        assert!(r.get("a.bin").is_err(), "offset {offset} of {len}");
        assert_eq!(r.get("b.bin").unwrap(), data(200_000, 2), "the other file reads");
    }
    r.cat.chunks.get_mut(&id).unwrap().offset = loc.offset;
    assert_eq!(r.get("a.bin").unwrap(), data(300_000, 1));
}

/// A box that holds back every large part of a file until it is let go
struct Holding(Arc<MemStore>, Arc<(std::sync::Mutex<(bool, usize)>, std::sync::Condvar)>);

impl Holding {
    fn pass(&self, bytes: u64) {
        if bytes > 256 << 10 {
            let mut g = self.1 .0.lock().unwrap();
            g.1 += 1;
            drop(self.1 .1.wait_while(g, |g| g.0).unwrap());
        }
    }
}

impl PieceStore for Holding {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.0.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.0.get(n).inspect(|b| self.pass(b.len() as u64)) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.pass(l); self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.0.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.0.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.0.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { self.0.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.0.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

// A large file coming in, more parts of it than there are workers: a sync's
// question to every box, and a small file, are answered meanwhile
#[test]
fn nothing_else_waits_while_a_large_file_comes_in() {
    let mut w = world(3);
    let large = data(48 << 20, 7);
    w.c.put("large", &large).unwrap();
    w.c.put("small", &data(200 << 10, 8)).unwrap();
    let (_dir, mut c) = reader(&mut w);
    let gate = Arc::new((std::sync::Mutex::new((true, 0)), std::sync::Condvar::new()));
    for (i, b) in w.boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{}", i % 3), &format!("home{i}"), &format!("box{i}"), Arc::new(Holding(b.clone(), gate.clone())));
    }
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        let many = std::thread::available_parallelism().map_or(4, |n| n.get());
        let whole = s.spawn(|| c.get("large").unwrap());
        let began = std::time::Instant::now();
        while gate.0.lock().unwrap().1 < many && began.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        s.spawn(|| tell.send((c.places().len(), c.get("small").unwrap().len())).unwrap());
        let got = told.recv_timeout(std::time::Duration::from_secs(5));
        let held = !whole.is_finished();
        gate.0.lock().unwrap().0 = false;
        gate.1.notify_all();
        assert!(held, "the large one was read already");
        assert_eq!(got, Ok((3, 200 << 10)), "a sync or a small file waited for the large one");
        assert!(whole.join().unwrap() == large);
    });
}
