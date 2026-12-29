use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore, Scoped};
use commonty_storage::client::Client;
use commonty_storage::keys::{KeySigner, Keys};
use commonty_storage::repair::{
    receipt_name, run_box, Arbiter, Fleet, Helpers, Lease, LocalArbiter, Throttle,
};
use commonty_storage::spot;
use commonty_storage::stripe::{keep_name, parse_stripe_name, piece_name, Keep, Stripe};
use commonty_storage_net::arbiter::FleetBox;
use commonty_storage_net::config::{owner_signer, place_for, place_id, BoxConfig};
use commonty_storage_net::listed::Listed;
use commonty_storage_net::noise;
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::removed::Removed;
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::{direct_with, Repairer};
use commonty_storage_net::wire::{now, Answer, Op, Request, Status};
use ed25519_dalek::SigningKey;
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::TempDir;

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

// Exercise the real authority protocol; a raw writable directory deliberately
// does not advertise the isolated-retention capability used by upload admission.
fn authority_disk(path: &std::path::Path) -> Arc<DirStore> {
    let authority=Arc::new(DirStore::create_local(path).unwrap());
    let socket=path.with_extension("sock");
    let listener=std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move||commonty_storage::retention_rpc::serve_listener(listener,
        vec![Some(Arc::new(commonty_storage::retention_rpc::Disk::new(authority,0)))]).unwrap());
    Arc::new(DirStore::remote(path,&socket,0))
}

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

struct Served {
    key: SigningKey,
    region: String,
    home: String,
    // the box's whole directory, and the owner's space in it
    disk: Arc<DirStore>,
    store: Arc<Scoped>,
    server: Arc<PieceServer>,
    // the owners an admin removed, as this box has seen them (no grace here)
    removed: Arc<Removed>,
    addr: SocketAddr,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    done: Option<tokio::task::JoinHandle<()>>,
}

struct World {
    rt: tokio::runtime::Runtime,
    dir: TempDir,
    keys: Keys,
    boxes: Vec<Served>,
    arbiter: LocalArbiter,
    // given back last, once the folders are gone
    _disks: Disks,
}

// One process keeps account of 32 disks at most (usage_index.rs), and a test's
// boxes are all in this one: a World waits until there is room for its own
struct Disks(usize);

static DISKS: (std::sync::Mutex<usize>, std::sync::Condvar) = (std::sync::Mutex::new(24), std::sync::Condvar::new());

impl Disks {
    fn take(n: usize) -> Disks {
        let left = DISKS.0.lock().unwrap();
        *DISKS.1.wait_while(left, |left| *left < n).unwrap() -= n;
        Disks(n)
    }
}

impl Drop for Disks {
    fn drop(&mut self) {
        *DISKS.0.lock().unwrap() += self.0;
        DISKS.1.notify_all();
    }
}

// A box as the tests' devices see it. The boxes of a World share one disk, and
// where the pieces go is settled by the boxes' free room when all else is
// equal: asked one after the other they would differ by whatever is written
// between, so each says the same. `Some`: this many GB, without asking the box, and for 0
// a box that does not answer that
struct Room(Arc<dyn PieceStore>, Option<u64>);

const EVEN: (u64, u64) = (1 << 40, 1 << 41);

impl PieceStore for Room {
    fn space(&self) -> std::io::Result<(u64, u64)> {
        match self.1 {
            Some(0) => Err(std::io::ErrorKind::TimedOut.into()),
            Some(gb) => Ok((gb << 30, EVEN.1)),
            None => self.0.space().map(|_| EVEN),
        }
    }
    fn free(&self) -> std::io::Result<u64> { self.space().map(|s| s.0) }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        if self.1.is_some() { return Ok(vec![]); }
        Ok(self.0.disks()?.into_iter().map(|(disk, _, _, up)| (disk, EVEN.0, EVEN.1, up)).collect())
    }
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.put(n, b) }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.0.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> std::io::Result<Vec<String>> { self.0.list_page(p, a, l) }
    fn ask_again(&self) { self.0.ask_again() }
    fn ask_again_hourly(&self) { self.0.ask_again_hourly() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { self.0.takes_checkpoints() }
    fn retention_capability(&self) -> std::io::Result<bool> { self.0.retention_capability() }
    fn commit_recovery(&self, n: &str, b: &[u8], d: &[(String, [u8; 32])]) -> std::io::Result<()> { self.0.commit_recovery(n, b, d) }
    fn commit_recovery_listed(&self, n: &str, b: &[u8], l: &commonty_storage::recovery_list::ListRef) -> std::io::Result<()> { self.0.commit_recovery_listed(n, b, l) }
    fn retention_protected(&self, n: &str) -> std::io::Result<bool> { self.0.retention_protected(n) }
    fn latch_protection(&self, n: &str) -> std::io::Result<()> { self.0.latch_protection(n) }
    fn protection_receipt(&self, n: &str) -> std::io::Result<Vec<u8>> { self.0.protection_receipt(n) }
    fn authority_key(&self) -> std::io::Result<[u8; 32]> { self.0.authority_key() }
    fn shared_challenge(&self, n: &str) -> std::io::Result<[u8; 32]> { self.0.shared_challenge(n) }
    fn authorize_shared(&self, n: &str, c: [u8; 32], a: &[u8]) -> std::io::Result<()> { self.0.authorize_shared(n, c, a) }
    fn retirement_proof(&self, n: &str) -> std::io::Result<Vec<u8>> { self.0.retirement_proof(n) }
    fn recovery_receipt(&self, n: &str, e: u64) -> std::io::Result<Vec<u8>> { self.0.recovery_receipt(n, e) }
    fn admit_recovery_certificate(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.admit_recovery_certificate(n, b) }
    fn reserve_capacity(&self, n: &str, d: u64) -> std::io::Result<u64> { self.0.reserve_capacity(n, d) }
    fn capacity_grant(&self, n: &str) -> std::io::Result<u64> { self.0.capacity_grant(n) }
    fn charged_usage(&self, n: &str) -> std::io::Result<u64> { self.0.charged_usage(n) }
}

impl World {
    // n independent homes, alternating between two geographic regions
    fn new(n: usize) -> World {
        World::serving(n, &[])
    }

    // n boxes serving the World's owner and `others` too
    fn serving(n: usize, others: &[[u8; 32]]) -> World {
        World::gated(n, others, None)
    }

    // and taking chains only at the roots `gate` gives
    fn gated(n: usize, others: &[[u8; 32]], gate: Option<Arc<commonty_storage_net::removed::RootGate>>) -> World {
        World::built(n, others, gate, None)
    }

    // n boxes whose settings name no peers: each knows the others only from
    // the Worker's signed list, as `listed` holds it
    fn listed(n: usize) -> (World, Arc<Listed>) {
        let listed = Arc::new(Listed::default());
        (World::built(n, &[], None, Some(listed.clone())), listed)
    }

    fn built(n: usize, others: &[[u8; 32]], gate: Option<Arc<commonty_storage_net::removed::RootGate>>, listed: Option<Arc<Listed>>) -> World {
        let disks = Disks::take(n);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let dir = TempDir::new().unwrap();
        let keys = Keys::generate().unwrap();
        SPACE.with(|s| *s.borrow_mut() = owner_prefix(&keys.owner()));
        // Box keys of this World alone. Fixed keys made a stopped box's port,
        // rebound by another run's box with the same key, answer for it: the
        // client checks the key, and the key was right.
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).unwrap();
        let box_keys: Vec<SigningKey> = (0..n)
            .map(|i| SigningKey::from_bytes(blake3::keyed_hash(&seed, &[i as u8]).as_bytes()))
            .collect();
        let pubs: Vec<[u8; 32]> = box_keys
            .iter()
            .map(|k| k.verifying_key().to_bytes())
            .collect();
        let mut w = World {
            rt,
            dir,
            keys,
            boxes: Vec::new(),
            arbiter: LocalArbiter::from_seed([42; 32]),
            _disks: disks,
        };
        for (i, k) in box_keys.into_iter().enumerate() {
            let disk = authority_disk(&w.dir.path().join(format!("box{i}")));
            let peers: Vec<[u8; 32]> = match &listed {
                Some(_) => vec![],
                None => pubs.iter().copied().filter(|p| *p != pubs[i]).collect(),
            };
            let removed = Arc::new(Removed::load(disk.root(), 0).unwrap());
            let server = Arc::new(
                PieceServer::new(
                    disk.clone(),
                    k.clone(),
                    &[&[w.keys.owner()], others].concat(),
                    &peers,
                    &[key(99).verifying_key().to_bytes()],
                    1 << 30,
                )
                .with_arbiter(w.arbiter.key())
                .with_removed(removed.clone()),
            );
            let server = match &listed {
                Some(l) => Arc::new(Arc::try_unwrap(server).ok().unwrap().with_listed(l.clone())),
                None => server,
            };
            let server = match &gate {
                Some(g) => Arc::new(Arc::try_unwrap(server).ok().unwrap().with_roots(g.clone())),
                None => server,
            };
            w.boxes.push(Served {
                key: k,
                region: format!("region{}", i % 2),
                home: format!("home{i}"),
                store: Arc::new(Scoped::new(disk.clone(), &w.keys.owner())),
                disk,
                server,
                removed,
                addr: "127.0.0.1:0".parse().unwrap(),
                stop: None,
                done: None,
            });
            w.start(i);
        }
        if let Some(l) = &listed {
            l.replace(w.boxes.iter().enumerate().map(|(i, b)| w.listed_box(i, b)).collect());
        }
        // a box takes nothing signed in the second it started
        for b in &w.boxes {
            b.server.restarted_at(now() - 1);
        }
        w
    }

    // box i as the Worker's signed list carries it
    fn listed_box(&self, i: usize, b: &Served) -> FleetBox {
        FleetBox {
            name: format!("box{i}"),
            key: b.key.verifying_key().to_bytes(),
            at: 0,
            tpm_sig: None,
            addrs: vec![format!("http://{}", b.addr)],
            relay: None,
        }
    }

    // box i's own repair as its daemon makes it: settings with no peers,
    // the others from `listed`, the World's arbiter
    fn repairer(&self, i: usize, listed: &Arc<Listed>) -> Repairer {
        let b = &self.boxes[i];
        let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
            "listen": "127.0.0.1:0",
            "data": b.disk.root(),
            "key_file": self.dir.path().join(format!("box{i}.key")),
            "owners": [commonty_storage_net::wire::hex(&self.keys.owner())],
            "region": b.region,
            "home": b.home,
            "name": format!("box{i}"),
        }))
        .unwrap();
        let mut r = Repairer::new(&cfg, &b.key, b.disk.clone()).unwrap().with_listed(listed.clone());
        r.arbiter = Arc::new(LocalArbiter::from_seed([42; 32]));
        r
    }

    fn start(&mut self, i: usize) {
        let b = &mut self.boxes[i];
        let addr = b.addr;
        let listener = self
            .rt
            .block_on(tokio::net::TcpListener::bind(addr))
            .unwrap();
        b.addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        // each box admits against its own budget, as each box's daemon does;
        // one process-wide budget made parallel tests refuse each other's frames
        let serving = direct_with(listener, b.server.clone(), b.key.clone(), commonty_storage_net::resource::per_server());
        b.done = Some(self.rt.spawn(async move {
            tokio::select! {
                _ = serving => {}
                _ = rx => {}
            }
        }));
        b.stop = Some(tx);
    }

    fn stop(&mut self, i: usize) {
        let b = &mut self.boxes[i];
        if let Some(tx) = b.stop.take() {
            let _ = tx.send(());
        }
        if let Some(d) = b.done.take() {
            let _ = self.rt.block_on(d);
        }
    }

    fn remote(&self, i: usize, signer: &SigningKey) -> RemoteStore {
        self.remote_as(i, Arc::new(signer.clone()))
    }

    // the owner's space on box i, reached over the network
    fn space(&self, i: usize, signer: Arc<dyn KeySigner>) -> Scoped {
        Scoped::new(Arc::new(self.remote_as(i, signer)), &self.keys.owner())
    }

    fn remote_as(&self, i: usize, signer: Arc<dyn KeySigner>) -> RemoteStore {
        let b = &self.boxes[i];
        RemoteStore::new(
            b.key.verifying_key().to_bytes(),
            signer,
            vec![Route::Direct(format!("http://{}", b.addr))],
        )
    }

    fn device(&self, name: &str) -> Client {
        let dir = self.dir.path().join(name);
        let mut c = Client::create(&dir, name, Keys::from_master(*self.keys.master())).unwrap();
        self.attach(&mut c);
        c
    }

    // the boxes as this device reaches them, with its own key (the recovery
    // key's while it is not in the account)
    fn attach(&self, c: &mut Client) {
        self.attach_with(c, vec![None; self.boxes.len()]);
    }

    fn attach_with(&self, c: &mut Client, room: Vec<Option<u64>>) {
        for (i, b) in self.boxes.iter().enumerate() {
            c.attach(
                place_id(&b.key.verifying_key().to_bytes()),
                &b.region,
                &b.home,
                &format!("box{i}"),
                Arc::new(Room(Arc::new(self.space(i, c.access().signer)), room[i])),
            );
        }
    }

    // box i's own view: itself on disk, the others over the network, signed by its key
    fn fleet(&self, i: usize) -> Fleet {
        let mut places = Vec::new();
        let mut stores: Vec<Option<Arc<dyn PieceStore>>> = Vec::new();
        for (j, b) in self.boxes.iter().enumerate() {
            let mut p = place_for(
                &b.key.verifying_key().to_bytes(),
                &b.region,
                &b.home,
                &format!("box{j}"),
            );
            let store: Arc<dyn PieceStore> = if i == j {
                b.store.clone()
            } else {
                Arc::new(self.space(j, Arc::new(self.boxes[i].key.clone())))
            };
            match store.free() {
                Ok(_) => {
                    p.up = true;
                    p.free = EVEN.0;
                }
                Err(_) => p.up = false,
            }
            places.push(p);
            stores.push(Some(store));
        }
        Fleet { places, stores }
    }

    // every live box's repair round, as each box's daemon runs it
    fn repair(&self, live: &[usize], lost: bool) -> (usize, usize) {
        let r = self.repair_report(live, lost);
        (r.rebuilt, r.removed)
    }

    // the same rounds, every box's report summed, for a failure to say why
    fn repair_report(&self, live: &[usize], lost: bool) -> commonty_storage::repair::Report {
        let mut total = commonty_storage::repair::Report::default();
        for _ in 0..4 {
            let mut changed = false;
            for &i in live {
                let silence = |_: u64| if lost { u64::MAX } else { 0 };
                let throttle = Throttle::new(0);
                let helpers = Helpers { spots: commonty_storage::repair::SPOT_EVERY,
                    arbiter: &self.arbiter,
                    throttle: &throttle,
                    now: now(),
                    full: commonty_storage::repair::FullCheck::ALWAYS,
                    quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered
                };
                let signers = commonty_storage_net::service::signers_in(
                    self.boxes[i].store.as_ref(),
                    &self.keys.owner(),
                );
                let r = run_box(&self.fleet(i), i, &signers, &silence, &helpers);
                total.add(&r);
                changed |= r.changed();
            }
            if !changed {
                break;
            }
        }
        total
    }
}

// every piece of every stripe the owner signed is somewhere, whole
fn all_pieces_somewhere(w: &World) -> usize {
    let owner = w.boxes[0].server.signers(&w.keys.owner());
    let mut stripes = std::collections::BTreeMap::new();
    for b in &w.boxes {
        for name in b.store.list("stripes/").unwrap() {
            if let Ok(st) = Stripe::decode(&b.store.get(&name).unwrap()) {
                if st.valid(&owner) {
                    stripes.insert(name, st);
                }
            }
        }
    }
    for st in stripes.values() {
        for i in 0..st.n() {
            let pname = piece_name(&st.bundle, st.k, st.m, i);
            let whole = w.boxes.iter().any(|b| {
                b.store
                    .get(&pname)
                    .ok()
                    .and_then(|f| {
                        commonty_storage::piece::verify(&f, &st.fingerprints[i as usize])
                            .ok()
                            .map(|_| ())
                    })
                    .is_some()
            });
            assert!(whole, "piece {i} of a stripe is nowhere");
        }
    }
    stripes.len()
}

