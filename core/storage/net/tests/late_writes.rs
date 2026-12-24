//! Writes that take effect late: random walks of one device over three real
//! piece servers, with the real client. A write a box received may be held
//! back, the device told it got no answer, and applied at any later moment:
//! after other writes, after the device was locked and unlocked, or after a
//! newer client opened its folder. At the end every held write lands and a new
//! device of the account signs in. It must show the newest state a box took.
//!
//!     cargo test --release -p commonty-storage-net --test late_writes -- --nocapture --ignored
//!
//! LATE_WALKS sets how many walks, LATE_SEED runs one, LATE_PERCENT how many
//! writes in a hundred are held back (0: none, the control), LATE_ONLY one
//! kind of write. A seed holds the same writes back for one kind that is
//! written once a box; the client's random ids move pieces between runs.

use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::keys::Keys;
use commonty_storage::Client;
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::wire::{Op, Request};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, RwLock};
use tempfile::TempDir;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

// what the device holds: a file's name and its size, which is the save that
// wrote it
type Files = BTreeMap<String, u64>;

struct Held {
    at: usize,
    frame: Vec<u8>,
    // the save the device was at when it sent this
    rev: usize,
}

// what the three boxes of one thread share with its walk
#[derive(Default)]
struct Net {
    // one stream a box: the client writes to the boxes side by side, and a
    // seed must hold the same writes back whichever arrives first
    chance: Option<[Rng; 3]>,
    percent: u64,
    // the one kind of write held back, else any
    only: Option<String>,
    down: [bool; 3],
    rev: usize,
    held: Vec<Held>,
    // the saves whose catalog a box took, and those whose content the device
    // had wholly up: a box was told a save that is in both
    took: BTreeSet<usize>,
    up: BTreeSet<usize>,
    // a piece or a record of it was held back in the sync under way
    short: bool,
    log: Vec<String>,
}

type Server = Arc<RwLock<Arc<PieceServer>>>;

struct Served {
    key: SigningKey,
    url: String,
    server: Server,
    disk: Arc<DirStore>,
}

// the box does as asked, and says whether that told it a catalog
fn apply(net: &mut Net, b: usize, server: &Server, disk: &DirStore, frame: &[u8], rev: usize) -> Vec<u8> {
    let answer = server.read().unwrap().clone().handle(frame);
    if let Ok((req, _)) = Request::open(frame) {
        let catalog = req.name.rsplit_once("/index/").is_some_and(|(_, d)| d.len() == 16);
        if req.op == Op::Put && catalog && disk.get(&req.name).is_ok_and(|held| held == req.body) {
            net.took.insert(rev);
            net.log.push(format!("box{b} took the catalog of save {rev}"));
        }
    }
    answer
}

// the kinds of write: catalog, mark, piece, delete, other
fn is(want: Option<&str>, r: &Request) -> bool {
    let Some(want) = want else { return true };
    let index = r.name.rsplit_once("/index/").map(|(_, d)| d.len());
    let kind = match (r.op, index) {
        (Op::Delete, _) => "delete",
        (_, Some(16)) => "catalog",
        (_, Some(_)) => "mark",
        _ if r.name.contains("/pieces/") => "piece",
        _ => "other",
    };
    kind == want
}

struct Boxes {
    rt: tokio::runtime::Runtime,
    dir: TempDir,
    keys: Keys,
    boxes: Vec<Served>,
    net: Arc<Mutex<Net>>,
}

impl Boxes {
    fn new() -> Boxes {
        let dir = if std::path::Path::new("/dev/shm").is_dir() { TempDir::new_in("/dev/shm") } else { TempDir::new() }.unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let net: Arc<Mutex<Net>> = Default::default();
        let keys = Keys::generate().unwrap();
        let box_keys: Vec<SigningKey> = (0..3).map(|i| SigningKey::from_bytes(&[i + 1; 32])).collect();
        let mut boxes = Vec::new();
        for (b, key) in box_keys.into_iter().enumerate() {
            let disk = Arc::new(DirStore::create_local(&dir.path().join(format!("first{b}"))).unwrap());
            let server: Server = Arc::new(RwLock::new(Arc::new(PieceServer::new(disk.clone(), key.clone(), &[keys.owner()], &[], &[], 1 << 30))));
            let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let (to, on) = (net.clone(), server.clone());
            // the box's disk changes with each walk
            let root = dir.path().to_path_buf();
            let handle = move |frame: &[u8]| {
                let mut net = to.lock().unwrap();
                if net.down[b] {
                    return Vec::new();
                }
                let write = Request::open(frame).is_ok_and(|(r, _)| matches!(r.op, Op::Put | Op::Delete) && is(net.only.as_deref(), &r));
                let percent = net.percent;
                if write && net.chance.as_mut().is_some_and(|c| c[b].below(100) < percent) {
                    net.short |= Request::open(frame).is_ok_and(|(r, _)| r.name.contains("/pieces/") || r.name.contains("/stripes/"));
                    let rev = net.rev;
                    // by box, each box's in the order they came
                    let after = net.held.iter().rposition(|h| h.at <= b).map_or(0, |i| i + 1);
                    net.held.insert(after, Held { at: b, frame: frame.to_vec(), rev });
                    return Vec::new();
                }
                let walk = std::fs::read_to_string(root.join("walk")).unwrap_or_default();
                let disk = DirStore::create_local(&root.join(format!("walk{walk}/box{b}"))).unwrap();
                let rev = net.rev;
                apply(&mut net, b, &on, &disk, frame, rev)
            };
            rt.spawn(commonty_storage_net::noise::serve_with(listener, key.clone(), Arc::new(handle), commonty_storage_net::resource::per_server()));
            boxes.push(Served { key, url, server, disk });
        }
        Boxes { rt, dir, keys, boxes, net }
    }

