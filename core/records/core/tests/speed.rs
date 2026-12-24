//! The budgets of docs/design/records.md that the core alone decides, at a
//! quarter of the phone's time (release only: a debug build measures nothing).
use commonty_records::replica::set;
use commonty_records::{Access, Disk, Kind, LogId, Replica, Seal};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Mem(Vec<u8>, std::sync::Arc<commonty_records::MemPages>);
impl Disk for Mem {
    fn pages(&self) -> std::sync::Arc<dyn commonty_records::PageStore> {
        self.1.clone()
    }
    fn append(&mut self, b: &[u8]) -> std::io::Result<()> {
        self.0.extend_from_slice(b);
        Ok(())
    }
    fn sync(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn read(&self) -> std::io::Result<Vec<u8>> {
        Ok(self.0.clone())
    }
    fn replace(&mut self, b: &[u8]) -> std::io::Result<()> {
        self.0 = b.to_vec();
        Ok(())
    }
}
/// No sealing: what the store's cipher costs is storage's to measure
struct Plain;
impl Seal for Plain {
    fn list_keys(&self) -> commonty_records::ListKeys {
        commonty_records::ListKeys { seal: [3; 32], cut: [4; 32] }
    }

    fn seal(&self, _: &LogId, _: u64, plain: &[u8]) -> Vec<u8> {
        plain.to_vec()
    }
    fn open(&self, _: &LogId, _: u64, sealed: &[u8]) -> Option<Vec<u8>> {
        Some(sealed.to_vec())
    }
    fn seal_local(&self, plain: &[u8]) -> Vec<u8> {
        plain.to_vec()
    }
    fn open_local(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        Some(sealed.to_vec())
    }
}

fn device(log: u8, a: &Access) -> Replica<Mem, Plain> {
    Replica::open([log; 16], Mem::default(), Plain, a.clone()).unwrap()
}
fn id(i: u64) -> [u8; 16] {
    commonty_records::hash(&i.to_le_bytes())[..16].try_into().unwrap()
}

fn within(what: &str, budget: Duration, took: Duration) {
    println!("{what}: {took:?} of {budget:?}");
    assert!(took <= budget, "{what} took {took:?}, over {budget:?}");
}

/// 10,000 changes from another device in 100 batches: 100 ms on a phone
#[test]
#[cfg_attr(debug_assertions, ignore = "release only")]
fn merging_ten_thousand_changes() {
    let mut a = Access::default();
    a.admit([1; 16], Vec::new());
    a.admit([2; 16], Vec::new());
    let (mut one, mut two) = (device(1, &a), device(2, &a));
    for batch in 0..100u64 {
        let ops = (0..100).map(|i| set("t", id(batch * 100 + i), "title", Kind::Latest, b"", Some(b"a title of some length"))).collect();
        one.write(ops, 0).unwrap();
    }
    let batches: Vec<_> = one.batches().map(|(l, n, b)| (l, n, b.to_vec())).collect();
    let start = Instant::now();
    for (l, n, b) in &batches {
        two.receive(*l, *n, b);
    }
    within("merging 10,000 changes", Duration::from_millis(25), start.elapsed());
    let mut n = 0;
    two.cells().each(|_, _| n += 1);
    assert_eq!(n, 10_000);
}

/// One small change sends about its own size: under 512 bytes
#[test]
fn a_small_change_is_small() {
    let mut a = Access::default();
    for log in 1..=6 {
        a.admit([log; 16], Vec::new());
    }
    let mut one = device(1, &a);
    // other devices to have seen
    for log in 2..=6 {
        let mut d = device(log, &a);
        d.write(vec![set("t", id(u64::from(log)), "f", Kind::Latest, b"", Some(b"x"))], 0).unwrap();
        for (l, n, b) in d.batches() {
            one.receive(l, n, b);
        }
    }
    let n = one.write(vec![set("contacts", id(99), "name", Kind::Latest, b"", Some(b"Ada Lovelace"))], 0).unwrap();
    let sent = one.batches().find(|b| b.0 == [1; 16] && b.1 == n).unwrap().2.len();
    // the cipher's tag and the signature come on top of what is measured here
    assert!(sent + 64 + 40 < 512, "{sent} bytes");
}