thread_local! {
    // the owner space of the test's World, for the raw requests below
    static SPACE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

// a name in the World's owner space
fn o(name: &str) -> String {
    SPACE.with(|s| format!("{}{name}", s.borrow()))
}

// a raw request, its name put in the owner's space (join requests aside)
fn ask(
    server: &PieceServer,
    signer: &dyn KeySigner,
    mut req: Request,
    at: u64,
) -> (Answer, Vec<u8>) {
    if !matches!(req.op, Op::Free | Op::Binding) && !req.name.starts_with("join/") {
        req.name = o(&req.name);
    }
    ask_raw(server, signer, req, at)
}

// a raw request, its name as given
fn ask_raw(
    server: &PieceServer,
    signer: &dyn KeySigner,
    mut req: Request,
    at: u64,
) -> (Answer, Vec<u8>) {
    let frame = req.seal(signer, at).unwrap();
    let id = commonty_storage_net::wire::request_id(&frame).unwrap();
    let bytes = server.handle(&frame);
    (Answer::open(&bytes, &server.key(), &id).unwrap(), frame)
}

// A keep record never goes over a newer one, and only the owner's goes in
#[test]
fn an_older_keep_record_is_refused() {
    let w = World::new(2);
    let s = &w.boxes[0].server;
    let me = s.key();
    let owner = owner_signer(&w.keys);
    let name = keep_name(&[3; 32], 2, 1);
    let keep = |rev: u64| {
        let mut kp = Keep {
            bundle: [3; 32],
            k: 2,
            m: 1,
            rev,
            seen: vec![],
            kept: vec![],
            signer: [0; 32],
            signature: [0; 64],
        };
        kp.sign(w.keys.signer());
        kp.encode()
    };
    let put = |body: Vec<u8>, at: u64| {
        ask(s, &owner, Request::new(Op::Put, &name, 0, 0, me, body), at)
            .0
            .status
    };
    assert_eq!(put(keep(2), now() + 1), Status::Ok);
    assert_eq!(put(keep(1), now() + 2), Status::Refused);
    assert_eq!(put(keep(3), now() + 3), Status::Ok);
    let mut forged = keep(9);
    let last = forged.len() - 1;
    forged[last] ^= 1;
    assert_eq!(put(forged, now() + 4), Status::Refused);
    let stored = Keep::decode(&w.boxes[0].store.get(&name).unwrap()).unwrap();
    assert_eq!(stored.rev, 3);
    // a sibling may read it, never write it
    let peer = w.boxes[1].key.clone();
    let get = Request::new(Op::Get, &name, 0, 0, me, vec![]);
    assert_eq!(ask(s, &peer, get, now() + 5).0.status, Status::Ok);
    let put_peer = Request::new(Op::Put, &name, 0, 0, me, keep(4));
    assert_eq!(ask(s, &peer, put_peer, now() + 6).0.status, Status::Refused);
}

// A reader whose clock is behind a just-restarted box's (real boxes and
// loaded VMs drift) signs again just after the second the box started, once;
// a request from before the restart is still refused, and so is a clock more
// than SKEW off (storage-boxes 2026-12-10: a reader refused twice after a restart)
#[test]
fn a_reader_a_little_behind_a_restarted_box_is_served_and_far_behind_is_not() {
    use commonty_storage_net::server::{SKEW, STARTED};
    let w = World::new(1);
    let owner = owner_signer(&w.keys);
    let me = w.boxes[0].server.key();
    let behind = 30;
    let expected_start=now()+behind;
    w.boxes[0].server.restarted_at(expected_start);
    // the box says when it started
    let put = Request::new(Op::Put, &o("index/skew"), 0, 0, me, b"x".to_vec());
    let (a, _) = ask(&w.boxes[0].server, &owner, put, now());
    assert_eq!(a.status, Status::Stale);
    let said = String::from_utf8(a.body).unwrap();
    let started: u64 = said.strip_prefix(STARTED).unwrap().parse().unwrap();
    assert_eq!(started,expected_start);
    // the reader's client signs again after it: one round trip, no waiting
    struct CountedSigner {key:SigningKey,calls:std::sync::atomic::AtomicUsize}
    impl KeySigner for CountedSigner {
        fn public(&self)->[u8;32]{self.key.public()}
        fn sign(&self,bytes:&[u8])->[u8;64]{self.calls.fetch_add(1,std::sync::atomic::Ordering::SeqCst);self.key.sign(bytes)}
    }
    let signer=Arc::new(CountedSigner{key:owner.clone(),calls:std::sync::atomic::AtomicUsize::new(0)});
    let r = w.remote_as(0,signer.clone());
    r.put(&o("index/skew2"), b"hello").unwrap();
    // Assert the protocol's single retry, independent of host CPU scheduling.
    assert_eq!(signer.calls.load(std::sync::atomic::Ordering::SeqCst),2);
    assert_eq!(r.get(&o("index/skew2")).unwrap(), b"hello");
    assert_eq!(signer.calls.load(std::sync::atomic::Ordering::SeqCst),4);
    // more than SKEW behind: refused, as before
    w.boxes[0].server.restarted_at(now() + SKEW + 60);
    let r = w.remote(0, &owner);
    assert_eq!(r.get(&o("index/skew2")).unwrap_err().kind(), std::io::ErrorKind::TimedOut);
}

#[test]
fn requests_must_be_signed_fresh_once_and_for_this_box() {
    let w = World::new(1);
    let s = &w.boxes[0].server;
    let me = s.key();
    let owner = owner_signer(&w.keys);
    let put = |name: &str| Request::new(Op::Put, name, 0, 0, me, b"x".to_vec());
    let (a, frame) = ask(s, &owner, put("index/1"), now() + 1);
    assert_eq!(a.status, Status::Ok);
    // the same frame again
    let again = s.handle(&frame);
    let id = commonty_storage_net::wire::request_id(&frame).unwrap();
    assert_eq!(
        Answer::open(&again, &me, &id).unwrap().status,
        Status::Stale
    );
    assert_eq!(
        ask(s, &owner, put("index/2"), now() - 600).0.status,
        Status::Stale
    );
    assert_eq!(
        ask(s, &key(50), put("index/3"), now() + 1).0.status,
        Status::Refused
    );
    let mut elsewhere = put("index/4");
    elsewhere.to = [1; 32];
    assert_eq!(
        ask(s, &owner, elsewhere, now() + 1).0.status,
        Status::Refused
    );
    assert_eq!(
        ask_raw(s, &owner, put("tmp/x"), now() + 1).0.status,
        Status::Bad
    );
    assert_eq!(ask(s, &owner, put("../x"), now() + 1).0.status, Status::Bad);
    // a changed byte: the box answers, unsigned to any request
    let mut req = put("index/5");
    let mut bad = req.seal(&owner, now() + 1).unwrap();
    let last = bad.len() - 1;
    bad[last] ^= 1;
    let ans = Answer::open(&s.handle(&bad), &me, &[0; 32]).unwrap();
    assert_eq!(ans.status, Status::Bad);
    assert!(!w.boxes[0].store.exists("index/5").unwrap());
}

// A copy damaged on the disk itself, whose retained archive is the same
// damaged file, is kept by the store as evidence while a commitment pins it.
// It must not stay a holder: the box takes itself out of the record, and the
// piece is rebuilt on another box (storage-boxes, the liar turned honest).
#[test]
fn a_damaged_copy_a_commitment_pins_leaves_the_record_and_is_rebuilt() {
    let w = World::new(4);
    let mut c = w.device("laptop");
    let movie = data(3_000_000, 7);
    c.put("movie.mkv", &movie).unwrap();
    c.flush().unwrap();
    c.sync().unwrap();
    let bad = (0..4).find(|&i| !w.boxes[i].store.list("pieces/").unwrap().is_empty()).unwrap();
    let names = w.boxes[bad].store.list("pieces/").unwrap();
    let space = format!("o/{}", commonty_storage_net::wire::hex(&w.keys.owner()));
    for n in &names {
        // in place, as a failing disk would: every alias of the inode changes
        let path = w.boxes[bad].disk.root().join(&space).join(n);
        let mut f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        use std::io::{Seek, SeekFrom, Write};
        f.seek(SeekFrom::Start(200_000)).unwrap();
        f.write_all(&[0xA5; 64]).unwrap();
    }
    let report = w.repair_report(&(0..4).collect::<Vec<_>>(), false);
    assert!(report.bad_pieces >= names.len(), "{report:?}");
    // the store kept the damaged bytes: a commitment pins them. Without
    // home-loss protection (commonty_storage::protection) nothing pins a copy:
    // the damaged one is dropped, and the piece rebuilt here or elsewhere
    if commonty_storage::protection::ON {
        assert!(names.iter().all(|n| w.boxes[bad].store.exists(n).unwrap()), "nothing pinned: the test proves nothing");
    }
    let place = commonty_storage_net::config::place_id(&w.boxes[bad].key.verifying_key().to_bytes());
    // the newest record of each stripe (an old one may stay pinned beside the damaged copy)
    let mut newest: std::collections::BTreeMap<String, Stripe> = Default::default();
    for b in &w.boxes {
        for name in b.store.list("stripes/").unwrap_or_default() {
            let Ok(st) = Stripe::decode(&b.store.get(&name).unwrap()) else { continue };
            if newest.get(&name).is_none_or(|o| o.rev < st.rev) {
                newest.insert(name, st);
            }
        }
    }
    // a copy the record lists there is a whole one (rebuilt over the damaged)
    for (name, st) in &newest {
        for h in st.holders.iter().filter(|h| h.place == place) {
            let pname = piece_name(&st.bundle, st.k, st.m, h.piece as u32);
            let whole = w.boxes[bad].store.get(&pname).ok()
                .is_some_and(|f| commonty_storage::piece::verify(&f, &st.fingerprints[h.piece as usize]).is_ok());
            assert!(whole, "{name} still lists the damaged copy of piece {}", h.piece);
        }
    }
    all_pieces_somewhere(&w);
    let mut reader = w.device("reader");
    reader.sync().unwrap();
    assert_eq!(reader.get("movie.mkv").unwrap(), movie);
}

// The same damage, its piece made to be rebuilt on another box: the damaged
// box is away while the others repair, and comes back. No record lists the
// damaged copy, every piece is somewhere, and a reader gets the movie (the
// rebuild elsewhere happened by chance in a busy CI run, 2026-12-23)
#[test]
fn a_damaged_copy_rebuilt_on_another_box_leaves_no_record_of_it() {
    let mut w = World::new(4);
    let mut c = w.device("laptop");
    let movie = data(3_000_000, 7);
    c.put("movie.mkv", &movie).unwrap();
    c.flush().unwrap();
    c.sync().unwrap();
    let bad = (0..4).find(|&i| !w.boxes[i].store.list("pieces/").unwrap().is_empty()).unwrap();
    let names = w.boxes[bad].store.list("pieces/").unwrap();
    let space = format!("o/{}", commonty_storage_net::wire::hex(&w.keys.owner()));
    for n in &names {
        let path = w.boxes[bad].disk.root().join(&space).join(n);
        let mut f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        use std::io::{Seek, SeekFrom, Write};
        f.seek(SeekFrom::Start(200_000)).unwrap();
        f.write_all(&[0xA5; 64]).unwrap();
    }
    w.stop(bad);
    let others: Vec<usize> = (0..4).filter(|&i| i != bad).collect();
    let report = w.repair_report(&others, true);
    assert!(report.rebuilt >= names.len(), "{report:?}");
    for n in &names {
        assert!(others.iter().any(|&i| w.boxes[i].store.exists(n).unwrap()), "{n} not rebuilt on another box");
    }
    w.start(bad);
    w.repair_report(&(0..4).collect::<Vec<_>>(), false);
    let place = commonty_storage_net::config::place_id(&w.boxes[bad].key.verifying_key().to_bytes());
    let mut newest: std::collections::BTreeMap<String, Stripe> = Default::default();
    for b in &w.boxes {
        for name in b.store.list("stripes/").unwrap_or_default() {
            let Ok(st) = Stripe::decode(&b.store.get(&name).unwrap()) else { continue };
            if newest.get(&name).is_none_or(|o| o.rev < st.rev) {
                newest.insert(name, st);
            }
        }
    }
    for (name, st) in &newest {
        for h in st.holders.iter().filter(|h| h.place == place) {
            let pname = piece_name(&st.bundle, st.k, st.m, h.piece as u32);
            let whole = w.boxes[bad].store.get(&pname).ok()
                .is_some_and(|f| commonty_storage::piece::verify(&f, &st.fingerprints[h.piece as usize]).is_ok());
            assert!(whole, "{name} still lists the damaged copy of piece {}", h.piece);
        }
    }
    all_pieces_somewhere(&w);
    let mut reader = w.device("reader");
    reader.sync().unwrap();
    assert_eq!(reader.get("movie.mkv").unwrap(), movie);
}

#[test]
fn files_survive_a_box_going_away_and_coming_back() {
    let mut w = World::new(4);
    let mut c = w.device("laptop");
    let files: Vec<(String, Vec<u8>)> = vec![
        ("small.txt".into(), b"hello over the network".to_vec()),
        ("photo.jpg".into(), data(3_000_000, 1)),
        ("movie.mkv".into(), data(20_000_000, 2)),
    ];
    for (p, d) in &files {
        c.put(p, d).unwrap();
    }
    let r = c.flush().unwrap();
    assert!(r.uploaded >= 2, "{r:?}");
    c.sync().unwrap();
    let stripes = all_pieces_somewhere(&w);
    assert!(stripes >= 2);

    let read_all = |w: &World, name: &str| {
        let mut other = w.device(name);
        other.sync().unwrap();
        for (p, d) in &files {
            assert_eq!(&other.get(p).unwrap(), d, "{p}");
        }
        // a range in the middle of the movie, as a player asks for it
        let mut r = other.reader("movie.mkv").unwrap();
        use std::io::{Read, Seek, SeekFrom};
        r.seek(SeekFrom::Start(12_345_678)).unwrap();
        let mut buf = vec![0u8; 100_000];
        r.read_exact(&mut buf).unwrap();
        assert_eq!(&buf[..], &files[2].1[12_345_678..12_445_678]);
    };
    read_all(&w, "reader1");

    // a box holding pieces of every stripe goes away; files still read
    let pieces: Vec<Vec<String>> = (0..4).map(|i| w.boxes[i].store.list("pieces/").unwrap()).collect();
    let gone = (0..4).find(|&i| !pieces[i].is_empty()).unwrap();
    w.stop(gone);
    assert!(w.remote(gone, &w.boxes[gone].key).free().is_err(), "a stopped box still answers");
    read_all(&w, "reader2");

    let live: Vec<usize> = (0..4).filter(|&i| i != gone).collect();
    // A device's recovery commit (reader2's sync) re-places bundles that no
    // longer survive a home loss, so it may restore some of them first; the
    // boxes' repair must rebuild whatever of the gone box is still missing.
    let held: Vec<String> = live.iter().flat_map(|&i| w.boxes[i].store.list("pieces/").unwrap()).collect();
    let missing = pieces[gone].iter().filter(|p| !held.contains(p)).count();
    let report = w.repair_report(&live, true);
    assert!(report.rebuilt >= missing, "rebuilt {} of {missing} missing: {report:?}", report.rebuilt);
    // the rebuilt pieces carry the whole files without the box that left
    let held_by_gone = w.boxes[gone].store.list("pieces/").unwrap();
    for name in &held_by_gone {
        assert!(
            live.iter().any(|&i| w.boxes[i].store.exists(name).unwrap()),
            "{name} not rebuilt"
        );
    }
    read_all(&w, "reader3");
    // the owner's device checks the rebuilt copies while the box is away
    c.sync().unwrap();

    // It comes back with old copies. Repair removes only copies that no
    // retained commitment still pins; reported removals match actual names.
    w.start(gone);
    let copies = |w: &World| {
        (0..4)
            .map(|i| w.boxes[i].store.list("pieces/").unwrap().len())
            .sum::<usize>()
    };
    let before = copies(&w);
    c.sync().unwrap();
    let (_, removed) = w.repair(&(0..4).collect::<Vec<_>>(), false);
    // Copies still referenced by retained commitments stay until retirement.
    assert_eq!(copies(&w), before - removed);
    all_pieces_somewhere(&w);
    read_all(&w, "reader4");
}

#[test]
fn boxes_cannot_delete_or_plant_and_rebuilt_pieces_wait_for_their_record() {
    let w = World::new(3);
    let mut c = w.device("laptop");
    c.put("a", &data(500_000, 3)).unwrap();
    c.flush().unwrap();
    let (b0, b1) = (&w.boxes[0], &w.boxes[1]);
    let peer = w.space(1, Arc::new(b0.key.clone()));
    let checker_raw = w.remote(1, &key(99));
    let checker = Scoped::new(Arc::new(w.remote(1, &key(99))), &w.keys.owner());
    let stripe = b1.store.list("stripes/").unwrap()[0].clone();
    let st = Stripe::decode(&b1.store.get(&stripe).unwrap()).unwrap();
    let mine = b1.store.list("pieces/").unwrap()[0].clone();

    // another box reads, but never deletes
    assert!(peer.exists(&mine).unwrap());
    assert!(peer.delete(&mine).is_err());
    assert!(b1.store.exists(&mine).unwrap());
    assert!(peer.put("index/evil", b"x").is_err());
    assert!(peer.get("index/").is_err() || peer.list("index/").is_err());
    // a piece that is not the owner's, under a real name
    assert!(peer.put(&mine, b"junk").is_err());
    let (bundle, k, m) = parse_stripe_name(&stripe).unwrap();
    let other = (0..st.n())
        .find(|i| !b1.store.exists(&piece_name(&bundle, k, m, *i)).unwrap())
        .unwrap();
    let (fake, _) =
        commonty_storage::piece::make(&bundle, other, k, m, &data(st.piece_len as usize, 9));
    assert!(peer.put(&piece_name(&bundle, k, m, other), &fake).is_err());
    // a record not signed by the owner
    let mut forged = st.clone();
    forged.len += 1;
    assert!(peer.put(&stripe, &forged.encode()).is_err());

    // the checker reads records and asks for blocks, nothing else
    assert!(checker.get(&mine).is_err());
    assert!(checker.list("stripes/").unwrap().contains(&stripe));
    let index = mine.rsplit('.').next().unwrap().parse::<u32>().unwrap();
    for leaf in 0..spot::blocks_in(&st) {
        let a = checker_raw.spot(&o(&stripe), index, leaf).unwrap();
        assert!(spot::check(&st, index, leaf, &a));
    }

    // a real rebuilt piece sent to a box with no record waits aside
    let fresh = authority_disk(&w.dir.path().join("newbox"));
    let newkey = key(77);
    let server = PieceServer::new(
        fresh.clone(),
        newkey.clone(),
        &[w.keys.owner()],
        &[b0.key.verifying_key().to_bytes()],
        &[],
        1 << 30,
    );
    let piece_file = b1.store.get(&mine).unwrap();
    let send = |name: &str, body: Vec<u8>| {
        ask(
            &server,
            &b0.key,
            Request::new(Op::Put, name, 0, 0, newkey.verifying_key().to_bytes(), body),
            now() + 1,
        )
        .0
    };
    assert_eq!(send(&mine, piece_file.clone()).status, Status::Ok);
    let fresh = Scoped::new(fresh.clone(), &w.keys.owner());
    assert!(!fresh.exists(&mine).unwrap());
    // the record's signer is a device: the box needs the owner's account first
    assert_eq!(send(&stripe, st.encode()).status, Status::Refused);
    let account = b0.store.get(commonty_storage::account::ACCOUNT).unwrap();
    assert_eq!(
        send(commonty_storage::account::ACCOUNT, account).status,
        Status::Ok
    );
    assert_eq!(send(&stripe, st.encode()).status, Status::Ok);
    assert!(fresh.exists(&mine).unwrap());
    assert_eq!(fresh.get(&mine).unwrap(), piece_file);
    // an older record does not replace a newer one
    let mut newer = st.clone();
    newer.rev += 5;
    assert_eq!(send(&stripe, newer.encode()).status, Status::Ok);
    assert_eq!(send(&stripe, st.encode()).status, Status::Refused);

    // a receipt only the arbiter signed is taken, and never an older one
    let lease = Lease::of(w.keys.owner(), &st, 0).unwrap();
    let rname = receipt_name(&bundle, k, m, 0);
    // `gen` commits in a fresh table: the receipt for that generation
    let real = |seed: u8, gen: u64| {
        let a = LocalArbiter::from_seed([seed; 32]);
        let mut last = None;
        for g in 0..gen {
            assert!(a.claim(&lease, 1, 77, g, now()).granted());
            last = a.commit(&lease, 1, now());
        }
        last.unwrap()
    };
    assert!(peer.put(&rname, &real(5, 3).encode()).is_err());
    assert!(peer.put(&rname, &real(42, 3).encode()).is_ok());
    assert!(peer.put(&rname, &real(42, 2).encode()).is_err());
    // filed under another piece's name
    assert!(peer
        .put(&receipt_name(&bundle, k, m, 1), &real(42, 4).encode())
        .is_err());
}

#[test]
fn a_box_with_damaged_pieces_fails_its_checks_and_loses_nothing() {
    let w = World::new(4);
    let mut c = w.device("laptop");
    let d = data(4_000_000, 5);
    c.put("doc", &d).unwrap();
    c.flush().unwrap();
    c.sync().unwrap();
    let liar = (0..4)
        .find(|&i| !w.boxes[i].store.list("pieces/").unwrap().is_empty())
        .unwrap();
    let store = &w.boxes[liar].store;
    let stripe = store.list("stripes/").unwrap()[0].clone();
    let st = Stripe::decode(&store.get(&stripe).unwrap()).unwrap();
    let pname = store.list("pieces/").unwrap()[0].clone();
    let index = pname.rsplit('.').next().unwrap().parse::<u32>().unwrap();
    // it keeps the header (so it still looks like it holds the piece) and
    // changes or drops the data behind it
    let mut file = store.get(&pname).unwrap();
    let hsize = commonty_storage::piece::header_size_for(st.piece_len);
    for b in &mut file[hsize..] {
        *b ^= 0x55;
    }
    std::fs::write(
        w.boxes[liar]
            .disk
            .root()
            .join(owner_prefix(&w.keys.owner()))
            .join(&pname),
        &file,
    )
    .unwrap();
    let checker = w.remote(liar, &key(99));
    let stripe = o(&stripe);
    let failed = (0..spot::blocks_in(&st))
        .filter(|&leaf| {
            !checker
                .spot(&stripe, index, leaf)
                .is_ok_and(|a| spot::check(&st, index, leaf, &a))
        })
        .count() as u64;
    assert_eq!(failed, spot::blocks_in(&st), "a damaged block passed");
    file.truncate(hsize);
    std::fs::write(
        w.boxes[liar]
            .disk
            .root()
            .join(owner_prefix(&w.keys.owner()))
            .join(&pname),
        &file,
    )
    .unwrap();
    assert!(!checker
        .spot(&stripe, index, 0)
        .is_ok_and(|a| spot::check(&st, index, 0, &a)));

    // the owner still reads, and repair puts the piece back without trusting the liar
    let mut other = w.device("reader");
    other.sync().unwrap();
    assert_eq!(other.get("doc").unwrap(), d);
    w.repair(&(0..4).collect::<Vec<_>>(), false);
    all_pieces_somewhere(&w);
    let mut again = w.device("reader2");
    again.sync().unwrap();
    assert_eq!(again.get("doc").unwrap(), d);
}

#[test]
fn an_answer_changed_on_the_way_is_refused_and_the_next_route_used() {
    let w = World::new(1);
    let rt = &w.rt;
    // a route that passes the bytes on, flipping one on the way back
    let target = w.boxes[0].addr;
    let liar_addr = proxy(rt, target, |from_box: &mut Vec<u8>, _: &mut Vec<u8>| {
        if from_box.len() > 40 {
            from_box[40] ^= 1;
        }
    });
    let b = &w.boxes[0];
    let owner = owner_signer(&w.keys);
    let only_liar = RemoteStore::new(
        b.key.verifying_key().to_bytes(),
        Arc::new(owner.clone()),
        vec![Route::Direct(format!("http://{liar_addr}"))],
    );
    assert!(only_liar.put(&o("index/x"), b"hello").is_err());
    let straight = RemoteStore::new(
        b.key.verifying_key().to_bytes(),
        Arc::new(owner.clone()),
        vec![Route::Direct(format!("http://{target}"))],
    );
    straight.put(&o("index/x"), b"hello").unwrap();
    let both = RemoteStore::new(
        b.key.verifying_key().to_bytes(),
        Arc::new(owner),
        vec![
            Route::Direct(format!("http://{liar_addr}")),
            Route::Direct(format!("http://{target}")),
        ],
    );
    assert_eq!(both.get(&o("index/x")).unwrap(), b"hello");
    assert_eq!(
        both.route_used(),
        Some(&Route::Direct(format!("http://{target}")))
    );
}

#[test]
fn names_that_leave_the_box_are_refused() {
    let w = World::new(2);
    let s = &w.boxes[0].server;
    let me = s.key();
    let owner = owner_signer(&w.keys);
    let peer = &w.boxes[1].key;
    let req = |op: Op, name: &str| Request::new(op, name, 0, 1 << 20, me, b"x".to_vec());
    for name in [
        "pieces/../x",
        "pieces/../../etc/passwd",
        "stripes/./a",
        "pieces//a",
        "/etc/passwd",
        "pieces/a\\..\\b",
        "pieces/a\0b",
        "pieces/a/",
        "",
    ] {
        for op in [
            Op::Put,
            Op::Get,
            Op::Range,
            Op::Exists,
            Op::Delete,
            Op::Spot,
        ] {
            assert_eq!(
                ask(s, &owner, req(op, name), now() + 1).0.status,
                Status::Bad,
                "{op:?} {name:?}"
            );
            assert_eq!(
                ask(s, peer, req(op, name), now() + 1).0.status,
                Status::Bad,
                "{op:?} {name:?}"
            );
        }
    }
    for prefix in [
        "../",
        "pieces/../",
        "pieces",
        "/",
        "pieces/..",
        "stripes/../../",
        "a\\b/",
    ] {
        assert_eq!(
            ask(s, &owner, req(Op::List, prefix), now() + 1).0.status,
            Status::Bad,
            "{prefix:?}"
        );
        assert_eq!(
            ask(s, peer, req(Op::List, prefix), now() + 1).0.status,
            Status::Bad,
            "{prefix:?}"
        );
    }
    // the right ones still work
    assert_eq!(
        ask(s, peer, req(Op::List, "stripes/"), now() + 1).0.status,
        Status::Ok
    );
    assert_eq!(
        ask(s, peer, req(Op::List, "index/"), now() + 1).0.status,
        Status::Refused
    );
    assert_eq!(
        ask(s, &owner, req(Op::List, ""), now() + 1).0.status,
        Status::Ok
    );
    // and the store itself refuses to list outside its directory
    let store = &w.boxes[0].store;
    for prefix in ["../", "pieces/../../", "/etc/", "a\\b/"] {
        assert!(store.list(prefix).is_err(), "{prefix:?}");
    }
}

// a box that answers every read with a full part, signed with its own key
fn hostile_box(w: &World, first: Vec<u8>) -> SocketAddr {
    let key = w.boxes[0].key.clone();
    let listener =
        w.rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
    let addr = listener.local_addr().unwrap();
    let k = key.clone();
    let handle = Arc::new(move |body: &[u8]| {
        let (req, id) = Request::open(body).unwrap();
        let mut part = if req.a == 0 {
            first.clone()
        } else {
            Vec::new()
        };
        // more than asked for when the first part says so, else exactly
        let len = (req.b as usize).max(part.len());
        part.resize(len, 7);
        Answer::ok(part).seal(&k, &id)
    });
    w.rt.spawn(noise::serve_with(listener, key, handle, commonty_storage_net::resource::per_server()));
    addr
}

// a TCP middle that can look at and change what passes, each read as it comes
type Tamper = fn(&mut Vec<u8>, &mut Vec<u8>);
fn proxy(rt: &tokio::runtime::Runtime, target: SocketAddr, tamper: Tamper) -> SocketAddr {
    proxy_seen(
        rt,
        target,
        tamper,
        Arc::new(std::sync::Mutex::new(Vec::new())),
    )
}

fn proxy_seen(
    rt: &tokio::runtime::Runtime,
    target: SocketAddr,
    tamper: Tamper,
    seen: Arc<std::sync::Mutex<Vec<u8>>>,
) -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let _guard = rt.enter();
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let Ok(upstream) = std::net::TcpStream::connect(target) else {
                continue;
            };
            let pairs = [
                (
                    conn.try_clone().unwrap(),
                    upstream.try_clone().unwrap(),
                    false,
                ),
                (upstream, conn, true),
            ];
            for (mut from, mut to, back) in pairs {
                let seen = seen.clone();
                std::thread::spawn(move || {
                    use std::io::{Read, Write};
                    let mut buf = vec![0u8; 1 << 16];
                    loop {
                        let n = match from.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        let mut chunk = buf[..n].to_vec();
                        if back {
                            tamper(&mut chunk, &mut Vec::new());
                        }
                        seen.lock().unwrap().extend_from_slice(&chunk);
                        if to.write_all(&chunk).is_err() {
                            break;
                        }
                    }
                    let _ = to.shutdown(std::net::Shutdown::Both);
                });
            }
        }
    });
    addr
}

#[test]
fn the_house_network_sees_neither_names_nor_bytes_and_only_the_box_answers() {
    let w = World::new(2);
    let owner = owner_signer(&w.keys);
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let middle = proxy_seen(&w.rt, w.boxes[0].addr, |_, _| {}, seen.clone());
    let pk = w.boxes[0].key.verifying_key().to_bytes();
    let r = RemoteStore::new(
        pk,
        Arc::new(owner.clone()),
        vec![Route::Direct(format!("http://{middle}"))],
    );
    let secret = b"a recognisable secret payload, sent many times over".repeat(200);
    r.put(&o("index/a-recognisable-name"), &secret).unwrap();
    assert_eq!(r.get(&o("index/a-recognisable-name")).unwrap(), secret);
    let wire = seen.lock().unwrap().clone();
    assert!(wire.len() > secret.len());
    let find = |needle: &[u8]| wire.windows(needle.len()).any(|x| x == needle);
    assert!(!find(b"a-recognisable-name"), "a name crossed in the clear");
    assert!(!find(b"recognisable secret"), "bytes crossed in the clear");
    assert!(
        !find(b"CSQ1") && !find(b"CSA1"),
        "frames crossed in the clear"
    );
    // another box at the expected address cannot answer for this one
    let other = RemoteStore::new(
        pk,
        Arc::new(owner),
        vec![Route::Direct(format!("http://{}", w.boxes[1].addr))],
    );
    let e = other.exists("index/a-recognisable-name").unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData, "{e}");
}

#[test]
fn a_box_cannot_make_a_reader_take_more_than_the_blob() {
    let w = World::new(1);
    let owner = owner_signer(&w.keys);
    let remote = |addr: SocketAddr| {
        RemoteStore::new(
            w.boxes[0].key.verifying_key().to_bytes(),
            Arc::new(owner.clone()),
            vec![Route::Direct(format!("http://{addr}"))],
        )
    };
    // a piece whose header says 100 bytes, followed by an endless stream
    let (small, _) = commonty_storage::piece::make(&[1; 32], 0, 2, 1, &[5; 100]);
    let header = small[..commonty_storage::piece::header_size_for(100)].to_vec();
    let name = piece_name(&[1; 32], 2, 1, 0);
    let e = remote(hostile_box(&w, header)).get(&name).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData, "{e}");
    // a header claiming a size no bundle has
    let mut huge = small[..commonty_storage::piece::fixed_size()].to_vec();
    let at = commonty_storage::piece::fixed_size() - 12;
    huge[at..at + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    let e = remote(hostile_box(&w, huge)).get(&name).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData, "{e}");
    // a part larger than was asked for
    let e = remote(hostile_box(&w, vec![0; 2000]))
        .get_range("index/x", 0, 1000)
        .unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData, "{e}");
}

#[test]
fn a_new_device_joins_through_a_box_on_the_network() {
    use commonty_storage::catalog::BoxRec;
    use commonty_storage::client::{finish_join_with, request_join, Access};
    let other_owner = Keys::generate().unwrap();
    let w = World::serving(3, &[other_owner.owner()]);
    let mut laptop = w.device("laptop");
    // a device of another owner the box serves
    let mut theirs =
        Client::create(&w.dir.path().join("theirs"), "theirs", other_owner.clone()).unwrap();
    theirs.attach(
        place_id(&w.boxes[0].key.verifying_key().to_bytes()),
        "r",
        "h",
        "box0",
        Arc::new(Scoped::new(
            Arc::new(w.remote_as(0, theirs.access().signer)),
            &other_owner.owner(),
        )),
    );
    theirs.sync().unwrap();
    let theirs = w.remote_as(0, theirs.device_key());
    let d = data(300_000, 8);
    laptop.put("doc", &d).unwrap();
    laptop.sync().unwrap();
    let b = &w.boxes[0];
    let bk = b.key.verifying_key().to_bytes();
    // the phone has no key the box knows: it asks as a stranger
    let stranger = key(61);
    let as_stranger: Arc<dyn PieceStore> = Arc::new(w.remote(0, &stranger));
    let rec = BoxRec {
        place: place_id(&bk),
        path: "net:box0".into(),
        region: b.region.clone(),
        home: b.home.clone(),
        name: "box0".into(),
    };
    let phone_dir = w.dir.path().join("phone");
    let code = request_join(&phone_dir, "phone", as_stranger.clone(), &rec).unwrap();
    // a stranger reads and writes nothing else, and cannot clear the request
    let other = w.remote(0, &key(62));
    assert!(as_stranger.list("stripes/").is_err());
    assert!(as_stranger.put("pieces/ab/x", b"x").is_err());
    assert!(as_stranger.get("index/x").is_err());
    let join = b.disk.list("join/").unwrap()[0].clone();
    assert!(other.delete(&join).is_err());
    assert!(other.put(&join, b"mine now").is_err());
    assert!(other.get(&join).is_err());
    assert!(b.disk.exists(&join).unwrap());
    // no device lists join requests: they are found by the code alone
    assert!(theirs.list("join/").is_err());
    assert!(w.remote_as(0, laptop.device_key()).list("join/").is_err());
    // another owner's device can neither clear nor replace it
    assert!(theirs.delete(&join).is_err());
    assert!(theirs.put(&join, b"mine now").is_err());
    // approved on the laptop, through its own requests to the box
    let (name, fp_a) = laptop.approve(&code).unwrap();
    assert_eq!(name, "phone");
    // once answered, nobody answers it again, the other owner's device included
    let answer = format!("{join}.answer");
    let given = b.disk.get(&answer).unwrap();
    assert!(theirs.put(&answer, b"a different answer").is_err());
    assert!(theirs.delete(&answer).is_err());
    assert_eq!(b.disk.get(&answer).unwrap(), given);
    let owner_box: Arc<dyn PieceStore> = Arc::new(w.remote(0, &owner_signer(&w.keys)));
    // the phone reaches the box with its own key, which the account lists now
    let reopen = |access: Access| {
        assert_eq!(access.owner, Some(w.keys.owner()));
        Some(Arc::new(w.space(0, access.signer)) as Arc<dyn PieceStore>)
    };
    let (mut phone, fp_b) = finish_join_with(&phone_dir, as_stranger, &reopen).unwrap();
    assert_eq!(fp_a, fp_b);
    w.attach(&mut phone);
    phone.sync().unwrap();
    assert_eq!(phone.get("doc").unwrap(), d);
    assert!(b.disk.list("join/").unwrap().is_empty());
    assert!(b.disk.list("joinkeys/").unwrap().is_empty());
    drop(owner_box);
}

#[test]
fn reads_rank_boxes_by_measured_round_trips() {
    use commonty_storage::client::Ranker;
    use commonty_storage_net::remote::Nearest;
    let w = World::new(2);
    let owner = owner_signer(&w.keys);
    let n = Nearest::default();
    let pk = |i: usize| w.boxes[i].key.verifying_key().to_bytes();
    let near = n.track(1, w.remote(0, &owner));
    let far = n.track(
        2,
        RemoteStore::new(
            pk(1),
            Arc::new(owner.clone()),
            vec![Route::Relay("http://127.0.0.1:9".into())],
        ),
    );
    // before any answer: the shared network is near, the relay far
    assert!(n.distance(1) < n.distance(2));
    let _ = far.free();
    near.free().unwrap();
    assert!(n.latency.get(1).is_some());
    // no answer: counted as far as a box can be until it answers
    assert_eq!(n.latency.get(2), Some(commonty_storage_net::remote::FAILED_US));
    assert!(n.distance(1) < n.distance(2));
    // measured round trips move the order; an answer replaces the penalty
    n.latency.note(2, 10);
    assert_eq!(n.latency.get(2), Some(10));
    for _ in 0..50 {
        n.latency.note(1, 1_000_000);
    }
    assert!(n.distance(2) < n.distance(1));
}

#[test]
fn a_request_is_taken_once_even_across_a_restart() {
    let w = World::new(1);
    let b = &w.boxes[0];
    let owner = owner_signer(&w.keys);
    let put = Request::new(Op::Put, "index/r", 0, 0, b.server.key(), b"x".to_vec());
    let (a, frame) = ask(&b.server, &owner, put, now() + 1);
    assert_eq!(a.status, Status::Ok);
    // the box restarts: the nonces it had seen are gone, the request is not new
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let restarted = PieceServer::new(
        b.disk.clone(),
        b.key.clone(),
        &[w.keys.owner()],
        &[],
        &[],
        1 << 20,
    );
    let id = commonty_storage_net::wire::request_id(&frame).unwrap();
    let again = Answer::open(&restarted.handle(&frame), &restarted.key(), &id).unwrap();
    assert_eq!(again.status, Status::Stale);
}

#[test]
fn a_box_says_who_it_is_with_its_tpm_key() {
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use base64::Engine;
    use commonty_storage_net::tpm;
    use p256::ecdsa::signature::Signer;
    use p256::pkcs8::EncodePublicKey;
    let mut w = World::new(2);
    let tpm_key = p256::ecdsa::SigningKey::from_slice(&[9u8; 32]).unwrap();
    let spki = STANDARD.encode(
        tpm_key
            .verifying_key()
            .to_public_key_der()
            .unwrap()
            .as_bytes(),
    );
    let pk = w.boxes[0].key.verifying_key().to_bytes();
    let sig: p256::ecdsa::Signature = tpm_key.sign(&tpm::message("box0", &pk, 1_000));
    let sig = URL_SAFE_NO_PAD.encode(sig.to_bytes());
    // box 0 restarts with its binding; box 1 has none
    w.stop(0);
    let b = &mut w.boxes[0];
    b.server = Arc::new(
        PieceServer::new(
            b.disk.clone(),
            b.key.clone(),
            &[w.keys.owner()],
            &[],
            &[],
            1 << 20,
        )
        .with_binding("box0", 1_000, &sig),
    );
    w.start(0);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let owner = owner_signer(&w.keys);
    let (name, at, got) = w.remote(0, &owner).binding().unwrap();
    assert_eq!((name.as_str(), at), ("box0", 1_000));
    assert!(tpm::verify(&spki, &name, &pk, at, &got));
    // the same signature does not vouch for another box's key, or another time
    let other = w.boxes[1].key.verifying_key().to_bytes();
    assert!(!tpm::verify(&spki, &name, &other, at, &got));
    assert!(!tpm::verify(&spki, &name, &pk, at + 1, &got));
    assert!(w.remote(1, &owner).binding().is_err());
    // anyone may ask, as a new device does before it has the owner's key
    assert_eq!(w.remote(0, &key(77)).binding().unwrap().2, got);
}

// A rebuild larger than the repair budget's burst is paid in parts over the
// rounds, and goes ahead once paid: a home connection is never swamped, and a
// big piece is not refused for ever.
#[test]
fn a_rebuild_larger_than_the_burst_goes_through_in_parts() {
    let mut w = World::new(4);
    let mut c = w.device("laptop");
    c.put("big", &data(1_500_000, 21)).unwrap();
    c.flush().unwrap();
    c.sync().unwrap();
    let gone = (0..4)
        .find(|&i| !w.boxes[i].store.list("pieces/").unwrap().is_empty())
        .unwrap();
    w.stop(gone);
    let live: Vec<usize> = (0..4).filter(|&i| i != gone).collect();
    // 10 kB/s: a burst of 600 kB, less than one rebuild's reads and write
    let throttle = Throttle::new(10_000);
    assert!(throttle.burst < 1_500_000);
    let start = now();
    let (mut rebuilt, mut throttled, mut rounds) = (0, 0, 0);
    while rebuilt == 0 && rounds < 200 {
        rounds += 1;
        let t = start + rounds * 30;
        for &i in &live {
            let helpers = Helpers { spots: commonty_storage::repair::SPOT_EVERY,
                arbiter: &w.arbiter,
                throttle: &throttle,
                now: t,
                full: commonty_storage::repair::FullCheck::ALWAYS,
                quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered
            };
            let r = run_box(
                &w.fleet(i),
                i,
                &w.boxes[i].server.signers(&w.keys.owner()),
                &|_| u64::MAX,
                &helpers,
            );
            rebuilt += r.rebuilt;
            throttled += r.throttled;
        }
    }
    assert!(rebuilt >= 1, "never rebuilt");
    assert!(throttled >= 1, "the budget never held a rebuild back");
    // paid at 10 kB/s after the first burst: it took at least that long
    assert!(rounds * 30 >= 60, "{rounds} rounds");
}

