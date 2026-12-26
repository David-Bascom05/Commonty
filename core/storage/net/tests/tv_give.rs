//! Giving a TV its shelf and pass (docs/design/tv.md, Writing it), through real
//! box servers: what the device writes is what the TV can then read, and no
//! device, however long away, brings a removed TV back.

use commonty_accounts_limited::ordered::{follows, Order};
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore, Scoped};
use commonty_storage::keys::Keys;
use commonty_storage::shelf::{Item, LIST};
use commonty_storage::stripe::piece_name;
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::tv::{Heads, TvGate};
use commonty_storage_net::tv_give::{remove, Brought, Giving, Orders, Stores, Tv};
use commonty_storage_net::wire::{hex, now, request_id, Answer, Op, Request, Status};
use ed25519_dalek::SigningKey;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

type Key = [u8; 32];
const FILM: Key = [0xf1; 32];
const OTHER: Key = [0xf2; 32];
const TV: u8 = 30;

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

/// The users Worker: one list, ordered by its own rule.
#[derive(Default)]
struct Worker {
    head: Mutex<Option<Order>>,
    silent: AtomicBool,
    /// another device's order that lands just before the next one
    before: Mutex<Option<Order>>,
}
impl Heads for Worker {
    fn head(&self, _: &Key, _: &Key) -> Result<Option<Order>, String> {
        if self.silent.load(SeqCst) { Err("no answer".into()) } else { Ok(*self.head.lock().unwrap()) }
    }
}
impl Orders for Worker {
    fn order(&self, _: &Key, _: &Key, next: &Order) -> Result<(), String> {
        if self.silent.load(SeqCst) {
            return Err("no answer".into());
        }
        let mut head = self.head.lock().unwrap();
        if let Some(b) = self.before.lock().unwrap().take() {
            *head = Some(b);
        }
        follows(head.as_ref(), next).map_err(|_| "a newer list is ordered")?;
        *head = Some(*next);
        Ok(())
    }
}

/// A box as the device reaches it, which can be out of reach.
struct Reached(Scoped, AtomicBool);
impl Reached {
    fn up(&self) -> io::Result<&Scoped> {
        if self.1.load(SeqCst) { Err(io::Error::other("out of reach")) } else { Ok(&self.0) }
    }
}
impl PieceStore for Reached {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.up()?.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.up()?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.up()?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.up()?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.up()?.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.up()?.list(p) }
    fn free(&self) -> io::Result<u64> { self.up()?.free() }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.up()?.list_page(p, a, l) }
    fn space(&self) -> io::Result<(u64, u64)> { self.up()?.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.up()?.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { self.up()?.takes_checkpoints() }
    commonty_storage::no_retention!();
}

struct World {
    _dir: tempfile::TempDir,
    owner: Key,
    worker: Arc<Worker>,
    boxes: Vec<(Arc<Reached>, PieceServer)>,
    tv: Tv,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let owner = Keys::from_master([42; 32]).owner();
    let worker = Arc::new(Worker::default());
    let boxes = (0..2u8)
        .map(|i| {
            let disk = Arc::new(DirStore::create(&dir.path().join(format!("box{i}"))).unwrap());
            let server = PieceServer::new(disk.clone(), key(10 + i), &[owner], &[], &[], 1 << 30).with_tvs(Arc::new(TvGate::new(worker.clone())));
            let store = Scoped::new(disk, &owner);
            for film in [FILM, OTHER] {
                store.put(&piece_name(&film, 2, 1, 0), b"film").unwrap();
            }
            (Arc::new(Reached(store, AtomicBool::new(false))), server)
        })
        .collect();
    let tv = Tv::new([1; 32], key(TV).verifying_key().to_bytes(), now()).unwrap();
    World { _dir: dir, owner, worker, boxes, tv }
}

