//! What a store costs with `RECORDS` records (10 unless said), on two devices
//! and one box in memory: time, requests, bytes each way, memory, disk.
//!   RECORDS=100000 cargo test --release -p commonty-records-store --test cost -- --nocapture
use commonty_records_store::app::{Db, Indexes, Set, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Default)]
struct Box_ {
    held: Mutex<BTreeMap<String, Vec<u8>>>,
    asked: AtomicU64,
    up: AtomicU64,
    down: AtomicU64,
    names: AtomicU64,
}
impl PieceStore for Box_ {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        self.asked.fetch_add(1, Relaxed);
        self.up.fetch_add(b.len() as u64, Relaxed);
        let mut h = self.held.lock().unwrap();
        match h.get(n) {
            Some(x) if x != b => Err(io::Error::other("held")),
            _ => { h.insert(n.into(), b.into()); Ok(()) }
        }
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> {
        self.asked.fetch_add(1, Relaxed);
        let v = self.held.lock().unwrap().get(n).cloned().ok_or(io::ErrorKind::NotFound)?;
        self.down.fetch_add(v.len() as u64, Relaxed);
        Ok(v)
    }
    fn get_range(&self, _: &str, _: u64, _: u64) -> io::Result<Vec<u8>> { unimplemented!() }
    fn exists(&self, n: &str) -> io::Result<bool> {
        self.asked.fetch_add(1, Relaxed);
        Ok(self.held.lock().unwrap().contains_key(n))
    }
    fn delete(&self, n: &str) -> io::Result<()> {
        self.asked.fetch_add(1, Relaxed);
        self.held.lock().unwrap().remove(n);
        Ok(())
    }
    fn list(&self, p: &str) -> io::Result<Vec<String>> {
        self.asked.fetch_add(1, Relaxed);
        let v: Vec<String> = self.held.lock().unwrap().range(p.to_string()..).take_while(|(k, _)| k.starts_with(p)).map(|(k, _)| k.clone()).collect();
        self.names.fetch_add(v.len() as u64, Relaxed);
        Ok(v)
    }
    fn free(&self) -> io::Result<u64> { Ok(1 << 40) }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        Ok((self.free()?, 0))
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(Vec::new())
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        Ok(true)
    }
    fn takes_records(&self) -> io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}
impl Box_ {
    fn took(&self, what: &str, t: Instant) -> [u64; 3] {
        let (asked, up, down) = (self.asked.swap(0, Relaxed), self.up.swap(0, Relaxed), self.down.swap(0, Relaxed));
        println!("{what:34} {:>10.2} ms  requests {asked:>6}  up {up:>11}  down {down:>11}  names {:>7}", t.elapsed().as_secs_f64() * 1e3, self.names.swap(0, Relaxed));
        [asked, up, down]
    }
}
fn mem(what: &str) {
    let Ok(s) = std::fs::read_to_string("/proc/self/status") else { return };
    let f = |k: &str| s.lines().find(|l| l.starts_with(k)).unwrap().split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() / 1024;
    println!("{what:34} memory now {} MB, most {} MB", f("VmRSS"), f("VmHWM"));
}
const MAIL: Table = Table::new("mail", 1);
const F: [Text; 5] = [Text::new("subject"), Text::new("from"), Text::new("date"), Text::new("file"), Text::new("read")];
const TAGS: Set = Set::new("tags");

/// Requests, bytes up and bytes down: the same however much the store holds.
/// Never raised
fn within(what: &str, took: [u64; 3], most: [u64; 3]) {
    assert!(took.iter().zip(most).all(|(t, m)| *t <= m), "{what}: {took:?} over {most:?}");
}

#[test]
fn cost() {
    run(std::env::var("RECORDS").map_or(10, |n| n.parse().unwrap()));
}

#[test]
fn the_same_limits_at_10_000_records() {
    // a debug build takes long
    if !cfg!(debug_assertions) {
        run(10_000);
    }
}