// A revoked device, on real boxes: refused from the moment a box takes the
// link, its old account cannot be put back, and records it signs are refused.
#[test]
fn boxes_refuse_a_revoked_device() {
    use commonty_storage::account::ACCOUNT;
    use commonty_storage::client::{finish_join_with, request_join, Access};
    let w = World::new(3);
    let mut laptop = w.device("laptop");
    laptop.put("doc", &data(200_000, 9)).unwrap();
    laptop.sync().unwrap();
    // the laptop reaches the boxes with its own key from now on
    let mut laptop = Client::open(&w.dir.path().join("laptop")).unwrap();
    w.attach(&mut laptop);
    laptop.sync().unwrap();
    let rec = commonty_storage::catalog::BoxRec {
        place: place_id(&w.boxes[0].key.verifying_key().to_bytes()),
        path: "net:box0".into(),
        region: w.boxes[0].region.clone(),
        home: w.boxes[0].home.clone(),
        name: "box0".into(),
    };
    let phone_dir = w.dir.path().join("phone");
    let stranger: Arc<dyn PieceStore> = Arc::new(w.remote(0, &key(63)));
    let code = request_join(&phone_dir, "phone", stranger.clone(), &rec).unwrap();
    laptop.approve(&code).unwrap();
    let reopen = |a: Access| Some(Arc::new(w.space(0, a.signer)) as Arc<dyn PieceStore>);
    let (mut phone, _) = finish_join_with(&phone_dir, stranger, &reopen).unwrap();
    w.attach(&mut phone);
    phone.sync().unwrap();
    let old_account = w.boxes[0].store.get(ACCOUNT).unwrap();
    let phone_box = w.space(1, phone.device_key());
    assert!(phone_box.list("stripes/").is_ok());
    let r = laptop.revoke("phone").unwrap();
    assert_eq!(r.gen, 1);
    for b in &w.boxes {
        assert!(!b
            .server
            .signers(&w.keys.owner())
            .accepts(&phone.device_key().public()));
    }
    // the phone is a stranger now
    assert!(phone_box.list("stripes/").is_err());
    assert!(phone_box.get(ACCOUNT).is_err());
    assert!(phone_box.put("pieces/ab/x", b"x").is_err());
    let r = phone.sync();
    assert!(r.is_err() || r.unwrap().published == 0);
    assert!(
        phone.flush().is_err()
            || phone
                .cat
                .bundles
                .values()
                .all(|b| b.stripe.is_none()
                    || b.state != commonty_storage::catalog::BundleState::Sealed)
    );
    // the account from before the revoke is refused, from anyone
    assert!(w
        .space(1, Arc::new(key(64)))
        .put(ACCOUNT, &old_account)
        .is_err());
    let lb = w.space(1, laptop.device_key());
    assert!(lb.put(ACCOUNT, &old_account).is_err());
    // a keep record the phone signs is refused even when a box forwards it
    let st = laptop
        .cat
        .bundles
        .values()
        .next()
        .unwrap()
        .stripe
        .clone()
        .unwrap();
    let mut kp = Keep {
        bundle: st.bundle,
        k: st.k,
        m: st.m,
        rev: 1000,
        seen: vec![0; st.n() as usize],
        kept: vec![],
        signer: [0; 32],
        signature: [0; 64],
    };
    kp.sign(phone.device_key().as_ref());
    let name = keep_name(&st.bundle, st.k, st.m);
    assert!(lb.put(&name, &kp.encode()).is_err());
    // the laptop's records are the ones the boxes hold, and everything reads
    assert!(all_pieces_somewhere(&w) >= 1);
    let mut rescued = w.device("rescued");
    rescued.sync().unwrap();
    assert_eq!(rescued.get("doc").unwrap(), data(200_000, 9));
}

// A box keeps two owners' files apart: each owner's records and pieces live
// in its own space, checked against its own account; nothing one owner's
// devices sign changes the other's; an owner the box does not serve is refused.
#[test]
fn two_owners_on_one_box_are_kept_apart() {
    let other = Keys::generate().unwrap();
    let w = World::serving(3, &[other.owner()]);
    let mut a = w.device("a");
    let fa = data(300_000, 21);
    a.put("mine", &fa).unwrap();
    a.sync().unwrap();
    // the other owner's device, with its boxes scoped to its own space
    let mut b = Client::create(&w.dir.path().join("b"), "b", other.clone()).unwrap();
    for (i, bx) in w.boxes.iter().enumerate() {
        let space = Scoped::new(Arc::new(w.remote_as(i, b.access().signer)), &other.owner());
        b.attach(
            place_id(&bx.key.verifying_key().to_bytes()),
            &bx.region,
            &bx.home,
            &format!("box{i}"),
            Arc::new(space),
        );
    }
    let fb = data(250_000, 22);
    b.put("theirs", &fb).unwrap();
    b.sync().unwrap();
    assert_eq!(b.get("theirs").unwrap(), fb);
    let snapshot = |i: usize| {
        let mut all: Vec<(String, Vec<u8>)> = w.boxes[i]
            .store
            .list("")
            .unwrap()
            .into_iter()
            .filter(|n| !n.starts_with("index/"))
            .map(|n| {
                let v = w.boxes[i].store.get(&n).unwrap();
                (n, v)
            })
            .collect();
        all.sort();
        all
    };
    let before: Vec<_> = (0..3).map(snapshot).collect();
    assert!(!before[0].is_empty());
    // b's device reaching into a's space: refused, whatever it tries
    let st = a
        .cat
        .bundles
        .values()
        .next()
        .unwrap()
        .stripe
        .clone()
        .unwrap();
    let into_a = w.space(0, b.device_key());
    let pname = piece_name(&st.bundle, st.k, st.m, 0);
    assert!(into_a.list("stripes/").is_err());
    assert!(into_a.get(&pname).is_err());
    assert!(into_a.delete(&pname).is_err());
    assert!(into_a.put(&pname, b"junk").is_err());
    let mut forged = st.clone();
    forged.rev += 100;
    forged.holders.clear();
    forged.sign(b.device_key().as_ref());
    let sname = commonty_storage::stripe::stripe_name(&st.bundle, st.k, st.m);
    assert!(into_a.put(&sname, &forged.encode()).is_err());
    let mut kp = Keep {
        bundle: st.bundle,
        k: st.k,
        m: st.m,
        rev: 1000,
        seen: vec![0; st.n() as usize],
        kept: vec![],
        signer: [0; 32],
        signature: [0; 64],
    };
    kp.sign(b.device_key().as_ref());
    assert!(into_a
        .put(&keep_name(&st.bundle, st.k, st.m), &kp.encode())
        .is_err());
    // nor with b's root key, nor b's account, nor through another box
    let b_root = w.space(0, Arc::new(other.signer().clone()));
    assert!(b_root.put(&sname, &forged.encode()).is_err());
    let b_account = Scoped::new(Arc::new(w.remote_as(0, b.device_key())), &other.owner())
        .get(commonty_storage::account::ACCOUNT)
        .unwrap();
    assert!(into_a
        .put(commonty_storage::account::ACCOUNT, &b_account)
        .is_err());
    assert!(w
        .space(1, b.device_key())
        .put(&sname, &forged.encode())
        .is_err());
    // a's space is as it was, and a reads its file, b reads its own
    let after: Vec<_> = (0..3).map(snapshot).collect();
    assert_eq!(before, after);
    assert_eq!(a.get("mine").unwrap(), fa);
    assert!(a.get("theirs").is_err());
    // an owner the boxes do not serve stores nothing
    let stranger = Keys::generate().unwrap();
    let mut c = Client::create(&w.dir.path().join("c"), "c", stranger.clone()).unwrap();
    for (i, bx) in w.boxes.iter().enumerate() {
        let space = Scoped::new(
            Arc::new(w.remote_as(i, c.access().signer)),
            &stranger.owner(),
        );
        c.attach(
            place_id(&bx.key.verifying_key().to_bytes()),
            &bx.region,
            &bx.home,
            &format!("box{i}"),
            Arc::new(space),
        );
    }
    c.put("x", b"nothing").unwrap();
    assert!(c.flush().is_err() || c.cat.bundles.values().all(|b| b.stripe.is_none()));
    for bx in &w.boxes {
        assert!(!bx
            .disk
            .root()
            .join(owner_prefix(&stranger.owner()))
            .exists());
    }
}

// A box that kept one owner's blobs at its top moves them into that owner's
// space when it starts serving with an allow-list of that one owner.
#[test]
fn a_one_owner_box_moves_its_blobs_into_the_owners_space() {
    let dir = TempDir::new().unwrap();
    let disk = DirStore::create(dir.path()).unwrap();
    disk.put("pieces/ab/x.2-1.0", b"piece").unwrap();
    disk.put("stripes/x.2-1", b"record").unwrap();
    let owner = [7u8; 32];
    assert_eq!(
        commonty_storage_net::server::move_to_owner_space(dir.path(), &[owner, [8; 32]]).unwrap(),
        0
    );
    assert_eq!(
        commonty_storage_net::server::move_to_owner_space(dir.path(), &[owner]).unwrap(),
        2
    );
    let space = Scoped::new(Arc::new(disk), &owner);
    assert_eq!(space.get("pieces/ab/x.2-1.0").unwrap(), b"piece");
    assert_eq!(
        space.list("stripes/").unwrap(),
        vec!["stripes/x.2-1".to_string()]
    );
}

// The account is changed only by a newer one: never deleted, its head not
// writable, and an older chain refused even when the chain itself is gone,
// since the box keeps the newest head apart. Unserved owners cost nothing.
#[test]
fn the_account_on_a_box_only_moves_forward() {
    use commonty_storage::account::{ACCOUNT, ACCOUNT_HEAD};
    let w = World::new(1);
    let mut laptop = w.device("laptop");
    laptop.sync().unwrap();
    let mut phone = w.device("phone");
    phone.sync().unwrap();
    laptop.sync().unwrap();
    let older = w.boxes[0].store.get(ACCOUNT).unwrap();
    laptop.revoke("phone").unwrap();
    let newest = w.boxes[0].store.get(ACCOUNT).unwrap();
    assert_ne!(older, newest);
    let mine = w.space(0, laptop.device_key());
    assert!(mine.delete(ACCOUNT).is_err());
    assert!(mine.put(ACCOUNT_HEAD, b"\0\0\0\0\0\0\0\0").is_err());
    assert!(mine.delete(ACCOUNT_HEAD).is_err());
    assert!(mine.put(ACCOUNT, &older).is_err());
    // the chain lost from the disk: the head the box kept still refuses it
    let disk = w.boxes[0].disk.root().join(owner_prefix(&w.keys.owner()));
    std::fs::remove_file(disk.join(ACCOUNT)).unwrap();
    assert!(mine.put(ACCOUNT, &older).is_err());
    assert!(w.space(0, Arc::new(key(70))).put(ACCOUNT, &older).is_err());
    assert!(mine.put(ACCOUNT, &newest).is_ok());
    assert!(!w.boxes[0]
        .server
        .signers(&w.keys.owner())
        .accepts(&phone.device_key().public()));
    // requests naming owners the box does not serve are refused, and leave nothing
    let s = &w.boxes[0].server;
    for n in 0..50u8 {
        let name = format!("{}stripes/", owner_prefix(&[n; 32]));
        let req = Request::new(Op::List, &name, 0, 0, s.key(), vec![]);
        assert_eq!(
            ask_raw(s, &key(80), req, now() + 1).0.status,
            Status::Refused
        );
    }
    assert!(s.cached_owners() <= 1);
}

// A box missed a revoke, and the revoked device signed a branch of its own
// there, so the box refuses the revoke. The owner takes the account back
// with the recovery key: the box ends on the owner's branch, and the phone,
// and the device it added, are refused.
#[test]
fn the_recovery_key_takes_back_a_box_that_took_a_revoked_devices_branch() {
    use commonty_storage::account::{Member, ACCOUNT};
    use commonty_storage::keys::{DeviceKey, FileDeviceKey};
    let mut w = World::new(3);
    let mut first = w.device("laptop");
    let f = data(300_000, 30);
    first.put("f", &f).unwrap();
    first.sync().unwrap();
    drop(first);
    let mut phone = w.device("phone");
    phone.sync().unwrap();
    drop(phone);
    // both reach the boxes with their own keys from now on
    let mut laptop = Client::open(&w.dir.path().join("laptop")).unwrap();
    w.attach(&mut laptop);
    laptop.sync().unwrap();
    let mut phone = Client::open(&w.dir.path().join("phone")).unwrap();
    w.attach(&mut phone);
    phone.sync().unwrap();
    // box 2 is away while the laptop revokes the phone
    w.stop(2);
    // fresh connections: the laptop reaches box 2 no more
    w.attach(&mut laptop);
    let r = laptop.revoke("phone").unwrap();
    let lagging = place_id(&w.boxes[2].key.verifying_key().to_bytes());
    assert_eq!(r.pending, vec![lagging]);
    w.start(2);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    w.attach(&mut laptop);
    // the phone, still listed there, adds a device of its own on box 2
    let extra = FileDeviceKey::from_secret([77; 32]);
    let xm = Member {
        id: 77,
        name: "extra".into(),
        sign: extra.public(),
        seal: extra.seal_public(),
    };
    let mut fork = phone.account().clone();
    let mut devices = fork.devices().to_vec();
    devices.push(xm.clone());
    let (g, keys) = phone.ring().current();
    let recovery = fork.last().unwrap().recovery;
    fork.append(
        phone.device_key().as_ref(),
        g,
        recovery,
        devices,
        keys,
        None,
        &[xm.seal],
    )
    .unwrap();
    let on_two = w.space(2, phone.device_key());
    on_two.put(ACCOUNT, &fork.encode()).unwrap();
    let owner = w.keys.owner();
    assert!(w.boxes[2].server.signers(&owner).accepts(&extra.public()));
    // the revoke cannot reach it now
    laptop.sync().unwrap();
    assert_eq!(laptop.account_pending(), vec![lagging]);
    assert!(laptop
        .status()
        .warnings
        .iter()
        .any(|x| x.contains("ACCOUNT NOT EVERYWHERE")));
    // the recovery key takes it back
    let plan = laptop.plan_take_back().unwrap();
    let t = laptop.take_back(&w.keys, &plan).unwrap();
    assert_eq!(t.forks, 1);
    assert!(t.pending.is_empty(), "{t:?}");
    for b in &w.boxes {
        let s = b.server.signers(&owner);
        assert!(!s.accepts(&phone.device_key().public()));
        assert!(!s.accepts(&extra.public()));
        assert!(s.accepts(&laptop.device_key().public()));
        assert_eq!(b.store.get(ACCOUNT).unwrap(), laptop.account().encode());
    }
    // the branch cannot be put back, by anyone
    assert!(on_two.put(ACCOUNT, &fork.encode()).is_err());
    assert!(w
        .space(2, laptop.device_key())
        .put(ACCOUNT, &fork.encode())
        .is_err());
    // nothing to take back a second time, and everything reads
    assert_eq!(laptop.plan_take_back().unwrap().forks, 0);
    laptop.sync().unwrap();
    assert_eq!(laptop.get("f").unwrap(), f);
    let mut rescued = w.device("rescued");
    rescued.sync().unwrap();
    assert_eq!(rescued.get("f").unwrap(), f);
    // the rescued device's link reaches the laptop too
    laptop.sync().unwrap();
    assert!(laptop.account_pending().is_empty());
}
// A member an admin removed (docs/design/storage.md, Removing a member): once
// a box has seen it, its devices and root are refused everything in its space
// and outside it, other boxes cannot send it pieces there, and the other
// owner is served as before. Erasure stays blocked without retention evidence.
#[test]
fn a_removed_owner_is_refused_but_retention_blocks_physical_erasure() {
    let other = Keys::generate().unwrap();
    let w = World::serving(3, &[other.owner()]);
    let mut a = w.device("a");
    let fa = data(300_000, 31);
    a.put("mine", &fa).unwrap();
    a.sync().unwrap();
    let mut b = Client::create(&w.dir.path().join("b"), "b", other.clone()).unwrap();
    for (i, bx) in w.boxes.iter().enumerate() {
        let space = Scoped::new(Arc::new(w.remote_as(i, b.access().signer)), &other.owner());
        b.attach(
            place_id(&bx.key.verifying_key().to_bytes()),
            &bx.region,
            &bx.home,
            &format!("box{i}"),
            Arc::new(space),
        );
    }
    let fb = data(250_000, 32);
    b.put("theirs", &fb).unwrap();
    b.sync().unwrap();
    assert_eq!(b.get("theirs").unwrap(), fb);
    let theirs = |i: usize| w.boxes[i].disk.root().join(owner_prefix(&other.owner()));
    let held: Vec<bool> = (0..3).map(|i| theirs(i).join("pieces").exists()).collect();
    assert!(held.iter().filter(|h| **h).count() >= 2, "{held:?}");
    let a_before: Vec<Vec<String>> = (0..3).map(|i| w.boxes[i].store.list("").unwrap()).collect();
    // read from the disk: `store` sees the first owner's space alone
    let space = owner_prefix(&other.owner());
    let b_before: Vec<Vec<String>> = w.boxes.iter().map(|bx| bx.disk.list(&space).unwrap()).collect();
    assert!(b_before.iter().all(|n| !n.is_empty()), "{b_before:?}");

    for bx in &w.boxes {
        assert_eq!(bx.removed.note(&[other.owner()], now()).unwrap(), vec![other.owner()]);
        assert!(!bx.server.serves(&other.owner()) && bx.server.serves(&w.keys.owner()));
    }
    // its device: no read, no write, not even how full a box is
    let st = b.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    let pname = piece_name(&st.bundle, st.k, st.m, 0);
    for i in 0..3 {
        let its = Scoped::new(Arc::new(w.remote_as(i, b.device_key())), &other.owner());
        assert!(its.get(&pname).is_err());
        assert!(its.list("stripes/").is_err());
        assert!(its.put("pieces/zz/new", b"more").is_err());
        assert!(its.get(commonty_storage::account::ACCOUNT).is_err());
        assert!(w.remote_as(i, b.device_key()).free().is_err());
        // nor its root
        let root = Scoped::new(Arc::new(w.remote_as(i, Arc::new(other.signer().clone()))), &other.owner());
        assert!(root.get(&pname).is_err());
    }
    // another box cannot send it pieces in its space either
    let peer = Scoped::new(Arc::new(w.remote_as(0, Arc::new(w.boxes[1].key.clone()))), &other.owner());
    assert!(peer.get(&pname).is_err());
    // the other owner reads and writes as before
    assert_eq!(a.get("mine").unwrap(), fa);
    a.put("later", &data(100_000, 33)).unwrap();
    a.sync().unwrap();

    // Even with no grace, account removal is not retention expiry evidence:
    // with protection nothing goes. Without it the space does, theirs alone
    let on = commonty_storage::protection::ON;
    for bx in &w.boxes {
        let r = bx.removed.erase(bx.disk.as_ref(), &other.owner(), now());
        if on {
            assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
        } else {
            assert!(r.unwrap() > 0);
        }
    }
    for (i, before) in a_before.iter().enumerate() {
        let left = w.boxes[i].disk.list(&space).unwrap();
        assert_eq!(left, if on { b_before[i].clone() } else { vec![] }, "box{i}");
        let now_a = w.boxes[i].store.list("").unwrap();
        // a catalog's mark is replaced by its next one, and the old taken away
        let mark = |n: &String| n.rsplit_once("index/").is_some_and(|(_, m)| m.contains('.'));
        let lost: Vec<&String> = before.iter().filter(|n| !mark(n) && !now_a.contains(n)).collect();
        assert!(lost.is_empty(), "box{i} lost a blob of the other owner: {lost:?}");
    }
    assert_eq!(a.get("mine").unwrap(), fa);
}

// Replacing the recovery key (docs/design/storage.md): boxes that take the
// hand-over refuse the old root at once, for requests, records and chains; a
// box that missed it refuses the old root's requests once the users log
// moved, and its chains, and a branch the old root made there meanwhile is taken back with
// the new key and never taken again.
#[test]
fn boxes_refuse_the_old_root_once_they_hold_the_hand_over() {
    use commonty_storage::account::{Member, ACCOUNT};
    use commonty_storage::keys::{DeviceKey, FileDeviceKey};
    let table = Arc::new(std::sync::Mutex::new(Some(std::collections::BTreeMap::new())));
    let gate = Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(FakeRoots(table.clone())), 0));
    let mut w = World::gated(3, &[], Some(gate));
    table.lock().unwrap().as_mut().unwrap().insert(w.keys.owner(), w.keys.owner());
    let mut first = w.device("laptop");
    let f = data(200_000, 31);
    first.put("f", &f).unwrap();
    first.sync().unwrap();
    drop(first);
    let mut laptop = Client::open(&w.dir.path().join("laptop")).unwrap();
    w.attach(&mut laptop);
    laptop.sync().unwrap();
    let owner = w.keys.owner();
    let old = Keys::from_master(*w.keys.master());
    let new = Keys::generate().unwrap();
    let old_signer: Arc<dyn KeySigner> = Arc::new(old.signer().clone());
    macro_rules! as_old {
        ($i:expr) => {
            w.space($i, old_signer.clone())
        };
    }
    assert!(
        as_old!(0).list("stripes/").is_ok(),
        "the root in force is the owner"
    );
    // box 2 is away during the hand-over; the users log took it first
    w.stop(2);
    w.attach(&mut laptop);
    table.lock().unwrap().as_mut().unwrap().insert(owner, new.owner());
    let r = laptop.hand_over(&old, &new, false).unwrap();
    let lagging = place_id(&w.boxes[2].key.verifying_key().to_bytes());
    assert_eq!(r.pending, vec![lagging]);
    for i in 0..2 {
        let s = w.boxes[i].server.signers(&owner);
        assert!(!s.accepts(&old.owner()) && s.accepts(&new.owner()));
        assert!(as_old!(i).list("stripes/").is_err());
        assert!(as_old!(i).put("pieces/ab/x", b"x").is_err());
        assert!(w
            .space(i, Arc::new(new.signer().clone()))
            .list("stripes/")
            .is_ok());
    }
    // a keep record the old root signs is refused, even sent by the laptop
    let st = laptop
        .cat
        .bundles
        .values()
        .find_map(|b| b.stripe.clone())
        .unwrap();
    let mut kp = Keep {
        bundle: st.bundle,
        k: st.k,
        m: st.m,
        rev: 1000,
        seen: vec![0; st.n() as usize],
        kept: vec![],
        signer: [0; 32],
        signature: [0; 64],
    };
    kp.sign(old.signer());
    let lb = w.space(0, laptop.device_key());
    assert!(lb
        .put(&keep_name(&st.bundle, st.k, st.m), &kp.encode())
        .is_err());
    // box 2 comes back without the link: the old root is still the owner there
    w.start(2);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    w.attach(&mut laptop);
    // the old root is still the root of the chain there, but the users log
    // has moved on: it signs nothing there either
    assert_eq!(w.boxes[2].server.signers(&owner).root, Some(old.owner()));
    assert!(as_old!(2).list("stripes/").is_err());
    // and a device of its own it adds there, by the old root
    let extra = FileDeviceKey::from_secret([78; 32]);
    let xm = Member {
        id: 78,
        name: "extra".into(),
        sign: extra.public(),
        seal: extra.seal_public(),
    };
    let stale = commonty_storage::account::Account::decode(&w.boxes[2].store.get(ACCOUNT).unwrap())
        .unwrap();
    let mut fork = stale.clone();
    let mut devices = fork.devices().to_vec();
    devices.push(xm.clone());
    let g0 = old.gen0();
    fork.append(
        old.signer(),
        fork.gen() + 1,
        old.recovery_public(),
        devices,
        &g0,
        None,
        &[],
    )
    .unwrap();
    // it is refused there too: the users log holds the new root
    assert!(as_old!(2).put(ACCOUNT, &fork.encode()).is_err());
    assert!(!w.boxes[2].server.signers(&owner).accepts(&extra.public()));
    // the same old-root chain is refused where the hand-over is
    assert!(as_old!(0).put(ACCOUNT, &fork.encode()).is_err());
    assert!(lb.put(ACCOUNT, &fork.encode()).is_err());
    // the laptop's next sync brings box 2 the hand-over
    laptop.sync().unwrap();
    assert!(laptop.account_pending().is_empty());
    let _ = lagging;
    for b in &w.boxes {
        let s = b.server.signers(&owner);
        assert!(!s.accepts(&old.owner()) && !s.accepts(&extra.public()));
        assert!(s.accepts(&new.owner()) && s.accepts(&laptop.device_key().public()));
    }
    assert!(as_old!(2).list("stripes/").is_err());
    assert!(w
        .space(2, Arc::new(extra.signing_key()))
        .list("stripes/")
        .is_err());
    assert!(as_old!(2).put(ACCOUNT, &fork.encode()).is_err());
    assert!(as_old!(2).put(ACCOUNT, &stale.encode()).is_err());
    // the files read with the new key and the laptop
    laptop.sync().unwrap();
    assert_eq!(laptop.get("f").unwrap(), f);
    let dir = w.dir.path().join("rescued");
    let mut rescued = Client::recover_account(&dir, "rescued", &new.recovery_key(), owner).unwrap();
    w.attach(&mut rescued);
    rescued.sync().unwrap();
    let mut rescued = Client::open(&dir).unwrap();
    w.attach(&mut rescued);
    rescued.sync().unwrap();
    assert_eq!(rescued.get("f").unwrap(), f);
}

// The users log's roots, as a test sets them; None: the log cannot be read
type RootTable = Option<std::collections::BTreeMap<[u8; 32], [u8; 32]>>;
struct FakeRoots(Arc<std::sync::Mutex<RootTable>>);

impl commonty_storage_net::removed::RootSource for FakeRoots {
    fn allows(&self, _storage: &[u8; 32], _purpose: commonty_accounts_core::policy::Purpose, _now: u64) -> Result<bool, String> {
        // This fixture models only roots; existing accounts are active while
        // the authority is available. Explicit policy cases use PolicyRoots.
        self.roots().map(|_| true)
    }
    fn roots(&self) -> Result<std::collections::BTreeMap<[u8; 32], [u8; 32]>, String> {
        self.0.lock().unwrap().clone().ok_or_else(|| "the users service cannot be read".into())
    }
}

// A box takes a chain only at the root the users log holds for the account
// (docs/design/storage.md, Replacing the recovery key): a history the old key
// made up on its own (its own first link, its own hand-over) is refused even
// by a box that never held the account; the owner's hand-over is taken once
// the log holds the new root; a log that cannot be read takes only an
// extension at the root held that adds no one (a revoke goes through).
#[test]
fn boxes_take_chains_only_at_the_root_the_users_log_holds() {
    let table = Arc::new(std::sync::Mutex::new(Some(std::collections::BTreeMap::new())));
    let gate = Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(FakeRoots(table.clone())), 0));
    let w = World::gated(3, &[], Some(gate));
    let owner = w.keys.owner();
    table.lock().unwrap().as_mut().unwrap().insert(owner, owner);
    let mut a = w.device("laptop");
    a.put("f", &data(60_000, 7)).unwrap();
    a.sync().unwrap();
    // the old key, on its own: a first link of its own and a hand-over to a key of its own
    let thief_root = Keys::generate().unwrap();
    let tk = commonty_storage::keys::FileDeviceKey::from_secret([77; 32]);
    let tm = commonty_storage::account::Member {
        id: 77,
        name: "thief".into(),
        sign: commonty_storage::keys::KeySigner::public(&tk),
        seal: commonty_storage::keys::DeviceKey::seal_public(&tk),
    };
    let any = commonty_storage::keys::GenKeys::from_secret([0; 32], &[6; 32]);
    let mut made_up = commonty_storage::account::Account::new(owner);
    made_up.append(w.keys.signer(), 0, w.keys.recovery_public(), vec![tm], &any, None, &[]).unwrap();
    made_up
        .hand_over(w.keys.signer(), thief_root.signer(), &tk, thief_root.recovery_public(), &any, &any)
        .unwrap();
    assert!(made_up.valid());
    // the owner replaces the key: the log first, then the boxes
    let new = Keys::generate().unwrap();
    table.lock().unwrap().as_mut().unwrap().insert(owner, new.owner());
    a.hand_over(&w.keys, &new, true).unwrap();
    for (i, b) in w.boxes.iter().enumerate() {
        let held = commonty_storage::account::Account::decode(&b.store.get(commonty_storage::account::ACCOUNT).unwrap()).unwrap();
        assert_eq!(held.root(), new.owner());
        // the made-up history, at a box holding the account or not, is refused
        let _ = b;
        let space = Scoped::new(Arc::new(w.remote_as(i, Arc::new(commonty_storage::keys::FileDeviceKey::from_secret([77; 32])))), &owner);
        assert!(space.put(commonty_storage::account::ACCOUNT, &made_up.encode()).is_err());
    }
    // the log unreadable: an extension at the root held (a revoke, say) is
    // still taken; a made-up chain at another root still is not
    *table.lock().unwrap() = None;
    let mut later = a.account().clone();
    let d = later.devices().to_vec();
    later.append(new.signer(), later.gen(), new.recovery_public(), d, &any, None, &[]).unwrap();
    assert!(Scoped::new(Arc::new(w.remote_as(0, a.device_key())), &owner).put(commonty_storage::account::ACCOUNT, &later.encode()).is_ok());
    assert_eq!(w.boxes[0].store.get(commonty_storage::account::ACCOUNT).unwrap(), later.encode());
    // one that adds a device waits for the log
    let mut more = later.clone();
    let mut d = more.devices().to_vec();
    d.push(commonty_storage::account::Member {
        id: 79,
        name: "more".into(),
        sign: commonty_storage::keys::KeySigner::public(&commonty_storage::keys::FileDeviceKey::from_secret([79; 32])),
        seal: commonty_storage::keys::DeviceKey::seal_public(&commonty_storage::keys::FileDeviceKey::from_secret([79; 32])),
    });
    more.append(new.signer(), more.gen(), new.recovery_public(), d, &any, None, &[]).unwrap();
    assert!(Scoped::new(Arc::new(w.remote_as(0, a.device_key())), &owner).put(commonty_storage::account::ACCOUNT, &more.encode()).is_err());
    assert_eq!(w.boxes[0].store.get(commonty_storage::account::ACCOUNT).unwrap(), later.encode());
    let space = Scoped::new(Arc::new(w.remote_as(1, Arc::new(commonty_storage::keys::FileDeviceKey::from_secret([77; 32])))), &owner);
    assert!(space.put(commonty_storage::account::ACCOUNT, &made_up.encode()).is_err());
}

