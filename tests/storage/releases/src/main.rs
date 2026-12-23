//! The same steps on a released version's devices and boxes and on this
//! tree's, then: did each step answer alike, does every device read the same
//! files, and is the same on the boxes' disks? What differs is counted by
//! kind; a kind MEANT does not name fails the run.
//!
//!   run.sh <work folder> [--service] [--walks N] [--steps N] [--seed N]
//!
//! TRACE=1 prints every step with both answers.
//!
//! `--service`: this tree's boxes with their retention service (the release
//! has none). Without it, as a release without retention would run.
use std::collections::BTreeMap;

mod before {
    use old as storage;
    mod boxes {
        use super::storage;
        include!("old_box.rs");
    }
    include!("side.rs");
}
mod after {
    use new as storage;
    mod boxes {
        use super::storage;
        include!("new_box.rs");
    }
    include!("side.rs");
}

#[derive(Clone, Debug)]
pub enum Op {
    Put(usize, String, Vec<u8>),
    Import(usize, String, Vec<u8>),
    Delete(usize, String),
    Purge(usize, String),
    Sync(usize),
    Clean(usize),
    Repair(usize),
    Thin(usize),
    Reopen(usize),
    Away(usize, bool),
    Wait(u64),
    Join,
}

impl Op {
    fn device(&self) -> usize {
        match self {
            Op::Put(d, ..) | Op::Import(d, ..) | Op::Delete(d, _) | Op::Purge(d, _) | Op::Sync(d) | Op::Clean(d) | Op::Repair(d) | Op::Thin(d) | Op::Reopen(d) => *d,
            _ => 0,
        }
    }
    fn short(&self) -> String {
        match self {
            Op::Put(d, n, b) => format!("Put({d}, {n}, {} bytes)", b.len()),
            Op::Import(d, n, b) => format!("Import({d}, {n}, {} bytes)", b.len()),
            o => format!("{o:?}"),
        }
    }
}

// what a box's disk holds: files and bytes under each first folder, and the
// bytes no live name leads to
#[derive(Default, Debug, Clone)]
pub struct Disk {
    pub folders: BTreeMap<String, (usize, u64)>,
    pub kept: u64,
}

// (with the service, without, the kind, why it is meant)
const MEANT: &[(bool, bool, &str, &str)] = &[
    (true, false, "disk: folder recovery", "recovery commits and their certificates (storage-retention-protocol.md)"),
    (true, false, "disk: kept bytes", "deleted and replaced values stay ninety days (storage.md, History)"),
];

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}

fn body(seed: u64, len: usize) -> Vec<u8> {
    let mut out = vec![0; len];
    blake3::Hasher::new().update(&seed.to_le_bytes()).finalize_xof().fill(&mut out);
    out
}

#[derive(Default)]
struct Found(BTreeMap<String, (usize, String)>);
impl Found {
    fn add(&mut self, kind: &str, what: String) {
        self.0.entry(kind.into()).or_insert((0, what)).0 += 1;
    }
}

// Both sides' steps draw the same random bytes, each in a thread of its own
// (a map's order is drawn once a thread)
// (fixed.c): what differs is then never chance
extern "C" { fn dlsym(handle: *mut u8, name: *const u8) -> *mut u8; }
static DRAWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
fn alike<A: Send, B: Send>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B + Send) -> (A, B) {
    let n = DRAWN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let seed = std::env::var("RANDOM_SEED").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(1).wrapping_mul(1_000_003).wrapping_add(n);
    let begin = || unsafe {
        let f = dlsym(std::ptr::null_mut(), b"fixed_random\0".as_ptr());
        if !f.is_null() { std::mem::transmute::<*mut u8, extern "C" fn(u64)>(f)(seed) }
    };
    fn run<T: Send>(begin: impl Fn(), f: impl FnOnce() -> T + Send) -> T {
        begin();
        std::thread::scope(|s| s.spawn(f).join().unwrap())
    }
    (run(begin, a), run(begin, b))
}

struct Pair {
    old: before::Fleet,
    new: after::Fleet,
    // where this is, for the first example of a kind
    name: String,
    boxes: usize,
    // a step answered differently: what differs after it may follow from it
    apart: bool,
}

// a difference that comes after a step the two answered differently
const FOLLOWS: &str = "follows: after a step they answered differently";

impl Pair {
    fn new(name: &str, boxes: usize, service: bool) -> Pair {
        let (old, new) = alike(|| before::Fleet::new(boxes, false), || after::Fleet::new(boxes, service));
        Pair { old, new, name: name.into(), boxes, apart: false }
    }

    fn add(&self, found: &mut Found, kind: &str, what: String) {
        found.add(if self.apart { FOLLOWS } else { kind }, what);
    }

