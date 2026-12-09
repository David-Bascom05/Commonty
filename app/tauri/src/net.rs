//! The app's own encrypted connections to the owner's boxes
//! (docs/design/app.md): core/storage/net's RemoteStore, straight to a box on a
//! shared network (Noise) or through the relay where it cannot, every
//! request signed by this device's key. Where the boxes are comes from the
//! storage Worker, signed with its key and checked by the client
//! (storage's locate.rs). None of it is the window's business
use commonty_app_core::sync::next_wait;
use commonty_storage::boxes::{PieceStore, Scoped};
use commonty_storage::client::Client;
use commonty_storage::keys::Key;
use commonty_storage::catalog::BoxRec;
use commonty_storage_net::arbiter::{fleet_boxes, Worker};
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{parse_spec, spec, Nearest, RemoteStore, Route};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A box on the network, left alone for a while after it did not answer
/// (core::sync::next_wait): while away every call fails at once, so a box
/// that is away costs one connect timeout, not one per call
pub struct Reach {
    inner: Arc<dyn PieceStore>,
    // (away until, the last wait in seconds)
    away: Mutex<(Option<Instant>, u64)>,
}

/// no answer at all, as opposed to an answer saying no
fn unanswered(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    matches!(
        e.kind(),
        ConnectionRefused
            | ConnectionReset
            | ConnectionAborted
            | NotConnected
            | TimedOut
            | HostUnreachable
            | NetworkUnreachable
            | AddrNotAvailable
    )
}

