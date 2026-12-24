//! What one save costs as the library grows: the real client, its real
//! requests, three real piece servers with their retention authorities, over
//! loopback HTTP. Counted at the box: requests, bytes in, bytes out, and the
//! bytes its serving thread read (`/proc/thread-self/io`, rchar).
//!
//! Bound: storing one small file costs the same whatever is already stored.
//! And ten members each doing one ordinary save on one box are never refused.
//!
//!     cargo test --release -p commonty-storage-net --test save_cost -- --nocapture
//!     ... -- --ignored      past 4,096 bundles, and 22,000 files

use commonty_storage::boxes::{DirStore, Scoped};
use commonty_storage::keys::Keys;
use commonty_storage::Client;
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::server::PieceServer;
use ed25519_dalek::SigningKey;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, RwLock};
use tempfile::TempDir;

#[derive(Default)]
struct Count {
    requests: AtomicU64,
    sent: AtomicU64,
    received: AtomicU64,
    disk: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Cost {
    // per box, the busiest
    requests: u64,
    received_by_boxes: u64,
    read_by_device: u64,
    box_disk: u64,
}

struct Served {
    key: SigningKey,
    url: String,
    disk: Arc<DirStore>,
    server: Arc<RwLock<Arc<PieceServer>>>,
    count: Arc<Count>,
    authority: Authority,
}

struct Authority(std::process::Child);

impl Drop for Authority {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "not a test: the retention authority's process"]
fn authority_process() {
    let Ok(path) = std::env::var("SAVE_COST_AUTHORITY") else { return };
    let path = std::path::PathBuf::from(path);
    let authority = Arc::new(DirStore::create_local(&path).unwrap());
    let listener = std::os::unix::net::UnixListener::bind(path.with_extension("sock")).unwrap();
    commonty_storage::retention_rpc::serve_listener(listener, vec![Some(Arc::new(commonty_storage::retention_rpc::Disk::new(authority, 0)))]).unwrap();
}

struct World {
    rt: tokio::runtime::Runtime,
    dir: TempDir,
    owners: Vec<[u8; 32]>,
    boxes: Vec<Served>,
    // answers the client was refused, by what they said
    refused: Arc<Mutex<Vec<String>>>,
}

fn rchar() -> u64 {
    let io = std::fs::read_to_string("/proc/thread-self/io").expect("Linux: /proc/thread-self/io");
    io.lines().find_map(|l| l.strip_prefix("rchar: ")).unwrap().parse().unwrap()
}

// the box's own end of a direct connection (noise), as its daemon serves it
fn serve(rt: &tokio::runtime::Runtime, key: &SigningKey, server: Arc<RwLock<Arc<PieceServer>>>, count: Arc<Count>) -> String {
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = move |frame: &[u8]| {
        let before = rchar();
        let box_ = server.read().unwrap().clone();
        let answer = box_.handle(frame);
        // the reading of /proc itself is some 100 bytes
        count.disk.fetch_add((rchar() - before).saturating_sub(128), SeqCst);
        count.requests.fetch_add(1, SeqCst);
        count.received.fetch_add(frame.len() as u64, SeqCst);
        count.sent.fetch_add(answer.len() as u64, SeqCst);
        answer
    };
    rt.spawn(commonty_storage_net::noise::serve_with(listener, key.clone(), Arc::new(handle), commonty_storage_net::resource::per_server()));
    url
}

impl World {
    fn new(members: usize) -> (World, Vec<Keys>) {
        let dir = if std::path::Path::new("/dev/shm").is_dir() { TempDir::new_in("/dev/shm") } else { TempDir::new() }.unwrap();
        let keys: Vec<Keys> = (0..members).map(|_| Keys::generate().unwrap()).collect();
        let owners: Vec<[u8; 32]> = keys.iter().map(|k| k.owner()).collect();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let mut w = World { rt, dir, owners, boxes: Vec::new(), refused: Default::default() };
        let box_keys: Vec<SigningKey> = (0..3).map(|i| SigningKey::from_bytes(&[i + 1; 32])).collect();
        for (i, k) in box_keys.iter().enumerate() {
            let path = w.dir.path().join(format!("box{i}"));
            DirStore::create_local(&path).unwrap();
            let socket = path.with_extension("sock");
            // its own process, as on a box: what it reads is then countable
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["authority_process", "--exact", "--ignored"])
                .env("SAVE_COST_AUTHORITY", &path)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let authority = Authority(child);
            while std::os::unix::net::UnixStream::connect(&socket).is_err() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let disk = Arc::new(DirStore::remote(&path, &socket, 0));
            let server = Arc::new(RwLock::new(Arc::new(w.piece_server(&disk, k, &box_keys))));
            let count = Arc::new(Count::default());
            let url = serve(&w.rt, k, server.clone(), count.clone());
            w.boxes.push(Served { key: k.clone(), url, disk, server, count, authority });
        }
        w.forget_nonces();
        (w, keys)
    }