    fn step(&mut self, op: Op, found: &mut Found) {
        let (a, b) = alike(|| self.old.step(&op), || self.new.step(&op));
        if a != b {
            let verb = op.short().split('(').next().unwrap_or("").to_lowercase();
            // one works and the other does not, or both say it in other words
            let good = |s: &str| !s.contains("Err: ");
            let kind = if good(&a) == good(&b) { format!("words: {verb}") } else { format!("answer: {verb}: {}", if good(&a) { "worked, now refused" } else { "refused, now works" }) };
            self.add(found, &kind, format!("{}, {}: before {a:?}, now {b:?}", self.name, op.short()));
            self.apart |= good(&a) != good(&b);
        }
        if std::env::var_os("TRACE").is_some() {
            println!("{} {}: {a} | {b}", self.name, op.short());
        }
        let d = op.device();
        let (a, b) = (self.old.waiting(d), self.new.waiting(d));
        if (a == 0) != (b == 0) {
            self.add(found, &format!("waiting: {}", if a == 0 { "sent, now waits" } else { "waited, now sent" }), format!("{}, after {}: before {a} bundles wait, now {b}", self.name, op.short()));
        }
    }

    // every box there, every device caught up and cleaned up
    fn settle(&mut self, found: &mut Found) {
        for b in 0..self.boxes {
            self.step(Op::Away(b, false), found);
        }
        for _ in 0..3 {
            for d in 0..self.old.devices() {
                self.step(Op::Sync(d), found);
            }
        }
        for _ in 0..3 {
            for d in 0..self.old.devices() {
                self.step(Op::Clean(d), found);
            }
        }
        self.step(Op::Repair(0), found);
        for d in 0..self.old.devices() {
            self.step(Op::Sync(d), found);
        }
    }

    fn compare(&self, found: &mut Found) {
        for d in 0..self.old.devices() {
            let (a, b) = (self.old.files(d), self.new.files(d));
            for name in a.keys().chain(b.keys().filter(|n| !a.contains_key(*n))) {
                if a.get(name) != b.get(name) {
                    self.add(found, "reading: another file, or none", format!("{}, device {d}, {name}: before {:?}, now {:?}", self.name, a.get(name), b.get(name)));
                } else if self.old.versions(d, name) != self.new.versions(d, name) {
                    self.add(found, "reading: another number of versions", format!("{}, device {d}, {name}: before {}, now {}", self.name, self.old.versions(d, name), self.new.versions(d, name)));
                }
            }
        }
        for i in 0..self.boxes {
            let (a, b) = (self.old.disk(i), self.new.disk(i));
            let none = (0, 0);
            for f in a.folders.keys().chain(b.folders.keys().filter(|f| !a.folders.contains_key(*f))) {
                let (x, y) = (a.folders.get(f).unwrap_or(&none), b.folders.get(f).unwrap_or(&none));
                // a catalog's bytes differ by a few with its random ids
                let near = x.0 == y.0 && x.1.abs_diff(y.1) <= 64 + x.1 / 20;
                if !near {
                    self.add(found, &format!("disk: folder {f}"), format!("{}, box {i}: before {} files {} bytes, now {} files {} bytes", self.name, x.0, x.1, y.0, y.1));
                }
            }
            if b.kept > a.kept + 4096 {
                self.add(found, "disk: kept bytes", format!("{}, box {i}: {} bytes no name leads to, before {}", self.name, b.kept, a.kept));
            }
        }
    }
}

const NAMES: [&str; 6] = ["notes", "photos/a", "photos/b", "work/plan", "work/table", "film"];

fn walk(seed: u64, steps: usize, service: bool, found: &mut Found) {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let boxes = 3 + r.next(2);
    let mut p = Pair::new("", boxes, service);
    let mut away = vec![false; boxes];
    for i in 0..steps {
        p.name = format!("walk {seed} step {i}");
        let d = r.next(p.old.devices());
        let name = NAMES[r.next(NAMES.len())].to_string();
        let size = [40, 3_000, 90_000, 700_000][r.next(4)];
        let made = body(seed * 1000 + i as u64, size);
        let op = match r.next(100) {
            0..=29 => Op::Put(d, name, made),
            30..=35 => Op::Import(d, name, made),
            36..=43 => Op::Delete(d, name),
            44..=45 => Op::Purge(d, name),
            46..=69 => Op::Sync(d),
            70..=75 => Op::Clean(d),
            76..=79 => Op::Repair(d),
            80 => Op::Thin(d),
            81..=84 => Op::Reopen(d),
            // one box away at most: two are more than 2+1 bears
            85..=90 => match away.iter().position(|a| *a) {
                Some(b) => {
                    away[b] = false;
                    Op::Away(b, false)
                }
                None => {
                    let b = r.next(boxes);
                    away[b] = true;
                    Op::Away(b, true)
                }
            },
            91..=96 => Op::Wait([600, 90_000, 40 * 86_400][r.next(3)]),
            _ if p.old.devices() < 3 => Op::Join,
            _ => Op::Sync(d),
        };
        p.step(op, found);
        if i % 20 == 19 {
            p.settle(found);
            away.fill(false);
            p.compare(found);
        }
    }
    p.settle(found);
    p.compare(found);
}

