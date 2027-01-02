//! What a device reads while its allowance for the relay is spent
use commonty_storage::boxes::{unasked, MemStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use tempfile::TempDir;

/// A box reached through the relay: spent, no part of a piece is asked for.
/// A whole piece still goes through, as when the next minute has begun
#[derive(Default)]
struct Relayed {
    inner: MemStore,
    spent: AtomicBool,
    whole: AtomicU64,
}

impl PieceStore for Relayed {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.inner.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> {
        let b = self.inner.get(n)?;
        if n.starts_with("pieces/") {
            self.whole.fetch_add(b.len() as u64, SeqCst);
        }
        Ok(b)
    }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> {
        if self.spent.load(SeqCst) {
            return Err(unasked("the relay's minute is spent".into()));
        }
        self.inner.get_range(n, o, l)
    }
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

#[test]
fn a_record_is_not_read_as_a_whole_bundle_when_the_relay_is_spent() {
    let tmp = TempDir::new().unwrap();
    let (mut laptop, _) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
    let boxes: Vec<Arc<Relayed>> = (0..3).map(|_| Arc::new(Relayed { inner: MemStore::new(1 << 32), ..Default::default() })).collect();
    let attach = |c: &mut Client| {
        for (i, b) in boxes.iter().enumerate() {
            c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), b.clone());
        }
    };
    attach(&mut laptop);
    for i in 0..200u32 {
        laptop.put(&format!("e/{i}"), blake3::hash(&i.to_le_bytes()).to_hex().repeat(100).as_bytes()).unwrap();
    }
    laptop.flush().unwrap();
    laptop.sync().unwrap();
    let dir = tmp.path().join("phone");
    let place = BoxRec { place: 1, path: "mem:1".into(), region: "r0".into(), home: "h0".into(), name: "b0".into() };
    let code = request_join(&dir, "phone", boxes[0].clone(), &place).unwrap();
    laptop.approve(&code).unwrap();
    let (mut phone, _) = finish_join(&dir, boxes[0].clone()).unwrap();
    attach(&mut phone);
    phone.sync().unwrap();
    let plan = phone.plan("e/7").unwrap();
    for b in &boxes {
        b.spent.store(true, SeqCst);
        b.whole.store(0, SeqCst);
    }
    assert!(phone.get("e/7").unwrap_err().not_asked());
    assert!(plan.range(0, 10).unwrap_err().not_asked());
    assert_eq!(boxes.iter().map(|b| b.whole.load(SeqCst)).sum::<u64>(), 0, "bytes of whole pieces");
    // the next minute
    for b in &boxes {
        b.spent.store(false, SeqCst);
    }
    assert_eq!(phone.get("e/7").unwrap().len(), 6400);
    assert_eq!(plan.range(0, 10).unwrap().len(), 10);
}