    fn piece_server(&self, disk: &Arc<DirStore>, key: &SigningKey, all: &[SigningKey]) -> PieceServer {
        let peers: Vec<[u8; 32]> = all.iter().filter(|k| k.to_bytes() != key.to_bytes()).map(|k| k.verifying_key().to_bytes()).collect();
        let arbiter = commonty_storage::repair::LocalArbiter::from_seed([42; 32]);
        PieceServer::new(disk.clone(), key.clone(), &self.owners, &peers, &[], 1 << 30).with_arbiter(arbiter.key())
    }

    // each box as just started, its nonce cache empty: the build of a library
    // takes real hours of requests, minutes here
    fn forget_nonces(&self) {
        let keys: Vec<SigningKey> = self.boxes.iter().map(|b| b.key.clone()).collect();
        for b in &self.boxes {
            let s = self.piece_server(&b.disk, &b.key, &keys);
            s.restarted_at(0);
            *b.server.write().unwrap() = Arc::new(s);
        }
    }

    fn attach(&self, c: &mut Client) {
        let owner = c.owner();
        for (i, b) in self.boxes.iter().enumerate() {
            let key = b.key.verifying_key().to_bytes();
            let store = RemoteStore::new(key, c.access().signer, vec![Route::Direct(b.url.clone())]);
            c.attach(place_id(&key), "r", &format!("home{i}"), &format!("box{i}"), Arc::new(Scoped::new(Arc::new(store), &owner)));
        }
    }

    fn device(&self, member: usize, keys: &Keys) -> (std::path::PathBuf, Client) {
        let at = self.dir.path().join(format!("member{member}"));
        let mut c = Client::create(&at, "laptop", Keys::from_master(*keys.master())).unwrap();
        self.attach(&mut c);
        self.sync(&mut c);
        (at, c)
    }

    fn sync(&self, c: &mut Client) {
        match c.sync() {
            Ok(r) => {
                if let Some(e) = r.flush {
                    self.refused.lock().unwrap().push(e);
                }
            }
            Err(e) => self.refused.lock().unwrap().push(e.to_string()),
        }
    }

    // `n` more bundles of one small file each, sealed one by one and uploaded
    // by one sync (building them save by save is what is too dear)
    fn grow(&self, c: &mut Client, from: usize, n: usize) {
        c.upload_elsewhere = true;
        for i in from..from + n {
            c.put(&format!("Documents/{:02}/note_{i:06}.txt", i % 50), format!("note {i}").as_bytes()).unwrap();
            c.flush().unwrap();
        }
        c.upload_elsewhere = false;
        self.building(|| self.sync(c));
        self.building(|| self.sync(c));
    }

    // runs `work`, the boxes' nonces forgotten as it goes: a whole library's
    // upload is days of a member's requests
    fn building(&self, work: impl FnOnce()) {
        self.forget_nonces();
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut last = 0;
                while !done.load(SeqCst) {
                    let now: u64 = self.boxes.iter().map(|b| b.count.requests.load(SeqCst)).max().unwrap();
                    if now - last > 20_000 {
                        self.forget_nonces();
                        last = now;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            });
            work();
            done.store(true, SeqCst);
        });
    }

    // `n` small files, as one import
    fn import(&self, c: &mut Client, n: usize) {
        for i in 0..n {
            c.put(&format!("Documents/{:02}/note_{i:06}.txt", i % 50), format!("note {i}").as_bytes()).unwrap();
        }
        self.building(|| self.sync(c));
    }

    fn save(&self, c: &mut Client, name: &str) -> Cost {
        self.forget_nonces();
        let at: Vec<[u64; 4]> = self.boxes.iter().map(Served::totals).collect();
        c.put(name, name.as_bytes()).unwrap();
        self.sync(c);
        let mut cost = Cost::default();
        for (b, was) in self.boxes.iter().zip(at) {
            let now = b.totals();
            cost.requests = cost.requests.max(now[0] - was[0]);
            cost.received_by_boxes += now[1] - was[1];
            cost.read_by_device += now[2] - was[2];
            cost.box_disk += now[3] - was[3];
        }
        cost
    }
}

impl Served {
    // the disk count is its serving threads' reads and its authority's
    fn totals(&self) -> [u64; 4] {
        let c = &self.count;
        let io = std::fs::read_to_string(format!("/proc/{}/io", self.authority.0.id())).unwrap();
        let authority: u64 = io.lines().find_map(|l| l.strip_prefix("rchar: ")).unwrap().parse().unwrap();
        [c.requests.load(SeqCst), c.received.load(SeqCst), c.sent.load(SeqCst), c.disk.load(SeqCst) + authority]
    }
}

fn show(what: &str, files: usize, c: Cost) {
    println!(
        "{what}, {files} files stored: one more save asks each box {} times, sends {} bytes, reads {} bytes back, and the boxes read {} bytes from disk",
        c.requests, c.received_by_boxes, c.read_by_device, c.box_disk
    );
}