impl World {
    fn stores(&self) -> Stores {
        self.boxes.iter().enumerate().map(|(i, b)| (i as u64, b.0.clone() as Arc<dyn PieceStore>)).collect()
    }
    fn away(&self, i: usize, away: bool) {
        self.boxes[i].0 .1.store(away, SeqCst);
    }
    // one round: a list that names one item for each of `parts`
    fn give(&self, tv: &Tv, parts: &[&str], objects: &[Key]) -> Result<Brought, String> {
        let mut g = Giving::start(tv, self.worker.as_ref(), &self.stores());
        let made: Vec<Item> = parts.iter().map(|p| g.key().item(p.as_bytes()).unwrap()).collect();
        for i in &made {
            g.put(i.clone())?;
        }
        g.bring(names(&made).join(" ").as_bytes(), &names(&made).into_iter().collect(), objects.iter().copied().collect())
    }
    fn asks(&self, i: usize, inner: &str) -> Answer {
        let server = &self.boxes[i].1;
        let mut req = Request::new(Op::Get, &format!("{}{inner}", owner_prefix(&self.owner)), 0, 0, server.key(), vec![]);
        let frame = req.seal(&key(TV), now() + 1).unwrap();
        let id = request_id(&frame).unwrap();
        Answer::open(&server.handle(&frame), &server.key(), &id).unwrap()
    }
    fn plays(&self, i: usize, film: Key) -> Status {
        self.asks(i, &piece_name(&film, 2, 1, 0)).status
    }
    fn shelf(&self, name: &str) -> String {
        format!("tv/{}/shelf/{name}", hex(&self.tv.key))
    }
    // what the TV reads at box `i`: the list's number, and each item it names
    fn sees(&self, i: usize) -> (u64, Vec<String>) {
        let key = self.tv.shelf_key();
        let (n, list) = key.open_list(&self.asks(i, &self.shelf(LIST)).body, 0).unwrap();
        let list = String::from_utf8(list).unwrap();
        let read = |name: &str| String::from_utf8(key.open_item(name, &self.asks(i, &self.shelf(name)).body).unwrap()).unwrap();
        (n, list.split_whitespace().map(read).collect())
    }
    fn files(&self, i: usize, dir: &str) -> usize {
        self.boxes[i].0 .0.list(&format!("tv/{}/{dir}", hex(&self.tv.key))).unwrap().len()
    }
    fn number(&self) -> u64 {
        self.worker.head.lock().unwrap().unwrap().number
    }
    // the boxes' few seconds of going by the last word are over
    fn later(&mut self) {
        for (i, b) in self.boxes.iter_mut().enumerate() {
            let disk = Arc::new(DirStore::create(&self._dir.path().join(format!("box{i}"))).unwrap());
            b.1 = PieceServer::new(disk, key(10 + i as u8), &[self.owner], &[], &[], 1 << 30).with_tvs(Arc::new(TvGate::new(self.worker.clone())));
        }
    }
}

fn names(items: &[Item]) -> Vec<String> {
    items.iter().map(|i| i.name.clone()).collect()
}

#[test]
fn what_is_given_is_what_the_tv_reads_at_every_box() {
    let mut w = world();
    assert_eq!(w.plays(0, FILM), Status::Refused, "nothing before it is given");
    w.later();
    assert_eq!(w.give(&w.tv, &["poster", "keys"], &[FILM]).unwrap(), Brought::Whole);
    for i in 0..2 {
        assert_eq!(w.plays(i, FILM), Status::Ok);
        assert_eq!(w.plays(i, OTHER), Status::Refused);
        assert_eq!(w.sees(i), (1, vec!["poster".into(), "keys".into()]));
    }
}

#[test]
fn a_change_takes_the_old_away_and_no_change_writes_nothing() {
    let mut w = world();
    w.give(&w.tv, &["poster", "keys"], &[FILM]).unwrap();
    let ordered = w.number();
    w.give(&w.tv, &["poster", "keys"], &[FILM]).unwrap();
    assert_eq!((w.number(), w.sees(0).0), (ordered, 1), "the same again is no change");
    w.give(&w.tv, &["poster", "other keys"], &[OTHER]).unwrap();
    w.later();
    for i in 0..2 {
        assert_eq!((w.plays(i, FILM), w.plays(i, OTHER)), (Status::Refused, Status::Ok));
        assert_eq!(w.sees(i), (2, vec!["poster".into(), "other keys".into()]));
        assert_eq!((w.files(i, "pass/"), w.files(i, "shelf/")), (1, 3), "one pass; the list and two items");
    }
}

#[test]
fn a_box_that_was_away_gets_it_the_next_time() {
    let mut w = world();
    w.give(&w.tv, &["a"], &[FILM]).unwrap();
    w.away(1, true);
    assert_eq!(w.give(&w.tv, &["b"], &[OTHER]).unwrap(), Brought::Whole, "every box that answers");
    w.away(1, false);
    w.later();
    assert_eq!(w.plays(1, OTHER), Status::Refused, "it has not the pass that counts");
    assert_eq!(w.plays(1, FILM), Status::Refused, "nor does the one it has");
    w.give(&w.tv, &["b"], &[OTHER]).unwrap();
    w.later();
    assert_eq!(w.plays(1, OTHER), Status::Ok);
    assert_eq!(w.sees(1), w.sees(0));
}

