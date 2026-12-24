//! Writes that take effect late: random walks of one device over three real
//! piece servers, with the real client. A write a box received may be held
//! back, the device told it got no answer, and applied at any later moment:
//! after other writes, after the device was locked and unlocked, or after a
//! newer client opened its folder. At the end every held write lands and a new
//! device of the account signs in. It must show the newest state a box took.
//!
//!     cargo test --release -p commonty-storage-net --test late_writes -- --nocapture --ignored
//!
//! A walk is a list of steps and a set of held writes, both from the seed, and
//! the client's own chance is seeded too: a seed is one run.
//!
//! LATE_WALKS sets how many walks, LATE_SEED runs one and prints it,
//! LATE_PERCENT how many writes in a hundred are held back (0: none, the
//! control), LATE_ONLY one kind of write (catalog, mark, piece, delete,
//! other), LATE_SHRINK=1 cuts the walk of LATE_SEED down to the fewest steps
//! and held writes that still fail.

use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::keys::Keys;
use commonty_storage::Client;
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::wire::{Answer, Op, Request};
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
const NOW: u64 = 1_800_000_000;
type Files = BTreeMap<String, u64>;


// The order a map is walked in comes from its hash keys, which the standard
// library asks of the `getrandom` symbol, once a thread. This answers for it
// on a walk's thread, so that the client visits the boxes in the seed's order.
// The client's ids and keys come from crypto::seeded
mod hash_keys {
    use std::cell::Cell;

    thread_local! {
        static SEED: Cell<Option<u64>> = const { Cell::new(None) };
    }

    pub fn seed(seed: u64) {
        SEED.with(|s| s.set(Some(seed)));
    }

    extern "C" {
        fn syscall(number: i64, ...) -> i64;
    }

    #[no_mangle]
    unsafe extern "C" fn getrandom(buf: *mut u8, len: usize, flags: u32) -> isize {
        let Some(seed) = SEED.with(Cell::get) else {
            // SYS_getrandom
            return syscall(318, buf, len, flags) as isize;
        };
        let out = std::slice::from_raw_parts_mut(buf, len);
        let mut r = super::Rng(seed ^ 0x6861_7368);
        out.iter_mut().for_each(|b| *b = r.next() as u8);
        len as isize
    }
}

// a write by where it falls: the step under way, the box, and which of the
// step's writes to that box it is. It stays the same when other steps go
type Write = (usize, usize, usize);

#[derive(Clone)]
struct Holds {
    percent: u64,
    // the one kind of write held back, else any
    only: Option<String>,
    // else the dice: exactly these
    exactly: Option<BTreeSet<Write>>,
}

impl Holds {
    fn holds(&self, seed: u64, w: Write) -> bool {
        match &self.exactly {
            Some(set) => set.contains(&w),
            None => mix(seed, (w.0 as u64) << 24 | (w.1 as u64) << 16 | w.2 as u64) % 100 < self.percent,
        }
    }
}

fn mix(seed: u64, x: u64) -> u64 {
    Rng(seed ^ x.wrapping_mul(0xD6E8_FEB8_6659_FD93)).next()
}

struct Held {
    write: Write,
    frame: Vec<u8>,
    // the save the device was at when it sent this
    rev: usize,
}

// what the three boxes of one thread share with its walk
#[derive(Default)]
struct Net {
    seed: u64,
    holds: Option<Holds>,
    down: [bool; 3],
    step: usize,
    // writes to each box so far in this step
    nth: [usize; 3],
    rev: usize,
    // by box, each box's in the order they came: the client writes to the
    // boxes side by side
    held: Vec<Held>,
    ever_held: BTreeSet<Write>,
    // the saves whose catalog a box took, and those whose content the device
    // had wholly up: a box was told a save that is in both
    took: BTreeSet<usize>,
    up: BTreeSet<usize>,
    // a piece or a record of it was held back in the sync under way
    short: bool,
    log: Vec<String>,
}