impl Reach {
    pub fn new(inner: Arc<dyn PieceStore>) -> Reach {
        Reach {
            inner,
            away: Mutex::new((None, 0)),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, (Option<Instant>, u64)> {
        self.away.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_away(&self) -> bool {
        self.state().0.is_some_and(|t| Instant::now() < t)
    }

    fn noted<T>(&self, r: io::Result<T>, answered_only: bool) -> io::Result<T> {
        let mut s = self.state();
        match &r {
            Ok(_) => *s = (None, 0),
            Err(e) if !answered_only || unanswered(e) => {
                let wait = next_wait(s.1);
                *s = (Some(Instant::now() + Duration::from_secs(wait)), wait);
            }
            Err(_) => *s = (None, 0),
        }
        r
    }

    fn call<T>(&self, f: impl FnOnce(&dyn PieceStore) -> io::Result<T>) -> io::Result<T> {
        if self.is_away() {
            return Err(io::Error::new(io::ErrorKind::NotConnected, "the box is away"));
        }
        self.noted(f(self.inner.as_ref()), true)
    }

    /// One try now, away or not: any failure counts as away
    pub fn probe(&self) -> bool {
        self.noted(self.inner.free(), false).is_ok()
    }

    /// A new network: every box is worth a try again
    pub fn reset(&self) {
        *self.state() = (None, 0);
    }
}

impl PieceStore for Reach {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.call(|s| s.put(name, bytes))
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.call(|s| s.get(name))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.call(|s| s.get_range(name, offset, len))
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.call(|s| s.exists(name))
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.call(|s| s.delete(name))
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.call(|s| s.list(prefix))
    }
    fn free(&self) -> io::Result<u64> {
        self.call(|s| s.free())
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.call(|s| s.space())
    }
}

type Reached = (Option<Key>, BTreeMap<u64, Arc<Reach>>);

#[derive(Default)]
pub struct Net {
    nearest: Arc<Nearest>,
    // relays whose Worker has been given the account this run
    told: Mutex<BTreeSet<String>>,
    // the boxes connected, by place, and the key they were reached with
    reached: Mutex<Reached>,
    // when the fleet's boxes were last taken from the storage Worker
    learned: Mutex<Option<Instant>>,
}

/// how often a device that knows boxes asks for the fleet's again
const LEARN_EVERY: Duration = Duration::from_secs(60 * 60);

/// The fleet's boxes as the storage Worker at `url` signed them with `key`
/// (docs/design/storage.md, Placement), as catalog records reached through it
pub fn fleet_records(url: &str, key: &Key, signer: Option<Arc<dyn commonty_storage::keys::KeySigner>>) -> Result<Vec<BoxRec>, String> {
    let unknown = commonty_storage::locate::UNKNOWN.to_string();
    // asked signed, the list carries where each box answers directly; a
    // device the Worker does not know yet gets the plain list
    let boxes = match signer {
        Some(s) => Worker::new(url, s).boxes_signed(key).or_else(|_| fleet_boxes(url, key))?,
        None => fleet_boxes(url, key)?,
    };
    Ok(boxes
        .into_iter()
        .map(|b| BoxRec {
            place: place_id(&b.key),
            // the box's own addresses first (on the same network, no
            // Cloudflare request per piece), the relay after
            path: spec(&b.key, &commonty_storage_net::remote::fleet_routes(&b.key, &b.addrs, url, &[])),
            region: unknown.clone(),
            home: unknown.clone(),
            name: b.name,
        })
        .collect())
}

impl Net {
    fn reached(&self) -> std::sync::MutexGuard<'_, Reached> {
        self.reached.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Every box in the catalog named by a network address, reached as this
    /// device reaches it now (its key, or the recovery key while the account
    /// does not list it yet). Called again after a sync: boxes another device
    /// added, and every box again once the device signs with its own key.
    /// How many boxes are on the network
    pub fn connect(&self, c: &mut Client) -> usize {
        let access = c.access();
        let me = access.signer.public();
        let mut reached = self.reached();
        if reached.0 != Some(me) {
            *reached = (Some(me), BTreeMap::new());
        }
        let mut n = 0;
        for b in c.cat.boxes.clone() {
            let Some((key, routes)) = parse_spec(&b.path) else {
                continue;
            };
            // the catalog's place is the key's: a record naming another is not taken
            if place_id(&key) != b.place {
                continue;
            }
            n += 1;
            if let Some(r) = reached.1.get(&b.place) {
                if c.store(b.place).is_none() {
                    c.attach(b.place, &b.region, &b.home, &b.name, r.clone());
                }
                continue;
            }
            if let Some(account) = &access.account {
                for r in &routes {
                    if let Route::Relay(base) = r {
                        let new = self
                            .told
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(base.clone());
                        if new {
                            if let Err(e) = Worker::new(base, access.signer.clone()).account(account) {
                                eprintln!("the Worker did not take the account: {e}");
                            }
                        }
                    }
                }
            }
            let remote = RemoteStore::new(key, access.signer.clone(), routes);
            let store: Arc<dyn PieceStore> = Arc::new(self.nearest.track(b.place, remote));
            let store: Arc<dyn PieceStore> = match access.owner {
                Some(owner) => Arc::new(Scoped::new(store, &owner)),
                None => store,
            };
            let reach = Arc::new(Reach::new(store));
            reached.1.insert(b.place, reach.clone());
            c.attach(b.place, &b.region, &b.home, &b.name, reach);
        }
        c.ranker = self.nearest.clone();
        n
    }

    /// The fleet's boxes put in the catalog, as the storage Worker signed
    /// them: at once while this device knows no box on the network, then at
    /// most hourly. How many were new
    pub fn learn(&self, c: &mut Client, url: Option<&str>, key: Option<&Key>) -> usize {
        let (Some(url), Some(key)) = (url, key) else { return 0 };
        let knows = c.cat.boxes.iter().any(|b| parse_spec(&b.path).is_some());
        let mut last = self.learned.lock().unwrap_or_else(|e| e.into_inner());
        if knows && last.is_some_and(|t| t.elapsed() < LEARN_EVERY) {
            return 0;
        }
        match fleet_records(url, key, Some(c.access().signer.clone())) {
            Ok(records) => {
                *last = Some(Instant::now());
                records
                    .into_iter()
                    .filter(|b| c.know_box(b.place, &b.path, &b.name).unwrap_or(false))
                    .count()
            }
            Err(e) => {
                eprintln!("the fleet's boxes, not heard: {e}");
                0
            }
        }
    }

    /// Every box tried at once, so the away ones are known before a sync
    /// and each costs at most one connect timeout, side by side. How many answered
    pub fn probe(&self) -> usize {
        let boxes: Vec<Arc<Reach>> = self.reached().1.values().cloned().collect();
        std::thread::scope(|s| {
            let tries: Vec<_> = boxes.iter().map(|b| s.spawn(|| b.probe())).collect();
            tries
                .into_iter()
                .map(|t| t.join().unwrap_or(false))
                .filter(|ok| *ok)
                .count()
        })
    }

    /// Whether the box at `place` answered this device when last tried
    pub fn answering(&self, place: u64) -> bool {
        self.reached().1.get(&place).is_some_and(|r| !r.is_away())
    }

    pub fn reset(&self) {
        for r in self.reached().1.values() {
            r.reset();
        }
    }

    /// Where the boxes are, as the Worker last signed it; kept as it was when
    /// it does not answer. Only with the Worker's key known to the client
    pub fn locate(&self, c: &mut Client) {
        if c.worker_key.is_none() {
            return;
        }
        let Some(base) = relay(c) else { return };
        match Worker::new(&base, c.device_key()).where_now() {
            Ok((seen, named)) => {
                if let Err(e) = c.take_where(seen, named) {
                    eprintln!("where the boxes are: {e}");
                }
            }
            Err(e) => eprintln!("where the boxes are, not heard: {e}"),
        }
    }
}

/// What the device's network is, as the routes it would use: the local
/// address towards the internet, IPv4 and IPv6. Sends nothing (a UDP
/// socket only picks its route); None where there is no network
pub fn network_now() -> Option<String> {
    let local = |bind: &str, to: &str| {
        let s = std::net::UdpSocket::bind(bind).ok()?;
        s.connect(to).ok()?;
        s.local_addr().ok().map(|a| a.ip().to_string())
    };
    let v4 = local("0.0.0.0:0", "192.0.2.1:9");
    let v6 = local("[::]:0", "[2001:db8::1]:9");
    (v4.is_some() || v6.is_some()).then(|| format!("{v4:?} {v6:?}"))
}

/// The Worker the boxes' relay is: it saw them connect
pub(crate) fn relay(c: &Client) -> Option<String> {
    c.cat
        .boxes
        .iter()
        .filter_map(|b| parse_spec(&b.path))
        .flat_map(|(_, routes)| routes)
        .find_map(|r| match r {
            Route::Relay(base) => Some(base),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devkey::HeldKey;
    use commonty_app_keystore::FileStore;
    use commonty_storage::boxes::DirStore;
    use commonty_storage::catalog::BoxRec;
    use commonty_storage::keys::{DeviceKey, Keys};
    use commonty_storage_net::remote::spec;
    use commonty_storage_net::server::PieceServer;
    use commonty_storage_net::service::direct;
    use ed25519_dalek::SigningKey;

    // one box on the loopback network, serving `owner`
    fn serve(rt: &tokio::runtime::Runtime, dir: &std::path::Path, owner: [u8; 32]) -> String {
        let key = SigningKey::from_bytes(&[11; 32]);
        let disk = Arc::new(DirStore::create(dir).unwrap());
        let server = Arc::new(PieceServer::new(disk, key.clone(), &[owner], &[], &[], 1 << 30));
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr = listener.local_addr().unwrap();
        rt.spawn(direct(listener, server, key.clone()));
        // a box takes nothing signed in the second it started
        std::thread::sleep(std::time::Duration::from_millis(1100));
        spec(
            &key.verifying_key().to_bytes(),
            &[Route::Direct(format!("http://{addr}"))],
        )
    }

    fn add(c: &mut Client, spec: &str) {
        let (key, _) = parse_spec(spec).unwrap();
        c.cat.boxes.push(BoxRec {
            place: place_id(&key),
            path: spec.to_string(),
            region: "r".into(),
            home: "h".into(),
            name: "box".into(),
        });
        c.save().unwrap();
    }

    #[test]
    fn the_app_lists_and_opens_another_devices_files_from_a_real_box() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        // the owner's laptop, on the command line, saves a file to the box
        let (mut laptop, recovery) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
        let spec = serve(&rt, &tmp.path().join("box"), laptop.owner());
        add(&mut laptop, &spec);
        let net = Net::default();
        assert_eq!(net.connect(&mut laptop), 1);
        laptop.put("letters/one.txt", b"from the laptop").unwrap();
        laptop.sync().unwrap();
        drop(laptop);

        // the app on an older device of the same owner: master key in a file,
        // the box in its catalog, its own key in the key store
        let app_dir = tmp.path().join("app");
        let keys = Keys::from_recovery(&recovery).unwrap();
        let mut old = Client::create(&app_dir, "phone", keys).unwrap();
        add(&mut old, &spec);
        drop(old);
        let store = FileStore::new(tmp.path().join("keys"));
        let device: Arc<dyn DeviceKey> = Arc::new(HeldKey::load(&store, Some("123456")).unwrap());
        let mut c = Client::open_with(&app_dir, device.clone()).unwrap();
        let net = Net::default();
        assert_eq!(net.connect(&mut c), 1);
        c.sync().unwrap();
        assert!(c.account().member(&device.public()).is_some());
        // reconnected with the device's own key now that the account lists it
        net.connect(&mut c);
        let names: Vec<String> = c.list().into_iter().map(|l| l.name).collect();
        assert_eq!(names, vec!["letters/one.txt".to_string()]);
        assert_eq!(c.get("letters/one.txt").unwrap(), b"from the laptop");
    }

    // a storage Worker that answers each request with `body`, `n` times
    fn worker_answering(body: String, n: usize) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for _ in 0..n {
                let (mut s, _) = l.accept().unwrap();
                // the whole request read before closing: Windows resets a
                // connection closed with bytes unread, and the client then
                // sees no answer
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    req.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&req).to_lowercase();
                    let whole = text.find("\r\n\r\n").is_some_and(|end| {
                        let len = text
                            .lines()
                            .find_map(|h| h.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        req.len() >= end + 4 + len
                    });
                    if n == 0 || whole {
                        break;
                    }
                }
                let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                s.write_all(head.as_bytes()).unwrap();
                s.write_all(body.as_bytes()).unwrap();
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    // A device that knows no box takes the fleet's from the storage Worker,
    // as its key signed them, reached through its relay; a list signed by
    // another key adds nothing (docs/design/storage.md, Placement)
    #[test]
    fn a_device_that_knows_no_box_takes_the_fleets_as_the_worker_signed_them() {
        use commonty_storage_net::arbiter::box_message;
        use ed25519_dalek::Signer;
        let worker = SigningKey::from_bytes(&[21; 32]);
        let liar = SigningKey::from_bytes(&[22; 32]);
        let list = |by: &SigningKey| {
            let key = SigningKey::from_bytes(&[11; 32]).verifying_key().to_bytes();
            let sig = by.sign(box_message("home1", &key, 7).as_bytes());
            serde_json::json!({ "boxes": [{ "name": "home1", "key": hex::encode(key), "at": 7, "sig": hex::encode(sig.to_bytes()) }] }).to_string()
        };
        let tmp = tempfile::tempdir().unwrap();
        let (mut c, _) = Client::init(&tmp.path().join("d"), "d").unwrap();
        let wk = worker.verifying_key().to_bytes();
        let lying = worker_answering(list(&liar), 1);
        assert_eq!(Net::default().learn(&mut c, Some(&lying), Some(&wk)), 0);
        assert!(c.cat.boxes.is_empty());
        let url = worker_answering(list(&worker), 2);
        let net = Net::default();
        assert_eq!(net.learn(&mut c, Some(&url), Some(&wk)), 1);
        let b = &c.cat.boxes[0];
        assert_eq!(b.name, "home1");
        assert_eq!(parse_spec(&b.path).unwrap().1, vec![Route::Relay(url.clone())]);
        // known now: not asked again within the hour, and kept across a restart
        assert_eq!(net.learn(&mut c, Some(&url), Some(&wk)), 0);
        assert_eq!(Net::default().learn(&mut c, Some(&url), Some(&wk)), 0);
        // without the Worker's key, nothing is asked
        let (mut d, _) = Client::init(&tmp.path().join("e"), "e").unwrap();
        assert_eq!(Net::default().learn(&mut d, Some(&url), None), 0);
        assert!(d.cat.boxes.is_empty());
    }

    // A box first known through the relay that later names its own
    // addresses: a device takes them, first, and keeps the relay after
    #[test]
    fn a_known_box_takes_the_addresses_it_names_later() {
        use commonty_storage_net::arbiter::{addrs_message, box_message};
        use ed25519_dalek::Signer;
        let worker = SigningKey::from_bytes(&[21; 32]);
        let boxk = SigningKey::from_bytes(&[11; 32]);
        let key = boxk.verifying_key().to_bytes();
        let list = |addrs: &[&str]| {
            let sig = worker.sign(box_message("home1", &key, 7).as_bytes());
            let addrs: Vec<String> = addrs.iter().map(|a| a.to_string()).collect();
            let asig = boxk.sign(addrs_message(&key, 3, &addrs).as_bytes());
            serde_json::json!({ "boxes": [{ "name": "home1", "key": hex::encode(key), "at": 7, "sig": hex::encode(sig.to_bytes()),
                "addrs": addrs, "addrs_at": 3, "addrs_sig": hex::encode(asig.to_bytes()) }] }).to_string()
        };
        let tmp = tempfile::tempdir().unwrap();
        let (mut c, _) = Client::init(&tmp.path().join("d"), "d").unwrap();
        let wk = worker.verifying_key().to_bytes();
        let url = worker_answering(list(&[]), 1);
        assert_eq!(Net::default().learn(&mut c, Some(&url), Some(&wk)), 1);
        assert_eq!(parse_spec(&c.cat.boxes[0].path).unwrap().1, vec![Route::Relay(url.clone())]);
        let again = worker_answering(list(&["http://192.168.1.21:7480"]), 1);
        assert_eq!(Net::default().learn(&mut c, Some(&again), Some(&wk)), 0);
        assert_eq!(
            parse_spec(&c.cat.boxes[0].path).unwrap().1,
            vec![Route::Direct("http://192.168.1.21:7480".into()), Route::Relay(url)]
        );
    }

    #[test]
    fn only_network_boxes_whose_place_is_their_key_are_connected() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut c, _) = Client::init(&tmp.path().join("d"), "d").unwrap();
        let key = [5u8; 32];
        let good = spec(&key, &[Route::Direct("http://127.0.0.1:9".into())]);
        add(&mut c, &good);
        c.cat.boxes.push(BoxRec {
            place: 1,
            path: good.replace("05", "06"),
            region: "r".into(),
            home: "h".into(),
            name: "liar".into(),
        });
        c.cat.boxes.push(BoxRec {
            place: 2,
            path: tmp.path().join("plain").to_string_lossy().into_owned(),
            region: "r".into(),
            home: "h".into(),
            name: "dir".into(),
        });
        assert_eq!(Net::default().connect(&mut c), 1);
        assert!(c.store(place_id(&key)).is_some());
        assert!(c.store(1).is_none());
    }
}

#[cfg(test)]
mod reach_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // a box that answers as told, counting the calls that reach it
    struct Fake {
        calls: AtomicUsize,
        fail: Mutex<Option<io::ErrorKind>>,
    }