fn run(n: usize) {
    let dir = tempfile::TempDir::new().unwrap();
    let open = |who: u8| {
        let mut ring = Ring::default();
        ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
        let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
        Db::open(&dir.path().join(who.to_string()), keys, Box::new(|_| Standing::Now), Indexes::default().by_value(&MAIL, F[1]).words(&MAIL, F[0])).unwrap()
    };
    let b = Box_::default();
    let boxes: [&dyn PieceStore; 1] = [&b];
    let mut one = open(1);
    let mut two = open(2);
    one.sync(&boxes).unwrap();
    two.sync(&boxes).unwrap();
    let t = Instant::now();
    let mut ids = Vec::new();
    let mut left = n;
    while left > 0 {
        let now = left.min(1000);
        one.edit(&MAIL, |e| for i in 0..now {
            let id = e.new_record();
            e.put(id, F[0], format!("Re: the message about number {i} of {left}"));
            e.put(id, F[1], format!("sender{}@example.org", i % 50));
            e.put(id, F[2], "2026-12-23T04:00");
            e.put(id, F[3], "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4");
            e.put(id, F[4], "0");
            e.add(id, TAGS, "inbox");
            ids.push(id);
        }).unwrap();
        left -= now;
    }
    b.took("write all", t);
    let t = Instant::now(); one.sync(&boxes).unwrap(); b.took("sync all (one)", t);
    mem("one holds all");
    let t = Instant::now(); two.sync(&boxes).unwrap(); b.took("sync all (two)", t);
    let t = Instant::now(); one.checkpoint(&boxes).unwrap(); b.took("checkpoint", t);
    for (w, d) in [("two agrees", 2), ("one settles", 1), ("two settles", 2), ("one again", 1)] {
        let t = Instant::now(); if d == 2 { &mut two } else { &mut one }.sync(&boxes).unwrap(); b.took(w, t);
    }
    mem("both, settled");
    let mut x = 88172645463325252u64;
    let mut rnd = || { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as usize };
    let mut times = Vec::new();
    for i in 0..300 {
        let id = ids[rnd() % ids.len()];
        let t = Instant::now();
        one.edit(&MAIL, |e| e.put(id, F[4], format!("{i}"))).unwrap();
        times.push(t.elapsed());
        if i == 0 {
            within("a write", b.took("-", t), [0, 0, 0]);
            let t = Instant::now();
            one.sync(&boxes).unwrap();
            within("sync one small change", b.took("sync one small change", t), [20, 512, 600]);
            let t = Instant::now();
            one.sync(&boxes).unwrap();
            within("sync with nothing new", b.took("sync with nothing new", t), [20, 0, 600]);
            let t = Instant::now();
            two.sync(&boxes).unwrap();
            within("taking one small change", b.took("two takes it", t), [20, 0, 1024]);
        }
    }
    times.sort();
    println!("one edit: median {:?}, 99th {:?}, most {:?}", times[150], times[296], times[299]);
    let t = Instant::now(); one.sync(&boxes).unwrap(); b.took("300 edits: one syncs, offers", t);
    for (w, d) in [("300: two agrees", 2), ("300: one settles", 1), ("300: two settles", 2), ("300: one again", 1)] {
        let t = Instant::now(); if d == 2 { &mut two } else { &mut one }.sync(&boxes).unwrap(); b.took(w, t);
    }
    println!("held by the box {}", b.held.lock().unwrap().values().map(Vec::len).sum::<usize>());
    for f in std::fs::read_dir(dir.path().join("1")).unwrap() { let f = f.unwrap(); println!("  on disk {:?} {}", f.file_name().to_string_lossy().chars().take(12).collect::<String>(), f.metadata().unwrap().len()); }
    drop(one); drop(two);
    mem("closed");
    let t = Instant::now(); let one = open(1); assert!(!one.list(&MAIL, 50).is_empty());
    within("open and list", b.took("open, first list", t), [0, 0, 0]);
    drop(one.store().unwrap()); b.took("open, first edit possible", t);
    mem("opened");
    let mut three = { drop(one); open(3) };
    let t = Instant::now(); three.sync(&boxes).unwrap(); b.took("a new device's first sync", t);
}
