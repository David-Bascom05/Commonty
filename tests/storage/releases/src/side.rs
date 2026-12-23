// One version's devices and boxes. Included twice (main.rs), so each step is
// the same code on both; `boxes::make` is the version's own.
use super::{Disk, Op};
use std::collections::{BTreeMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use storage::{boxes::PieceStore, Client};

pub struct Fleet {
    dir: tempfile::TempDir,
    boxes: Vec<Arc<boxes::Sized>>,
    devices: Vec<Option<Client>>,
    key: String,
    now: u64,
}

// what a version says of an error, without the random names in it
fn said(e: impl std::fmt::Display) -> String {
    let words: Vec<String> = e.to_string().split(' ').map(|w| if w.len() >= 12 && w.chars().all(|c| c.is_ascii_hexdigit()) { "<name>".into() } else { w.into() }).collect();
    format!("Err: {}", words.join(" "))
}

impl Fleet {
    pub fn new(boxes: usize, service: bool) -> Fleet {
        let dir = tempfile::TempDir::new().unwrap();
        let boxes = (0..boxes).map(|i| Arc::new(boxes::make(&dir.path().join(format!("box{i}")), service))).collect();
        let (client, key) = Client::init(&dir.path().join("device0"), "device0").unwrap();
        let mut f = Fleet { dir, boxes, devices: vec![], key, now: 1_800_000_000 };
        let client = f.reach(client);
        f.devices.push(Some(client));
        f
    }

    fn reach(&self, mut c: Client) -> Client {
        for (i, b) in self.boxes.iter().enumerate() {
            c.attach(100 + i as u64, "here", &format!("home{i}"), &format!("box{i}"), b.clone() as Arc<dyn PieceStore>);
        }
        c.clock = Some(self.now);
        c
    }

    #[allow(dead_code)] // asked of one side only
    pub fn devices(&self) -> usize {
        self.devices.len()
    }

    pub fn step(&mut self, op: &Op) -> String {
        self.now += 1;
        let now = self.now;
        let ok = |r: Result<String, storage::Error>| r.unwrap_or_else(said);
        if let Op::Join = op {
            let n = self.devices.len();
            let c = Client::recover(&self.dir.path().join(format!("device{n}")), &format!("device{n}"), &self.key).unwrap();
            let c = self.reach(c);
            self.devices.push(Some(c));
            return "joined".into();
        }
        match op {
            Op::Away(b, away) => {
                self.boxes[*b].away.store(*away, Ordering::SeqCst);
                return String::new();
            }
            Op::Wait(s) => {
                self.now += s;
                return String::new();
            }
            Op::Reopen(d) => {
                self.devices[*d] = None;
                let c = Client::open(&self.dir.path().join(format!("device{d}"))).unwrap();
                self.devices[*d] = Some(self.reach(c));
                return "opened".into();
            }
            _ => {}
        }
        let d = op.device();
        let c = self.devices[d].as_mut().unwrap();
        c.clock = Some(now);
        match op {
            Op::Put(_, name, body) => ok(c.put(name, body).map(|_| "saved".into())),
            Op::Delete(_, name) => ok(c.delete(name).map(|_| "deleted".into())),
            Op::Purge(_, name) => ok(c.purge(name, name).map(|n| format!("purged {n}"))),
            Op::Sync(_) => ok(c.sync().map(|r| r.flush.map_or("synced".into(), |e| format!("synced, but {}", said(e))))),
            Op::Clean(_) => ok(c.gc().map(|_| "cleaned".into())),
            Op::Repair(_) => ok(c.repair(false).map(|r| format!("repaired, bad {} stuck {}", r.bad_pieces, r.stuck))),
            Op::Thin(_) => ok(c.thin_history().map(|n| format!("thinned {n}"))),
            Op::Import(_, name, body) => ok(import(c, name, body)),
            _ => unreachable!(),
        }
    }

    pub fn waiting(&self, d: usize) -> usize {
        self.devices[d].as_ref().unwrap().waiting_uploads()
    }

    // every name a device lists, with what it reads there
    pub fn files(&self, d: usize) -> BTreeMap<String, String> {
        let c = self.devices[d].as_ref().unwrap();
        c.list().iter().map(|l| (l.name.clone(), match c.get(&l.name) {
            Ok(b) => format!("{} bytes {}", b.len(), &blake3::hash(&b).to_hex()[..8]),
            Err(e) => said(e),
        })).collect()
    }

    pub fn versions(&self, d: usize, name: &str) -> String {
        self.devices[d].as_ref().unwrap().history(name).map_or_else(said, |h| h.len().to_string())
    }

    pub fn disk(&self, i: usize) -> Disk {
        let root = self.dir.path().join(format!("box{i}"));
        let mut disk = Disk::default();
        walk(&root, &root, &mut disk, &mut HashSet::new());
        disk
    }
}

fn import(c: &mut Client, name: &str, body: &[u8]) -> Result<String, storage::Error> {
    let mut d = c.direct_begin()?;
    c.direct_file(&mut d, name, body.len() as u64)?;
    let full = c.direct_add(&mut d, body)?;
    let last = c.direct_last(&mut d);
    for up in full.into_iter().chain(last) {
        let p = match up.prepare() {
            Ok(p) => p,
            Err(e) => {
                c.direct_abort(d);
                return Err(e);
            }
        };
        c.start_upload(&p)?;
        if let Err(e) = p.send() {
            c.direct_abort(d);
            return Err(e);
        }
        c.finish_upload(p)?;
    }
    c.direct_commit(d).map(|v| format!("imported {}", v.len()))
}

// each file under its first folder; what no name of the store leads to
// (kept old values, lists of the retention authority) is `kept`
fn walk(root: &Path, dir: &Path, disk: &mut Disk, seen: &mut HashSet<u64>) {
    let mut later = vec![];
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let m = std::fs::symlink_metadata(&p).unwrap();
        let first = p.strip_prefix(root).unwrap().iter().next().unwrap().to_string_lossy().into_owned();
        if first == ".retained-v1" && dir == root {
            later.push(p);
        } else if m.is_dir() {
            walk(root, &p, disk, seen);
        } else if first.starts_with(".retained-v1") {
            if seen.insert(m.ino()) {
                disk.kept += m.len();
            }
        } else {
            seen.insert(m.ino());
            let f = disk.folders.entry(first).or_default();
            f.0 += 1;
            f.1 += m.len();
        }
    }
    // the store's own names first: a kept value they share is not extra
    for p in later {
        walk(root, &p, disk, seen);
    }
}