    impl Fake {
        fn answer(&self) -> io::Result<()> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match *self.fail.lock().unwrap() {
                Some(k) => Err(io::Error::new(k, "no")),
                None => Ok(()),
            }
        }
    }

    impl PieceStore for Fake {
        fn put(&self, _: &str, _: &[u8]) -> io::Result<()> {
            self.answer()
        }
        fn get(&self, _: &str) -> io::Result<Vec<u8>> {
            self.answer().map(|_| vec![])
        }
        fn get_range(&self, _: &str, _: u64, _: u64) -> io::Result<Vec<u8>> {
            self.answer().map(|_| vec![])
        }
        fn exists(&self, _: &str) -> io::Result<bool> {
            self.answer().map(|_| true)
        }
        fn delete(&self, _: &str) -> io::Result<()> {
            self.answer()
        }
        fn list(&self, _: &str) -> io::Result<Vec<String>> {
            self.answer().map(|_| vec![])
        }
        fn free(&self) -> io::Result<u64> {
            self.answer().map(|_| 1)
        }
    }

    fn fake(fail: Option<io::ErrorKind>) -> (Arc<Fake>, Reach) {
        let f = Arc::new(Fake {
            calls: AtomicUsize::new(0),
            fail: Mutex::new(fail),
        });
        (f.clone(), Reach::new(f))
    }

    #[test]
    fn a_box_that_does_not_answer_is_left_alone_until_reset() {
        let (f, r) = fake(Some(io::ErrorKind::TimedOut));
        assert!(r.get("a").is_err());
        assert!(r.is_away());
        for _ in 0..10 {
            assert!(r.put("a", b"x").is_err());
            assert!(r.list("index/").is_err());
        }
        assert_eq!(f.calls.load(Ordering::SeqCst), 1, "away: no more tries");
        // back on a new network
        *f.fail.lock().unwrap() = None;
        r.reset();
        assert!(r.get("a").is_ok());
        assert!(!r.is_away());
    }

    #[test]
    fn an_answer_saying_no_is_not_away() {
        let (f, r) = fake(Some(io::ErrorKind::NotFound));
        assert!(r.get("a").is_err());
        assert!(r.get("a").is_err());
        assert!(!r.is_away());
        assert_eq!(f.calls.load(Ordering::SeqCst), 2);
        // a probe that fails at all counts
        assert!(!r.probe());
        assert!(r.is_away());
    }
}