// A box serves the current members of the users log besides its own list
// (docs/design/storage.md, Placement): a member it was never told of stores
// and reads once the log holds them, from a device that knows no box but the
// network; refused before; refused at once when the log says an admin removed
// them; the first member served throughout. No list names the second.
#[test]
fn boxes_serve_the_members_the_users_log_holds_and_no_one_else() {
    let table = Arc::new(std::sync::Mutex::new(Some(std::collections::BTreeMap::new())));
    let gate = Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(FakeRoots(table.clone())), 0));
    let w = World::gated(3, &[], Some(gate.clone()));
    // the World's owner is on the boxes' own list, and a member besides
    table.lock().unwrap().as_mut().unwrap().insert(w.keys.owner(), w.keys.owner());
    let mut a = w.device("a");
    let fa = data(200_000, 41);
    a.put("mine", &fa).unwrap();
    a.sync().unwrap();
    // a new member, on no box's list: refused while the log does not hold them
    let other = Keys::generate().unwrap();
    let mut b = Client::create(&w.dir.path().join("b"), "b", other.clone()).unwrap();
    for (i, bx) in w.boxes.iter().enumerate() {
        let space = Scoped::new(Arc::new(w.remote_as(i, b.access().signer)), &other.owner());
        b.attach(place_id(&bx.key.verifying_key().to_bytes()), &bx.region, &bx.home, &format!("box{i}"), Arc::new(space));
    }
    for bx in &w.boxes {
        assert!(!bx.server.serves(&other.owner()));
    }
    let fb = data(150_000, 42);
    b.put("theirs", &fb).unwrap();
    // (offline first: kept on the device for a later sync)
    let _ = b.sync();
    assert!(w.boxes.iter().all(|bx| !bx.disk.root().join(owner_prefix(&other.owner())).exists()));
    // signed up: the log holds them, and every box serves them
    table.lock().unwrap().as_mut().unwrap().insert(other.owner(), other.owner());
    b.sync().unwrap();
    assert_eq!(b.get("theirs").unwrap(), fb);
    assert!(w.boxes.iter().filter(|bx| bx.disk.root().join(owner_prefix(&other.owner())).join("pieces").exists()).count() >= 2);
    // removed by an admin: the log's root for them is no key, refused at once
    table.lock().unwrap().as_mut().unwrap().insert(other.owner(), [0; 32]);
    // the next read of the log, whatever asks for it (a repair round at least)
    gate.refresh(now() + 1);
    for (i, bx) in w.boxes.iter().enumerate() {
        assert!(!bx.server.serves(&other.owner()));
        let its = Scoped::new(Arc::new(w.remote_as(i, b.device_key())), &other.owner());
        assert!(its.list("stripes/").is_err());
        assert!(its.put("pieces/zz/new", b"more").is_err());
        assert!(w.remote_as(i, b.device_key()).free().is_err());
        assert!(bx.server.serves(&w.keys.owner()));
    }
    // signed again with the same storage name: a removal stays once seen
    for bx in &w.boxes {
        bx.removed.note(&[other.owner()], now()).unwrap();
    }
    table.lock().unwrap().as_mut().unwrap().insert(other.owner(), other.owner());
    for bx in &w.boxes {
        assert!(!bx.server.serves(&other.owner()));
    }
    // the first member as before
    assert_eq!(a.get("mine").unwrap(), fa);
    a.put("later", &data(50_000, 43)).unwrap();
    a.sync().unwrap();
}

// A box with no users log takes the first root's chains only: no hand-over,
// whoever made it, since nothing anchors the new root
#[test]
fn a_box_without_a_users_log_takes_no_hand_over() {
    let w = World::new(3);
    let mut a = w.device("laptop");
    a.put("f", &data(30_000, 8)).unwrap();
    a.sync().unwrap();
    let new = Keys::generate().unwrap();
    assert!(a.hand_over(&w.keys, &new, true).is_err());
    assert_eq!(a.account().root(), w.keys.owner());
    for b in &w.boxes {
        assert!(b.server.signers(&w.keys.owner()).accepts(&w.keys.owner()));
    }
}

struct PolicyRoots {
    policy: Arc<std::sync::Mutex<Option<commonty_accounts_core::policy::Status>>>,
}
impl commonty_storage_net::removed::RootSource for PolicyRoots {
    fn roots(&self) -> Result<std::collections::BTreeMap<[u8; 32], [u8; 32]>, String> {
        Ok(Default::default()) // the fixture's explicit sealed owner remains valid
    }
    fn allows(&self, _storage: &[u8; 32], purpose: commonty_accounts_core::policy::Purpose, now: u64) -> Result<bool, String> {
        self.policy.lock().unwrap().map(|s| commonty_accounts_core::policy::allows(s, purpose, now)).ok_or("policy unavailable".into())
    }
}

#[test]
fn export_policy_denies_new_content_even_via_peer_but_keeps_existing_repairs() {
    use commonty_accounts_core::policy::{Status as PolicyStatus, EXPORT_SECONDS};
    let policy = Arc::new(std::sync::Mutex::new(Some(PolicyStatus::Active)));
    let gate = Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(PolicyRoots { policy: policy.clone() }), 0));
    let w = World::gated(3, &[], Some(gate));
    let mut c = w.device("export");
    c.put("before", &data(180_000, 21)).unwrap(); c.sync().unwrap();
    let stripe = c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let stripe_path = commonty_storage::stripe::stripe_name(&stripe.bundle, stripe.k, stripe.m);
    *policy.lock().unwrap() = Some(PolicyStatus::Export { since: now(), deadline: now() + EXPORT_SECONDS });
    let owner = Scoped::new(Arc::new(w.remote_as(0, c.device_key())), &w.keys.owner());
    assert!(owner.put("new-content", b"new").is_err());
    assert!(owner.delete(&stripe_path).is_err());
    assert!(owner.get(commonty_storage::account::ACCOUNT).is_ok());
    let peer = Scoped::new(Arc::new(w.remote_as(0, Arc::new(w.boxes[1].key.clone()))), &w.keys.owner());
    let existing = owner.get(&stripe_path).unwrap();
    assert!(peer.put(&stripe_path, &existing).is_ok());
    let mut forged = stripe.clone(); forged.bundle = [0xa5; 32]; forged.sign(w.keys.signer());
    let forged_path = commonty_storage::stripe::stripe_name(&forged.bundle, forged.k, forged.m);
    assert!(peer.put(&forged_path, &forged.encode()).is_err());
    *policy.lock().unwrap() = Some(PolicyStatus::Export { since: 1, deadline: now() });
    assert!(owner.get(&stripe_path).is_err());
    assert!(owner.get(commonty_storage::account::ACCOUNT).is_ok());
    // no policy to be had: content is refused, the account's own chain is
    // still kept (sign-in and recovery go on whatever the users Worker does)
    *policy.lock().unwrap() = None;
    assert!(owner.get(&stripe_path).is_err());
    assert!(owner.get(commonty_storage::account::ACCOUNT).is_ok());
}

// A box reached at the address it named for itself (FleetBox addrs) costs
// no relay frame: the relay is only the fallback (docs/internal/cloudflare-budget.md)
#[test]
fn a_box_reached_at_its_own_address_costs_no_relay_frame() {
    use std::io::Read;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let w = World::new(1);
    // a relay that only counts who comes to it
    let relay = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let relay_addr = relay.local_addr().unwrap();
    let frames = Arc::new(AtomicUsize::new(0));
    let counted = frames.clone();
    std::thread::spawn(move || {
        for s in relay.incoming().flatten() {
            counted.fetch_add(1, Ordering::SeqCst);
            let mut s = s;
            let _ = s.read(&mut [0u8; 1024]);
        }
    });
    let b = &w.boxes[0];
    let owner = owner_signer(&w.keys);
    let routes = commonty_storage_net::remote::fleet_routes(
        &b.key.verifying_key().to_bytes(),
        &[format!("http://{}", b.addr)],
        &format!("http://{relay_addr}"),
        &[],
    );
    assert!(matches!(routes.last(), Some(Route::Relay(_))));
    let r = RemoteStore::new(b.key.verifying_key().to_bytes(), Arc::new(owner), routes);
    for i in 0..20 {
        r.put(&o(&format!("index/{i}")), b"hello").unwrap();
        assert_eq!(r.get(&o(&format!("index/{i}"))).unwrap(), b"hello");
    }
    assert_eq!(r.list(&o("index/")).unwrap().len(), 20);
    assert_eq!(frames.load(Ordering::SeqCst), 0);
    assert_eq!(r.route_used(), Some(&Route::Direct(format!("http://{}", b.addr))));
}

// A Cloudflare relay stand-in that counts each frame and answers it as the
// relay would, from the box itself
fn counting_relay(server: Arc<PieceServer>) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let frames = Arc::new(AtomicUsize::new(0));
    let counted = frames.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (server, counted) = (server.clone(), counted.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let mut len = 0;
                    loop {
                        let mut h = String::new();
                        r.read_line(&mut h).unwrap();
                        if h.trim().is_empty() {
                            break;
                        }
                        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap();
                        }
                    }
                    let mut body = vec![0; len];
                    r.read_exact(&mut body).unwrap();
                    counted.fetch_add(1, Ordering::SeqCst);
                    let answer = server.handle(&body);
                    let mut w = &s;
                    write!(w, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", answer.len()).unwrap();
                    w.write_all(&answer).unwrap();
                }
            });
        }
    });
    (url, frames)
}

// The transport (docs/design/transport.md): a device whose box answers on
// it sends the Cloudflare relay not one frame, files of any size; with the
// transport gone, the relay carries the same requests, and a key the box's
// records do not name is refused before a frame
#[test]
fn over_the_transport_cloudflare_carries_no_frame() {
    use commonty_storage_net::link::{roster_of, serve, BoxTrust, Link, ALPN};
    use commonty_transport::iroh::{Config, IrohTransport};
    use commonty_transport::{Path, Roster, Transport};
    use std::sync::atomic::Ordering;
    let w = World::new(1);
    let b = &w.boxes[0];
    let box_key = b.key.verifying_key().to_bytes();
    let (cf, frames) = counting_relay(b.server.clone());
    let local = vec!["127.0.0.1:0".parse().unwrap()];

    // the box: its storage key is its node key; it lets in the owner's devices
    let mut c = Config::new(
        b.key.to_bytes(),
        Arc::new(BoxTrust { boxes: Roster::new(), servers: vec![b.server.clone()] }),
    );
    c.alpns = vec![ALPN.to_vec()];
    c.bind = local.clone();
    let on_box = w.rt.block_on(IrohTransport::bind(c)).unwrap();
    let box_addr = on_box.addr();
    let serving = w.rt.spawn(serve(on_box.clone(), b.server.clone()));

    // the device: its own key (the owner's here), trusting the boxes list
    let owner = owner_signer(&w.keys);
    let device_boxes = Roster::new();
    device_boxes.replace(roster_of(&[("box0".into(), box_key)]));
    let mut c = Config::new(owner.to_bytes(), device_boxes);
    c.bind = local.clone();
    let on_device = w.rt.block_on(IrohTransport::bind(c)).unwrap();
    let link = Link::new(w.rt.handle().clone());
    link.set(on_device.clone());
    let routes = vec![Route::Net(box_addr.clone()), Route::Relay(cf.clone())];
    let r = RemoteStore::new(box_key, Arc::new(owner.clone()), routes).with_link(link.clone());

    let big = data(12 << 20, 9);
    r.put(&o("index/big"), &big).unwrap();
    assert_eq!(r.get(&o("index/big")).unwrap(), big);
    for i in 0..50 {
        r.put(&o(&format!("index/{i}")), b"hello").unwrap();
        assert!(r.exists(&o(&format!("index/{i}"))).unwrap());
    }
    assert_eq!(frames.load(Ordering::SeqCst), 0, "a frame went through Cloudflare");
    assert!(matches!(r.route_used(), Some(Route::Net(_))));
    assert!(matches!(link.path(&commonty_transport::NodeKey(box_key)), Some(Path::Direct(_))));

    // a stranger's key: refused before any frame reaches the box
    let stranger = key(77);
    let mut c = Config::new(stranger.to_bytes(), {
        let r = Roster::new();
        r.replace(roster_of(&[("box0".into(), box_key)]));
        r
    });
    c.bind = local.clone();
    let on_stranger = w.rt.block_on(IrohTransport::bind(c)).unwrap();
    let slink = Link::new(w.rt.handle().clone());
    slink.set(on_stranger);
    let mut req = Request::new(Op::Free, "", 0, 0, box_key, vec![]);
    let frame = req.seal(&stranger, now()).unwrap();
    assert!(slink.exchange(&box_addr, &frame).is_err());

    // the transport gone: the same device goes through the relay
    serving.abort();
    w.rt.block_on(on_box.close());
    r.put(&o("index/after"), b"again").unwrap();
    assert_eq!(r.get(&o("index/after")).unwrap(), b"again");
    assert!(frames.load(Ordering::SeqCst) >= 2);
    assert_eq!(r.route_used(), Some(&Route::Relay(cf)));
}

// A relay on a box (docs/design/transport.md, Relays) serves the fleet's
// boxes and any member's device by its account chain: a key the chain does
// not list, a chain whose owner the users log does not name, and a device a
// newer chain dropped are refused, and the dropped device's connections are
// closed when that newer chain arrives
#[test]
fn a_box_relay_serves_members_devices_by_their_chain_and_drops_revoked_ones() {
    use commonty_storage::client::{finish_join_with, request_join, Access};
    use commonty_storage_net::relay_gate::{token, RelayGate};
    use commonty_transport::{NodeKey, Roster};
    let w = World::new(3);
    let mut laptop = w.device("laptop");
    laptop.put("doc", &data(1000, 9)).unwrap();
    laptop.sync().unwrap();
    let mut laptop = Client::open(&w.dir.path().join("laptop")).unwrap();
    w.attach(&mut laptop);
    laptop.sync().unwrap();
    let rec = commonty_storage::catalog::BoxRec {
        place: place_id(&w.boxes[0].key.verifying_key().to_bytes()),
        path: "net:box0".into(),
        region: w.boxes[0].region.clone(),
        home: w.boxes[0].home.clone(),
        name: "box0".into(),
    };
    let phone_dir = w.dir.path().join("phone");
    let stranger: Arc<dyn PieceStore> = Arc::new(w.remote(0, &key(63)));
    let code = request_join(&phone_dir, "phone", stranger.clone(), &rec).unwrap();
    laptop.approve(&code).unwrap();
    let reopen = |a: Access| Some(Arc::new(w.space(0, a.signer)) as Arc<dyn PieceStore>);
    let (mut phone, _) = finish_join_with(&phone_dir, stranger, &reopen).unwrap();
    w.attach(&mut phone);
    phone.sync().unwrap();
    laptop.sync().unwrap();
    let with_phone = token(&laptop.account().encode());
    let phone_key = NodeKey(phone.device_key().public());
    let laptop_key = NodeKey(laptop.device_key().public());

    let table = Arc::new(std::sync::Mutex::new(Some(std::collections::BTreeMap::new())));
    table.lock().unwrap().as_mut().unwrap().insert(w.keys.owner(), w.keys.owner());
    let members = Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(FakeRoots(table.clone())), 0));
    let boxes = Roster::new();
    boxes.replace(commonty_storage_net::link::roster_of(&[("box1".into(), w.boxes[1].key.verifying_key().to_bytes())]));
    let gate = RelayGate::new(boxes, Some(members));
    let kicked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let k = kicked.clone();
    gate.on_kick(Arc::new(move |key| k.lock().unwrap().push(*key)));

    assert!(gate.admit_device(&phone_key, &with_phone));
    assert!(gate.admit_device(&laptop_key, &with_phone));
    // a key the chain does not list, or no chain at all
    assert!(!gate.admit_device(&NodeKey(key(70).verifying_key().to_bytes()), &with_phone));
    assert!(!gate.admit_device(&phone_key, "not-a-chain"));
    assert!(!gate.admit_device(&phone_key, ""));
    // an owner the users log does not name
    let nobody = Arc::new(commonty_storage_net::removed::RootGate::new(
        Box::new(FakeRoots(Arc::new(std::sync::Mutex::new(Some(Default::default()))))),
        0,
    ));
    let other = RelayGate::new(Roster::new(), Some(nobody));
    assert!(!other.admit_device(&laptop_key, &with_phone));

    // the phone revoked: the newer chain closes its connections and refuses it,
    // the old chain no longer brings it in
    laptop.revoke("phone").unwrap();
    let without = token(&laptop.account().encode());
    assert!(gate.admit_device(&laptop_key, &without));
    assert_eq!(*kicked.lock().unwrap(), vec![phone_key]);
    assert!(!gate.admit_device(&phone_key, &with_phone));
    assert!(!gate.admit_device(&phone_key, &without));
    assert!(gate.admit_device(&laptop_key, &with_phone), "the laptop is in both");
}

// The relay's hold on revocation (relay_gate.rs): a revoked key with two
// connections is closed when one of them already ended; a restarted relay,
// or a relay on a box that holds the newer chain, never takes the older one
// back; and a recheck closes the keys of an owner the users log dropped.
#[test]
fn a_box_relay_keeps_revocations_across_connections_restarts_and_rechecks() {
    use commonty_storage::client::{finish_join_with, request_join, Access};
    use commonty_storage_net::relay_gate::{token, RelayGate};
    use commonty_transport::relay::Admit;
    use commonty_transport::{NodeKey, Roster};
    let w = World::new(3);
    let mut laptop = w.device("laptop");
    laptop.put("doc", &data(1000, 9)).unwrap();
    laptop.sync().unwrap();
    let mut laptop = Client::open(&w.dir.path().join("laptop")).unwrap();
    w.attach(&mut laptop);
    laptop.sync().unwrap();
    let rec = commonty_storage::catalog::BoxRec {
        place: place_id(&w.boxes[0].key.verifying_key().to_bytes()),
        path: "net:box0".into(),
        region: w.boxes[0].region.clone(),
        home: w.boxes[0].home.clone(),
        name: "box0".into(),
    };
    let phone_dir = w.dir.path().join("phone");
    let stranger: Arc<dyn PieceStore> = Arc::new(w.remote(0, &key(63)));
    let code = request_join(&phone_dir, "phone", stranger.clone(), &rec).unwrap();
    laptop.approve(&code).unwrap();
    let reopen = |a: Access| Some(Arc::new(w.space(0, a.signer)) as Arc<dyn PieceStore>);
    let (mut phone, _) = finish_join_with(&phone_dir, stranger, &reopen).unwrap();
    w.attach(&mut phone);
    phone.sync().unwrap();
    laptop.sync().unwrap();
    let with_phone = token(&laptop.account().encode());
    let phone_key = NodeKey(phone.device_key().public());
    let laptop_key = NodeKey(laptop.device_key().public());
    let table = Arc::new(std::sync::Mutex::new(Some(std::collections::BTreeMap::new())));
    table.lock().unwrap().as_mut().unwrap().insert(w.keys.owner(), w.keys.owner());
    let members = Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(FakeRoots(table.clone())), 0));
    let kept = w.dir.path().join("relay-chains");
    let kicked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let gate = RelayGate::kept(Roster::new(), Some(members.clone()), None, Some(kept.clone()));
    let k = kicked.clone();
    gate.on_kick(Arc::new(move |key| k.lock().unwrap().push(*key)));

    // the phone on two connections; one ends
    assert!(gate.admit_device(&phone_key, &with_phone));
    assert!(gate.admit_device(&phone_key, &with_phone));
    gate.left(&phone_key);
    laptop.revoke("phone").unwrap();
    laptop.sync().unwrap();
    let without = token(&laptop.account().encode());
    assert!(gate.admit_device(&laptop_key, &without));
    assert!(kicked.lock().unwrap().contains(&phone_key), "the other connection stayed open");

    // restarted: the kept chain is newer than the one the phone shows
    let again = RelayGate::kept(Roster::new(), Some(members.clone()), None, Some(kept));
    assert!(!again.admit_device(&phone_key, &with_phone));
    // a relay that never saw the newer chain, on a box that holds it
    let on_box = RelayGate::kept(
        Roster::new(),
        Some(members.clone()),
        Some(w.boxes[0].disk.clone() as Arc<dyn PieceStore>),
        None,
    );
    assert!(!on_box.admit_device(&phone_key, &with_phone));
    // and one with neither still takes it: what a revoked device costs is
    // that relay's bandwidth until the newer chain reaches it
    let blind = RelayGate::new(Roster::new(), Some(members.clone()));
    assert!(blind.admit_device(&phone_key, &with_phone));

    // the owner dropped from the users log: the recheck closes the laptop
    assert_eq!(again.recheck(), 0);
    assert!(again.admit_device(&laptop_key, &without));
    let k2 = Arc::new(std::sync::Mutex::new(Vec::new()));
    let k = k2.clone();
    again.on_kick(Arc::new(move |key| k.lock().unwrap().push(*key)));
    table.lock().unwrap().as_mut().unwrap().clear();
    // the log is read at most once a second
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(again.recheck(), 1);
    assert_eq!(*k2.lock().unwrap(), vec![laptop_key]);
    assert!(!again.admit_device(&laptop_key, &without));
    table.lock().unwrap().as_mut().unwrap().insert(w.keys.owner(), w.keys.owner());
    std::thread::sleep(std::time::Duration::from_millis(1100));

    // a kept chain cut short (a crash mid-write, before the rename made it
    // atomic): the account is served no one, and a recheck closes it
    let torn = w.dir.path().join("relay-torn");
    let gate = RelayGate::kept(Roster::new(), Some(members.clone()), None, Some(torn.clone()));
    assert!(gate.admit_device(&laptop_key, &without));
    let kept_file = torn.join(commonty_storage_net::wire::hex(&w.keys.owner()));
    let whole = std::fs::read(&kept_file).unwrap();
    assert!(!torn.join(format!("{}.new", commonty_storage_net::wire::hex(&w.keys.owner()))).exists());
    std::fs::write(&kept_file, &whole[..whole.len() / 2]).unwrap();
    assert_eq!(gate.recheck(), 1);
    assert!(!gate.admit_device(&laptop_key, &without));
    let restarted = RelayGate::kept(Roster::new(), Some(members), None, Some(torn));
    assert!(!restarted.admit_device(&laptop_key, &without));
}

// A locked phone reaches its box through a relay too: its add key is served
// by the grant one of its account's devices signed, and by nothing else; and
// it is closed with a later grant, the device, the member and the grant's end
#[test]
fn a_box_relay_serves_an_add_key_by_its_grant_and_drops_it_with_the_grant() {
    use commonty_storage::adder::{Grant, GOOD_FOR};
    use commonty_storage::client::{finish_join_with, request_join, Access};
    use commonty_storage_net::relay_gate::{adder_token, token, RelayGate};
    use commonty_transport::relay::Admit;
    use commonty_transport::{NodeKey, Roster};
    let w = World::new(3);
    let mut laptop = w.device("laptop");
    laptop.put("doc", &data(1000, 9)).unwrap();
    laptop.sync().unwrap();
    let mut laptop = Client::open(&w.dir.path().join("laptop")).unwrap();
    w.attach(&mut laptop);
    laptop.sync().unwrap();
    let rec = commonty_storage::catalog::BoxRec {
        place: place_id(&w.boxes[0].key.verifying_key().to_bytes()),
        path: "net:box0".into(),
        region: w.boxes[0].region.clone(),
        home: w.boxes[0].home.clone(),
        name: "box0".into(),
    };
    let phone_dir = w.dir.path().join("phone");
    let stranger: Arc<dyn PieceStore> = Arc::new(w.remote(0, &key(63)));
    let code = request_join(&phone_dir, "phone", stranger.clone(), &rec).unwrap();
    laptop.approve(&code).unwrap();
    let reopen = |a: Access| Some(Arc::new(w.space(0, a.signer)) as Arc<dyn PieceStore>);
    let (mut phone, _) = finish_join_with(&phone_dir, stranger, &reopen).unwrap();
    w.attach(&mut phone);
    phone.sync().unwrap();
    laptop.sync().unwrap();
    let chain = laptop.account().encode();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let gen = laptop.account().gen();
    let grant = |adder: u8, number: u64, ends: u64| {
        let g = Grant {
            owner: w.keys.owner(),
            device: phone.device_key().public(),
            adder: key(adder).verifying_key().to_bytes(),
            gen,
            number,
            ends,
            bytes: 1 << 20,
            parts: 10,
            half: 1 << 20,
        };
        g.sign(phone.device_key().as_ref()).unwrap()
    };
    let node = |n: u8| NodeKey(key(n).verifying_key().to_bytes());

    let table = Arc::new(std::sync::Mutex::new(Some(std::collections::BTreeMap::new())));
    table.lock().unwrap().as_mut().unwrap().insert(w.keys.owner(), w.keys.owner());
    let members = Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(FakeRoots(table.clone())), 0));
    let kicked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let gated = |store: Option<Arc<dyn PieceStore>>| {
        let gate = RelayGate::kept(Roster::new(), Some(members.clone()), store, None);
        let k = kicked.clone();
        gate.on_kick(Arc::new(move |key| k.lock().unwrap().push(*key)));
        gate
    };
    let closed = || std::mem::take(&mut *kicked.lock().unwrap());
    let gate = gated(None);

    let first = grant(80, 1, now + 3600);
    assert!(gate.admit_adder(&node(80), &adder_token(&chain, &first)));
    // the chain alone says nothing of an add key, nor a grant of another key
    assert!(!gate.admit_device(&node(80), &token(&chain)));
    assert!(!gate.admit_adder(&node(81), &adder_token(&chain, &first)));
    // a grant changed by one bit, run out, or for longer than any runs
    let mut bent = first.clone();
    *bent.last_mut().unwrap() ^= 1;
    assert!(!gate.admit_adder(&node(80), &adder_token(&chain, &bent)));
    assert!(!gate.admit_adder(&node(82), &adder_token(&chain, &grant(82, 9, now - 1))));
    assert!(!gate.admit_adder(&node(82), &adder_token(&chain, &grant(82, 9, now + 2 * GOOD_FOR))));
    for odd in ["adder.", "adder..", "adder.x.y"] {
        assert!(!gate.admit_adder(&node(80), odd));
    }
    // none of those refused ones counted as a later grant
    assert_eq!(gate.sweep(), 0);

    // the device's later grant closes the key of the one before
    assert!(gate.admit_adder(&node(83), &adder_token(&chain, &grant(83, 2, now + 3600))));
    assert_eq!(closed(), vec![node(80)]);
    gate.left(&node(80));
    assert!(!gate.admit_adder(&node(80), &adder_token(&chain, &first)));

    // a relay that saw neither, on a box that holds the later one
    let on_box = gated(Some(w.boxes[0].disk.clone() as Arc<dyn PieceStore>));
    let name = |n: u8| format!("adders/{}", commonty_storage_net::wire::hex(&node(n).0));
    let space = Scoped::new(w.boxes[0].disk.clone() as Arc<dyn PieceStore>, &w.keys.owner());
    assert!(on_box.admit_adder(&node(80), &adder_token(&chain, &first)));
    space.put(&name(83), &grant(83, 2, now + 3600)).unwrap();
    assert_eq!(on_box.recheck(), 1);
    assert_eq!(closed(), vec![node(80)]);
    assert!(!on_box.admit_adder(&node(80), &adder_token(&chain, &first)));

    // closed at its end, with no event but the pass
    let short = gated(None);
    let soon = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 3;
    assert!(short.admit_adder(&node(84), &adder_token(&chain, &grant(84, 1, soon))));
    assert_eq!(short.sweep(), 0);
    std::thread::sleep(std::time::Duration::from_millis(3100));
    assert_eq!(short.sweep(), 1);
    assert_eq!(closed(), vec![node(84)]);

    // the phone revoked: its add key goes with it
    laptop.revoke("phone").unwrap();
    let without = laptop.account().encode();
    let laptop_key = NodeKey(laptop.device_key().public());
    assert!(gate.admit_device(&laptop_key, &token(&without)));
    assert_eq!(closed(), vec![node(83)]);
    for c in [&chain, &without] {
        assert!(!gate.admit_adder(&node(83), &adder_token(c, &grant(83, 2, now + 3600))));
    }

    // the owner off the users log
    let last = gated(None);
    assert!(last.admit_adder(&node(83), &adder_token(&chain, &grant(83, 2, now + 3600))));
    table.lock().unwrap().as_mut().unwrap().clear();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(last.recheck(), 1);
    assert_eq!(closed(), vec![node(83)]);
}

// A box the boxes list drops (removed, banned) loses its relay session at
// the next check, which runs after each refresh of the list
#[test]
fn a_box_dropped_from_the_list_loses_its_relay_session() {
    use commonty_storage_net::relay_gate::RelayGate;
    use commonty_transport::relay::Admit;
    use commonty_transport::{NodeKey, Roster};
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let (a, b) = (NodeKey(key(21).verifying_key().to_bytes()), NodeKey(key(22).verifying_key().to_bytes()));
    let boxes = Roster::new();
    boxes.replace(commonty_storage_net::link::roster_of(&[("a".into(), a.0), ("b".into(), b.0)]));
    let gate = RelayGate::new(boxes.clone(), None);
    assert!(rt.block_on(gate.admit(&a, None)));
    assert!(rt.block_on(gate.admit(&b, None)));
    assert_eq!(gate.recheck(), 0);
    boxes.replace(commonty_storage_net::link::roster_of(&[("b".into(), b.0)]));
    // before the relay can close anything: the kick waits for it
    assert_eq!(gate.sweep(), 1);
    let kicked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let k = kicked.clone();
    gate.on_kick(Arc::new(move |key| k.lock().unwrap().push(*key)));
    assert_eq!(*kicked.lock().unwrap(), vec![a]);
    // still connected (the relay has not said it ended): closed again
    assert_eq!(gate.recheck(), 1);
    assert_eq!(*kicked.lock().unwrap(), vec![a, a]);
    gate.left(&a);
    assert_eq!(gate.sweep(), 0);
    assert!(!rt.block_on(gate.admit(&a, None)));
    // a key never on the list is not let in without a chain
    assert!(!rt.block_on(gate.admit(&NodeKey(key(23).verifying_key().to_bytes()), None)));
}

