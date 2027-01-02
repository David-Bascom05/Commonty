//! Boxes as they run: each a folder of its own under its own retention
//! authority, asked through its socket, with signed time the test sets
//! (`time_evidence::fake`). Homes are what the test says they are.
#![allow(dead_code)]
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::retention_lifecycle::{poll_with, Cleaner, Status};
use commonty_storage::retention_queue::{Budget, Round};
use commonty_storage::retention_rpc::{serve_listener, Disk};
use commonty_storage::time_evidence::fake;
use commonty_storage::Client;
use std::collections::BTreeMap;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const DAY: u64 = 86_400;
/// Whose keys sign the time: any but a running box's
const SEED: u8 = 7;

/// The store a device holds: the box as it is reached, which a test switches
/// off (`on`)
pub struct Reached {
    pub held: Arc<DirStore>,
    pub on: AtomicBool,
    pub asked: Mutex<BTreeMap<&'static str, (u64, u64)>>,
}

impl Reached {
    fn up(&self) -> std::io::Result<()> {
        if self.on.load(Ordering::SeqCst) { Ok(()) } else { Err(std::io::Error::new(std::io::ErrorKind::NotConnected, "box offline")) }
    }
    fn count(&self, op: &'static str, bytes: u64) {
        let mut asked = self.asked.lock().unwrap();
        let n = asked.entry(op).or_default();
        n.0 += 1;
        n.1 += bytes;
    }
    pub fn switch(&self, on: bool) { self.on.store(on, Ordering::SeqCst); }
    /// requests by kind since the last call, each with the bytes it carried
    pub fn taken(&self) -> BTreeMap<&'static str, (u64, u64)> { std::mem::take(&mut self.asked.lock().unwrap()) }
}

impl PieceStore for Reached {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.up()?;
        let got = self.held.put(name, bytes);
        self.count("put", bytes.len() as u64);
        got
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> {
        self.up()?;
        let got = self.held.get(name);
        self.count("get", got.as_ref().map_or(0, |b| b.len() as u64));
        got
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
        self.up()?;
        let got = self.held.get_range(name, offset, len);
        self.count("get_range", got.as_ref().map_or(0, |b| b.len() as u64));
        got
    }
    fn exists(&self, name: &str) -> std::io::Result<bool> {
        self.up()?;
        let got = self.held.exists(name);
        self.count("exists", 0);
        got
    }
    fn delete(&self, name: &str) -> std::io::Result<()> {
        self.up()?;
        let got = self.held.delete(name);
        self.count("delete", 0);
        got
    }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> {
        self.up()?;
        let got = self.held.list(prefix);
        self.count("list", 0);
        got
    }
    fn list_page(&self, prefix:&str, after:&str, limit:usize) -> std::io::Result<Vec<String>> {
        self.up()?;
        let got = self.held.list_page(prefix, after, limit);
        self.count("list_page", 0);
        got
    }
    fn free(&self) -> std::io::Result<u64> {
        self.up()?;
        let got = self.held.free();
        self.count("free", 0);
        got
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.up()?;
        let got = self.held.space();
        self.count("space", 0);
        got
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        self.up()?;
        let got = self.held.disks();
        self.count("disks", 0);
        got
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        self.up()?;
        let got = self.held.takes_checkpoints();
        self.count("takes_checkpoints", 0);
        got
    }
    fn takes_records(&self) -> std::io::Result<bool> {
        self.up()?;
        let got = self.held.takes_records();
        self.count("takes_records", 0);
        got
    }
    fn takes_later_kinds(&self) -> std::io::Result<bool> {
        self.up()?;
        let got = self.held.takes_later_kinds();
        self.count("takes_later_kinds", 0);
        got
    }
    fn retention_capability(&self) -> std::io::Result<bool> {
        self.up()?;
        let got = self.held.retention_capability();
        self.count("retention_capability", 0);
        got
    }
    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8; 32])]) -> std::io::Result<()> {
        self.up()?;
        let got = self.held.commit_recovery(name, bytes, dependencies);
        self.count("commit_recovery", 0);
        got
    }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &commonty_storage::recovery_list::ListRef) -> std::io::Result<()> {
        self.up()?;
        let got = self.held.commit_recovery_listed(name, bytes, list);
        self.count("commit_recovery_listed", 0);
        got
    }
    fn retention_protected(&self, namespace: &str) -> std::io::Result<bool> {
        self.up()?;
        let got = self.held.retention_protected(namespace);
        self.count("retention_protected", 0);
        got
    }
    fn latch_protection(&self, namespace: &str) -> std::io::Result<()> {
        self.up()?;
        let got = self.held.latch_protection(namespace);
        self.count("latch_protection", 0);
        got
    }
    fn protection_receipt(&self, namespace:&str) -> std::io::Result<Vec<u8>> {
        self.up()?;
        let got = self.held.protection_receipt(namespace);
        self.count("protection_receipt", 0);
        got
    }
    fn authority_key(&self) -> std::io::Result<[u8; 32]> {
        self.up()?;
        let got = self.held.authority_key();
        self.count("authority_key", 0);
        got
    }
    fn shared_challenge(&self, namespace: &str) -> std::io::Result<[u8; 32]> {
        self.up()?;
        let got = self.held.shared_challenge(namespace);
        self.count("shared_challenge", 0);
        got
    }
    fn authorize_shared(&self, namespace: &str, commit: [u8; 32], authorization: &[u8]) -> std::io::Result<()> {
        self.up()?;
        let got = self.held.authorize_shared(namespace, commit, authorization);
        self.count("authorize_shared", 0);
        got
    }
    fn retirement_proof(&self, name: &str) -> std::io::Result<Vec<u8>> {
        self.up()?;
        let got = self.held.retirement_proof(name);
        self.count("retirement_proof", 0);
        got
    }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> std::io::Result<Vec<u8>> {
        self.up()?;
        let got = self.held.recovery_receipt(name, epoch);
        self.count("recovery_receipt", 0);
        got
    }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.up()?;
        let got = self.held.admit_recovery_certificate(name, bytes);
        self.count("admit_recovery_certificate", 0);
        got
    }
    fn reserve_capacity(&self, namespace: &str, desired_total_bytes: u64) -> std::io::Result<u64> {
        self.up()?;
        let got = self.held.reserve_capacity(namespace, desired_total_bytes);
        self.count("reserve_capacity", 0);
        got
    }
    fn capacity_grant(&self, namespace: &str) -> std::io::Result<u64> {
        self.up()?;
        let got = self.held.capacity_grant(namespace);
        self.count("capacity_grant", 0);
        got
    }
    fn charged_usage(&self, namespace: &str) -> std::io::Result<u64> {
        self.up()?;
        let got = self.held.charged_usage(namespace);
        self.count("charged_usage", 0);
        got
    }
}
pub struct House {
    pub root: PathBuf,
    /// what the box's own programs hold: the one that can take away
    pub authority: Arc<DirStore>,
    /// what a device reaches
    pub store: Arc<Reached>,
    pub home: String,
}

