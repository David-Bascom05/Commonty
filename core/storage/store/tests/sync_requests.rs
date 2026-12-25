//! What a sync with nothing new asks of the boxes does not grow with what is
//! stored, however long the boxes take to answer
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

#[derive(Default)]
struct Net {
    slow: AtomicBool,
    asked: Mutex<BTreeMap<String, usize>>,
}

struct Far(MemStore, Arc<Net>);

impl Far {
    // by kind: the call and the folder it is about
    fn asked(&self, call: &str, n: &str) -> &MemStore {
        *self.1.asked.lock().unwrap().entry(format!("{call} {}", n.split('/').next().unwrap())).or_default() += 1;
        &self.0
    }
}

impl PieceStore for Far {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.asked("put", n).put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.asked("get", n).get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.asked("get", n).get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.asked("exists", n).exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.asked("delete", n).delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.asked("list", p).list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.asked("list", p).list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> {
        // past a second in all, so the clock has moved once four have answered
        if self.1.slow.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(260));
        }
        self.asked("free", "").free()
    }
    fn space(&self) -> io::Result<(u64, u64)> { self.asked("space", "").space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.asked("disks", "").disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

struct Phone {
    _dir: TempDir,
    c: Client,
    net: Arc<Net>,
}

impl Phone {
    fn new() -> Phone {
        let dir = TempDir::new().unwrap();
        let (mut c, _) = Client::init(&dir.path().join("phone"), "phone").unwrap();
        let net = Arc::new(Net::default());
        for i in 0..4u64 {
            c.attach(i + 1, "r", &format!("h{i}"), &format!("b{i}"), Arc::new(Far(MemStore::new(1 << 40), net.clone())));
        }
        c.sync().unwrap();
        Phone { _dir: dir, c, net }
    }

    // nothing new to send or take in, `stripes` stored
    fn stores(&mut self, stripes: usize) {
        let have = |c: &Client| c.cat.bundles.values().filter(|b| b.stripe.is_some()).count();
        for i in have(&self.c)..stripes {
            self.c.put(&format!("f{i}"), format!("file {i}").as_bytes()).unwrap();
            self.c.flush().unwrap();
        }
        assert_eq!(have(&self.c), stripes);
        self.c.sync().unwrap();
        self.c.sync().unwrap();
    }

    // what one sync asks, of near boxes or of slow ones
    fn asks(&mut self, slow: bool) -> BTreeMap<String, usize> {
        self.net.slow.store(slow, SeqCst);
        self.net.asked.lock().unwrap().clear();
        self.c.sync().unwrap();
        std::mem::take(&mut *self.net.asked.lock().unwrap())
    }
}

#[test]
fn a_sync_with_nothing_new_asks_the_same_however_much_is_stored() {
    let mut phone = Phone::new();
    phone.stores(10);
    let few = phone.asks(false);
    assert!(few.values().sum::<usize>() > 0, "nothing was asked at all");
    phone.stores(300);
    assert_eq!(few, phone.asks(false), "10 stripes and then 300");
    assert_eq!(few, phone.asks(true), "10 stripes and then 300, on slow boxes");
}