// A device away from home reaches its box only through a box's relay (no
// direct path at all), showing its account chain; Cloudflare carries no
// frame. Without the chain the relay does not serve it.
#[test]
fn a_device_reaches_a_box_through_a_box_relay_with_its_chain() {
    use commonty_storage_net::link::{roster_of, serve, BoxTrust, Link, ALPN};
    use commonty_storage_net::relay_gate::{token, RelayGate};
    use commonty_transport::iroh::{Config, IrohTransport};
    use commonty_transport::relay::Relay;
    use commonty_transport::{NodeAddr, NodeKey, Path, Roster};
    use std::sync::atomic::Ordering;
    let w = World::new(1);
    let mut laptop = w.device("laptop");
    laptop.put("doc", &data(1000, 9)).unwrap();
    laptop.sync().unwrap();
    let mut laptop = Client::open(&w.dir.path().join("laptop")).unwrap();
    w.attach(&mut laptop);
    laptop.sync().unwrap();
    let chain = token(&laptop.account().encode());
    let b = &w.boxes[0];
    let box_key = b.key.verifying_key().to_bytes();
    let (cf, frames) = counting_relay(b.server.clone());

    let table = Arc::new(std::sync::Mutex::new(Some(std::collections::BTreeMap::new())));
    table.lock().unwrap().as_mut().unwrap().insert(w.keys.owner(), w.keys.owner());
    let members = Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(FakeRoots(table)), 0));
    let boxes = Roster::new();
    boxes.replace(roster_of(&[("box0".into(), box_key)]));
    let gate = RelayGate::new(boxes.clone(), Some(members));
    let (certs, tls) = iroh_relay::server::testing::self_signed_tls_certs_and_config();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let _relay = w
        .rt
        .block_on(Relay::spawn_tls(listener, tls, None, &url, gate, 0))
        .unwrap();
    let cert = certs[0].to_vec();
    let config = |secret: [u8; 32], trust: Arc<dyn commonty_transport::Trust>, token: Option<String>| {
        let mut c = Config::new(secret, trust);
        c.relays = vec![url.clone()];
        c.relay_roots = vec![cert.clone()];
        c.relay_only = true;
        c.relay_token = token;
        c
    };

    // the box, on the relay only
    let mut c = config(b.key.to_bytes(), Arc::new(BoxTrust { boxes: Roster::new(), servers: vec![b.server.clone()] }), None);
    c.alpns = vec![ALPN.to_vec()];
    let on_box = w.rt.block_on(IrohTransport::bind(c)).unwrap();
    assert!(w.rt.block_on(on_box.online(std::time::Duration::from_secs(30))));
    w.rt.spawn(serve(on_box.clone(), b.server.clone()));

    // the laptop, its device key its node key, its chain its token
    let file: [u8; 32] = std::fs::read(w.dir.path().join("laptop").join("device-key")).unwrap().try_into().unwrap();
    let secret = commonty_storage::keys::FileDeviceKey::from_secret(file).signing_key().to_bytes();
    assert_eq!(
        ed25519_dalek::SigningKey::from_bytes(&secret).verifying_key().to_bytes(),
        laptop.device_key().public()
    );
    let on_laptop = w.rt.block_on(IrohTransport::bind(config(secret, boxes.clone(), Some(chain)))).unwrap();
    assert!(w.rt.block_on(on_laptop.online(std::time::Duration::from_secs(30))));
    let link = Link::new(w.rt.handle().clone());
    link.set(on_laptop.clone());
    let to = NodeAddr { key: NodeKey(box_key), direct: vec![], relays: vec![url.clone()] };
    let r = RemoteStore::new(box_key, laptop.access().signer, vec![Route::Net(to.clone()), Route::Relay(cf)])
        .with_link(link.clone());
    let space = Scoped::new(Arc::new(r), &w.keys.owner());
    space.put("index/through", &data(3 << 20, 4)).unwrap();
    assert_eq!(space.get("index/through").unwrap(), data(3 << 20, 4));
    assert_eq!(frames.load(Ordering::SeqCst), 0, "a frame went through Cloudflare");
    assert!(matches!(link.path(&NodeKey(box_key)), Some(Path::Relayed(_))));

    // no chain: the relay does not serve it, so it never reaches the box
    let bare = w.rt.block_on(IrohTransport::bind(config(key(71).to_bytes(), boxes, None))).unwrap();
    assert!(!w.rt.block_on(bare.online(std::time::Duration::from_secs(5))));
}

// A guest (docs/design/games.md, Guests) is served by a box's relay on the
// pass its invite made: its inviter's chain, the invite one of the
// inviter's devices signed, and the link key's word for the guest's own key.
// One key per invite; only while the guests ledger grants the pass's thing
// to the key (a gate with no ledger serves no guest); refused when run out,
// signed by a device the chain does not list, or made for another key; and
// closed when the inviter leaves the users log or the ledger takes the
// guest off.
#[test]
fn a_box_relay_serves_a_guest_by_its_pass_while_its_inviter_is_a_member() {
    use commonty_storage_net::relay_gate::{invite_message, GuestPass, RelayGate};
    use commonty_transport::{NodeKey, Roster};
    let w = World::new(1);
    let mut laptop = w.device("laptop");
    laptop.put("doc", &data(1000, 9)).unwrap();
    laptop.sync().unwrap();
    let mut laptop = Client::open(&w.dir.path().join("laptop")).unwrap();
    w.attach(&mut laptop);
    laptop.sync().unwrap();
    let chain = laptop.account().encode();
    let device = laptop.device_key();
    let link_secret = [81u8; 32];
    let link = commonty_accounts_guests::link_key(&link_secret).verifying_key().to_bytes();
    let host = w.boxes[0].key.verifying_key().to_bytes();
    let thing = "games:valheim-1";
    let pass_for = |thing: &str, until: u64, signer: &dyn KeySigner, guest: &SigningKey| {
        GuestPass {
            inviter: chain.clone(),
            thing: thing.into(),
            link,
            host,
            until,
            device: signer.public(),
            sig: signer.sign(invite_message(thing, &link, &host, until).as_bytes()),
            proof: commonty_accounts_guests::prove(&link_secret, &guest.verifying_key().to_bytes()),
        }
        .token()
    };
    let pass = |until: u64, signer: &dyn KeySigner, guest: &SigningKey| pass_for(thing, until, signer, guest);
    let (guest, other) = (key(80), key(82));
    let (gk, ok) = (NodeKey(guest.verifying_key().to_bytes()), NodeKey(other.verifying_key().to_bytes()));
    // the guests ledger's word: these keys reach this thing while it holds
    struct Ledger(Arc<std::sync::Mutex<bool>>, Vec<[u8; 32]>, &'static str);
    impl commonty_storage_net::relay_gate::GuestLedger for Ledger {
        fn reaches(&self, guest: &[u8; 32], thing: &str) -> Option<bool> {
            Some(*self.0.lock().unwrap() && self.1.contains(guest) && thing == self.2)
        }
    }
    let table = Arc::new(std::sync::Mutex::new(Some(std::collections::BTreeMap::new())));
    table.lock().unwrap().as_mut().unwrap().insert(w.keys.owner(), w.keys.owner());
    let members = || Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(FakeRoots(table.clone())), 0));
    let good = pass(now() + 3600, device.as_ref(), &guest);
    // no ledger, no guests: a pass alone is not enough
    assert!(!RelayGate::new(Roster::new(), Some(members())).admit_guest(&gk, &good));
    let always = Arc::new(std::sync::Mutex::new(true));
    let gate = RelayGate::new(Roster::new(), Some(members())).with_guests(Arc::new(Ledger(always, vec![gk.0, ok.0], thing)));
    let kicked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let k = kicked.clone();
    gate.on_kick(Arc::new(move |key| k.lock().unwrap().push(*key)));

    assert_eq!(GuestPass::parse(&good).unwrap().token(), good);
    assert!(gate.admit_guest(&gk, &good));
    // a thing the ledger grants the guest not, though the pass names it
    assert!(!gate.admit_guest(&gk, &pass_for("games:other-1", now() + 3600, device.as_ref(), &guest)));
    // the same pass from another key: the link key vouched for the guest's
    assert!(!gate.admit_guest(&ok, &good));
    // the invite's link taken by another key: one key per invite
    assert!(!gate.admit_guest(&ok, &pass(now() + 3600, device.as_ref(), &other)));
    // run out, or too far ahead, or signed by a key the chain does not list
    assert!(!gate.admit_guest(&gk, &pass(now() - 1, device.as_ref(), &guest)));
    assert!(!gate.admit_guest(&gk, &pass(now() + 365 * 86400, device.as_ref(), &guest)));
    let stranger = key(83);
    let signer: Arc<dyn KeySigner> = Arc::new(stranger);
    assert!(!gate.admit_guest(&gk, &pass(now() + 3600, signer.as_ref(), &guest)));
    // a guest token is no chain, and a chain no guest pass
    assert!(!gate.admit_device(&gk, &good));
    assert!(!gate.admit_guest(&gk, &commonty_storage_net::relay_gate::token(&chain)));

    // a pass lives a day at most
    assert!(!gate.admit_guest(&gk, &pass(now() + 25 * 3600, device.as_ref(), &guest)));

    // a guest the ledger takes off is refused and swept out at once, pass
    // or no pass
    let holds = Arc::new(std::sync::Mutex::new(true));
    let led = RelayGate::new(Roster::new(), Some(members())).with_guests(Arc::new(Ledger(holds.clone(), vec![gk.0], thing)));
    let kicked2 = Arc::new(std::sync::Mutex::new(Vec::new()));
    let k2 = kicked2.clone();
    led.on_kick(Arc::new(move |key| k2.lock().unwrap().push(*key)));
    assert!(led.admit_guest(&gk, &good));
    *holds.lock().unwrap() = false;
    assert_eq!(led.sweep(), 1);
    assert_eq!(*kicked2.lock().unwrap(), vec![gk]);
    assert!(!led.admit_guest(&gk, &good));

    // the inviter leaves the users log: the recheck closes the guest
    table.lock().unwrap().as_mut().unwrap().clear();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(gate.recheck(), 1);
    assert_eq!(*kicked.lock().unwrap(), vec![gk]);
    assert!(!gate.admit_guest(&gk, &good));
}

// Which boxes are relays (relay_check): a box offers its relay, a box of
// another home probes it from outside (its TLS by the pin, admitted as a
// box, then address discovery) and tells it so over the transport; the
// candidate takes that word only from another home and only for what it
// offers now. A box of its own home, or a key the relay does not serve,
// passes nothing.
#[test]
fn a_relay_passes_only_when_a_box_of_another_home_reaches_it() {
    use commonty_storage_net::link::roster_of;
    use commonty_storage_net::relay_check::{answer, check_others, RelayRole, RelaySet, CHECK_ALPN};
    use commonty_storage_net::relay_gate::RelayGate;
    use commonty_transport::iroh::{Config, IrohTransport};
    use commonty_transport::relay::{probe, Relay, RelayCert};
    use commonty_transport::{NodeKey, RelaySpec, Roster, Transport};
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let (cand, far, near) = (key(91), key(92), key(93));
    let pk = |k: &SigningKey| NodeKey(k.verifying_key().to_bytes());
    let boxes = Roster::new();
    boxes.replace(roster_of(&[("cand".into(), pk(&cand).0), ("far".into(), pk(&far).0), ("near".into(), pk(&near).0)]));
    let homes: Vec<(NodeKey, &str)> = vec![(pk(&cand), "home-a"), (pk(&near), "home-a"), (pk(&far), "home-b")];
    let cert = RelayCert::make().unwrap();
    let role = RelayRole::new(
        pk(&cand),
        cert.clone(),
        3600,
        Box::new(move |k: &NodeKey| homes.iter().find(|(h, _)| h == k).map(|(_, n)| n.to_string())),
    );
    // its sockets bound once and kept: a port taken, freed and bound again
    // could be another test's by then (its address discovery never answered)
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let tcp = listener.local_addr().unwrap();
    let url = RelaySpec::new(tcp, 0, cert.pin()).url;
    let gate = RelayGate::new(boxes.clone(), None);
    let relay = rt
        .block_on(Relay::spawn_public_on(listener, SocketAddr::from(([127, 0, 0, 1], 0)), &cert, std::slice::from_ref(&url), gate, 0))
        .unwrap();
    let spec = RelaySpec::new(tcp, relay.quic_addr().unwrap().port(), cert.pin());
    assert_eq!(spec.url, url);
    assert!(role.offer(Some(spec.clone())));
    // Server::spawn binds sockets but its accept/authentication tasks start
    // asynchronously. Establish authenticated readiness before asking iroh's
    // discovery/backoff state machine to choose this newly created relay.
    rt.block_on(probe(&spec, cand.to_bytes())).expect("candidate relay authenticated listener ready");
    let node = |k: &SigningKey| {
        let mut c = Config::new(k.to_bytes(), boxes.clone());
        c.alpns = vec![CHECK_ALPN.to_vec()];
        c.relay_only = true;
        rt.block_on(IrohTransport::bind(c)).unwrap()
    };
    // the candidate on its own relay, answering checks
    let on_cand = node(&cand);
    rt.block_on(on_cand.set_pinned(std::slice::from_ref(&spec))).unwrap();
    assert!(rt.block_on(on_cand.online(std::time::Duration::from_secs(20))));
    let (t, r) = (on_cand.clone(), role.clone());
    rt.spawn(async move {
        while let Some(c) = t.accept().await {
            tokio::spawn(answer(c, r.clone()));
        }
    });
    let others = vec![(pk(&cand), Some("home-a".to_string()), spec.clone())];

    // a box of the same home checks nothing
    let on_near = node(&near);
    let set = RelaySet::default();
    assert!(rt.block_on(check_others(on_near, &set, near.to_bytes(), Some("home-a".into()), others.clone())).is_empty());
    assert_eq!(role.record(now()), Some((spec.clone(), false)));
    // a key the relay does not serve cannot even probe it
    assert!(rt.block_on(probe(&spec, key(94).to_bytes())).is_err());
    // under another pin, nothing answers
    let mut wrong = spec.clone();
    wrong.pin[0] ^= 1;
    assert!(rt.block_on(probe(&wrong, far.to_bytes())).is_err());

    // a box of another home reaches it and says so: the relay passes
    let on_far = node(&far);
    let passed = rt.block_on(check_others(on_far.clone(), &set, far.to_bytes(), Some("home-b".into()), others));
    assert_eq!(passed, vec![spec.clone()]);
    for _ in 0..100 {
        if role.record(now()).is_some_and(|(_, ok)| ok) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(role.record(now()), Some((spec.clone(), true)));
    // and the checker goes through it from then on
    assert!(rt.block_on(on_far.pinned()).contains(&spec));
}

// A box converts a video for its owner's device (docs/design/movies.md,
// Playing): the order checked (this box, now, once, signed by a device of
// the owner it names), the video read by range from the owner's stripes
// with the chunks' own keys, handed to the converter's socket, and what the
// converter makes passed back.
#[cfg(unix)]
#[test]
fn a_box_converts_its_owners_video_from_the_stripes() {
    use commonty_storage_convert::{self as order, Kind, Order, Start};
    use commonty_storage_net::convert::{Convert, Stores};
    let w = World::new(3);
    let mut c = w.device("phone");
    let body = data(3_000_000, 21);
    let mut stored = vec![7u8; 64];
    stored.extend_from_slice(&body);
    c.put("movies/o/film", &stored).unwrap();
    c.sync().unwrap();
    let file = commonty_storage::shared::encode(&c.keyed_file("movies/o/film").unwrap());
    let sock_dir = TempDir::new().unwrap();
    let sock = sock_dir.path().join("convert.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let want = body.clone();
    // the converter: asks two ranges, checks them, makes one piece
    let converter = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        let mut r = std::io::BufReader::new(s.try_clone().unwrap());
        let mut w = s;
        let Some((Kind::Start, b)) = order::read_frame(&mut r).unwrap() else { panic!("start first") };
        let start = Start::decode(&b).unwrap();
        assert_eq!((start.container.as_str(), start.total, start.height), ("mkv", want.len() as u64, 720));
        for (id, at, len) in [(1u32, 0u64, 1000u64), (2, 2_999_000, 5000)] {
            order::write_frame(&mut w, Kind::Range, &order::range_body(id, at, len)).unwrap();
            let Some((Kind::Bytes, b)) = order::read_frame(&mut r).unwrap() else { panic!("bytes") };
            let (got, bytes) = order::split_id(&b).unwrap();
            let end = (at + len).min(want.len() as u64) as usize;
            assert_eq!((got, bytes), (id, &want[at as usize..end]));
        }
        order::write_frame(&mut w, Kind::Piece, b"converted").unwrap();
        order::write_frame(&mut w, Kind::End, b"").unwrap();
    });
    let fleet = w.fleet(0);
    let stores: Stores = Arc::new(move |_owner: &[u8; 32]| {
        fleet.places.iter().zip(&fleet.stores).filter_map(|(p, s)| s.clone().map(|s| (p.id, s))).collect()
    });
    let me = w.boxes[0].key.verifying_key().to_bytes();
    let conv = Convert::new(me, sock.clone(), vec![w.boxes[0].server.clone()], stores);
    let dk = c.device_key();
    let order = |nonce: u8, to: [u8; 32], at: u64, container: &str| Order {
        to, owner: c.owner(), device: dk.public(), at, nonce: [nonce; 16], container: container.into(),
        from_ms: 0, height: 720, kbps: 2500, copy: 0, burn: 255, skip: 64, total: body.len() as u64, file: file.clone(),
    };
    let signed = |o: &Order| o.encode(&dk.sign(&o.signed_bytes()));
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let wire = signed(&order(1, me, now(), "mkv"));
    let (c2, w2) = (conv.clone(), wire.clone());
    let work = std::thread::spawn(move || c2.serve_order(&w2, now(), &tx));
    assert_eq!(rx.blocking_recv(), Some((Kind::Piece, b"converted".to_vec())));
    assert_eq!(rx.blocking_recv(), Some((Kind::End, vec![])));
    work.join().unwrap().unwrap();
    converter.join().unwrap();
    // refused: taken once, another box's, not of now, not a video, a longer
    // video than its file, another device's signature, a stranger's device
    let t = now();
    assert!(conv.check(&wire, t).unwrap_err().contains("already"));
    assert!(conv.check(&signed(&order(2, [9; 32], t, "mkv")), t).unwrap_err().contains("another box"));
    assert!(conv.check(&signed(&order(3, me, t - 1000, "mkv")), t).unwrap_err().contains("not of now"));
    assert!(conv.check(&signed(&order(4, me, t, "m3u8")), t).unwrap_err().contains("container"));
    let mut forged = signed(&order(5, me, t, "mkv"));
    let n = forged.len();
    forged[n - 1] ^= 1;
    assert!(conv.check(&forged, t).unwrap_err().contains("did not sign"));
    let stranger = key(77);
    let mut o = order(6, me, t, "mkv");
    o.device = stranger.verifying_key().to_bytes();
    let wire = o.encode(&ed25519_dalek::Signer::sign(&stranger, &o.signed_bytes()).to_bytes());
    assert!(conv.check(&wire, t).unwrap_err().contains("not a device of that owner"));
    let (tx, _rx) = tokio::sync::mpsc::channel(8);
    let mut long = order(7, me, t, "mkv");
    long.total += 1;
    assert!(conv.serve_order(&signed(&long), t, &tx).unwrap_err().contains("longer"));
}

// A conversion's ranges come back to the same chunks (ffmpeg's probe reads
// the head twice, and each range is answered in parts): each chunk is read
// from the stripes and opened once, and a range again costs no read
#[cfg(unix)]
#[test]
fn a_box_opens_each_chunk_of_a_conversion_once() {
    use commonty_storage_convert::{self as order, Kind, Order};
    use commonty_storage_net::convert::{Convert, Stores};
    use std::sync::atomic::{AtomicU64, Ordering as O};
    struct Counted(Arc<dyn PieceStore>, Arc<AtomicU64>);
    impl PieceStore for Counted {
        fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.put(n, b) }
        fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.1.fetch_add(1, O::SeqCst); self.0.get(n) }
        fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.1.fetch_add(1, O::SeqCst); self.0.get_range(n, o, l) }
        fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
        fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
        fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
        fn free(&self) -> std::io::Result<u64> { self.0.free() }
        fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
            commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
        }
        fn space(&self) -> std::io::Result<(u64, u64)> {
            self.free().map(|f| (f, 0))
        }
        fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
            Ok(vec![])
        }
        fn takes_checkpoints(&self) -> std::io::Result<bool> {
            Ok(true)
        }
        commonty_storage::no_retention!();
    }
    let w = World::new(3);
    let mut c = w.device("phone");
    let body = data(3_000_000, 22);
    c.put("movies/o/film", &body).unwrap();
    c.sync().unwrap();
    let file = commonty_storage::shared::encode(&c.keyed_file("movies/o/film").unwrap());
    let sock_dir = TempDir::new().unwrap();
    let sock = sock_dir.path().join("convert.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let reads = Arc::new(AtomicU64::new(0));
    let (want, r2) = (body.clone(), reads.clone());
    // the converter: a range, then it again and inside it, each checked;
    // the store reads after the first are counted
    let converter = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        let mut r = std::io::BufReader::new(s.try_clone().unwrap());
        let mut w = s;
        let Some((Kind::Start, _)) = order::read_frame(&mut r).unwrap() else { panic!("start first") };
        let mut after_first = 0;
        for (id, at, len) in [(1u32, 0u64, 1000u64), (2, 0, 1000), (3, 500, 300), (4, 10, 900)] {
            order::write_frame(&mut w, Kind::Range, &order::range_body(id, at, len)).unwrap();
            let Some((Kind::Bytes, b)) = order::read_frame(&mut r).unwrap() else { panic!("bytes") };
            let (got, bytes) = order::split_id(&b).unwrap();
            assert_eq!((got, bytes), (id, &want[at as usize..(at + len) as usize]));
            if id == 1 { after_first = r2.load(O::SeqCst); }
        }
        let again = r2.load(O::SeqCst) - after_first;
        order::write_frame(&mut w, Kind::End, b"").unwrap();
        (after_first, again)
    });
    let fleet = w.fleet(0);
    let r3 = reads.clone();
    let stores: Stores = Arc::new(move |_owner: &[u8; 32]| {
        fleet.places.iter().zip(&fleet.stores).filter_map(|(p, s)| s.clone().map(|s| (p.id, Arc::new(Counted(s, r3.clone())) as Arc<dyn PieceStore>))).collect()
    });
    let me = w.boxes[0].key.verifying_key().to_bytes();
    let conv = Convert::new(me, sock.clone(), vec![w.boxes[0].server.clone()], stores);
    let dk = c.device_key();
    let o = Order { to: me, owner: c.owner(), device: dk.public(), at: now(), nonce: [1; 16], container: "mkv".into(),
        from_ms: 0, height: 720, kbps: 2500, copy: 0, burn: 255, skip: 0, total: body.len() as u64, file };
    let wire = o.encode(&dk.sign(&o.signed_bytes()));
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let work = std::thread::spawn(move || conv.serve_order(&wire, now(), &tx));
    assert_eq!(rx.blocking_recv(), Some((Kind::End, vec![])));
    work.join().unwrap().unwrap();
    let (first, again) = converter.join().unwrap();
    assert!(first > 0, "the first range read the stripes");
    assert_eq!(again, 0, "a range again, or inside one, read the stripes again");
}

// A device that is no owner's opens many streams at once, each an order's
// head naming itself, then a large body: the box takes at most a few at
// once, checks each head before reading on, answers none of them and reads
// none of the bodies. A head naming another device than the connection's is
// refused the same way.
#[cfg(unix)]
#[test]
fn a_strangers_orders_are_refused_before_their_bodies_are_read() {
    use commonty_storage_convert::{self as order, Order};
    use commonty_storage_net::convert::{Convert, Stores};
    use commonty_transport::{Kind, NodeKey, Peer, Roster, Transport};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let w = World::new(1);
    let me = w.boxes[0].key.verifying_key().to_bytes();
    let stores: Stores = Arc::new(|_: &[u8; 32]| std::collections::HashMap::new());
    let conv = Convert::new(me, w.dir.path().join("none.sock"), vec![w.boxes[0].server.clone()], stores);
    let stranger = key(88).verifying_key().to_bytes();
    let roster = Roster::new();
    roster.set(NodeKey(stranger), Peer { kind: Kind::Device, name: "stranger".into(), owner: String::new() });
    roster.set(NodeKey(me), Peer { kind: Kind::Box, name: "box0".into(), owner: String::new() });
    let hub = commonty_transport::mem::Hub::new();
    let on_box = hub.node(NodeKey(me), roster.clone(), vec![order::ALPN.to_vec()]);
    let device = hub.node(NodeKey(stranger), roster, vec![]);
    let head = |device: [u8; 32]| {
        let o = Order { to: me, owner: w.keys.owner(), device, at: now(), nonce: [1; 16], container: "mkv".into(),
            from_ms: 0, height: 720, kbps: 2000, copy: 0, burn: 255, skip: 0, total: 1, file: vec![] };
        o.signed_bytes()[..order::HEAD].to_vec()
    };
    let (mine, other) = (head(stranger), head(key(89).verifying_key().to_bytes()));
    w.rt.block_on(async move {
        let t = on_box.clone();
        tokio::spawn(async move {
            while let Some(conn) = t.accept().await {
                tokio::spawn(conv.clone().answer(conn));
            }
        });
        let conn = device.dial(&commonty_transport::NodeAddr::new(NodeKey(me)), order::ALPN).await.unwrap();
        let started = std::time::Instant::now();
        let mut tasks = Vec::new();
        for i in 0..64 {
            let conn = conn.clone();
            let head = if i % 2 == 0 { mine.clone() } else { other.clone() };
            tasks.push(tokio::spawn(async move {
                let Ok(mut s) = conn.open().await else { return (0u64, 0usize) };
                let _ = s.send.write_all(&head).await;
                // a body far past what the pipe holds: it goes only if read
                let body = vec![0u8; 4 << 20];
                let sent = tokio::time::timeout(std::time::Duration::from_secs(3), s.send.write_all(&body)).await;
                let sent = if matches!(sent, Ok(Ok(()))) { body.len() as u64 } else { 0 };
                let mut answer = Vec::new();
                let _ = tokio::time::timeout(std::time::Duration::from_secs(3), s.recv.read_to_end(&mut answer)).await;
                (sent, answer.len())
            }));
        }
        for t in tasks {
            let (sent, answered) = t.await.unwrap();
            assert_eq!(answered, 0, "a stranger's order is answered with nothing");
            assert_eq!(sent, 0, "a stranger's body was read");
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(30));
    });
}

// Boxes are data: a box's settings name no peers, and its repair and its
// piece server know the others from the Worker's signed list alone. Every
// box sees all of a stripe's pieces (none stuck), a lost piece is rebuilt,
// and a box the list drops is out of the fleet and refused as a peer
#[test]
fn boxes_with_no_peers_set_repair_each_other_through_the_signed_list() {
    let (w, listed) = World::listed(3);
    let mut c = w.device("laptop");
    c.put("photo.jpg", &data(3_000_000, 7)).unwrap();
    c.put("movie.mkv", &data(9_000_000, 8)).unwrap();
    let r = c.flush().unwrap();
    assert!(r.uploaded >= 1, "{r:?}");
    c.sync().unwrap();
    let stripes = all_pieces_somewhere(&w);
    assert!(stripes >= 1);
    let reps: Vec<Repairer> = (0..3).map(|i| w.repairer(i, &listed)).collect();
    for (i, r) in reps.iter().enumerate() {
        let rep = r.round();
        assert!(rep.stripes >= 1, "box{i}: {rep:?}");
        assert_eq!((rep.stuck, rep.waiting, rep.missing_pieces), (0, 0, 0), "box{i} sees every piece: {rep:?}");
    }

    // a piece lost on one box: another rebuilds it from the two left
    let lost = (0..3).find(|&i| !w.boxes[i].store.list("pieces/").unwrap().is_empty()).unwrap();
    let names = w.boxes[lost].store.list("pieces/").unwrap();
    for n in &names {
        // Inject actual media loss; ordinary deletion preserves admitted pins.
        std::fs::remove_file(w.boxes[lost].disk.root().join(o(n))).unwrap();
    }
    let mut rebuilt = 0;
    for _ in 0..3 {
        for r in &reps {
            rebuilt += r.round().rebuilt;
        }
    }
    assert!(rebuilt >= names.len(), "rebuilt {rebuilt} of {}", names.len());
    assert_eq!(all_pieces_somewhere(&w), stripes);
    for (i, r) in reps.iter().enumerate() {
        let rep = r.round();
        assert_eq!((rep.stuck, rep.missing_pieces), (0, 0), "box{i} after the rebuild: {rep:?}");
    }

    // box2 leaves the signed list: out of every other box's fleet, and refused
    let gone = w.boxes[2].key.verifying_key().to_bytes();
    let some_piece = w.boxes[0].store.list("pieces/").unwrap().into_iter().next().unwrap();
    assert!(w.space(0, Arc::new(w.boxes[2].key.clone())).get(&some_piece).is_ok(), "a listed box reads a sibling's piece");
    // a list not heard for a day grants no box anything, and repair reaches none
    let all = listed.boxes();
    listed.replace_at(all.clone(), now() - commonty_storage_net::listed::FRESH_FOR - 1);
    assert!(w.space(0, Arc::new(w.boxes[2].key.clone())).get(&some_piece).is_err(), "an old list still grants a peer");
    assert_eq!(reps[0].fleet().places.len(), 1, "an old list still names boxes to repair");
    listed.replace(all);
    assert!(w.space(0, Arc::new(w.boxes[2].key.clone())).get(&some_piece).is_ok());
    listed.replace(listed.boxes().into_iter().filter(|b| b.key != gone).collect());
    for r in &reps[..2] {
        assert!(!r.fleet().places.iter().any(|p| p.id == place_id(&gone)), "a box the list dropped is still a place");
    }
    assert!(w.space(0, Arc::new(w.boxes[2].key.clone())).get(&some_piece).is_err(), "a box the list dropped is still a peer");
}