pub fn boxes(dir: &Path, homes: &[&str]) -> Vec<House> {
    homes.iter().enumerate().map(|(i, home)| one(dir, i, home)).collect()
}

pub fn one(dir: &Path, i: usize, home: &str) -> House {
    keeping(dir, i, home, 0)
}

/// a box that keeps `reserve` bytes of its disk free: more than it has, and
/// it is full
pub fn keeping(dir: &Path, i: usize, home: &str, reserve: u64) -> House {
    let (root, at) = (dir.join(format!("box{i}")), dir.join(format!("at{i}")));
    std::fs::create_dir_all(at.join("state")).unwrap();
    let authority = Arc::new(DirStore::create_local(&root).unwrap().with_retention_policy(fake::policy(SEED)).unwrap());
    let _ = std::fs::remove_file(at.join("sock"));
    let listener = UnixListener::bind(at.join("sock")).unwrap();
    let disk = Arc::new(Disk::new(authority.clone(), reserve));
    std::thread::spawn(move || serve_listener(listener, vec![Some(disk)]).unwrap());
    let held = Arc::new(DirStore::remote(&at.join("state"), &at.join("sock"), 0));
    let store = Arc::new(Reached { held, on: AtomicBool::new(true), asked: Mutex::default() });
    House { root, authority, store, home: home.into() }
}

pub fn attach(c: &mut Client, boxes: &[House]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, "eu", &b.home, &format!("box{i}"), b.store.clone());
    }
    c.set_recovery_time_policy(&fake::policy(SEED)).unwrap();
}

impl House {
    /// The box's clean-up as often as it finds something to do, the signed
    /// time being `t` throughout
    pub fn clean_up(&self, t: u64) -> Status {
        let mut gone = 0;
        for quiet in 0.. {
            let mut s = poll_with(&self.authority, |_, nonce| Ok(fake::evidence(SEED, nonce, t))).unwrap();
            gone += s.reclaimed;
            if s.reclaimed == 0 && !s.reconciliation_pending && quiet > 1 || quiet > 200 {
                s.reclaimed = gone;
                return s;
            }
        }
        unreachable!()
    }
    /// The same as the daemon does it: what is due alone, a few in hand at once
    pub fn tend(&self, t: u64) {
        let mut cleaner = Cleaner::default();
        let budget = Budget { time: std::time::Duration::from_secs(20), bytes: u64::MAX };
        // what one turn starts is due at once: looked for again until nothing is
        for _ in 0..3 {
            while cleaner.round(&self.authority, budget, &mut |_, nonce| Ok(fake::evidence(SEED, nonce, t)), &|| t, &mut || ()).unwrap().0 != Round::Idle {}
        }
    }
    /// every file under the box's folder by its first two levels: how many
    pub fn census(&self) -> BTreeMap<String, usize> {
        fn walk(at: &Path, root: &Path, out: &mut BTreeMap<String, usize>) {
            for e in std::fs::read_dir(at).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(&p, root, out);
                    continue;
                }
                let rel = p.strip_prefix(root).unwrap();
                let key: Vec<_> = rel.parent().unwrap().iter().take(2).map(|c| c.to_string_lossy().into_owned()).collect();
                *out.entry(key.join("/")).or_default() += 1;
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.root, &self.root, &mut out);
        out
    }
    pub fn bytes(&self) -> u64 {
        fn walk(at: &Path, seen: &mut std::collections::BTreeSet<u64>) -> u64 {
            use std::os::unix::fs::MetadataExt;
            std::fs::read_dir(at).unwrap().map(|e| {
                let p = e.unwrap().path();
                let m = std::fs::symlink_metadata(&p).unwrap();
                if m.is_dir() { walk(&p, seen) } else if seen.insert(m.ino()) { m.len() } else { 0 }
            }).sum()
        }
        walk(&self.root, &mut Default::default())
    }
}
