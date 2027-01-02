//! A read any k of n boxes can serve waits for no box that is away while the
//! others may do (boxes.rs, `hurried_first`)
use commonty_storage::boxes::{goes_on_without, unasked, MemStore, PieceStore};
use commonty_storage::client::Client;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;

// a box whose connection is waited for when it is `away`, as RemoteStore
// waits for a dial; `late`, it is there once waited for
struct Dialled {
    inner: MemStore,
    away: AtomicBool,
    late: AtomicBool,
    waited: AtomicU64,
    asked: AtomicU64,
}

impl Dialled {
    fn there(&self) -> io::Result<()> {
        self.asked.fetch_add(1, SeqCst);
        if !self.away.load(SeqCst) { return Ok(()); }
        if goes_on_without() { return Err(unasked("not waited for".into())); }
        self.waited.fetch_add(1, SeqCst);
        if self.late.load(SeqCst) { Ok(()) } else { Err(io::ErrorKind::TimedOut.into()) }
    }
}

impl PieceStore for Dialled {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.inner.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.there()?; self.inner.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.there()?; self.inner.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.inner.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.inner.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.inner.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.inner.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { self.inner.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.inner.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.inner.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

fn world(dir: &std::path::Path) -> (Client, Vec<Arc<Dialled>>, Vec<u8>) {
    let (mut c, _) = Client::init(&dir.join("phone"), "phone").unwrap();
    let boxes: Vec<_> = (0..3).map(|_| Arc::new(Dialled { inner: MemStore::new(1 << 32), away: false.into(), late: false.into(), waited: 0.into(), asked: 0.into() })).collect();
    for (i, b) in boxes.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), b.clone());
    }
    let pack: Vec<u8> = (0..40_000u64).flat_map(|i| i.wrapping_mul(0x9e37_79b9_7f4a_7c15).to_le_bytes()).collect();
    c.put("pack", &pack).unwrap();
    c.flush().unwrap();
    c.sync().unwrap();
    for b in c.cached_stored() { assert!(c.drop_cached(&b)); }
    (c, boxes, pack)
}

fn waits(boxes: &[Arc<Dialled>]) -> u64 { boxes.iter().map(|b| b.waited.swap(0, SeqCst)).sum() }

#[test]
fn one_box_away_is_waited_for_by_no_read() {
    for planned in [true, false] {
        for gone in 0..3 {
            let tmp = tempfile::tempdir().unwrap();
            let (c, boxes, pack) = world(tmp.path());
            boxes[gone].away.store(true, SeqCst);
            let got = if planned { c.plan("pack").unwrap().range(0, u64::MAX).unwrap() } else { c.get("pack").unwrap() };
            assert!(got == pack);
            assert_eq!(waits(&boxes), 0, "planned {planned}, box {gone} away");
        }
    }
}

// Too few without it: then it is waited for, and the read is whole
#[test]
fn a_box_the_read_needs_is_waited_for() {
    for planned in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let (c, boxes, pack) = world(tmp.path());
        for b in &boxes[..2] { b.away.store(true, SeqCst); b.late.store(true, SeqCst); }
        let got = if planned { c.plan("pack").unwrap().range(0, u64::MAX).unwrap() } else { c.get("pack").unwrap() };
        assert!(got == pack);
        assert!(waits(&boxes) > 0);
    }
}

// Known to be away, it is asked nothing, and the others are asked once each
#[test]
fn a_box_known_to_be_away_is_not_asked() {
    struct Far(u64);
    impl commonty_storage::client::Ranker for Far {
        fn distance(&self, place: u64) -> u64 { if place == self.0 { 10_000_000 } else { 1 } }
    }
    for gone in 0..3 {
        let tmp = tempfile::tempdir().unwrap();
        let (mut c, boxes, pack) = world(tmp.path());
        c.ranker = Arc::new(Far(gone as u64 + 1));
        boxes[gone].away.store(true, SeqCst);
        for b in &boxes { b.asked.store(0, SeqCst); }
        assert!(c.plan("pack").unwrap().range(0, u64::MAX).unwrap() == pack);
        assert_eq!(boxes[gone].asked.load(SeqCst), 0, "box {gone}");
    }
}