// A box reads each of its own pieces in full once a week, in turn: a piece
// whose body went bad is found when its turn comes; one whose header or
// length went wrong is found at once. A verified retained original repairs
// its live alias without weakening the recovery pin.
#[test]
fn own_pieces_are_read_in_full_in_turn_and_bad_headers_at_once() {
    use commonty_storage::repair::{FullCheck, WEEK};
    let w = World::new(3);
    let mut c = w.device("laptop");
    c.put("movie.mkv", &data(9_000_000, 9)).unwrap();
    c.flush().unwrap();
    c.sync().unwrap();
    let round = |i: usize, full: FullCheck, t: u64| {
        let throttle = Throttle::new(0);
        let helpers = Helpers { spots: commonty_storage::repair::SPOT_EVERY, arbiter: &w.arbiter, throttle: &throttle, now: t, full, quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered };
        let signers = commonty_storage_net::service::signers_in(w.boxes[i].store.as_ref(), &w.keys.owner());
        run_box(&w.fleet(i), i, &signers, &|_| 0, &helpers)
    };
    let i = (0..3).find(|&i| !w.boxes[i].store.list("pieces/").unwrap().is_empty()).unwrap();
    let name = w.boxes[i].store.list("pieces/").unwrap().into_iter().next().unwrap();
    let whole = w.boxes[i].store.get(&name).unwrap();
    let t = now();
    // the last byte of the body flipped: no round reads it until its turn
    let mut rotten = whole.clone();
    *rotten.last_mut().unwrap() ^= 1;
    let live=w.boxes[i].disk.root().join(o(&name));
    std::fs::remove_file(&live).unwrap();std::fs::write(&live,&rotten).unwrap();
    let none_due = FullCheck { since: t, every: WEEK };
    assert_eq!(round(i, none_due, t).bad_pieces, 0);
    assert!(w.boxes[i].store.exists(&name).unwrap());
    // Over a week of rounds its turn comes once and the retained original restores it.
    let mut found = 0;
    let mut at = t;
    while at < t + WEEK && found == 0 {
        found += round(i, FullCheck { since: at, every: WEEK }, at + 300).bad_pieces;
        at += 300;
    }
    assert_eq!(found, 1, "a week of rounds never read it in full");
    if commonty_storage::protection::ON {
        assert_eq!(w.boxes[i].store.get(&name).unwrap(),whole,"pinned archive repairs the corrupt alias");
    }
    w.repair(&[0, 1, 2], false);
    assert_eq!(w.boxes.iter().filter(|b| b.store.get(&name).ok().as_ref() == Some(&whole)).count(), 1, "not rebuilt");
    let holder = (0..3).find(|&j| w.boxes[j].store.exists(&name).unwrap()).unwrap();
    // cut short by a byte, or its header changed: found in the next round
    // (the box then holds nothing of the stripe and drops its record: both
    // put back for the next case)
    let records: Vec<(String, Vec<u8>)> = w.boxes[holder].store.list("stripes/").unwrap().into_iter().map(|n| { let b = w.boxes[holder].store.get(&n).unwrap(); (n, b) }).collect();
    assert!(!records.is_empty());
    for bad in [whole[..whole.len() - 1].to_vec(), { let mut b = whole.clone(); b[8] ^= 1; b }] {
        let live=w.boxes[holder].disk.root().join(o(&name));
        std::fs::remove_file(&live).unwrap();std::fs::write(&live,&bad).unwrap();
        assert_eq!(round(holder, none_due, t).bad_pieces, 1);
        if commonty_storage::protection::ON {
            assert_eq!(w.boxes[holder].store.get(&name).unwrap(),whole);
        } else {
            // as in 0.46: with no archive to put it back from, it goes
            assert!(!w.boxes[holder].store.exists(&name).unwrap());
        }
        w.boxes[holder].store.put(&name, &whole).unwrap();
        for (n, b) in &records {
            w.boxes[holder].store.put(n, b).unwrap();
        }
    }
}

// Each piece's turn comes exactly once a cycle, however the rounds fall
#[test]
fn every_piece_has_one_turn_a_week() {
    use commonty_storage::repair::{FullCheck, WEEK};
    let bundles: Vec<[u8; 32]> = (0..200).map(|i| data(32, 1000 + i).try_into().unwrap()).collect();
    let start = 1_700_000_123;
    for step in [300, 317, 4_000] {
        let mut seen = std::collections::HashMap::new();
        let mut at = start;
        while at < start + WEEK {
            let next = (at + step).min(start + WEEK);
            let full = FullCheck { since: at, every: WEEK };
            for b in &bundles {
                for p in 0..3 {
                    if full.due(b, p, next) {
                        *seen.entry((*b, p)).or_insert(0) += 1;
                    }
                }
            }
            at = next;
        }
        assert_eq!(seen.len(), bundles.len() * 3, "a piece had no turn (step {step})");
        assert!(seen.values().all(|&n| n == 1), "a piece had two turns (step {step})");
    }
    assert!(FullCheck::ALWAYS.due(&bundles[0], 0, start));
    assert!(FullCheck { since: start, every: WEEK }.due(&bundles[0], 0, start + WEEK), "a week since: all due");
}

// The users Worker out of reach (accounts.md, Names: copies): a box keeps a
// join as the Worker's mailbox does (the request, the new device's way,
// the answer and the boxes sealed to it), so a device is added through it
#[test]
fn a_device_joins_through_a_box_kept_mailbox() {
    use commonty_storage::client::{finish_join_in, join_mailbox_name, request_join_in, Access};
    let w = World::serving(3, &[]);
    let mut laptop = w.device("laptop");
    laptop.put("doc", &data(10_000, 3)).unwrap();
    laptop.sync().unwrap();
    let phone_key: Arc<dyn commonty_storage::keys::DeviceKey> =
        Arc::new(commonty_storage::keys::FileDeviceKey::from_secret([71; 32]));
    let as_phone: Arc<dyn PieceStore> = Arc::new(w.remote_as(0, phone_key.clone()));
    let phone_dir = w.dir.path().join("phone");
    let code = request_join_in(&phone_dir, "phone", phone_key.as_ref(), as_phone.as_ref()).unwrap();
    let jname = join_mailbox_name(&phone_dir).unwrap();
    // the phone's way co-signature beside its request; nobody else's
    as_phone.put(&format!("{jname}.way"), b"the way's signature").unwrap();
    let other: Arc<dyn PieceStore> = Arc::new(w.remote(0, &key(63)));
    assert!(other.put(&format!("{jname}.way"), b"another").is_err());
    assert!(other.get(&format!("{jname}.way")).is_err());
    assert!(other.put(&format!("{jname}.boxes"), b"boxes").is_err(), "a stranger answers nothing");
    // the laptop reads the way and approves through the box as its mailbox
    let as_laptop: Arc<dyn PieceStore> = Arc::new(w.remote_as(0, laptop.device_key()));
    assert_eq!(as_laptop.get(&format!("{jname}.way")).unwrap(), b"the way's signature");
    laptop.approve_in(&code, Some(as_laptop.clone())).unwrap();
    assert!(as_laptop.put(&format!("{jname}.boxes"), b"again").is_err(), "answered once");
    // the phone finishes from the box: the answer and the boxes it was given
    let connect = |b: &commonty_storage::catalog::BoxRec, a: Access| {
        let i: usize = b.name.trim_start_matches("box").parse().ok()?;
        Some(Arc::new(w.space(i, a.signer)) as Arc<dyn PieceStore>)
    };
    let (phone, _) = finish_join_in(&phone_dir, phone_key, as_phone.as_ref(), &connect).unwrap();
    assert!(phone.account().member(&phone.device_key().public()).is_some());
}

#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn recovery_operations_preserve_authenticated_scope_on_the_wire() {
    use commonty_storage::{recovery, recovery_certificate::Receipt};
    let w=World::new(1);
    let client=Client::init_keys_with(&w.dir.path().join("recovery-device"),"device",&w.keys,Arc::new(commonty_storage::keys::FileDeviceKey::from_secret([81;32])), commonty_storage::FleetConfig::TOOL).unwrap();
    let remote=w.space(0,Arc::new(owner_signer(&w.keys)));
    assert!(remote.takes_checkpoints().unwrap() && remote.takes_later_kinds().unwrap(), "a box says what it can do");
    assert!(remote.retention_capability().unwrap(),"network forwards the separate retention authority capability");
    let authority=remote.authority_key().unwrap();
    let dependency="pieces/example";
    remote.put(dependency,b"exact dependency bytes").unwrap();
    let bytes=recovery::Envelope::create(&client.cat,client.ring(),client.account(),client.device_key().as_ref(),false).unwrap();
    let name=recovery::name(&bytes);
    remote.commit_recovery(&name,&bytes,&[(dependency.into(),*blake3::hash(b"exact dependency bytes").as_bytes())]).unwrap();
    let receipt:Receipt=serde_json::from_slice(&remote.recovery_receipt(&name,1).unwrap()).unwrap();
    assert!(receipt.verify());assert_eq!(receipt.authority,authority);
    assert_eq!(receipt.dependencies[0].0,dependency,"authority receipts use owner-relative canonical names");
    assert!(!remote.retention_protected("").unwrap());
    assert!(remote.charged_usage("").unwrap()>0);
    let stranger=w.space(0,Arc::new(key(82)));
    assert!(stranger.recovery_receipt(&name,1).is_err());
    assert!(stranger.reserve_capacity("",1024).is_err());
    assert!(stranger.latch_protection("").is_err());
}

#[test]
fn signed_remote_inventory_pages_are_exclusive_and_complete() {
    let w = World::new(1);
    let owner = owner_signer(&w.keys);
    for i in 0..13 { w.boxes[0].store.put(&format!("records/page-{i:03}"), b"small").unwrap(); }
    let remote = w.remote(0, &owner);
    let prefix = o("records/");
    let mut cursor = String::new();
    let mut all = Vec::new();
    loop {
        let page = remote.list_page(&prefix, &cursor, 3).unwrap();
        assert!(page.len() <= 3);
        let Some(last) = page.last() else { break; };
        assert!(page.iter().all(|n| n > &cursor));
        cursor = last.clone(); all.extend(page);
    }
    assert_eq!(all.len(), 13);
    assert_eq!(all, remote.list(&prefix).unwrap());
    assert!(remote.list_page(&prefix, "../bad", 3).is_err());
    assert!(remote.list_page(&prefix, "", 1025).is_err());
}

#[test]
fn scrub_batches_resume_after_daemon_restart_and_report_pending() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(DirStore::create_local(&dir.path().join("data")).unwrap());
    let owner = key(95).verifying_key().to_bytes();
    let prefix = owner_prefix(&owner);
    // Invalid records still consume enumeration budget and advance the cursor;
    // they cannot make a restart repeat the same first page forever.
    for i in 0..70 { store.put(&format!("{prefix}stripes/item-{i:03}"), b"invalid record").unwrap(); }
    let mut ready = false;
    for _ in 0..1000 {
        if store.reconcile_accounting().unwrap() { ready = true; break; }
    }
    assert!(ready, "fixture inventory initialization completes within bounded slices");
    let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
        "listen":"127.0.0.1:0", "data":dir.path().join("data"),
        "state_dir":dir.path().join("state"), "key_file":dir.path().join("key"),
        "name":"scan-test", "owner":hex::encode(owner)
    })).unwrap();
    let first = Repairer::new(&cfg, &key(96), store.clone()).unwrap();
    assert!(first.round().scrub_pending);
    let path = cfg.state().join("repair-scan.json");
    let before: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(before["after"], "stripes/item-031");
    drop(first);
    let restarted = Repairer::new(&cfg, &key(96), store).unwrap();
    assert!(restarted.round().scrub_pending);
    let after: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(after["after"], "stripes/item-063");
    assert!(restarted.round().scrub_pending, "finishing a resumed tail is not a full startup validation");
    assert!(restarted.round().scrub_pending);
    assert!(restarted.round().scrub_pending);
    assert!(!restarted.round().scrub_pending, "every name has now been revisited after restart");
}

// A device's recovery commit over the real wire: box server, retention RPC,
// authority. With the inline limit lowered, every long list (pins,
// requirements, placements) travels as chunks, the path a large library takes.
#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn a_device_commits_recovery_over_the_network_inline_and_chunked() {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) { commonty_storage::recovery_list::set_inline_limit_for_tests(commonty_storage::recovery_list::INLINE_LIMIT); }
    }
    let _restore = Restore;
    for limit in [commonty_storage::recovery_list::INLINE_LIMIT, 300] {
        commonty_storage::recovery_list::set_inline_limit_for_tests(limit);
        let w = World::new(3);
        let mut c = w.device("laptop");
        for i in 0..6 {
            c.put(&format!("f{i}.txt"), &data(40_000, 70 + i)).unwrap();
            c.flush().unwrap();
        }
        let status = c.commit_recovery().unwrap();
        assert!(status.current_protected, "limit {limit}: {status:?}");
        let commits = w.boxes[0].store.list("recovery/commits/").unwrap();
        assert!(!commits.is_empty(), "limit {limit}: nothing committed on box0");
        let listed = w.boxes[0].store.list("recovery/metadata/").unwrap().len();
        if limit < 1000 { assert!(listed > 0, "the chunked path stored no list chunks"); }
    }
}

// HW-15: a daemon's disks spend one repair allowance and share peer
// observations; separate daemons (and separate test worlds) never do
#[test]
fn one_daemon_shares_repair_state_and_separate_daemons_do_not() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(DirStore::create_local(&dir.path().join("data")).unwrap());
    let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
        "listen":"127.0.0.1:0", "data":dir.path().join("data"),
        "state_dir":dir.path().join("state"), "key_file":dir.path().join("key"), "name":"share-test",
        "owner":hex::encode(key(95).verifying_key().to_bytes())
    })).unwrap();
    let make = || Repairer::new(&cfg, &key(97), store.clone()).unwrap();
    let (a, b) = (make(), make());
    assert!(!Arc::ptr_eq(&a.throttle, &b.throttle) && !Arc::ptr_eq(&a.peers, &b.peers));
    let peers = Arc::new(commonty_storage_net::resource::PeerCache::default());
    let throttle = Arc::new(commonty_storage::repair::Throttle::new(cfg.repair_rate));
    let (a, b) = (a.sharing_daemon(&peers, &throttle), b.sharing_daemon(&peers, &throttle));
    assert!(Arc::ptr_eq(&a.throttle, &b.throttle) && Arc::ptr_eq(&a.peers, &b.peers));
}

// A box remembers the requests it took for two minutes, in one room for
// everybody: a member whose device asked without end (one sync over some ten
// thousand bundles) had every other member refused, and repair with them
#[test]
fn threat_a_member_asking_without_end_locks_out_no_one() {
    let w = World::new(1);
    let other = Keys::generate().unwrap();
    let (a, b, peer) = (owner_signer(&w.keys), owner_signer(&other), key(7));
    let server = PieceServer::new(w.boxes[0].disk.clone(), key(8), &[w.keys.owner(), other.owner()],
        &[peer.verifying_key().to_bytes()], &[], 1 << 30).with_request_room(256);
    let me = server.key();
    let ask = |by: &SigningKey, op: Op, name: &str| {
        let frame = Request::new(op, name, 0, 0, me, vec![]).seal(by, now() + 1).unwrap();
        let id = commonty_storage_net::wire::request_id(&frame).unwrap();
        Answer::open(&server.handle(&frame), &me, &id).unwrap().status
    };
    let mine = format!("{}index/1", owner_prefix(&w.keys.owner()));
    // in its own space, outside any, and as if in the other's
    let mut taken = 0;
    while ask(&a, if taken % 2 == 0 { Op::Exists } else { Op::Free }, if taken % 2 == 0 { mine.as_str() } else { "" }) != Status::Stale {
        taken += 1;
        assert!(taken <= 128, "one member holds more than half the room");
    }
    assert_eq!(taken, 128);
    assert_eq!(ask(&b, Op::Free, ""), Status::Ok, "the other member");
    assert_eq!(ask(&b, Op::List, &format!("{}index/", owner_prefix(&other.owner()))), Status::Ok);
    assert_eq!(ask(&peer, Op::Free, ""), Status::Ok, "the fleet's own work");
    // a stranger's requests take none of theirs
    for _ in 0..40 {
        ask(&key(70), Op::Binding, "");
    }
    assert_eq!(ask(&b, Op::Free, ""), Status::Ok);
    assert_eq!(ask(&peer, Op::Free, ""), Status::Ok);
}

// An account's list of devices is its owner's word: a member who lists another
// member's device, and then uses up the room, must not have that device's
// requests counted there and refused
#[test]
fn threat_listing_anothers_device_does_not_cut_it_off() {
    use commonty_storage::account::{Account, Member, ACCOUNT};
    let w = World::new(1);
    let victim = Keys::generate().unwrap();
    let laptop = key(60);
    let any = commonty_storage::keys::GenKeys::from_secret([0; 32], &[6; 32]);
    // both accounts name the victim's laptop; whichever the box lists first
    for keys in [&w.keys, &victim] {
        let m = Member { id: 1, name: "laptop".into(), sign: laptop.verifying_key().to_bytes(), seal: [9; 32] };
        let mut account = Account::new(keys.owner());
        account.append(keys.signer(), 0, keys.recovery_public(), vec![m], &any, None, &[]).unwrap();
        Scoped::new(w.boxes[0].disk.clone(), &keys.owner()).put(ACCOUNT, &account.encode()).unwrap();
    }
    let server = PieceServer::new(w.boxes[0].disk.clone(), key(8), &[w.keys.owner(), victim.owner()], &[], &[], 1 << 30)
        .with_request_room(256);
    let me = server.key();
    let ask = |by: &SigningKey, op: Op, name: &str| {
        let frame = Request::new(op, name, 0, 0, me, vec![]).seal(by, now() + 1).unwrap();
        let id = commonty_storage_net::wire::request_id(&frame).unwrap();
        Answer::open(&server.handle(&frame), &me, &id).unwrap().status
    };
    // the other member fills all it can, with its own key
    let mut filled = 0;
    while ask(w.keys.signer(), Op::Free, "") != Status::Stale {
        filled += 1;
        assert!(filled <= 128);
    }
    for _ in 0..20 {
        assert_eq!(ask(&laptop, Op::Free, ""), Status::Ok);
        // taken in, then refused as this box shares nothing: not for want of room
        assert_eq!(ask(&laptop, Op::Get, &format!("s/{}/files/one/x", "ab".repeat(32))), Status::Refused);
        assert_eq!(ask(&laptop, Op::List, &format!("{}index/", owner_prefix(&victim.owner()))), Status::Ok);
    }
}

// The reach book (docs/design/addresses.md, Reach records): a box answers it
// to the boxes of the list and to members' devices, sealed to the asker's
// one-time key, never to a stranger or the Worker; a box's repair pulls it
// from another box and keeps what is newer
#[test]
fn the_reach_book_goes_to_boxes_and_members_only_and_boxes_pull_it() {
    use commonty_storage_net::arbiter::addrs_message;
    use commonty_storage_net::reach::{self, Book, Record};
    let (w, listed) = World::listed(3);
    let worker = key(99).verifying_key().to_bytes();
    // box 1's own record, as its bind makes it
    let b1 = &w.boxes[1];
    let k1 = b1.key.verifying_key().to_bytes();
    // a house address as a box signs it (one on this machine is no box's)
    let addrs = vec!["http://192.168.1.21:7480".to_string()];
    let at = now();
    let mut book = Book::default();
    book.take(Record {
        key: k1,
        addrs: addrs.clone(),
        addrs_at: at,
        addrs_sig: Some(KeySigner::sign(&b1.key, addrs_message(&k1, at, &addrs).as_bytes())),
        relay: None,
        room: None,
    });
    assert_eq!(listed.take_book(book.clone()), 1);
    // a member's device and another box of the list hear it
    let owner = owner_signer(&w.keys);
    assert_eq!(reach::ask(&w.remote(0, &owner), &worker).unwrap(), book);
    assert_eq!(reach::ask(&w.remote(0, &w.boxes[2].key), &worker).unwrap(), book);
    // a stranger and the Worker (the spot checker) do not
    assert!(reach::ask(&w.remote(0, &key(77)), &worker).is_err());
    assert!(reach::ask(&w.remote(0, &key(99)), &worker).is_err());
    // the answer is sealed: what crosses the network names no address
    let a = w.remote(0, &owner).call(Op::Reach, "", 0, 0, reach::asking().1).unwrap();
    assert_eq!(a.status, Status::Ok);
    assert!(!String::from_utf8_lossy(&a.body).contains("192.168"));
    // box 2, knowing nothing yet, pulls the book from the others
    let own = Arc::new(Listed::new(listed.boxes()));
    let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
        "listen": "127.0.0.1:0",
        "data": w.boxes[2].disk.root(),
        "key_file": w.dir.path().join("box2.key"),
        "owners": [commonty_storage_net::wire::hex(&w.keys.owner())],
        "name": "box2",
        "worker_key": commonty_storage_net::wire::hex(&worker),
    }))
    .unwrap();
    let r = Repairer::new(&cfg, &w.boxes[2].key, w.boxes[2].disk.clone()).unwrap().with_listed(own.clone());
    assert!(own.book().records.is_empty());
    // up to two boxes asked, each answering the same record: taken once
    assert_eq!(r.pull_book(), 1);
    assert_eq!(own.book(), book);
    assert_eq!(r.pull_book(), 0, "nothing newer the second time");
    // the list now carries where box 1 answers, from the book
    assert_eq!(own.boxes().iter().find(|b| b.key == k1).unwrap().addrs, addrs);
}

// An owner's name for a box's home goes to the boxes (Op::Home), never the
// Worker: taken only from a device of the fleet's owner, as an opaque label,
// not dated ahead; a device then hears only its own owner's names
#[test]
fn only_the_fleet_owners_devices_name_homes_on_the_boxes() {
    use commonty_storage::locate::{home_message, Named};
    use commonty_storage_net::reach;
    let (w, listed) = World::listed(2);
    let owner = owner_signer(&w.keys);
    let b1 = w.boxes[1].key.verifying_key().to_bytes();
    let label = commonty_storage::homes::label(&[7; 32], "garage");
    let name = |by: &SigningKey, home: &str, at: u64| Named {
        box_key: b1,
        home: home.into(),
        at,
        signer: by.verifying_key().to_bytes(),
        sig: KeySigner::sign(by, home_message(&b1, home, at).as_bytes()),
    };
    let tell = |by: &SigningKey, n: &Named| {
        let body = serde_json::to_vec(&reach::named_json(n)).unwrap();
        w.remote(0, by).call(Op::Home, "", 0, 0, body).unwrap().status
    };
    let at = now() * 1000;
    // the box keeps names only once it knows whose count (the box binary sets it)
    let server = w.boxes[0].server.clone();
    listed.set_names_ok(Arc::new(move |n| server.fleet_named_ok(n)));
    assert_eq!(tell(&owner, &name(&owner, &label, at)), Status::Ok);
    assert_eq!(listed.homes().1.len(), 1);
    // a stranger, another box, a name signed by someone else, dated ahead, or
    // the name itself rather than its label: refused
    assert_eq!(tell(&key(77), &name(&key(77), &label, at)), Status::Refused);
    assert_eq!(tell(&w.boxes[1].key, &name(&w.boxes[1].key, &label, at)), Status::Refused);
    assert_eq!(tell(&owner, &name(&key(77), &label, at)), Status::Bad);
    assert_eq!(tell(&owner, &name(&owner, &label, (now() + 3600) * 1000)), Status::Bad);
    assert_eq!(tell(&owner, &name(&owner, "garage", at + 1)), Status::Bad);
    assert_eq!(listed.homes().1.len(), 1);
    // the owner's device hears it; what crosses carries no name, only the label
    let book = reach::ask(&w.remote(0, &owner), &key(99).verifying_key().to_bytes()).unwrap();
    assert_eq!(book.named.len(), 1);
    assert!(!serde_json::to_string(&book.to_json()).unwrap().contains("garage"));
}

// A box counts as seen (for homes) only by a request it truly took: for
// this box, fresh, from a box of the list; never a replay, one meant for
// another box, a stranger's or a member's device's, or the users log anyone
// may read
#[test]
fn only_requests_a_box_took_count_as_seeing_their_sender() {
    use commonty_storage_net::wire::Request;
    let w = World::new(2);
    let me = w.boxes[0].key.verifying_key().to_bytes();
    let other = w.boxes[1].key.verifying_key().to_bytes();
    let peer = &w.boxes[1].key;
    let frame = |op: Op, name: &str, to: [u8; 32], by: &SigningKey| Request::new(op, name, 0, 0, to, vec![]).seal(by, now()).unwrap();
    let seen = |f: &[u8]| w.boxes[0].server.handle_seen(f).1;
    let f = frame(Op::Free, "", me, peer);
    assert_eq!(seen(&f), Some(other), "a request taken");
    // the same frame again: a replay, refused as stale
    assert_eq!(seen(&f), None, "a replay counted");
    // meant for another box
    assert_eq!(seen(&frame(Op::Free, "", other, peer)), None);
    // a stranger's, and a member's device's: no box of the list
    assert_eq!(seen(&frame(Op::Get, &o("x"), me, &key(77))), None);
    assert_eq!(seen(&frame(Op::Free, "", me, &owner_signer(&w.keys))), None);
    // the users log, served to anyone before the checks
    assert_eq!(seen(&frame(Op::Get, commonty_storage_net::server::USERS_LOG, me, peer)), None);
}

// a name from an owner this box no longer serves counts for nothing
#[test]
fn a_removed_owners_names_count_for_nothing() {
    use commonty_storage::locate::{home_message, Named};
    let w = World::new(1);
    let owner = owner_signer(&w.keys);
    let b = w.boxes[0].key.verifying_key().to_bytes();
    let at = now() * 1000;
    let home = "ab".repeat(16);
    let n = Named { box_key: b, home: home.clone(), at, signer: owner.verifying_key().to_bytes(), sig: KeySigner::sign(&owner, home_message(&b, &home, at).as_bytes()) };
    assert!(w.boxes[0].server.fleet_named_ok(&n));
    w.boxes[0].removed.note(&[w.keys.owner()], now()).unwrap();
    assert!(!w.boxes[0].server.fleet_named_ok(&n));
}

// A Cloudflare relay stand-in for every box of the World: each frame counted
// and answered by the box its path names, as the relay would
fn counting_relay_for(w: &World) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    counting_relay_of(w.boxes.iter().map(|b| (b.server.clone(), b.key.verifying_key().to_bytes(), Arc::new(true.into()))).collect())
}

// The same for these servers, each with whether it is connected
fn counting_relay_of(servers: Vec<(Arc<PieceServer>, [u8; 32], Arc<std::sync::atomic::AtomicBool>)>) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let servers: std::collections::HashMap<String, _> =
        servers.into_iter().map(|(s, k, up)| (commonty_storage_net::wire::hex(&k), (s, up))).collect();
    let servers = Arc::new(servers);
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let frames = Arc::new(AtomicUsize::new(0));
    let counted = frames.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (servers, counted) = (servers.clone(), counted.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let to = line.split_whitespace().nth(1).and_then(|p| p.strip_prefix("/relay/send/")).unwrap_or("").to_string();
                    let mut len = 0;
                    loop {
                        let mut h = String::new();
                        r.read_line(&mut h).unwrap();
                        if h.trim().is_empty() {
                            break;
                        }
                        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap();
                        }
                    }
                    let mut body = vec![0; len];
                    r.read_exact(&mut body).unwrap();
                    counted.fetch_add(1, Ordering::SeqCst);
                    let up = servers.get(&to).is_none_or(|(_, up)| up.load(Ordering::SeqCst));
                    let answer = if up { servers.get(&to).map(|(s, _)| s.handle(&body)).unwrap_or_default() } else { b"that box is not connected".to_vec() };
                    let mut w = &s;
                    write!(w, "HTTP/1.1 {}\r\ncontent-length: {}\r\n\r\n", if up { "200 OK" } else { "502 Bad Gateway" }, answer.len()).unwrap();
                    w.write_all(&answer).unwrap();
                }
            });
        }
    });
    (url, frames)
}