#[test]
fn a_device_long_away_cannot_bring_a_removed_tv_back() {
    let mut w = world();
    w.give(&w.tv, &["a"], &[FILM]).unwrap();
    // what the other device still has in its storage
    let old: Tv = serde_json::from_slice(&serde_json::to_vec(&w.tv).unwrap()).unwrap();
    remove(&w.tv, w.worker.as_ref(), &w.stores(), now()).unwrap();
    let number = w.number();
    assert_eq!(w.give(&old, &["a"], &[FILM]).unwrap(), Brought::Removed);
    assert_eq!(w.number(), number, "nothing ordered");
    w.later();
    for i in 0..2 {
        assert_eq!(w.plays(i, FILM), Status::Refused);
    }
    // nor where no box that answers has the removal
    let w2 = world();
    w2.give(&w2.tv, &["a"], &[FILM]).unwrap();
    w2.away(0, true);
    remove(&w2.tv, w2.worker.as_ref(), &w2.stores(), now()).unwrap();
    w2.away(0, false);
    w2.away(1, true);
    assert!(w2.give(&w2.tv, &["a"], &[FILM]).is_err());
}

#[test]
fn removing_needs_no_box_and_says_when_it_did_not_happen() {
    let mut w = world();
    w.give(&w.tv, &["a"], &[FILM]).unwrap();
    w.worker.silent.store(true, SeqCst);
    assert!(remove(&w.tv, w.worker.as_ref(), &w.stores(), now()).is_err());
    w.worker.silent.store(false, SeqCst);
    assert_eq!(w.sees(0).1, ["a"], "still let in, and whole");
    (0..2).for_each(|i| w.away(i, true));
    remove(&w.tv, w.worker.as_ref(), &w.stores(), now()).unwrap();
    (0..2).for_each(|i| w.away(i, false));
    w.later();
    assert_eq!((w.plays(0, FILM), w.plays(1, FILM)), (Status::Refused, Status::Refused));
    // a second time clears what the boxes could not be told, and is no error
    remove(&w.tv, w.worker.as_ref(), &w.stores(), now()).unwrap();
    assert_eq!((w.files(0, "shelf/"), w.files(1, "shelf/")), (0, 0));
    let number = w.number();
    remove(&w.tv, w.worker.as_ref(), &w.stores(), now()).unwrap();
    assert_eq!(w.number(), number, "it is removed already");
}

#[test]
fn a_removal_wins_over_a_change_that_comes_just_before_it() {
    let mut w = world();
    w.give(&w.tv, &["a"], &[FILM]).unwrap();
    let theirs = Order { number: w.number() + 1, digest: [9; 32], public: false };
    *w.worker.before.lock().unwrap() = Some(theirs);
    remove(&w.tv, w.worker.as_ref(), &w.stores(), now()).unwrap();
    assert_eq!(w.number(), theirs.number + 1);
    w.later();
    assert_eq!(w.plays(0, FILM), Status::Refused);
}

#[test]
fn of_two_devices_at_once_neither_spoils_the_others() {
    let w = world();
    w.give(&w.tv, &["a"], &[FILM]).unwrap();
    // this one starts, the other one is done before it orders
    let mut g = Giving::start(&w.tv, w.worker.as_ref(), &w.stores());
    let item = g.key().item(b"mine").unwrap();
    g.put(item.clone()).unwrap();
    w.give(&w.tv, &["theirs"], &[OTHER]).unwrap();
    assert!(w.boxes[0].0 .0.exists(&w.shelf(&item.name)).unwrap(), "an item no list names yet is not theirs to delete");
    // an order that lost leaves the winner's pass as it was
    let theirs = Order { number: w.number() + 1, digest: [9; 32], public: false };
    *w.worker.before.lock().unwrap() = Some(theirs);
    let sees = w.sees(0);
    assert!(w.give(&w.tv, &["late"], &[FILM]).is_err());
    assert_eq!(w.files(0, "pass/"), 2, "the one that counted until then is not deleted");
    assert_eq!(w.sees(0), sees, "nor is the list changed");
}

#[test]
fn a_box_that_lies_about_the_pass_changes_nothing() {
    let w = world();
    w.give(&w.tv, &["a"], &[FILM]).unwrap();
    // the pass that counts, bent on both boxes: no next one is made from it
    for b in &w.boxes {
        let dir = format!("tv/{}/pass/", hex(&w.tv.key));
        let name = b.0 .0.list(&dir).unwrap().remove(0);
        let mut bytes = b.0 .0.get(&name).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        b.0 .0.put(&name, &bytes).unwrap();
    }
    let number = w.number();
    assert!(w.give(&w.tv, &["a"], &[OTHER]).is_err());
    assert_eq!(w.number(), number);
    // and it can still be removed
    remove(&w.tv, w.worker.as_ref(), &w.stores(), now()).unwrap();
}
