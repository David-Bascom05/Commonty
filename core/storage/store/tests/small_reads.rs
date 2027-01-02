//! What reading many small files costs in calls to the boxes: an app's
//! records are some hundred bytes each, and every call is a request of the
//! relay's for a device away from home
use commonty_storage::boxes::{as_behind, MemStore, PieceStore};
use commonty_storage::client::Client;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use tempfile::TempDir;

#[derive(Default)]
struct Counting {
    inner: MemStore,
    ranges: AtomicU64,
    // calls that were background work, and that were not
    behind: [AtomicU64; 2],
}

impl Counting {
    fn of_size(bytes: u64) -> Arc<Counting> {
        Arc::new(Counting { inner: MemStore::new(bytes), ..Default::default() })
    }
    fn asked(&self) {
        self.behind[commonty_storage::boxes::behind() as usize].fetch_add(1, SeqCst);
    }
}

impl PieceStore for Counting {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        self.asked();
        self.inner.put(n, b)
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> {
        self.asked();
        self.inner.get(n)
    }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> {
        self.asked();
        self.ranges.fetch_add(1, SeqCst);
        self.inner.get_range(n, o, l)
    }
    fn exists(&self, n: &str) -> io::Result<bool> { self.inner.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.inner.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> {
        self.asked();
        self.inner.list(p)
    }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.inner.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> {
        self.asked();
        self.inner.free()
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.asked();
        self.inner.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.inner.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

const FILES: u64 = 60;

// A piece's header is asked for once, by the client and by a file's plan
#[test]
fn a_small_file_is_one_call_once_its_piece_is_known() {
    for planned in [false, true] {
        let tmp = TempDir::new().unwrap();
        let (mut c, _) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
        let boxes: Vec<Arc<Counting>> = (0..3).map(|_| Counting::of_size(1 << 32)).collect();
        for (i, b) in boxes.iter().enumerate() {
            c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), b.clone());
        }
        for i in 0..FILES {
            c.put(&format!("e/{i}"), blake3::hash(&i.to_le_bytes()).as_bytes()).unwrap();
        }
        c.flush().unwrap();
        c.sync().unwrap();
        for b in c.cached_stored() {
            assert!(c.drop_cached(&b));
        }
        boxes.iter().for_each(|b| b.ranges.store(0, SeqCst));
        for i in 0..FILES {
            let name = format!("e/{i}");
            let got = if planned { c.plan(&name).unwrap().range(0, 100).unwrap() } else { c.get(&name).unwrap() };
            assert_eq!(got, blake3::hash(&i.to_le_bytes()).as_bytes());
        }
        let asked: u64 = boxes.iter().map(|b| b.ranges.load(SeqCst)).sum();
        // one more a piece of the few bundles they are in
        assert!((FILES..FILES + 10).contains(&asked), "planned {planned}: {asked} calls for {FILES} files");
    }
}

// What background work has read or sent for it counts as background work on
// every thread that does it: a large file's chunks, a bundle's parts, pieces
// put together from the others
#[test]
fn background_work_is_so_on_every_thread_it_starts() {
    let tmp = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
    let boxes: Vec<Arc<Counting>> = (0..3).map(|_| Counting::of_size(1 << 32)).collect();
    for (i, b) in boxes.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), b.clone());
    }
    let count = || {
        let n = [0, 1].map(|i| boxes.iter().map(|b| b.behind[i].swap(0, SeqCst)).sum::<u64>());
        (n[0], n[1])
    };
    // attaching the boxes asked them things as a person
    count();
    let film: Vec<u8> = (0..24u64 << 17).flat_map(|i| (i.wrapping_mul(0x9e37_79b9_7f4a_7c15)).to_le_bytes()).collect();
    as_behind(true, || {
        c.put("film", &film).unwrap();
        c.flush().unwrap();
        c.sync().unwrap();
    });
    let (person, behind) = count();
    assert!(person == 0 && behind > 0, "sent: {person} as a person's, {behind} behind");
    // an upload on its own, as the app sends: the boxes' free space, then the pieces
    as_behind(true, || {
        let song: Vec<u8> = film[..3 << 20].iter().map(|b| !b).collect();
        c.put("song", &song).unwrap();
        c.seal_open().unwrap();
        while let Some(up) = c.take_upload() {
            let ready = up.prepare().unwrap();
            if c.start_upload(&ready).unwrap() {
                ready.send().unwrap();
            }
            c.finish_upload(ready).unwrap();
        }
    });
    let (person, behind) = count();
    assert!(person == 0 && behind > 0, "sent apart: {person} as a person's, {behind} behind");
    for whose in [true, false] {
        for b in c.cached_stored() {
            assert!(c.drop_cached(&b));
        }
        assert!(as_behind(whose, || c.get("film")).unwrap() == film);
        let (person, behind) = count();
        assert!(if whose { person == 0 && behind > 0 } else { behind == 0 && person > 0 }, "read, behind {whose}: {person} as a person's, {behind} behind");
    }
}