    // every box empty and just started
    fn fresh(&mut self, seed: u64, percent: u64, only: Option<&str>) {
        std::fs::write(self.dir.path().join("walk"), seed.to_string()).unwrap();
        for (b, x) in self.boxes.iter_mut().enumerate() {
            x.disk = Arc::new(DirStore::create_local(&self.dir.path().join(format!("walk{seed}/box{b}"))).unwrap());
            let server = PieceServer::new(x.disk.clone(), x.key.clone(), &[self.keys.owner()], &[], &[], 1 << 30);
            server.restarted_at(0);
            *x.server.write().unwrap() = Arc::new(server);
        }
        *self.net.lock().unwrap() = Net { chance: Some(std::array::from_fn(|b| Rng(seed ^ 0x5eed ^ (b as u64 + 1) << 32))), percent, only: only.map(str::to_owned), ..Net::default() };
    }

    fn attach(&self, c: &mut Client) {
        let owner = c.owner();
        for (i, b) in self.boxes.iter().enumerate() {
            let key = b.key.verifying_key().to_bytes();
            let store = RemoteStore::new(key, c.access().signer, vec![Route::Direct(b.url.clone())]);
            c.attach(place_id(&key), "r", &format!("home{i}"), &format!("box{i}"), Arc::new(Scoped::new(Arc::new(store), &owner)));
        }
    }

    // a held write lands
    fn land(&self, which: usize) {
        let mut net = self.net.lock().unwrap();
        let h = net.held.remove(which);
        let x = &self.boxes[h.at];
        net.log.push(format!("a write of save {} lands late on box{}", h.rev, h.at));
        apply(&mut net, h.at, &x.server, &x.disk, &h.frame, h.rev);
    }
}

// a sync, and whether it left all of the device's saves on the boxes
fn sync(w: &Boxes, c: &mut Client) {
    w.net.lock().unwrap().short = false;
    let done = c.sync().is_ok_and(|r| r.flush.is_none());
    let mut net = w.net.lock().unwrap();
    if done && !net.short && c.waiting_uploads() == 0 {
        let rev = net.rev;
        net.up.insert(rev);
    }
}

fn listed(c: &Client) -> Files {
    c.list().into_iter().map(|f| (f.name, f.size)).collect()
}

struct Walk {
    wrong: Option<String>,
    log: Vec<String>,
    held: usize,
}