// Boxes started in the same second (a power cut, a rollout) ask each other
// for the reach book while none is up yet. With one try an hour each went
// without the others' addresses, all their traffic over the Cloudflare
// relay, until the next (vm storage-boxes, 2026-12-23). Every book is whole
// within a minute, and a box that stays off costs a handful of frames a day
#[test]
fn boxes_started_together_find_each_other_within_a_minute() {
    use commonty_storage_net::reach::Record;
    use std::sync::atomic::{AtomicBool, Ordering};
    let w = World::new(4);
    let worker = key(99).verifying_key().to_bytes();
    let keys: Vec<[u8; 32]> = w.boxes.iter().map(|b| b.key.verifying_key().to_bytes()).collect();
    // all four; box 3 off; box 3 answering, but without a record of its own
    for (off, mute) in [(None, false), (Some(3), false), (Some(3), true)] {
        let list: Vec<FleetBox> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| FleetBox { name: format!("box{i}"), key: *k, at: 0, tpm_sig: None, addrs: vec![], relay: None })
            .collect();
        // each box with a list and a book of its own, only its own record in it
        let known: Vec<Arc<Listed>> = w.boxes.iter().zip(&keys).map(|(b, k)| {
            let (l, at) = (Listed::new(list.clone()), now());
            let sig = KeySigner::sign(&b.key, commonty_storage_net::arbiter::addrs_message(k, at, &[]).as_bytes());
            if !mute || *k != keys[3] {
                l.take_own(Record { key: *k, addrs: vec![], addrs_at: at, addrs_sig: Some(sig), relay: None, room: None });
            }
            Arc::new(l)
        }).collect();
        let up: Vec<Arc<AtomicBool>> = keys.iter().map(|_| Arc::new(AtomicBool::new(false))).collect();
        let (cf, frames) = counting_relay_of(w.boxes.iter().enumerate().map(|(i, b)| {
            let s = PieceServer::new(b.disk.clone(), b.key.clone(), &[w.keys.owner()], &[], &[worker], 1 << 30).with_listed(known[i].clone());
            (Arc::new(s), keys[i], up[i].clone())
        }).collect());
        // a server takes nothing signed in the second it started
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let asks: Vec<Repairer> = w.boxes.iter().enumerate().map(|(i, b)| {
            let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
                "listen": "127.0.0.1:0", "data": b.disk.root(), "key_file": w.dir.path().join(format!("box{i}.key")),
                "owners": [commonty_storage_net::wire::hex(&w.keys.owner())], "name": format!("box{i}"),
                "relay": cf, "worker_key": commonty_storage_net::wire::hex(&worker),
            })).unwrap();
            Repairer::new(&cfg, &b.key, b.disk.clone()).unwrap().with_listed(known[i].clone())
        }).collect();
        let on: Vec<usize> = (0..4).filter(|i| Some(*i) != off).collect();
        let whole = |i: usize| known[i].missing(&keys[i]).iter().all(|k| off.is_some_and(|o| *k == keys[o]));

        // all in second 0, none connected; box i is in second i + 1
        let t0 = now();
        for &i in &on {
            assert_eq!(asks[i].pull_book_at(t0, true), 0);
        }
        assert!(on.iter().all(|&i| !whole(i)));
        up[3].store(mute, Ordering::SeqCst);
        let mut took = 0;
        for t in 1..=60 {
            for &i in &on {
                if t == i as u64 + 1 {
                    up[i].store(true, Ordering::SeqCst);
                }
                asks[i].pull_book_at(t0 + t, false);
            }
            if on.iter().all(|&i| whole(i)) {
                took = t;
                break;
            }
        }
        assert!(took > 0, "after a minute a book still lacks a box that is up");
        let first = frames.swap(0, Ordering::SeqCst);
        assert!(first <= 10 * on.len(), "{first} frames until every book was whole");

        // then: a box that did not answer, though a third had its record (an
        // old one, it may be), once more; and the box that is off, less and less
        let mut most = 0;
        for &i in &on {
            let day = t0 + took + 86_400;
            while let Some(t) = asks[i].book_next().filter(|t| *t < day) {
                asks[i].pull_book_at(t, false);
                most += 1;
                assert!(most < 1_000, "asks without end");
            }
            if off.is_none() {
                assert_eq!(asks[i].book_next(), None, "every book is whole");
            }
        }
        let later = frames.load(Ordering::SeqCst);
        assert!(later <= if off.is_some() { 12 * on.len() } else { 3 * on.len() }, "{later} frames in the day after");
        println!("off {off:?}, answering {mute}: whole after {took} s, {first} frames, then {later} in a day");
    }
}

// A round the relay's budget held back stops the clocks of that round alone. A
// disk pulled meanwhile, which its box names no more, and a box taken off the
// list are silent from then on like any other
#[test]
fn only_a_refusal_of_our_own_holds_a_clock_and_only_for_its_round() {
    use commonty_storage_core::disks::disk_place;
    use commonty_storage_core::repair::URGENT_AFTER;
    use commonty_storage_net::relay_budget::{Caps, RelayBudget};
    let (w, listed) = World::listed(3);
    let (cf, _) = counting_relay_for(&w);
    let b = &w.boxes[0];
    // a second counts for more than a day: every box is due to be asked for
    // its room and its disks in every round
    let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
        "listen": "127.0.0.1:0", "data": b.disk.root(), "key_file": w.dir.path().join("box0.key"),
        "owners": [commonty_storage_net::wire::hex(&w.keys.owner())], "name": "box0", "relay": cf, "time_scale": 100_000,
    })).unwrap();
    let blind = Arc::new(Listed::new(listed.boxes().into_iter().map(|mut b| {
        b.addrs.clear();
        b
    }).collect()));
    let budget = Arc::new(RelayBudget::new(Caps { minute: 100, day: 100 }));
    let mut r = Repairer::new(&cfg, &b.key, b.disk.clone()).unwrap().with_listed(blind.clone()).with_relay_budget(budget.clone());
    let second = || std::thread::sleep(std::time::Duration::from_millis(1100));
    let key = |i: usize| w.boxes[i].key.verifying_key().to_bytes();
    let (there, leaves) = (place_id(&key(1)), place_id(&key(2)));
    let pulled = disk_place(there, 1);

    // nothing may be asked: no clock runs, however long
    budget.refused(now(), Some(600));
    r.fleet();
    second();
    r.fleet();
    let t = now();
    assert_eq!([there, leaves, pulled].map(|p| r.silence(p, t)), [0, 0, 0]);
    // asked: both answer, neither names a second disk
    budget.answered();
    r.peers = Arc::default();
    assert!(r.fleet().places.iter().all(|p| p.up));
    second();
    let t = now();
    r.fleet();
    assert_eq!(r.silence(there, t), 0);
    assert!(r.silence(pulled, t) >= URGENT_AFTER, "a disk its box no longer names is never missed");
    // one leaves the list, though it still answers
    blind.replace(blind.boxes().into_iter().filter(|b| b.key != key(2)).collect());
    r.fleet();
    second();
    let t = now();
    r.fleet();
    assert_eq!(r.silence(there, t), 0);
    assert!(r.silence(leaves, t) >= URGENT_AFTER, "a box off the list is never missed");
}

// What a box remembers of another being away runs on the clock its silence
// runs on. On two clocks a box back for a while was still taken for away, and
// when the silence was long enough its pieces were rebuilt though it had them
// (storage-expiry, 2026-12-23: a second counts for a minute there)
#[test]
fn a_box_that_is_back_is_not_remembered_as_away_past_its_silence() {
    let (mut w, listed) = World::listed(2);
    let b = &w.boxes[0];
    let repairer = |scale: u64| {
        let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
            "listen": "127.0.0.1:0", "data": b.disk.root(), "key_file": w.dir.path().join("box0.key"),
            "owners": [commonty_storage_net::wire::hex(&w.keys.owner())], "name": "box0", "time_scale": scale,
        })).unwrap();
        Repairer::new(&cfg, &b.key, b.disk.clone()).unwrap().with_listed(listed.clone())
    };
    let (fast, real) = (repairer(60), repairer(1));
    let up = |r: &Repairer| r.fleet().places.iter().filter(|p| p.up).count();
    w.stop(1);
    assert_eq!((up(&fast), up(&real)), (1, 1));
    w.start(1);
    // half a minute of the fast clock, and more
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(up(&fast), 2, "back, and still taken for away");
    assert_eq!(up(&real), 1, "asked again within half a minute: each disk of a box would");
}

// An owner whose turn comes when the round is over: its stripes are not begun,
// and its first is the first of the next round
#[test]
fn an_owner_whose_turn_comes_too_late_begins_the_next_round() {
    let (w, listed) = World::listed(3);
    let mut c = w.device("laptop");
    for i in 0..3 {
        c.put(&format!("movie{i}.mkv"), &data(17_000_000, 40 + i)).unwrap();
    }
    c.flush().unwrap();
    c.sync().unwrap();
    let mut r = w.repairer(0, &listed);
    let all = r.round().stripes;
    assert!(all >= 3, "{all}");
    r.round_most = std::time::Duration::ZERO;
    for _ in 0..2 {
        let rep = r.round();
        assert_eq!((rep.stripes, rep.rebuilt, rep.scrub_pending), (0, 0, true), "{rep:?}");
    }
    r.round_most = commonty_storage::round::Round::MOST;
    assert_eq!(r.round().stripes, all, "one was passed over");
}

// A box OS rollout, 2026-12-20: the first box on the new release (the
// reach book's, 0.46) asked the old boxes (0.45) for the book, which they
// do not know, and read none of the addresses the old storage Worker still
// listed: every way it had to them was the Cloudflare relay, and its repair
// sent 144,295 frames through it in an hour. Now (docs/internal/
// cloudflare-budget.md, What happened on 2026-12-20): the new box reads the
// old boxes' own signed addresses from that list (arbiter::legacy_reach, as
// `listed` carries them here) and repairs them directly, no relay frame at
// all; a box that still knows no way but the relay is held to its relay
// budget, a round sending no more than the minute's cap, the next round in
// that minute nothing, and nothing rebuilt or dropped for it. The new box
// never publishes its own address to the old Worker (David, 2026-12-21):
// its binding carries none, and the old boxes reach it through the capped
// relay alone, slower, never a flood
#[test]
fn a_rollout_of_old_and_new_boxes_keeps_the_relay_within_its_budget() {
    // it turns the clock's minutes: in a process of its own
    if std::env::var_os("OWN_CLOCK").is_none() {
        let me = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "a_rollout_of_old_and_new_boxes_keeps_the_relay_within_its_budget"])
            .env("OWN_CLOCK", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&me.stdout);
        assert!(me.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&me.stderr));
        return;
    }
    let next_minute = || commonty_storage_net::wire::skip(61 - now() % 60);
    use commonty_storage_net::relay_budget::{Caps, RelayBudget, BOX};
    use std::sync::atomic::Ordering;
    let (w, listed) = World::listed(3);
    let mut c = w.device("laptop");
    c.put("photo.jpg", &data(3_000_000, 31)).unwrap();
    c.put("movie.mkv", &data(9_000_000, 32)).unwrap();
    c.flush().unwrap();
    c.sync().unwrap();
    let stripes = all_pieces_somewhere(&w);
    assert!(stripes >= 1, "{stripes} stripes");
    let (cf, frames) = counting_relay_for(&w);
    // box 0, on the new release, as its daemon makes its repair: no peers
    // set, the others from the Worker's list, the relay last
    let repairer = |view: &Arc<Listed>, budget: Arc<RelayBudget>| {
        let b = &w.boxes[0];
        let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
            "listen": "127.0.0.1:0",
            "data": b.disk.root(),
            "key_file": w.dir.path().join("box0.key"),
            "owners": [commonty_storage_net::wire::hex(&w.keys.owner())],
            "region": b.region,
            "home": b.home,
            "name": "box0",
            "relay": cf,
        }))
        .unwrap();
        let mut r = Repairer::new(&cfg, &b.key, b.disk.clone()).unwrap().with_listed(view.clone()).with_relay_budget(budget);
        r.arbiter = Arc::new(LocalArbiter::from_seed([42; 32]));
        r
    };

    // the old boxes' addresses read from the old Worker's list: every round
    // goes to them directly, and the relay carries nothing
    let fixed = repairer(&listed, Arc::new(RelayBudget::new(BOX)));
    for _ in 0..3 {
        let rep = fixed.round();
        assert!(rep.stripes >= 1, "{rep:?}");
        assert_eq!((rep.stuck, rep.missing_pieces), (0, 0), "{rep:?}");
    }
    assert_eq!(frames.load(Ordering::SeqCst), 0, "a frame went through the relay with the old boxes' addresses known");

    // as 0.46 was: the list read for keys alone, no book from the old boxes,
    // the relay the only way. A minute's cap of frames in a round at most
    // (a small cap here, so a test fleet's few stripes reach it: BOX's
    // rule, its numbers smaller)
    let blind = Arc::new(Listed::new(listed.boxes().into_iter().map(|mut b| {
        b.addrs.clear();
        b
    }).collect()));
    let caps = Caps { minute: 4, day: 6 };
    let budget = Arc::new(RelayBudget::new(caps));
    let r = repairer(&blind, budget.clone());
    // the start of a minute, so one round falls within it
    next_minute();
    let rep = r.round();
    let sent = frames.load(Ordering::SeqCst);
    assert!(sent > 0 && sent <= caps.minute as usize, "{sent} relay frames in one round, the cap {}", caps.minute);
    // the next round in the same minute sends nothing: nobody is due to be
    // asked again, and what it may not ask it counts below as not asked
    let again = r.round();
    assert_eq!(frames.load(Ordering::SeqCst), sent, "a second round went through the relay again");
    // what the budget held back is a box not asked, never a piece lost:
    // nothing rebuilt, nothing removed, every piece where it was
    for x in [&rep, &again] {
        assert_eq!((x.rebuilt, x.removed, x.bad_pieces), (0, 0, 0), "{x:?}");
        assert_eq!((x.stuck, x.missing_pieces, x.waiting, x.no_room), (0, 0, 0, 0), "{x:?}");
        assert!(x.not_asked > 0, "{x:?}");
    }
    let fleet = r.fleet();
    assert!(fleet.places.iter().all(|p| p.up), "a box counts as away for a frame not sent: {:?}", fleet.places);
    assert_eq!(all_pieces_somewhere(&w), stripes);
    // and the day: however many rounds, never more than the day's cap
    let (day0, _) = budget.counts();
    if day0 < u64::from(caps.day) {
        next_minute();
        r.round();
        r.round();
    }
    assert!(budget.counts().0 <= u64::from(caps.day), "{:?}", budget.counts());
    assert!(frames.load(Ordering::SeqCst) <= caps.day as usize);

    // the new box binds to an old Worker, whose list still carries every
    // old box's address: its binding names no address of its own
    let bodies: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let worker_url = {
        use std::io::{BufRead, BufReader, Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let kept = bodies.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    continue;
                }
                let mut len = 0;
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                kept.lock().unwrap().push(format!("{line} {}", String::from_utf8_lossy(&body)));
                let answer = b"{\"bound\":true}";
                let mut w = &s;
                write!(w, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", answer.len()).unwrap();
                w.write_all(answer).unwrap();
            }
        });
        url
    };
    let b = &w.boxes[0];
    let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
        "listen": "127.0.0.1:7480",
        "data": b.disk.root(),
        "key_file": w.dir.path().join("box0.key"),
        "owners": [commonty_storage_net::wire::hex(&w.keys.owner())],
        "name": "box0",
        "worker": worker_url,
        "worker_key": commonty_storage_net::wire::hex(&key(99).verifying_key().to_bytes()),
    }))
    .unwrap();
    let mut binder = Repairer::new(&cfg, &b.key, b.disk.clone()).unwrap().with_listed(listed.clone());
    binder.binding = Some((1, "tpm".into()));
    binder.bind();
    let sent = bodies.lock().unwrap().clone();
    let bind = sent.iter().find(|x| x.contains("/storage/bind")).expect("no binding sent");
    assert!(!bind.contains("addrs"), "the binding published an address: {bind}");

    // and an old box, knowing no address of the new one, reaches it through
    // the relay alone, within the budget (the Worker's own caps on each
    // box's mailbox hold boxes from before the budget: storage worker.test)
    let unknown = b.key.verifying_key().to_bytes();
    let old_view = Arc::new(Listed::new(listed.boxes().into_iter().map(|mut x| {
        if x.key == unknown {
            x.addrs.clear();
        }
        x
    }).collect()));
    let o = &w.boxes[1];
    let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
        "listen": "127.0.0.1:0",
        "data": o.disk.root(),
        "key_file": w.dir.path().join("box1.key"),
        "owners": [commonty_storage_net::wire::hex(&w.keys.owner())],
        "name": "box1",
        "relay": cf,
    }))
    .unwrap();
    let old_budget = Arc::new(RelayBudget::new(caps));
    let mut old = Repairer::new(&cfg, &o.key, o.disk.clone()).unwrap().with_listed(old_view).with_relay_budget(old_budget.clone());
    old.arbiter = Arc::new(LocalArbiter::from_seed([42; 32]));
    next_minute();
    let before = frames.load(Ordering::SeqCst);
    for _ in 0..3 {
        let x = old.round();
        assert_eq!((x.rebuilt, x.removed, x.bad_pieces), (0, 0, 0), "{x:?}");
    }
    let through = frames.load(Ordering::SeqCst) - before;
    assert!(through > 0 && through <= caps.minute as usize, "{through} frames from the old box to the new one");
    assert!(old_budget.counts().0 <= u64::from(caps.minute));
    assert_eq!(all_pieces_somewhere(&w), stripes);
}

// A disk that does not answer for a moment says nothing of who signs: the box
// refused the member until it started again
#[test]
fn a_disk_that_failed_once_leaves_no_member_refused() {
    let dir = tempfile::TempDir::new().unwrap();
    let keys = Keys::generate().unwrap();
    let power = Arc::new(commonty_storage::boxes::Faults::default());
    let disk = Arc::new(DirStore::create_local(&dir.path().join("box")).unwrap().with_faults(power.clone()));
    let server = PieceServer::new(disk, SigningKey::from_bytes(&[1; 32]), &[keys.owner()], &[], &[], 1 << 30);
    power.crash_after(0);
    assert!(power.step().is_err());
    assert!(!server.signers(&keys.owner()).accepts(&keys.owner()), "with no disk nobody signs");
    power.disarm();
    assert!(server.signers(&keys.owner()).accepts(&keys.owner()));
}

#[test]
fn a_boxs_notes_to_itself_are_written_by_no_other() {
    let w = World::new(1);
    let owner = w.space(0, Arc::new(owner_signer(&w.keys)));
    for name in ["unsent", "unsent/x", "unsent/1/x"] {
        assert!(owner.put(name, b"1").is_err(), "{name}");
        assert!(!w.boxes[0].store.exists(name).unwrap(), "{name}");
    }
    // nor in the way of the folder
    w.boxes[0].store.put("unsent/1/x", b"1").unwrap();
}

// The store's own no reaches the asker as one, not as a disk that failed: a
// recovery commitment is not deleted. A build without home-loss protection
// (commonty_storage::protection) makes no commitment; the no its store still
// says is the account check's, here another owner's account under this one's name
#[test]
fn what_a_boxs_store_refuses_is_refused() {
    let w = World::new(1);
    let owner = w.space(0, Arc::new(owner_signer(&w.keys)));
    let why = if commonty_storage::protection::ON {
        owner.delete(&format!("{}{}", commonty_storage::recovery::PREFIX, "0".repeat(64))).unwrap_err()
    } else {
        let other = World::new(1);
        other.device("other").sync().unwrap();
        let theirs = other.boxes[0].store.get(commonty_storage::account::ACCOUNT).unwrap();
        owner.put(commonty_storage::account::ACCOUNT, &theirs).unwrap_err()
    };
    assert_eq!(why.kind(), std::io::ErrorKind::PermissionDenied, "{why}");
}

// The boxes hold other content under the name a bundle is about to go up under:
// they keep the pieces they have, and the bundle goes under a new name
#[test]
fn a_box_keeps_the_piece_it_has_and_the_device_sends_under_a_new_name() {
    a_name_already_held(false);
}

// the same through the path the app's uploader takes (upload.rs)
#[test]
fn the_uploader_sends_under_a_new_name_what_a_box_refuses() {
    a_name_already_held(true);
}

fn a_name_already_held(uploader: bool) {
    let w = World::new(3);
    let mut c = w.device("phone");
    c.put("zero.txt", b"zero").unwrap();
    c.sync().unwrap();
    let one = data(40_000, 1);
    c.put("one.txt", &one).unwrap();
    // closed and named, not sent
    c.upload_elsewhere = true;
    c.sync().unwrap();
    let job = c.take_upload().unwrap();
    let id = job.bundle();
    let held: Vec<(String, Vec<u8>)> = (0..3)
        .map(|i| (piece_name(&id, 2, 1, i), commonty_storage::piece::make(&id, i, 2, 1, &data(30_000, 50 + i as u64)).0))
        .collect();
    for b in 0..3 {
        let space = w.space(b, c.device_key());
        for (name, piece) in &held {
            space.put(name, piece).unwrap();
        }
    }
    if uploader {
        let job = job.prepare().unwrap();
        assert!(c.start_upload(&job).unwrap());
        let refused = job.send().unwrap_err();
        c.upload_failed(&job, &refused).unwrap();
        let job = c.take_upload().unwrap().prepare().unwrap();
        assert_ne!(job.bundle(), id);
        assert!(c.start_upload(&job).unwrap());
        job.send().unwrap();
        c.finish_upload(job).unwrap();
    }
    c.upload_elsewhere = false;
    c.sync().unwrap();
    let report = c.sync().unwrap();
    assert_eq!((report.flush, c.waiting_uploads()), (None, 0));
    assert!(!c.cat.bundles.contains_key(&id), "sent under the name the boxes hold");
    for b in &w.boxes {
        for (name, piece) in &held {
            assert_eq!(b.store.get(name).unwrap(), *piece, "a box gave up the piece it had");
        }
    }
    let mut new = w.device("new");
    new.sync().unwrap();
    assert_eq!(new.get("zero.txt").unwrap(), b"zero");
    assert_eq!(new.get("one.txt").unwrap(), one);
}

// One bundle's name sent twice with other content, from a folder put back as
// it was: `first` and `second` are the boxes' room at each upload, by which
// the pieces are placed. Whatever the boxes hold then, every file reads back
// from them, on the device itself, on another that knew the first content, and
// on a new one, also after the boxes' own repair
fn two_contents_under_one_name(first: [u64; 3], second: [u64; 3], uploader: bool) {
    use std::{fs, path::Path};
    let what = format!("room {first:?} then {second:?}, uploader {uploader}");
    let w = World::new(3);
    let dir = w.dir.path().join("phone");
    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for e in fs::read_dir(from).unwrap().map(Result::unwrap) {
            let to = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() { copy(&e.path(), &to) } else { fs::copy(e.path(), to).unwrap(); }
        }
    }
    let attach = |c: &mut Client, room: [u64; 3]| w.attach_with(c, room.map(Some).to_vec());
    let send = |c: &mut Client| {
        if uploader {
            c.upload_elsewhere = true;
            c.seal_open().unwrap();
            for _ in 0..3 {
                let Some(job) = c.take_upload() else { break };
                let job = job.prepare().unwrap();
                assert!(c.start_upload(&job).unwrap());
                match job.send() {
                    Ok(()) => drop(c.finish_upload(job).unwrap()),
                    Err(e) => c.upload_failed(&job, &e).unwrap(),
                }
            }
            c.upload_elsewhere = false;
        }
        c.sync().unwrap();
        let report = c.sync().unwrap();
        assert_eq!((report.flush, c.waiting_uploads()), (None, 0), "{what}");
    };
    let (one, two, three) = (vec![1u8; 3000], vec![2u8; 5000], vec![3u8; 4000]);

    let mut c = Client::create(&dir, "phone", Keys::from_master(*w.keys.master())).unwrap();
    attach(&mut c, first);
    c.put("zero.txt", b"zero").unwrap();
    c.sync().unwrap();
    c.put("one.txt", &one).unwrap();
    c.save().unwrap();
    drop(c);
    let kept = w.dir.path().join("kept");
    copy(&dir, &kept);
    let mut c = Client::open(&dir).unwrap();
    attach(&mut c, first);
    c.put("two.txt", &two).unwrap();
    send(&mut c);
    let mut other = w.device("laptop");
    other.sync().unwrap();
    assert_eq!(other.get("two.txt").unwrap(), two, "{what}");
    drop(c);

    fs::remove_dir_all(&dir).unwrap();
    copy(&kept, &dir);
    let mut c = Client::open(&dir).unwrap();
    attach(&mut c, second);
    c.put("three.txt", &three).unwrap();
    send(&mut c);
    drop(c);

    for round in 0..3 {
        // from the boxes, not from a copy the device kept
        fs::remove_dir_all(dir.join("cache")).unwrap();
        fs::create_dir_all(dir.join("cache")).unwrap();
        let mut c = Client::open(&dir).unwrap();
        w.attach(&mut c);
        for (name, bytes) in [("zero.txt", &b"zero"[..]), ("one.txt", &one), ("three.txt", &three)] {
            assert_eq!(c.get(name).map_err(|e| e.to_string()).as_deref(), Ok(bytes), "{what}, round {round}: {name} on the phone");
        }
        for f in ["cache", "keep"] {
            let kept = w.dir.path().join("laptop").join(f);
            if kept.exists() {
                fs::remove_dir_all(&kept).unwrap();
                fs::create_dir_all(&kept).unwrap();
            }
        }
        let mut other = Client::open(&w.dir.path().join("laptop")).unwrap();
        w.attach(&mut other);
        assert_eq!(other.get("two.txt").map_err(|e| e.to_string()).as_deref(), Ok(&two[..]), "{what}, round {round}: two.txt on the laptop");
        other.sync().unwrap();
        for (name, bytes) in [("zero.txt", &b"zero"[..]), ("one.txt", &one), ("two.txt", &two), ("three.txt", &three)] {
            assert_eq!(other.get(name).map_err(|e| e.to_string()).as_deref(), Ok(bytes), "{what}, round {round}: {name} on the laptop");
        }
        let mut new = w.device(&format!("new{round}"));
        new.sync().unwrap();
        for (name, bytes) in [("one.txt", &one), ("two.txt", &two), ("three.txt", &three)] {
            assert_eq!(new.get(name).map_err(|e| e.to_string()).as_deref(), Ok(&bytes[..]), "{what}, round {round}: {name} on a new device");
        }
        w.repair(&[0, 1, 2], false);
    }
}

// every piece to the box it went to before
#[test]
fn a_name_used_twice_in_the_same_order_of_boxes_loses_no_file() {
    for uploader in [true, false] {
        two_contents_under_one_name([3, 2, 1], [3, 2, 1], uploader);
    }
}

// every piece to another box than the first time: no box holds the name it is
// given
#[test]
fn a_name_used_twice_in_another_order_of_boxes_loses_no_file() {
    for uploader in [true, false] {
        two_contents_under_one_name([3, 2, 1], [1, 3, 2], uploader);
    }
}

// a box that does not say its room at one of the two: another ratio, other names
#[test]
fn a_name_used_twice_in_another_ratio_loses_no_file() {
    for uploader in [true, false] {
        two_contents_under_one_name([3, 2, 1], [3, 2, 0], uploader);
        two_contents_under_one_name([3, 2, 0], [3, 2, 1], uploader);
    }
}

// A box keeps the stripe record it has from one that names other content, sent
// by the owner's device or by another box; the same content's record with other
// holders is taken from both
#[test]
fn a_box_keeps_its_record_from_one_that_names_other_content() {
    let w = World::new(3);
    let mut c = w.device("laptop");
    c.put("a", &data(500_000, 3)).unwrap();
    c.flush().unwrap();
    let st = c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let name = commonty_storage::stripe::stripe_name(&st.bundle, st.k, st.m);
    let held = w.boxes[1].store.get(&name).unwrap();
    let mut other = st.clone();
    other.rev += 5;
    other.fingerprints[0][0] ^= 1;
    other.sign(c.device_key().as_ref());
    let mut moved = st.clone();
    moved.rev += 1;
    moved.holders.pop();
    moved.sign(c.device_key().as_ref());
    let device = w.space(1, c.device_key());
    let sibling = w.space(1, Arc::new(w.boxes[0].key.clone()));
    for from in [&device, &sibling] {
        let why = from.put(&name, &other.encode()).unwrap_err().to_string();
        assert!(why.contains(commonty_storage::stripe::OTHER_PIECE), "{why}");
        assert_eq!(w.boxes[1].store.get(&name).unwrap(), held);
    }
    for from in [&device, &sibling] {
        moved.rev += 1;
        from.put(&name, &moved.encode()).unwrap();
        assert_eq!(w.boxes[1].store.get(&name).unwrap(), moved.encode());
    }
}

// box 1 holds `held`; what it says to `new` under the same name, from the
// device and from another box, and which of the two it has then
fn record_over_another(w: &World, device: Arc<dyn KeySigner>, held: &Stripe, new: &Stripe) -> [Result<(), String>; 2] {
    let name = commonty_storage::stripe::stripe_name(&held.bundle, held.k, held.m);
    let sibling: Arc<dyn KeySigner> = Arc::new(w.boxes[0].key.clone());
    [device, sibling].map(|signer| {
        w.boxes[1].store.put(&name, &held.encode()).unwrap();
        let said = w.space(1, signer).put(&name, &new.encode()).map_err(|e| e.to_string());
        let now = w.boxes[1].store.get(&name).unwrap();
        assert!(now == if said.is_ok() { new.encode() } else { held.encode() }, "{said:?}");
        said
    })
}