// the cases that have names: what a person does and what is then on the disks
fn named(service: bool, found: &mut Found) {
    let big = || body(7, 5 << 20);
    let mut p = Pair::new("a file saved and deleted", 3, service);
    for op in [Op::Put(0, "film".into(), big()), Op::Sync(0), Op::Delete(0, "film".into()), Op::Purge(0, "film".into())] {
        p.step(op, found);
    }
    p.settle(found);
    p.compare(found);

    let mut p = Pair::new("a file saved again and again", 3, service);
    for i in 0..10 {
        p.step(Op::Put(0, "table".into(), body(i, 200_000)), found);
        p.step(Op::Sync(0), found);
    }
    p.settle(found);
    p.compare(found);

    let mut p = Pair::new("a new device while one of four boxes is away", 4, service);
    for op in [Op::Put(0, "notes".into(), body(1, 3000)), Op::Sync(0), Op::Away(0, true), Op::Join, Op::Sync(1), Op::Put(1, "from the phone".into(), body(2, 3000)), Op::Sync(1), Op::Sync(1)] {
        p.step(op, found);
    }
    p.settle(found);
    p.compare(found);

    let mut p = Pair::new("a box away for good", 4, service);
    for op in [Op::Put(0, "notes".into(), body(1, 90_000)), Op::Sync(0), Op::Away(1, true), Op::Wait(3 * 86_400), Op::Repair(0), Op::Wait(3 * 86_400), Op::Repair(0), Op::Put(0, "later".into(), body(3, 90_000)), Op::Sync(0)] {
        p.step(op, found);
    }
    p.compare(found);
}

// what a box itself does with an owner that is gone, and with rebuilt pieces
// that waited for their record
fn boxes_own(found: &mut Found) {
    let owner = [7u8; 32];
    let space = format!("o/{}", hex::encode(owner));
    macro_rules! gone {
        ($net:ident, $of:expr) => {{
            let t = tempfile::TempDir::new().unwrap();
            std::fs::create_dir_all(t.path().join(&space).join("pieces")).unwrap();
            std::fs::write(t.path().join(&space).join("pieces/x"), [1; 5000]).unwrap();
            let r = $net::removed::Removed::load(t.path(), 100).unwrap();
            r.note(&[owner], 1000).unwrap();
            let said = r.erase($of(t.path()), &owner, 2000).map(|n| n > 0).map_err(|e| e.kind());
            (format!("{said:?}"), t.path().join(&space).join("pieces/x").exists())
        }};
    }
    let (a, b) = (gone!(old_net, |p| p), gone!(new_net, |p| p /* folder or store */));
    if a != b {
        found.add("erasing an account that is gone", format!("before {} (files there: {}), now {} (files there: {})", a.0, a.1, b.0, b.1));
    }
    macro_rules! waited {
        ($net:ident, $store:ident) => {{
            let t = tempfile::TempDir::new().unwrap();
            let store = std::sync::Arc::new($store::boxes::DirStore::create(&t.path().join("box")).unwrap());
            let key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
            let server = $net::server::PieceServer::new(store.clone(), key, &[owner], &[], &[], 1 << 30);
            $store::boxes::PieceStore::put(store.as_ref(), "incoming/o_x_pieces_y", &[1; 5000]).unwrap();
            let file = t.path().join("box/incoming/o_x_pieces_y");
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 86_400);
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
            server.expire_staged();
            file.exists()
        }};
    }
    let (a, b) = (waited!(old_net, old), waited!(new_net, new));
    if a != b {
        found.add("rebuilt pieces that waited three days", format!("before still there: {a}, now still there: {b}"));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |n: &str, d: u64| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(d);
    let service = args.iter().any(|a| a == "--service");
    // what differs only because of an earlier difference is counted, not judged
    let (walks, steps, seed) = (number("--walks", 20), number("--steps", 60) as usize, number("--seed", 1));
    let mut found = Found::default();
    boxes_own(&mut found);
    named(service, &mut found);
    for s in seed..seed + walks {
        walk(s, steps, service, &mut found);
    }
    println!("{} walks of {steps} steps, seeds {seed} to {}, this tree's boxes {} their retention service", walks, seed + walks - 1, if service { "with" } else { "without" });
    let mut unmeant = 0;
    for (kind, (n, first)) in &found.0 {
        if kind == FOLLOWS {
            println!("\n        {kind}: {n} times");
            continue;
        }
        let why = MEANT.iter().find(|(with, without, k, _)| k == kind && if service { *with } else { *without }).map(|m| m.3);
        unmeant += usize::from(why.is_none());
        println!("\n{} {kind}: {n} times\n   first: {first}{}", if why.is_some() { "meant  " } else { "DIFFERS" }, why.map(|w| format!("\n   why: {w}")).unwrap_or_default());
    }
    println!("\n{} kinds of difference, {unmeant} not meant", found.0.len());
    std::process::exit(i32::from(unmeant > 0));
}
