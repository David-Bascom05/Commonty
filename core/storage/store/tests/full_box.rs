//! A full disk keeps room for what makes room (reserve.rs): the other devices
//! hear of a deletion, file data does not get into the reserve, and no account
//! fills it.
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use std::io::{self, ErrorKind::StorageFull};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use tempfile::TempDir;

// a disk of 64 MiB: 2 MiB of it kept back, 512 KiB of that for one account
const TOTAL: u64 = 64 << 20;
const RESERVE: u64 = TOTAL / 32;
const ACCOUNT: u64 = RESERVE / 4;

fn used(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten()
        .map(|e| if e.path().is_dir() { used(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) })
        .sum()
}

// a box whose disk has `room` bytes for files
struct Disk {
    root: PathBuf,
    room: Arc<AtomicU64>,
    store: Arc<DirStore>,
}

fn disk(root: PathBuf) -> Disk {
    let room = Arc::new(AtomicU64::new(TOTAL));
    let (at, has) = (root.clone(), room.clone());
    let store = DirStore::create(&root).unwrap().with_space(Arc::new(move || Ok((has.load(SeqCst).saturating_sub(used(&at)), TOTAL))));
    Disk { root, room, store: Arc::new(store) }
}

impl Disk {
    // `free` bytes left, whatever holds the rest
    fn left(&self, free: u64) {
        self.room.store(used(&self.root) + free, SeqCst);
    }
}

// and, as a real disk, takes nothing that does not fit: a file is written whole
// beside the one it replaces
struct Real(Arc<DirStore>, Arc<AtomicU64>, PathBuf);

impl PieceStore for Real {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        if used(&self.2) + b.len() as u64 > self.1.load(SeqCst) {
            return Err(StorageFull.into());
        }
        self.0.put(n, b)
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.0.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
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

impl Disk {
    fn real(&self) -> Arc<Real> {
        Arc::new(Real(self.store.clone(), self.room.clone(), self.root.clone()))
    }
    // someone's files, until the disk takes not one byte more
    fn fill(&self) {
        let (real, mut size, mut n) = (self.real(), 1 << 20, 0);
        while size > 0 {
            n += 1;
            match real.put(&format!("o/other/pieces/{n}"), &vec![0; size]) {
                Ok(()) => {}
                Err(e) => {
                    assert_eq!(e.kind(), StorageFull);
                    size /= 2;
                }
            }
        }
    }
}

fn has(c: &Client, path: &str) -> bool {
    c.list().iter().any(|l| l.path == path)
}

#[test]
fn a_deletion_reaches_the_other_device_though_the_boxes_are_full() {
    let dir = TempDir::new().unwrap();
    let disks: Vec<Disk> = (0..3).map(|i| disk(dir.path().join(format!("box{i}")))).collect();
    let attach = |c: &mut Client, now: u64| {
        c.clock = Some(now);
        for (i, d) in disks.iter().enumerate() {
            c.attach(i as u64 + 1, "r", &format!("h{i}"), &format!("b{i}"), d.real());
        }
    };
    let (mut laptop, recovery) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    attach(&mut laptop, 1_000_000);
    laptop.put("keep", b"a file that stays").unwrap();
    laptop.put("go", &[7u8; 100_000]).unwrap();
    laptop.sync().unwrap();
    let mut phone = Client::create(&dir.path().join("phone"), "phone", Keys::from_recovery(&recovery).unwrap()).unwrap();
    attach(&mut phone, 1_000_100);
    phone.sync().unwrap();
    assert!(has(&phone, "go"));
    // a disk of 6 MiB each, filled by file data
    for d in &disks {
        d.room.store(6 << 20, SeqCst);
        d.fill();
    }
    let data = used(&disks[0].root);
    laptop.clock = Some(1_000_200);
    laptop.delete("go").unwrap();
    laptop.sync().unwrap();
    phone.clock = Some(1_000_300);
    phone.sync().unwrap();
    assert!(!has(&phone, "go"), "the phone never heard of the deletion");
    assert!(has(&phone, "keep"));
    // and a new file does not get in
    laptop.put("new", &[9u8; 200_000]).and_then(|_| laptop.sync().map(drop)).ok();
    assert!(used(&disks[0].root) < data + 100_000, "file data went into the reserve");
}

#[test]
fn file_data_is_refused_before_the_reserve() {
    let dir = TempDir::new().unwrap();
    let d = disk(dir.path().join("box"));
    let s = &d.store;
    s.put("o/a/pieces/ab/held", &[1; 1000]).unwrap();
    d.left(RESERVE + 500);
    assert_eq!(s.free().unwrap(), 500, "the reserve is not offered");
    s.put("o/a/pieces/ab/fits", &[2; 400]).unwrap();
    for name in ["o/a/pieces/ab/no", "o/a/o/space/pieces/no", "public/pieces/no", "incoming/o_a_no"] {
        assert_eq!(s.put(name, &[3; 400]).unwrap_err().kind(), StorageFull, "{name}");
    }
    // sent again, it is already here
    s.put("o/a/pieces/ab/held", &[1; 1000]).unwrap();
    assert_eq!(s.put("o/a/pieces/ab/held", &[1; 2000]).unwrap_err().kind(), StorageFull);
}

#[test]
fn no_account_fills_the_reserve() {
    let dir = TempDir::new().unwrap();
    let d = disk(dir.path().join("box"));
    let s = &d.store;
    let list = vec![5u8; ACCOUNT as usize / 2];
    s.put("o/a/index/0001", &list).unwrap();
    d.left(RESERVE);
    // as large as before, or smaller: any number of times
    for len in [list.len(), list.len() - 1, list.len()] {
        s.put("o/a/index/0001", &list[..len]).unwrap();
    }
    // what an account adds is counted, whatever it calls it
    let more = vec![6u8; ACCOUNT as usize / 2];
    s.put("o/a/index/0002", &more).unwrap();
    assert_eq!(s.put("o/a/index/0003", &more).unwrap_err().kind(), StorageFull);
    assert_eq!(s.put("o/a/not-a-list", &more).unwrap_err().kind(), StorageFull);
    s.delete("o/a/index/0002").unwrap();
    assert_eq!(s.put("o/a/index/0002", &more).unwrap_err().kind(), StorageFull, "deleting does not earn it back");
    // another account still has its own
    s.put("o/b/index/0001", &more).unwrap();
    // room again: counted anew once the disk is full again
    d.left(RESERVE * 2);
    s.put("o/a/index/0003", &more).unwrap();
    d.left(RESERVE);
    s.put("o/a/index/0004", &more).unwrap();
}

// a small file takes a block of the disk
#[test]
fn many_tiny_files_count_as_what_they_take() {
    let dir = TempDir::new().unwrap();
    let d = disk(dir.path().join("box"));
    d.left(RESERVE);
    let most = ACCOUNT / 4096;
    for i in 0..most {
        d.store.put(&format!("o/a/index/mark{i}"), b"1").unwrap();
    }
    assert_eq!(d.store.put("o/a/index/one-more", b"1").unwrap_err().kind(), StorageFull);
}