// A record a removed device signed counts for nobody: one of other content
// that counts takes its name, whatever number the old one has. Never the other
// way round
#[test]
fn a_removed_devices_record_gives_way_to_one_that_counts() {
    use commonty_storage::client::{finish_join_with, request_join, Access};
    let w = World::new(3);
    let mut laptop = w.device("laptop");
    laptop.put("doc", &data(200_000, 9)).unwrap();
    laptop.sync().unwrap();
    let mut laptop = Client::open(&w.dir.path().join("laptop")).unwrap();
    w.attach(&mut laptop);
    laptop.sync().unwrap();
    let rec = commonty_storage::catalog::BoxRec {
        place: place_id(&w.boxes[0].key.verifying_key().to_bytes()),
        path: "net:box0".into(),
        region: w.boxes[0].region.clone(),
        home: w.boxes[0].home.clone(),
        name: "box0".into(),
    };
    let phone_dir = w.dir.path().join("phone");
    let stranger: Arc<dyn PieceStore> = Arc::new(w.remote(0, &key(63)));
    let code = request_join(&phone_dir, "phone", stranger.clone(), &rec).unwrap();
    laptop.approve(&code).unwrap();
    let reopen = |a: Access| Some(Arc::new(w.space(0, a.signer)) as Arc<dyn PieceStore>);
    let (phone, _) = finish_join_with(&phone_dir, stranger, &reopen).unwrap();
    let good = laptop.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let mut theirs = good.clone();
    theirs.fingerprints[0][0] ^= 1;
    theirs.rev += 50;
    theirs.sign(phone.device_key().as_ref());

    let refused = |said: [Result<(), String>; 2]| said.iter().all(|s| s.as_ref().is_err_and(|e| e.contains(commonty_storage::stripe::OTHER_PIECE)));
    let said = record_over_another(&w, laptop.device_key(), &theirs, &good);
    assert!(refused(said.clone()), "while the phone is a device: {said:?}");
    laptop.revoke("phone").unwrap();
    let said = record_over_another(&w, laptop.device_key(), &theirs, &good);
    assert_eq!(said, [Ok(()), Ok(())]);
    let [by_device, by_box] = record_over_another(&w, laptop.device_key(), &good, &theirs);
    assert!(by_device.is_err() && by_box.is_err());

    // one whose own piece this box holds stays: the file may have no other
    let mut theirs = good.clone();
    theirs.sign(phone.device_key().as_ref());
    let mut other = good.clone();
    other.fingerprints.iter_mut().for_each(|f| f[0] ^= 1);
    other.sign(laptop.device_key().as_ref());
    assert!(!w.boxes[1].store.list("pieces/").unwrap().is_empty());
    let said = record_over_another(&w, laptop.device_key(), &theirs, &other);
    assert!(refused(said.clone()), "{said:?}");

    // a piece that cannot be read is not a missing one: nothing is replaced
    let unread = |said: &[Result<(), String>; 2]| said.iter().all(|s| s.as_ref().is_err_and(|e| !e.contains(commonty_storage::stripe::OTHER_PIECE)));
    let disk = w.boxes[1].disk.root();
    let space = disk.join(commonty_storage::boxes::owner_prefix(&w.keys.owner()));
    for i in 0..good.n() {
        let at = space.join(commonty_storage::stripe::piece_name(&good.bundle, good.k, good.m, i));
        if at.exists() {
            std::fs::rename(&at, w.dir.path().join("piece")).unwrap();
            std::fs::create_dir(&at).unwrap();
        }
    }
    let said = record_over_another(&w, laptop.device_key(), &theirs, &other);
    assert!(unread(&said), "{said:?}");
}

// A second device of `laptop`'s owner
fn phone_beside(w: &World, laptop: &mut Client) -> Client {
    use commonty_storage::client::{finish_join_with, request_join, Access};
    let rec = commonty_storage::catalog::BoxRec {
        place: place_id(&w.boxes[0].key.verifying_key().to_bytes()),
        path: "net:box0".into(),
        region: w.boxes[0].region.clone(),
        home: w.boxes[0].home.clone(),
        name: "box0".into(),
    };
    let dir = w.dir.path().join("phone");
    let stranger: Arc<dyn PieceStore> = Arc::new(w.remote(0, &key(63)));
    let code = request_join(&dir, "phone", stranger.clone(), &rec).unwrap();
    laptop.approve(&code).unwrap();
    let reopen = |a: Access| Some(Arc::new(w.space(0, a.signer)) as Arc<dyn PieceStore>);
    let (mut phone, _) = finish_join_with(&dir, stranger, &reopen).unwrap();
    w.attach(&mut phone);
    phone.sync().unwrap();
    phone
}

// A removed device's file, its record not signed again on two boxes or on any, and a record
// of other content that counts sent to every box under its name: the file is
// read after repairs and syncs, whichever comes first
#[test]
fn a_removed_devices_file_outlives_another_record_of_its_name() {
    for (repair_first, away) in [(false, 0..3), (true, 0..3), (false, 1..3), (true, 1..3)] {
        let w = World::new(3);
        let mut laptop = w.device("laptop");
        laptop.put("zero", b"zero").unwrap();
        laptop.sync().unwrap();
        let mut phone = phone_beside(&w, &mut laptop);
        let doc = data(300_000, 21);
        phone.put("doc", &doc).unwrap();
        phone.sync().unwrap();
        laptop.sync().unwrap();
        let by_phone = phone.device_key().public();
        let good = phone.cat.bundles.values().filter_map(|b| b.stripe.clone()).find(|s| s.signer == by_phone).unwrap();
        let name = commonty_storage::stripe::stripe_name(&good.bundle, good.k, good.m);
        let mut other = good.clone();
        other.rev += 5;
        other.fingerprints.iter_mut().for_each(|f| f[0] ^= 1);
        other.sign(laptop.device_key().as_ref());
        laptop.revoke("phone").unwrap();
        for b in &w.boxes[away.clone()] {
            b.store.put(&name, &good.encode()).unwrap();
        }
        for b in 0..3 {
            assert!(w.space(b, laptop.device_key()).put(&name, &other.encode()).is_err(), "box {b}");
        }
        for _ in 0..3 {
            if repair_first {
                w.repair(&[0, 1, 2], false);
            }
            laptop.sync().unwrap();
            w.repair(&[0, 1, 2], false);
        }
        let mut new = w.device("new");
        new.sync().unwrap();
        assert_eq!(new.get("doc").unwrap(), doc, "repair first: {repair_first}, away {away:?}");
    }
}

// A signer this box's account does not name may be a device it has not heard
// of yet: its record stays
#[test]
fn a_record_of_a_device_the_box_has_not_heard_of_stays() {
    let w = World::new(3);
    let mut c = w.device("laptop");
    c.put("a", &data(500_000, 3)).unwrap();
    c.flush().unwrap();
    let mine = c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let mut newer = mine.clone();
    newer.fingerprints[0][0] ^= 1;
    newer.sign(&key(55));
    let said = record_over_another(&w, c.device_key(), &newer, &mine);
    assert!(said.iter().all(|s| s.as_ref().is_err_and(|e| e.contains(commonty_storage::stripe::OTHER_PIECE))), "{said:?}");
}

// Two puts under one name on box 0 with its disk busy: each has looked at what
// is held, where it can, before either writes
fn put_while_the_disk_waits(w: &World, name: &str, puts: [(&dyn KeySigner, Vec<u8>); 2]) -> [Status; 2] {
    let b = &w.boxes[0];
    let marker = std::fs::File::options().read(true).write(true).open(b.disk.root().join("commonty-box")).unwrap();
    let busy = commonty_storage::boxes::exclusive_file_lock(marker).unwrap();
    let name = o(name);
    std::thread::scope(|scope| {
        let said = puts.map(|(signer, body)| {
            let server = &b.server;
            let req = Request::new(Op::Put, &name, 0, 0, server.key(), body);
            let put = scope.spawn(move || ask_raw(server, signer, req, now() + 1).0.status);
            std::thread::sleep(std::time::Duration::from_millis(300));
            put
        });
        drop(busy);
        said.map(|p| p.join().unwrap())
    })
}

// The owner's device and another box send records of two contents under one
// name at once: one is taken, the other refused, whichever comes first
#[test]
fn of_two_records_put_under_one_name_at_once_one_is_kept() {
    let w = World::new(3);
    let mut c = w.device("laptop");
    c.put("a", &data(500_000, 3)).unwrap();
    c.flush().unwrap();
    let st = c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let name = commonty_storage::stripe::stripe_name(&st.bundle, st.k, st.m);
    let mut other = st.clone();
    other.fingerprints[0][0] ^= 1;
    other.sign(c.device_key().as_ref());
    let (device, sibling) = (c.device_key(), &w.boxes[1].key);
    for device_first in [true, false] {
        w.boxes[0].store.delete(&name).unwrap();
        let bodies = [st.encode(), other.encode()];
        let mut signers: [&dyn KeySigner; 2] = [device.as_ref(), sibling];
        if !device_first {
            signers.reverse();
        }
        let said = put_while_the_disk_waits(&w, &name, [(signers[0], bodies[0].clone()), (signers[1], bodies[1].clone())]);
        let taken: Vec<usize> = (0..2).filter(|i| said[*i] == Status::Ok).collect();
        assert_eq!(taken.len(), 1, "device first {device_first}: {said:?}");
        assert_eq!(said[1 - taken[0]], Status::Refused);
        assert!(w.boxes[0].store.get(&name).unwrap() == bodies[taken[0]], "what was taken is what is held");
    }
}

// The same with a keep record and a receipt: the newer one stays
#[test]
fn of_two_versions_put_at_once_the_newer_stays() {
    let w = World::new(3);
    let owner = owner_signer(&w.keys);
    let name = keep_name(&[3; 32], 2, 1);
    let keep = |rev: u64| {
        let mut kp = Keep { bundle: [3; 32], k: 2, m: 1, rev, seen: vec![], kept: vec![], signer: [0; 32], signature: [0; 64] };
        kp.sign(w.keys.signer());
        kp.encode()
    };
    let said = put_while_the_disk_waits(&w, &name, [(&owner, keep(2)), (&owner, keep(1))]);
    assert_eq!(Keep::decode(&w.boxes[0].store.get(&name).unwrap()).unwrap().rev, 2, "{said:?}");

    let mut c = w.device("laptop");
    c.put("a", &data(500_000, 3)).unwrap();
    c.flush().unwrap();
    let st = c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let lease = Lease::of(w.keys.owner(), &st, 0).unwrap();
    let name = receipt_name(&st.bundle, st.k, st.m, 0);
    let receipt = |gen: u64| {
        let a = LocalArbiter::from_seed([42; 32]);
        let mut last = None;
        for g in 0..gen {
            assert!(a.claim(&lease, 1, 77, g, now()).granted());
            last = a.commit(&lease, 1, now());
        }
        last.unwrap().encode()
    };
    let sibling = &w.boxes[1].key;
    let said = put_while_the_disk_waits(&w, &name, [(sibling, receipt(3)), (sibling, receipt(2))]);
    assert!(w.boxes[0].store.get(&name).unwrap() == receipt(3), "{said:?}");
}

// Another box brings the piece the record names while the owner's device puts
// other bytes under its name: the record's piece stays
#[test]
fn of_two_pieces_put_at_once_the_records_own_stays() {
    let w = World::new(3);
    let mut c = w.device("laptop");
    c.put("a", &data(500_000, 3)).unwrap();
    c.flush().unwrap();
    let b = &w.boxes[0];
    let name = b.store.list("pieces/").unwrap()[0].clone();
    let piece = b.store.get(&name).unwrap();
    let (bundle, k, m, index) = commonty_storage_net::server::parse_piece_name(&name).unwrap();
    let other = commonty_storage::piece::make(&bundle, index, k, m, &data(3_000, 9)).0;
    b.store.delete(&name).unwrap();
    let device = c.device_key();
    let said = put_while_the_disk_waits(&w, &name, [(&w.boxes[1].key, piece.clone()), (device.as_ref(), other)]);
    assert!(b.store.get(&name).unwrap() == piece, "{said:?}");
}

// Both at once (#573 and #645): a bundle whose name the boxes hold with other
// content, and a chunk of it that does not open here. It is set apart once,
// never moved or tried again flush after flush; the file it alone held is
// named as not on the boxes, and its good chunk and the bundle beside it go up
#[test]
fn a_bundle_both_taken_and_damaged_is_set_apart_once_and_the_rest_goes_up() {
    use std::fs;
    let w = World::new(3);
    let dir = w.dir.path().join("phone");
    let open = || {
        let mut c = Client::open(&dir).unwrap();
        w.attach(&mut c);
        c
    };
    let save = |c: &mut Client, name: &str, bytes: &[u8]| {
        c.put(name, bytes).unwrap();
        c.save().unwrap();
    };
    let (one, three, four) = (vec![1u8; 3000], vec![3u8; 4000], vec![4u8; 4500]);

    let mut c = w.device("phone");
    save(&mut c, "zero.txt", b"zero");
    c.sync().unwrap();
    save(&mut c, "one.txt", &one);
    save(&mut c, "three.txt", &three);
    // closed and named, not sent; the boxes hold that name with other content
    c.upload_elsewhere = true;
    c.sync().unwrap();
    let taken = c.take_upload().unwrap().bundle();
    let held: Vec<(String, Vec<u8>)> = (0..3)
        .map(|i| (piece_name(&taken, 2, 1, i), commonty_storage::piece::make(&taken, i, 2, 1, &data(3_500, 50 + i as u64)).0))
        .collect();
    for b in 0..3 {
        let space = w.space(b, c.device_key());
        for (name, piece) in &held {
            space.put(name, piece).unwrap();
        }
    }
    c.upload_elsewhere = false;
    // beside it, a bundle of its own
    save(&mut c, "four.txt", &four);
    // the last chunk of the taken one (three.txt's) does not open here
    let cached = dir.join("cache").join(commonty_storage::stripe::hex(&taken));
    let mut bytes = fs::read(&cached).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&cached, &bytes).unwrap();

    let mut more = Vec::new();
    for _ in 0..4 {
        more.push(c.sync().unwrap().more);
    }
    assert!(more[1..].iter().all(|m| !m), "tried again flush after flush: {more:?}");
    assert_eq!(c.waiting_uploads(), 0);
    assert_eq!(c.files_not_on_boxes(), ["three.txt"]);
    // set apart where it was, not moved to a new name
    assert!(c.cat.bundles.contains_key(&taken));
    assert!(c.cat.condemned.contains_key(&taken));
    for b in &w.boxes {
        for (name, piece) in &held {
            assert_eq!(b.store.get(name).unwrap(), *piece, "a box gave up the piece it had");
        }
    }
    drop(c);

    // read from the boxes, not from the device's own copy
    fs::remove_dir_all(dir.join("cache")).unwrap();
    fs::create_dir_all(dir.join("cache")).unwrap();
    let c = open();
    for (name, bytes) in [("zero.txt", &b"zero"[..]), ("one.txt", &one), ("four.txt", &four)] {
        assert_eq!(c.get(name).map_err(|e| e.to_string()).as_deref(), Ok(bytes), "{name}");
    }
}

// Two devices putting other content under one piece's name at the same
// moment (a copied folder): one is taken, the other refused
#[test]
fn of_two_pieces_put_under_one_name_at_once_one_is_kept() {
    let w = World::new(1);
    let s = &w.boxes[0].server;
    let (me, owner) = (s.key(), owner_signer(&w.keys));
    for round in 0..40u8 {
        let bundle = [round; 32];
        let name = o(&commonty_storage::stripe::piece_name(&bundle, 2, 1, 0));
        let bodies = [1u8, 2].map(|byte| {
            commonty_storage::pipeline::pieces(&bundle, &[byte; 4000], 2, 1).unwrap().1.remove(0).file
        });
        let both = std::sync::Barrier::new(2);
        let said = std::thread::scope(|scope| {
            let put = bodies.clone().map(|body| {
                let req = Request::new(Op::Put, &name, 0, 0, me, body);
                let (both, owner) = (&both, &owner);
                scope.spawn(move || {
                    both.wait();
                    ask_raw(s, owner, req, now() + 1).0.status
                })
            });
            put.map(|p| p.join().unwrap())
        });
        let taken: Vec<usize> = (0..2).filter(|i| said[*i] == Status::Ok).collect();
        assert_eq!(taken.len(), 1, "round {round}: {said:?}");
        assert_eq!(said[1 - taken[0]], Status::Refused);
        assert!(w.boxes[0].disk.get(&name).unwrap() == bodies[taken[0]], "round {round}: what was taken is what is held");
    }
}

// Repair may put a lost piece on a box that holds another of the stripe, and
// a device may move one there: a box takes it, from another box and from the
// owner, keeps what it had, and refuses only other bytes under a name it has
#[test]
fn a_box_takes_a_second_piece_of_a_stripe_it_holds() {
    let w = World::new(3);
    let mut c = w.device("phone");
    c.put("f", &[5u8; 400_000]).unwrap();
    c.sync().unwrap();
    for (i, by_owner) in [(0usize, false), (1, true)] {
        let from = (i + 1) % 3;
        let had = w.boxes[i].store.list("pieces/").unwrap();
        let more = w.boxes[from].store.list("pieces/").unwrap();
        assert!(!had.is_empty() && more.iter().any(|n| !had.contains(n)));
        let signer: Arc<dyn KeySigner> = if by_owner { Arc::new(owner_signer(&w.keys)) } else { Arc::new(w.boxes[from].key.clone()) };
        let door = w.space(i, signer);
        for name in more.iter().filter(|n| !had.contains(n)) {
            let bytes = w.boxes[from].store.get(name).unwrap();
            door.put(name, &bytes).unwrap();
            door.put(name, &bytes).unwrap();
            assert!(w.boxes[i].store.get(name).unwrap() == bytes, "{name} by the owner {by_owner}");
        }
        assert!(had.iter().all(|n| w.boxes[i].store.exists(n).unwrap()));
    }
}

// A round over before the last record is no fault of the pass: the next goes
// on there, and with it every record has been looked at. The pass counts, as
// the last full read of each piece and as the one a start waits for
#[test]
#[allow(deprecated)] // fetch_update supports the repository's Rust 1.85 MSRV.
fn a_pass_with_a_round_cut_short_counts_as_whole() {
    let (w, listed) = World::listed(3);
    let mut c = w.device("laptop");
    for i in 0..4 {
        c.put(&format!("note{i}.txt"), &data(40_000, 60 + i)).unwrap();
        c.flush().unwrap();
    }
    c.sync().unwrap();
    let all = w.repairer(0, &listed).round().stripes;
    assert!(all >= 3, "{all}");
    let path = w.boxes[0].disk.root().join("repair-scan.json");
    let mut cut_short = 0;
    // over at each of the times a round looks at its clock
    for looks in 1..200 {
        let mut r = w.repairer(0, &listed);
        let _ = std::fs::remove_file(&path);
        let left = Arc::new(std::sync::atomic::AtomicUsize::new(looks));
        let clock = left.clone();
        r.round_clock = Some(Arc::new(move || {
            use std::sync::atomic::Ordering::SeqCst;
            match clock.fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1)) {
                Ok(_) => std::time::Duration::ZERO,
                Err(_) => commonty_storage::round::Round::MOST,
            }
        }));
        let cut = r.round();
        if cut.stripes >= all {
            break;
        }
        if cut.stripes == 0 {
            continue;
        }
        cut_short += 1;
        left.store(usize::MAX, std::sync::atomic::Ordering::SeqCst);
        let rest = r.round();
        assert!(!rest.scrub_pending, "cut at look {looks}: {cut:?} {rest:?}");
        let said: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(said["completed_since"].as_u64() > Some(0), "cut at look {looks}: {said}");
    }
    assert!(cut_short > 0, "no round was cut between records");
}

// The restore test over the boxes' real answers, with the recovery key's own
// signature and nothing else: whole, each fault named, no byte on a disk changed
#[test]
fn a_restore_test_reads_the_boxes_and_changes_nothing_on_them() {
    use commonty_storage::restore::{restore, Amount, Ask, Fault, Outcome, Places, Stop};
    let mut w = World::new(3);
    let mut c = w.device("laptop");
    c.put("docs/a.txt", b"first").unwrap();
    c.put("big.bin", &data(5_000_000, 3)).unwrap();
    c.flush().unwrap();
    c.put("docs/a.txt", b"second").unwrap();
    c.flush().unwrap();
    c.sync().unwrap();
    let ids: Vec<u64> = w.boxes.iter().map(|b| place_id(&b.key.verifying_key().to_bytes())).collect();
    let owner = w.keys.owner();
    let places = |signer: &Keys| -> Places {
        (0..3).map(|i| (ids[i], Arc::new(w.space(i, Arc::new(signer.signer().clone()))) as Arc<dyn PieceStore>)).collect()
    };
    fn files(dir: &std::path::Path, out: &mut std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                files(&e.path(), out);
            } else {
                out.insert(e.path(), std::fs::read(e.path()).unwrap());
            }
        }
    }
    let on_disks = || {
        let mut out = Default::default();
        for b in &w.boxes {
            files(&b.disk.root().join(owner_prefix(&owner)), &mut out);
        }
        out
    };
    let ask = |key: &Keys, places: &Places, account| {
        restore(&Ask { key, account, places, known: Default::default(), amount: Amount::Everything, now: now() })
    };
    let before = on_disks();
    assert!(before.len() > 6);
    let all = places(&w.keys);
    let r = ask(&w.keys, &all, None).unwrap();
    assert_eq!((r.outcome(), r.restored, r.older_restored), (Outcome::Good, 2, 1), "{:?}", r.lines());
    assert_eq!(on_disks(), before);

    // a stranger's key is refused by the boxes themselves
    let other = Keys::generate().unwrap();
    assert!(matches!(ask(&other, &places(&other), Some(owner)), Err(Stop::WrongKey | Stop::NoBoxAnswered)));

    // a piece gone from a disk, and one changed on it
    let s = c.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    let at = |i: u64| s.holders.iter().find(|h| h.piece == i).unwrap().place;
    let path = |i: u64| {
        let b = &w.boxes[ids.iter().position(|p| *p == at(i)).unwrap()];
        b.disk.root().join(owner_prefix(&owner)).join(piece_name(&s.bundle, s.k, s.m, i as u32))
    };
    let held = std::fs::read(path(0)).unwrap();
    std::fs::remove_file(path(0)).unwrap();
    let r = ask(&w.keys, &all, None).unwrap();
    assert_eq!((r.outcome(), r.faults), (Outcome::Weakened, vec![Fault::MissingPieces { place: at(0), pieces: 1 }]));
    let mut bad = held.clone();
    *bad.last_mut().unwrap() ^= 1;
    std::fs::write(path(0), bad).unwrap();
    let r = ask(&w.keys, &all, None).unwrap();
    assert_eq!((r.outcome(), r.faults), (Outcome::Weakened, vec![Fault::AlteredPieces { place: at(0), pieces: 1 }]));
    std::fs::write(path(0), held).unwrap();

    // a box that is off, dialed afresh (a stopped one still answers on a
    // connection it had)
    w.stop(1);
    let anew: Places = (0..3).map(|i| (ids[i], Arc::new(w.space(i, Arc::new(w.keys.signer().clone()))) as Arc<dyn PieceStore>)).collect();
    let r = ask(&w.keys, &anew, None).unwrap();
    assert_eq!((r.outcome(), r.faults), (Outcome::Weakened, vec![Fault::Silent { place: ids[1] }]));
}

// A removed device's record of other content under the name of `good`, and its
// pieces: names and bytes
fn others_record(good: &Stripe, phone: &Client) -> Vec<(String, Vec<u8>)> {
    let mut theirs = good.clone();
    let mut has = Vec::new();
    for i in 0..good.n() {
        let d = data(good.piece_len as usize, 70 + i as u64);
        let (file, fp) = commonty_storage::piece::make(&good.bundle, i, good.k, good.m, &d);
        theirs.fingerprints[i as usize] = fp;
        theirs.roots[i as usize] = commonty_storage::piece::root_of(&d);
        has.push((commonty_storage::stripe::piece_name(&good.bundle, good.k, good.m, i), file));
    }
    theirs.sign(phone.device_key().as_ref());
    has.push((commonty_storage::stripe::stripe_name(&good.bundle, good.k, good.m), theirs.encode()));
    has
}

// Box 2 has a record of other content under a file's name and refuses the good
// one: it gets no piece in any round and is no holder, so repair counts the
// piece as missing, until a fourth box gets it. No good piece goes
// anywhere, one that is there twice or on box 2 itself with them
#[test]
#[cfg_attr(feature = "home-loss-protection", ignore = "home-loss protection is on in this build: a box holds a pinned name to its value, so it has no other record of it")]
fn a_box_with_another_record_is_no_place_for_a_piece() {
    for (boxes, twice, its_own) in [(3, false, false), (3, true, false), (3, false, true), (4, false, false), (4, true, false)] {
        let said = format!("{boxes} boxes, twice {twice}, its own {its_own}");
        let w = World::new(boxes);
        let mut laptop = w.device("laptop");
        laptop.set_ratio("", 2, 1).unwrap();
        let doc = data(300_000, 21);
        laptop.put("doc", &doc).unwrap();
        laptop.sync().unwrap();
        let phone = phone_beside(&w, &mut laptop);
        laptop.sync().unwrap();
        let good = laptop.cat.bundles.values().filter_map(|b| b.stripe.clone()).max_by_key(|s| s.len).unwrap();
        let name = commonty_storage::stripe::stripe_name(&good.bundle, good.k, good.m);
        let whole = || -> std::collections::BTreeSet<(usize, u32)> {
            (0..boxes).flat_map(|i| (0..good.n()).map(move |p| (i, p))).filter(|(i, p)| commonty_storage::repair::good_piece(w.boxes[*i].store.as_ref(), &good, *p).is_some()).collect()
        };
        let place = |i: usize| place_id(&w.boxes[i].key.verifying_key().to_bytes());
        let Some(shut) = whole().iter().map(|(i, _)| *i).max() else { panic!("no piece") };
        let theirs = others_record(&good, &phone);
        let (record, pieces) = theirs.split_last().unwrap();
        for (p, (n, bytes)) in pieces.iter().enumerate() {
            let held = w.boxes[shut].store.get(n).ok();
            if let Some(b) = held.as_ref().filter(|_| twice) {
                w.boxes[(0..boxes).find(|i| *i != shut && whole().iter().any(|(at, _)| at == i)).unwrap()].store.put(n, b).unwrap();
            }
            if !(its_own && held.is_some()) {
                let _ = w.boxes[shut].store.delete(n);
                w.boxes[shut].store.put(n, bytes).unwrap_or_else(|e| panic!("{p}: {e}"));
            }
        }
        w.boxes[shut].store.put(&record.0, &record.1).unwrap();
        laptop.revoke("phone").unwrap();
        let before = whole();
        let live: Vec<usize> = (0..boxes).collect();
        let lists = |i: usize| w.boxes[i].store.get(&name).ok().and_then(|b| Stripe::decode(&b).ok()).filter(|s| s.content_commitment() == good.content_commitment()).map(|s| s.holders.iter().filter(|h| h.place == place(shut)).count());
        w.repair_report(&live, true);
        let r = w.repair_report(&live, true);
        assert_eq!(r.rebuilt, 0, "{said}: {r:?}");
        assert!(whole().is_superset(&before), "{said}: {before:?}, then {:?}", whole());
        let listed: Vec<_> = (0..boxes).filter(|i| *i != shut).filter_map(lists).collect();
        assert!(!listed.is_empty() && listed.iter().all(|n| *n == usize::from(its_own)), "{said}: {listed:?}");
        laptop.sync().unwrap();
        let short = boxes == 3 && !twice && !its_own;
        assert_eq!((r.missing_pieces > 0, r.short_stripes > 0), (short, short), "{said}: {r:?}");
        if boxes == 4 {
            let at: std::collections::BTreeSet<usize> = whole().iter().map(|(i, _)| *i).collect();
            assert_eq!(at.len(), 3, "{said}: {:?}", whole());
        }
        assert_eq!(laptop.get("doc").unwrap(), doc);
        let mut new = w.device("new");
        new.sync().unwrap();
        assert_eq!(new.get("doc").unwrap(), doc, "{said}");
    }
}

// Box 2 says it lost its piece, and not what record it has: it stays a holder
#[test]
#[cfg_attr(feature = "home-loss-protection", ignore = "home-loss protection is on in this build: a box holds a pinned name to its value, so it has no other record of it")]
fn a_box_that_does_not_say_its_record_stays_a_holder() {
    struct Untold(Arc<dyn PieceStore>, std::io::ErrorKind);
    impl PieceStore for Untold {
        fn put(&self, _: &str, _: &[u8]) -> std::io::Result<()> { Err(self.1.into()) }
        fn get(&self, name: &str) -> std::io::Result<Vec<u8>> {
            if name.starts_with("stripes/") { Err(self.1.into()) } else { self.0.get(name) }
        }
        fn get_range(&self, name: &str, at: u64, len: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(name, at, len) }
        fn exists(&self, name: &str) -> std::io::Result<bool> { self.0.exists(name) }
        fn delete(&self, name: &str) -> std::io::Result<()> { self.0.delete(name) }
        fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.0.list(prefix) }
        fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> { self.0.list_page(prefix, after, limit) }
        fn free(&self) -> std::io::Result<u64> { self.0.free() }
        fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
        fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
        fn takes_checkpoints(&self) -> std::io::Result<bool> { self.0.takes_checkpoints() }
        commonty_storage::no_retention!();
    }
    use std::io::ErrorKind::{ConnectionRefused, Other, TimedOut};
    let w = World::new(3);
    let mut laptop = w.device("laptop");
    laptop.put("doc", &data(300_000, 21)).unwrap();
    laptop.sync().unwrap();
    let phone = phone_beside(&w, &mut laptop);
    laptop.sync().unwrap();
    let good = laptop.cat.bundles.values().filter_map(|b| b.stripe.clone()).max_by_key(|s| s.len).unwrap();
    for (n, bytes) in others_record(&good, &phone) {
        let _ = w.boxes[2].store.delete(&n);
        w.boxes[2].store.put(&n, &bytes).unwrap();
    }
    laptop.revoke("phone").unwrap();
    let name = commonty_storage::stripe::stripe_name(&good.bundle, good.k, good.m);
    let there = place_id(&w.boxes[2].key.verifying_key().to_bytes());
    let lists = || Stripe::decode(&w.boxes[0].store.get(&name).unwrap()).unwrap().holders.iter().any(|h| h.place == there);
    for told in [Some(TimedOut), Some(ConnectionRefused), Some(Other), None] {
        assert!(lists(), "before {told:?}");
        let mut fleet = w.fleet(0);
        if let Some(e) = told {
            fleet.stores[2] = fleet.stores[2].take().map(|s| Arc::new(Untold(s, e)) as Arc<dyn PieceStore>);
        }
        let throttle = Throttle::new(0);
        let helpers = Helpers { spots: commonty_storage::repair::SPOT_EVERY, arbiter: &w.arbiter, throttle: &throttle, now: now(), full: commonty_storage::repair::FullCheck::ALWAYS,
            quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered };
        let signers = commonty_storage_net::service::signers_in(w.boxes[0].store.as_ref(), &w.keys.owner());
        run_box(&fleet, 0, &signers, &|_| 0, &helpers);
    }
    assert!(!lists(), "it said what record it has");
}
