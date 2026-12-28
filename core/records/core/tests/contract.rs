//! What a dependent may rely on (docs/design/ci.md, Units and their promises).
use commonty_records::replica::set;
use commonty_records::{Access, Disk, Kind, LogId, Refused, Replica, Seal};

#[derive(Clone, Default)]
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

const R: [u8; 16] = [7; 16];

fn give(from: &Replica<Mem, Plain>, to: &mut Replica<Mem, Plain>) {
    for (l, n, b) in from.batches() {
        to.receive(l, n, b);
    }
}

#[test]
fn a_write_reads_back_and_survives_reopening() {
    let mut access = Access::default();
    access.admit([1; 16], Vec::new());
    let mut d = Replica::open([1; 16], Mem::default(), Plain, access.clone()).unwrap();
    d.write(vec![set("t", R, "f", Kind::Latest, b"", Some(b"v"))], 0).unwrap();
    let again = Replica::open([1; 16], d.disk.clone(), Plain, access).unwrap();
    assert_eq!(d.cells(), again.cells());
    assert_eq!(again.cells().record("t", &R).len(), 1);
}

#[test]
fn fields_merge_by_themselves_and_both_are_kept_where_asked() {
    let mut access = Access::default();
    access.admit([1; 16], Vec::new());
    access.admit([2; 16], Vec::new());
    let mut a = Replica::open([1; 16], Mem::default(), Plain, access.clone()).unwrap();
    let mut b = Replica::open([2; 16], Mem::default(), Plain, access.clone()).unwrap();
    a.write(vec![set("t", R, "name", Kind::Latest, b"", Some(b"a")), set("t", R, "password", Kind::Both, b"", Some(b"one"))], 0).unwrap();
    b.write(vec![set("t", R, "note", Kind::Latest, b"", Some(b"b")), set("t", R, "password", Kind::Both, b"", Some(b"two"))], 0).unwrap();
    give(&a, &mut b);
    give(&b, &mut a);
    assert_eq!(a.cells(), b.cells());
    assert_eq!(a.cells().record("t", &R).iter().map(|(_, v)| v.len()).sum::<usize>(), 4);
}

#[test]
fn a_log_not_admitted_writes_nothing() {
    let mut d = Replica::open([9; 16], Mem::default(), Plain, Access::default()).unwrap();
    assert_eq!(d.write(vec![set("t", R, "f", Kind::Latest, b"", Some(b"v"))], 0), Err(Refused::NotAWriter));
}

/// Written before joining, and the log is let in on a start this device has
/// not read yet: its changes cannot be written again until it has. They stay
#[test]
fn a_rewrite_that_cannot_be_made_yet_changes_nothing() {
    let (a_log, b_log) = ([1; 16], [2; 16]);
    let mut access = Access::default();
    access.admit(a_log, Vec::new());
    let mut a = Replica::open(a_log, Mem::default(), Plain, access.clone()).unwrap();
    a.write(vec![set("t", R, "f", Kind::Latest, b"", Some(b"a"))], 0).unwrap();
    let mut early = access.clone();
    early.expect(b_log);
    let mut b = Replica::open(b_log, Mem::default(), Plain, early).unwrap();
    let mine = [8; 16];
    b.write(vec![set("t", mine, "f", Kind::Latest, b"", Some(b"mine"))], 0).unwrap();
    // let in having to see a's batch, which has not arrived
    access.admit(b_log, vec![(a_log, 1)]);
    b.set_access(access.clone());
    assert!(b.stuck());
    assert_eq!(b.rewrite_own(), Err(Refused::Behind));
    assert_eq!(b.batches().filter(|x| x.0 == b_log).count(), 1, "its own change is gone from what it holds");
    give(&a, &mut b);
    b.rewrite_own().unwrap();
    assert_eq!(b.cells().record("t", &mine).len(), 1);
    let again = Replica::open(b_log, b.disk.clone(), Plain, access).unwrap();
    assert_eq!(again.cells().record("t", &mine).len(), 1);
}