// an owner's write, as a person reads it
fn name(r: &Request) -> String {
    let n: Vec<String> = r.name.split('/').skip(2).map(|p| p.chars().take(22).collect()).collect();
    format!("{:?} {}", r.op, n.join("/"))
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
    if let Ok((req, id)) = Request::open(frame) {
        let said = Answer::open(&answer, &req.to, &id).map(|a| format!("{:?} {}", a.status, String::from_utf8_lossy(&a.body)));
        if matches!(req.op, Op::Put | Op::Delete) {
            net.log.push(format!("    box{b} {} (save {rev}): {}", name(&req), said.unwrap_or_else(|e| e.to_string())));
        }
        let catalog = req.name.rsplit_once("/index/").is_some_and(|(_, d)| d.len() == 16);
        if req.op == Op::Put && catalog && disk.get(&req.name).is_ok_and(|held| held == req.body) {
            net.took.insert(rev);
            net.log.push(format!("  box{b} took the catalog of save {rev}"));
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

// A box on a DirStore says the free room of the machine's own disk, which
// the other walks change, and the client places by it. Each box says the
// seed's number instead
fn fixed_free(key: &SigningKey, seed: u64, b: usize, frame: &[u8], answer: Vec<u8>) -> Vec<u8> {
    let Ok((req, id)) = Request::open(frame) else { return answer };
    if req.op != Op::Free {
        return answer;
    }
    let Ok(mut said) = Answer::open(&answer, &req.to, &id) else { return answer };
    if said.body.len() >= 16 {
        let free = (1 << 30) + (mix(seed, b as u64) % 1000) * (1 << 20);
        said.body[..8].copy_from_slice(&free.to_le_bytes());
        said.body[8..16].copy_from_slice(&(1u64 << 32).to_le_bytes());
    }
    said.seal(key, &id)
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
        let keys = Keys::from_master([7; 32]);
        let box_keys: Vec<SigningKey> = (0..3).map(|i| SigningKey::from_bytes(&[i + 1; 32])).collect();
        let mut boxes = Vec::new();
        for (b, key) in box_keys.into_iter().enumerate() {
            let disk = Arc::new(DirStore::create_local(&dir.path().join(format!("first{b}"))).unwrap());
            let server: Server = Arc::new(RwLock::new(Arc::new(PieceServer::new(disk.clone(), key.clone(), &[keys.owner()], &[], &[], 1 << 30))));
            let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let (to, on) = (net.clone(), server.clone());
            let key_of_box = key.clone();
            // the box's disk changes with each walk
            let root = dir.path().to_path_buf();
            let handle = move |frame: &[u8]| {
                let mut net = to.lock().unwrap();
                if net.down[b] {
                    return Vec::new();
                }
                if let Ok((r, _)) = Request::open(frame) {
                    let holds = net.holds.clone();
                    if let Some(holds) = holds.filter(|h| matches!(r.op, Op::Put | Op::Delete) && is(h.only.as_deref(), &r)) {
                        let write = (net.step, b, net.nth[b]);
                        net.nth[b] += 1;
                        if holds.holds(net.seed, write) {
                            net.short |= r.name.contains("/pieces/") || r.name.contains("/stripes/");
                            let rev = net.rev;
                            net.log.push(format!("    box{b} {} (save {rev}) is held, no answer [{}.{b}.{}]", name(&r), write.0, write.2));
                            net.ever_held.insert(write);
                            let after = net.held.iter().rposition(|h| h.write.1 <= b).map_or(0, |i| i + 1);
                            net.held.insert(after, Held { write, frame: frame.to_vec(), rev });
                            return Vec::new();
                        }
                    }
                }
                let walk = std::fs::read_to_string(root.join("walk")).unwrap_or_default();
                let disk = DirStore::create_local(&root.join(format!("walk{walk}/box{b}"))).unwrap();
                let rev = net.rev;
                let answer = apply(&mut net, b, &on, &disk, frame, rev);
                fixed_free(&key_of_box, net.seed, b, frame, answer)
            };
            rt.spawn(commonty_storage_net::noise::serve_with(listener, key.clone(), Arc::new(handle), commonty_storage_net::resource::per_server()));
            boxes.push(Served { key, url, server, disk });
        }
        let mut w = Boxes { rt, dir, keys, boxes, net };
        // what a process sets up once it sets up on the first walk, and takes
        // from that walk's chance: one walk is thrown away first
        walk(&mut w, 0, &steps(0), &holding(0, None));
        w
    }

    // every box empty and just started
    fn fresh(&mut self, seed: u64, holds: &Holds) {
        let _ = std::fs::remove_dir_all(self.dir.path().join(format!("walk{seed}")));
        std::fs::write(self.dir.path().join("walk"), seed.to_string()).unwrap();
        // an account of this walk's own: nothing kept by content or by account
        // joins one walk to another
        let mut master = [7; 32];
        master[..8].copy_from_slice(&seed.to_le_bytes());
        self.keys = Keys::from_master(master);
        for (b, x) in self.boxes.iter_mut().enumerate() {
            x.disk = Arc::new(DirStore::create_local(&self.dir.path().join(format!("walk{seed}/box{b}"))).unwrap());
            let server = PieceServer::new(x.disk.clone(), x.key.clone(), &[self.keys.owner()], &[], &[], 1 << 30);
            server.restarted_at(0);
            *x.server.write().unwrap() = Arc::new(server);
        }
        *self.net.lock().unwrap() = Net { seed, holds: Some(holds.clone()), ..Net::default() };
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
        let b = h.write.1;
        let x = &self.boxes[b];
        net.log.push(format!("  held write {}.{b}.{} of save {} lands on box{b}", h.write.0, h.write.2, h.rev));
        apply(&mut net, b, &x.server, &x.disk, &h.frame, h.rev);
    }
}

// one step of a walk: what is done, to which file or box, and which held
// write lands, all settled by the seed before the walk
#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    Save(u64),
    Delete(u64),
    Sync,
    Unlock,
    Newer,
    OlderSyncs,
    Turn(u64),
    CleanUp,
    Land(u64),
}

fn steps(seed: u64) -> Vec<(usize, Do)> {
    let mut r = Rng(seed);
    (0..8 + r.below(17) as usize)
        .map(|i| {
            let (what, file, pick) = (r.below(100), r.below(3), r.next());
            let done = match what {
                0..=29 => Do::Save(file),
                30..=36 => Do::Delete(file),
                37..=60 => Do::Sync,
                61..=68 => Do::Unlock,
                69..=72 => Do::Newer,
                73..=76 => Do::OlderSyncs,
                77..=84 => Do::Turn(file),
                85..=87 => Do::CleanUp,
                _ => Do::Land(pick),
            };
            (i + 1, done)
        })
        .collect()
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

// the boxes are written side by side, so their lines interleave as the
// threads ran: between the device's own lines, put each box's together
fn by_box(mut log: Vec<String>) -> Vec<String> {
    let of = |l: &String| l.trim_start().strip_prefix("box").and_then(|r| r.chars().next()).filter(|_| l.starts_with("  "));
    for run in log.chunk_by_mut(|a, b| of(a).is_some() && of(b).is_some()) {
        run.sort_by_key(of);
    }
    log
}

struct Walk {
    wrong: Option<String>,
    log: Vec<String>,
    held: usize,
    ever: BTreeSet<Write>,
}

fn walk(w: &mut Boxes, seed: u64, steps: &[(usize, Do)], holds: &Holds) -> Walk {
    // one thread of its own: what the client does side by side it does in one
    // order, and that thread's chance is the seed's
    rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .start_handler(move |_| {
            hash_keys::seed(seed);
            commonty_storage::crypto::seeded::seed(seed);
        })
        .build()
        .unwrap()
        .install(|| walk_here(w, seed, steps, holds))
}

fn walk_here(w: &mut Boxes, seed: u64, steps: &[(usize, Do)], holds: &Holds) -> Walk {
    w.fresh(seed, holds);
    let at = w.dir.path().join(format!("walk{seed}/device"));
    let mut c = Client::create(&at, "laptop", Keys::from_master(*w.keys.master())).unwrap();
    c.clock = Some(NOW);
    w.attach(&mut c);
    sync(w, &mut c);
    // an older client of the same folder, not yet gone
    let mut older: Option<Client> = None;
    let mut saves: Vec<Files> = vec![Files::new()];
    let mut held = 0;
    for &(id, done) in steps {
        {
            let mut net = w.net.lock().unwrap();
            (net.step, net.nth) = (id, [0; 3]);
        }
        c.clock = Some(NOW + id as u64);
        let say = |w: &Boxes, s: String| w.net.lock().unwrap().log.push(format!("{id}: {s}"));
        match done {
            Do::Save(f) => {
                let (file, rev) = (format!("f{f}"), saves.len());
                let data = vec![b'a' + (rev % 26) as u8; rev];
                say(w, format!("save {rev}: {file}"));
                w.net.lock().unwrap().rev = rev;
                if c.put(&file, &data).is_ok() {
                    let mut now = saves[rev - 1].clone();
                    now.insert(file, rev as u64);
                    saves.push(now);
                } else {
                    w.net.lock().unwrap().rev = rev - 1;
                }
            }
            Do::Delete(f) => {
                let (file, rev) = (format!("f{f}"), saves.len());
                if saves[rev - 1].contains_key(&file) {
                    say(w, format!("save {rev}: {file} deleted"));
                    w.net.lock().unwrap().rev = rev;
                    if c.delete(&file).is_ok() {
                        let mut now = saves[rev - 1].clone();
                        now.remove(&file);
                        saves.push(now);
                    } else {
                        w.net.lock().unwrap().rev = rev - 1;
                    }
                }
            }
            Do::Sync => {
                say(w, "sync".into());
                sync(w, &mut c);
            }
            Do::Unlock => {
                say(w, "locked and unlocked".into());
                drop(older.take());
                drop(c);
                c = Client::open(&at).unwrap();
                c.clock = Some(NOW + id as u64);
                w.attach(&mut c);
            }
            Do::Newer => {
                say(w, "a newer client opens the folder".into());
                let mut newer = Client::open(&at).unwrap();
                newer.clock = Some(NOW + id as u64);
                w.attach(&mut newer);
                older = Some(std::mem::replace(&mut c, newer));
            }
            Do::OlderSyncs => {
                if let Some(old) = older.as_mut() {
                    say(w, "the older client syncs".into());
                    let _ = old.sync();
                }
            }
            Do::Turn(b) => {
                let mut net = w.net.lock().unwrap();
                let b = b as usize;
                net.down[b] = !net.down[b];
                let s = format!("{id}: box{b} {}", if net.down[b] { "stops answering" } else { "answers again" });
                net.log.push(s);
            }
            Do::CleanUp => {
                say(w, "clean-up".into());
                let _ = c.gc();
            }
            Do::Land(pick) => {
                let n = w.net.lock().unwrap().held.len();
                if n > 0 {
                    w.land((pick % n as u64) as usize);
                    held += 1;
                }
            }
        }
    }
    drop(older);
    drop(c);
    w.net.lock().unwrap().log.push("the device is gone; what is still held lands".into());
    loop {
        let next = {
            let net = w.net.lock().unwrap();
            (0..net.held.len()).min_by_key(|&i| {
                let (s, b, n) = net.held[i].write;
                mix(net.seed ^ 0xface, (s as u64) << 24 | (b as u64) << 16 | n as u64)
            })
        };
        let Some(i) = next else { break };
        w.land(i);
        held += 1;
    }
    {
        let mut net = w.net.lock().unwrap();
        (net.down, net.holds) = ([false; 3], None);
        net.log.push("a new device signs in".into());
    }
    let told = {
        let net = w.net.lock().unwrap();
        net.took.intersection(&net.up).max().copied().unwrap_or(0)
    };
    let new_at = w.dir.path().join(format!("walk{seed}/new"));
    let mut new = Client::create(&new_at, "new", Keys::from_master(*w.keys.master())).unwrap();
    // never the wall clock: what a sync does depends on the second it is
    new.clock = Some(NOW + 1000);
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
    let (log, ever) = {
        let mut net = w.net.lock().unwrap();
        (std::mem::take(&mut net.log), std::mem::take(&mut net.ever_held))
    };
    let _ = std::fs::remove_dir_all(w.dir.path().join(format!("walk{seed}")));
    Walk { wrong, log: by_box(log), held, ever }
}

fn walks(seeds: &[u64], holds: &Holds) -> (Vec<(u64, String)>, usize, usize) {
    let threads = env("LATE_THREADS").map_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()), |n| n as usize);
    let next = AtomicUsize::new(0);
    let found = Mutex::new((Vec::new(), 0, 0));
    std::thread::scope(|scope| {
        for _ in 0..threads.min(seeds.len()) {
            scope.spawn(|| {
                let mut w = Boxes::new();
                while let Some(&seed) = seeds.get(next.fetch_add(1, SeqCst)) {
                    let one = walk(&mut w, seed, &steps(seed), holds);
                    let mut found = found.lock().unwrap();
                    found.2 += one.held;
                    if env("LATE_SEED").is_some() {
                        println!("{}", one.log.join("\n"));
                    }
                    // for comparing two runs
                    if let Ok(dir) = std::env::var("LATE_LOGS") {
                        std::fs::write(format!("{dir}/{seed}"), format!("{}\n{:?}\n", one.log.join("\n"), one.wrong)).unwrap();
                    }
                    if let Some(wrong) = one.wrong {
                        found.1 += 1;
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

// the fewest steps, then the fewest held writes, that still fail
fn shrink(seed: u64, holds: &Holds) {
    let mut w = Boxes::new();
    let mut steps = steps(seed);
    let first = walk(&mut w, seed, &steps, holds);
    let Some(wrong) = &first.wrong else { return println!("seed {seed} does not fail") };
    println!("seed {seed}: {} steps, {} held writes: {wrong}", steps.len(), first.ever.len());
    let mut holds = Holds { exactly: Some(first.ever), ..holds.clone() };
    let mut runs = 0;
    loop {
        let before = (steps.len(), holds.exactly.as_ref().map_or(0, BTreeSet::len));
        let mut i = 0;
        while i < steps.len() {
            let mut fewer = steps.clone();
            fewer.remove(i);
            runs += 1;
            let one = walk(&mut w, seed, &fewer, &holds);
            if one.wrong.is_some() {
                steps = fewer;
            } else {
                i += 1;
            }
        }
        for h in holds.exactly.clone().unwrap_or_default() {
            let mut fewer = holds.clone();
            fewer.exactly.as_mut().unwrap().remove(&h);
            runs += 1;
            if walk(&mut w, seed, &steps, &fewer).wrong.is_some() {
                holds = fewer;
            }
        }
        if before == (steps.len(), holds.exactly.as_ref().map_or(0, BTreeSet::len)) {
            break;
        }
    }
    let last = walk(&mut w, seed, &steps, &holds);
    println!("after {runs} runs: {} steps, {} held writes\n{}\n{}", steps.len(), holds.exactly.map_or(0, |h| h.len()), last.log.join("\n"), last.wrong.unwrap_or_default());
    w.rt.shutdown_background();
}

fn env(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|s| s.parse().ok())
}

fn holding(percent: u64, only: Option<String>) -> Holds {
    Holds { percent, only, exactly: None }
}

#[test]
fn with_no_write_held_back_a_new_device_shows_what_the_boxes_were_told() {
    let seeds: Vec<u64> = (0..40).collect();
    let (wrong, ..) = walks(&seeds, &holding(0, None));
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_seed_is_one_run() {
    let mut w = Boxes::new();
    for seed in 0..40 {
        let holds = holding(25, None);
        let a = walk(&mut w, seed, &steps(seed), &holds);
        let b = walk(&mut w, seed, &steps(seed), &holds);
        if let Some(i) = (0..a.log.len().max(b.log.len())).find(|&i| a.log.get(i) != b.log.get(i)) {
            panic!("seed {seed} differs:\n{}\n--\n{}", a.log[i.saturating_sub(6)..(i + 6).min(a.log.len())].join("\n"), b.log[i.saturating_sub(6)..(i + 6).min(b.log.len())].join("\n"));
        }
        assert_eq!(a.wrong, b.wrong, "seed {seed}");
    }
    w.rt.shutdown_background();
}

#[test]
#[ignore = "by hand"]
fn writes_that_land_late() {
    let holds = holding(env("LATE_PERCENT").unwrap_or(15), std::env::var("LATE_ONLY").ok());
    if let (Some(seed), Some(1)) = (env("LATE_SEED"), env("LATE_SHRINK")) {
        return shrink(seed, &holds);
    }
    let count = env("LATE_WALKS").unwrap_or(200);
    let seeds: Vec<u64> = env("LATE_SEED").map_or_else(|| (0..count).collect(), |s| vec![s]);
    let started = std::time::Instant::now();
    let (wrong, n, held) = walks(&seeds, &holds);
    println!("{} walks in {:?}, {held} writes landed late, {n} walks wrong", seeds.len(), started.elapsed());
    for (seed, what) in wrong.iter().take(env("LATE_SHOW").map_or(12, |n| n as usize)) {
        println!("seed {seed}: {what}");
    }
    assert_eq!(n, 0);
}

// the first seeds of note, by the kind of write held back. LATE_SHRINK cuts
// one down
#[test]
#[ignore = "by hand"]
fn kept_seeds() {
    let kept: [(&str, &[u64]); 3] = [("catalog", &[2, 3, 6, 7, 22]), ("piece", &[308, 595, 723]), ("other", &[82, 595, 912])];
    let wrong: Vec<_> = kept.iter().flat_map(|(kind, seeds)| walks(seeds, &holding(30, Some(kind.to_string()))).0.into_iter().map(move |(seed, what)| (*kind, seed, what))).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}