fn walk(w: &mut Boxes, seed: u64, percent: u64, only: Option<&str>) -> Walk {
    w.fresh(seed, percent, only);
    let mut r = Rng(seed);
    let at = w.dir.path().join(format!("walk{seed}/device"));
    let mut c = Client::create(&at, "laptop", Keys::from_master(*w.keys.master())).unwrap();
    w.attach(&mut c);
    sync(w, &mut c);
    // an older client of the same folder, not yet gone
    let mut older: Option<Client> = None;
    let mut saves: Vec<Files> = vec![Files::new()];
    let mut held = 0;
    for _ in 0..8 + r.below(17) {
        let what = r.below(100);
        let file = format!("f{}", r.below(3));
        let say = |w: &Boxes, s: String| w.net.lock().unwrap().log.push(s);
        match what {
            0..=29 => {
                let rev = saves.len();
                let data = vec![b'a' + (rev % 26) as u8; rev];
                if c.put(&file, &data).is_ok() {
                    let mut now = saves[rev - 1].clone();
                    now.insert(file.clone(), rev as u64);
                    saves.push(now);
                    w.net.lock().unwrap().rev = rev;
                    say(w, format!("save {rev}: {file}"));
                }
            }
            30..=36 => {
                let rev = saves.len();
                if saves[rev - 1].contains_key(&file) && c.delete(&file).is_ok() {
                    let mut now = saves[rev - 1].clone();
                    now.remove(&file);
                    saves.push(now);
                    w.net.lock().unwrap().rev = rev;
                    say(w, format!("save {rev}: {file} deleted"));
                }
            }
            37..=60 => {
                say(w, "sync".into());
                sync(w, &mut c);
            }
            61..=68 => {
                say(w, "locked and unlocked".into());
                drop(older.take());
                drop(c);
                c = Client::open(&at).unwrap();
                w.attach(&mut c);
            }
            69..=72 => {
                say(w, "a newer client opens the folder".into());
                let mut newer = Client::open(&at).unwrap();
                w.attach(&mut newer);
                older = Some(std::mem::replace(&mut c, newer));
            }
            73..=76 => {
                if let Some(old) = older.as_mut() {
                    say(w, "the older client syncs".into());
                    let _ = old.sync();
                }
            }
            77..=84 => {
                let b = r.below(3) as usize;
                let mut net = w.net.lock().unwrap();
                net.down[b] = !net.down[b];
                let s = format!("box{b} {}", if net.down[b] { "stops answering" } else { "answers again" });
                net.log.push(s);
            }
            85..=87 => {
                say(w, "clean-up".into());
                let _ = c.gc();
            }
            _ => {
                let n = w.net.lock().unwrap().held.len();
                if n > 0 {
                    w.land(r.below(n as u64) as usize);
                    held += 1;
                }
            }
        }
    }
    drop(older);
    drop(c);
    loop {
        let n = w.net.lock().unwrap().held.len();
        if n == 0 {
            break;
        }
        w.land(r.below(n as u64) as usize);
        held += 1;
    }
    {
        let mut net = w.net.lock().unwrap();
        (net.down, net.chance) = ([false; 3], None);
    }
    let told = {
        let net = w.net.lock().unwrap();
        net.took.intersection(&net.up).max().copied().unwrap_or(0)
    };
    let new_at = w.dir.path().join(format!("walk{seed}/new"));
    let mut new = Client::create(&new_at, "new", Keys::from_master(*w.keys.master())).unwrap();
    w.attach(&mut new);
    let synced = new.sync();
    let shown = listed(&new);
    // each file as that save left it, or as a later one did (content that
    // went up after all)
    let old = saves[told].keys().chain(shown.keys()).find(|f| !saves[told..].iter().any(|s| s.get(*f) == shown.get(*f)));
    let mut wrong = None;
    if let Err(e) = synced {
        wrong = Some(format!("the new device's sync fails: {e}"));
    } else if let Some(f) = old {
        let save = |size: Option<&u64>| size.map_or("none".to_owned(), |n| format!("save {n}"));
        wrong = Some(format!("{f} shows {}, a box was told {} (all up to save {told})", save(shown.get(f)), save(saves[told].get(f))));
    } else if let Some((name, size)) = shown.iter().find(|(name, size)| new.get(name).map_or(true, |d| d.len() as u64 != **size)) {
        wrong = Some(format!("lists {name} of save {size} and cannot read it"));
    }
    drop(new);
    let log = std::mem::take(&mut w.net.lock().unwrap().log);
    let _ = std::fs::remove_dir_all(w.dir.path().join(format!("walk{seed}")));
    Walk { wrong, log, held }
}

fn walks(seeds: &[u64], percent: u64, only: Option<&str>) -> (Vec<(u64, String)>, usize, usize) {
    let threads = std::env::var("LATE_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()));
    let next = AtomicUsize::new(0);
    let found = Mutex::new((Vec::new(), 0, 0));
    std::thread::scope(|scope| {
        for _ in 0..threads.min(seeds.len()) {
            scope.spawn(|| {
                let mut w = Boxes::new();
                while let Some(&seed) = seeds.get(next.fetch_add(1, SeqCst)) {
                    let one = walk(&mut w, seed, percent, only);
                    let mut found = found.lock().unwrap();
                    found.2 += one.held;
                    if let Some(wrong) = one.wrong {
                        found.1 += 1;
                        if std::env::var_os("LATE_SEED").is_some() {
                            println!("{}", one.log.join("\n"));
                        }
                        found.0.push((seed, wrong));
                    }
                }
                w.rt.shutdown_background();
            });
        }
    });
    let (mut list, n, held) = found.into_inner().unwrap();
    list.sort();
    (list, n, held)
}

fn env(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|s| s.parse().ok())
}

#[test]
fn with_no_write_held_back_a_new_device_shows_what_the_boxes_were_told() {
    let seeds: Vec<u64> = (0..40).collect();
    let (wrong, ..) = walks(&seeds, 0, None);
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
#[ignore = "by hand"]
fn writes_that_land_late() {
    let count = env("LATE_WALKS").unwrap_or(200);
    let seeds: Vec<u64> = env("LATE_SEED").map_or_else(|| (0..count).collect(), |s| vec![s]);
    let started = std::time::Instant::now();
    let (wrong, n, held) = walks(&seeds, env("LATE_PERCENT").unwrap_or(15), std::env::var("LATE_ONLY").ok().as_deref());
    println!("{} walks in {:?}, {held} writes landed late, {n} walks wrong", seeds.len(), started.elapsed());
    for (seed, what) in wrong.iter().take(12) {
        println!("seed {seed}: {what}");
    }
    assert_eq!(n, 0);
}

// the first seeds of note, with only catalog writes held back
#[test]
#[ignore = "by hand"]
fn kept_seeds() {
    let (wrong, ..) = walks(&[1, 9, 10, 16, 24], 30, Some("catalog"));
    assert!(wrong.is_empty(), "{wrong:?}");
}
