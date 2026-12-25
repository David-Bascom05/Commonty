//! A box that says how much room it has but answers no read costs the same
//! few requests however much is stored, and is not tried again at every sync
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use tempfile::TempDir;

#[derive(Default)]
struct Net {
    // the third box's reads get no answer
    silent: AtomicBool,
    asked: AtomicUsize,
    // of those, the reads of the third box
    of_it: AtomicUsize,
}

struct Half(MemStore, Arc<Net>, bool);

impl Half {
    fn asked(&self) -> &MemStore {
        self.1.asked.fetch_add(1, SeqCst);
        &self.0
    }
    fn read(&self) -> io::Result<&MemStore> {
        let store = self.asked();
        if self.2 {
            self.1.of_it.fetch_add(1, SeqCst);
            if self.1.silent.load(SeqCst) {
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
        Ok(store)
    }
}

impl PieceStore for Half {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.asked().put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.read()?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.read()?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.read()?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.asked().delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.read()?.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.read()?.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { self.asked().free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.asked().space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.asked().disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

struct Phone {
    _dir: TempDir,
    c: Client,
    net: Arc<Net>,
}

impl Phone {
    // `stripes` stored while the third box answers no read
    fn new(stripes: usize) -> Phone {
        let dir = TempDir::new().unwrap();
        let (mut c, _) = Client::init(&dir.path().join("phone"), "phone").unwrap();
        let net = Arc::new(Net::default());
        for i in 0..3u64 {
            c.attach(i + 1, "r", &format!("h{i}"), &format!("b{i}"), Arc::new(Half(MemStore::new(1 << 40), net.clone(), i == 2)));
        }
        c.sync().unwrap();
        net.silent.store(true, SeqCst);
        for i in 0..stripes {
            c.put(&format!("f{i}"), format!("file {i}").as_bytes()).unwrap();
            c.flush().unwrap();
        }
        assert_eq!(c.cat.bundles.values().filter(|b| b.stripe.is_some()).count(), stripes);
        c.sync().unwrap();
        Phone { _dir: dir, c, net }
    }

    // what one sync asks: of all the boxes, and the reads of the third
    fn asks(&mut self) -> (usize, usize) {
        self.net.asked.store(0, SeqCst);
        self.net.of_it.store(0, SeqCst);
        self.c.sync().unwrap();
        (self.net.asked.load(SeqCst), self.net.of_it.load(SeqCst))
    }
}

#[test]
fn a_box_that_answers_no_read_is_not_asked_over_and_over() {
    let three = |stripes| {
        let mut phone = Phone::new(stripes);
        [phone.asks(), phone.asks(), phone.asks()]
    };
    let (few, many) = (three(10), three(300));
    assert_eq!(few, many, "10 stripes and 300");
    assert_eq!(few[1], few[2], "{few:?}");
    assert!(few[2].0 < few[0].0, "what was left of the pass is done once: {few:?}");
}

#[test]
fn it_is_tried_again_after_longer_pauses_and_one_answer_brings_it_back() {
    let mut phone = Phone::new(10);
    phone.asks();
    let quiet = phone.asks();
    let mut at = phone.c.now();
    let mut later = |phone: &mut Phone, secs| {
        at += secs;
        phone.c.clock = Some(at);
        phone.asks()
    };
    // one question of its keep records more when a pause is over
    let tried = later(&mut phone, 61);
    assert_eq!(tried, (quiet.0 + 1, quiet.1 + 1), "tried once");
    assert_eq!(later(&mut phone, 61), quiet, "the next pause is longer");
    assert_eq!(later(&mut phone, 61), tried);
    // it answers again: back at the end of its pause, and then nothing to do
    phone.net.silent.store(false, SeqCst);
    let back = later(&mut phone, 500);
    assert!(back.0 > quiet.0 + 10, "its stripes are done with it: {back:?}");
    let marks = std::fs::read_to_string(phone.c.dir().join("keeps-signed")).unwrap();
    assert!(marks.lines().all(|l| l.split(' ').nth(4) == Some("1,2,3")), "{marks}");
    let after = later(&mut phone, 1);
    assert!(after.0 < back.0, "{after:?} after {back:?}");
}