// the same, with room for the catalog's own small growth
fn flat(what: &str, small: Cost, large: Cost) -> Vec<String> {
    let mut grew = Vec::new();
    for (name, a, b, room) in [
        ("requests to a box", small.requests, large.requests, 20),
        ("bytes sent to the boxes", small.received_by_boxes, large.received_by_boxes, 64 << 10),
        ("bytes read from the boxes", small.read_by_device, large.read_by_device, 64 << 10),
        ("bytes the boxes read from disk", small.box_disk, large.box_disk, 256 << 10),
    ] {
        if b > a + a / 2 + room {
            grew.push(format!("{what}: {name} {a} -> {b}"));
        }
    }
    grew
}

// one save in the running session, and the first one after a restart
fn costs(w: &World, at: &std::path::Path, c: &mut Client, files: usize) -> (Cost, Cost) {
    w.save(c, "settle");
    let warm = w.save(c, "one-more");
    show("same session", files, warm);
    let mut again = Client::open(at).unwrap();
    w.attach(&mut again);
    let cold = w.save(&mut again, "after-restart");
    show("after a restart", files, cold);
    *c = again;
    (warm, cold)
}

fn bound(sizes: [usize; 2], separate_bundles: bool) {
    let (w, keys) = World::new(1);
    let (at, mut c) = w.device(0, &keys[0]);
    let mut had = 0;
    let mut measured = Vec::new();
    for n in sizes {
        if separate_bundles {
            w.grow(&mut c, had, n - had);
        } else {
            w.import(&mut c, n - had);
        }
        had = n;
        assert!(c.cat.bundles.len() >= if separate_bundles { n } else { 1 }, "{} bundles", c.cat.bundles.len());
        println!("{} bundles, {} versions", c.cat.bundles.len(), c.cat.index.versions.len());
        measured.push(costs(&w, &at, &mut c, n));
    }
    let refused = w.refused.lock().unwrap().clone();
    let mut grew = flat("same session", measured[0].0, measured[1].0);
    grew.extend(flat("after a restart", measured[0].1, measured[1].1));
    assert!(refused.is_empty(), "{} saves or syncs refused, first: {}", refused.len(), refused[0]);
    assert!(grew.is_empty(), "one save costs more with more stored:\n{}", grew.join("\n"));
}

#[test]
fn one_save_costs_the_same_whatever_is_stored() {
    let sizes = std::env::var("SAVE_SIZES").ok().map(|v| {
        let v: Vec<usize> = v.split(',').map(|n| n.parse().unwrap()).collect();
        [v[0], v[1]]
    });
    bound(sizes.unwrap_or([50, 400]), true);
}

#[test]
#[ignore = "large: by hand"]
fn past_4096_bundles() {
    bound([1000, 4200], true);
}

#[test]
#[ignore = "large: by hand"]
fn past_22000_files() {
    bound([4000, 23000], false);
}

fn ten(bundles: usize) {
    let (w, keys) = World::new(10);
    let mut members: Vec<Client> = Vec::new();
    let mut homes = Vec::new();
    for (m, k) in keys.iter().enumerate() {
        let (at, mut c) = w.device(m, k);
        w.grow(&mut c, 0, bundles);
        println!("member {m} built");
        members.push(c);
        homes.push(at);
    }
    // a normal morning: each app just started
    for (c, at) in members.iter_mut().zip(&homes) {
        let mut again = Client::open(at).unwrap();
        w.attach(&mut again);
        *c = again;
    }
    w.refused.lock().unwrap().clear();
    w.forget_nonces();
    // within the four minutes a box keeps a request's nonce
    let at: Vec<u64> = w.boxes.iter().map(|b| b.totals()[0]).collect();
    let started = std::time::Instant::now();
    // all at once, as apps do when a household's morning starts
    std::thread::scope(|scope| {
        for (m, c) in members.iter_mut().enumerate() {
            let w = &w;
            scope.spawn(move || {
                c.put("today.txt", format!("member {m}").as_bytes()).unwrap();
                w.sync(c);
            });
        }
    });
    let asked: Vec<u64> = w.boxes.iter().zip(at).map(|(b, a)| b.totals()[0] - a).collect();
    let refused = w.refused.lock().unwrap().clone();
    println!(
        "ten members of {bundles} files each, one save each in {:?}: each box was asked {asked:?} times (it admits 65536 in a window); {} refused {:?}",
        started.elapsed(),
        refused.len(),
        refused.first()
    );
    assert!(refused.is_empty() && asked.iter().all(|a| *a < 65536), "{asked:?} {:?}", refused.first());
}

#[test]
fn ten_members_saving_once_are_never_refused() {
    ten(std::env::var("MEMBER_BUNDLES").ok().map_or(100, |v| v.parse().unwrap()));
}
