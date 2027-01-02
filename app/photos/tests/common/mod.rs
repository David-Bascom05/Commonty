//! A phone away from home, for the tests: boxes whose own address swallows
//! every packet, behind a stand-in for the Cloudflare relay that answers after
//! a set delay and writes down what each was asked.
use commonty_app_photos::prelude::*;
use commonty_accounts_worker::{local::serve, service::Service};
use commonty_app_authn::Fake;
use commonty_app_core::commands::SignIn;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::*;
use commonty_storage::catalog::BoxRec;
use commonty_storage_net::{remote::{spec, Route}, server::PieceServer, wire::Request};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

// how long the relay waits for a box (workers/storage/worker.js)
const WAIT: Duration = Duration::from_secs(60);

pub struct Asked { pub at: Instant, pub place: usize, pub what: String }

#[derive(Default)]
pub struct Relay {
    boxes: Mutex<Vec<([u8; 32], Arc<PieceServer>, Arc<AtomicBool>)>>,
    // one round trip, in ms; a new connection costs two more (TCP, TLS)
    pub trip: AtomicU64,
    pub asked: Mutex<Vec<Asked>>,
    pub connections: AtomicU64,
    // boxes whose requests are taken and never answered, a bit each
    pub silent: AtomicU64,
}

impl Relay {
    fn start() -> (Arc<Relay>, String) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (me, url) = (Arc::new(Relay::default()), format!("http://{}", l.local_addr().unwrap()));
        let r = me.clone();
        std::thread::spawn(move || for s in l.incoming().flatten() {
            let r = r.clone();
            std::thread::spawn(move || r.connection(s));
        });
        (me, url)
    }

    fn pause(&self, trips: u64) { std::thread::sleep(Duration::from_millis(self.trip.load(SeqCst) * trips)); }

    fn connection(&self, s: TcpStream) -> Option<()> {
        s.set_nodelay(true).ok()?;
        self.connections.fetch_add(1, SeqCst);
        let mut r = BufReader::new(s.try_clone().ok()?);
        let mut first = true;
        loop {
            let (mut line, mut len) = (String::new(), 0);
            if r.read_line(&mut line).ok()? == 0 { return None; }
            loop {
                let mut h = String::new();
                r.read_line(&mut h).ok()?;
                if h.trim().is_empty() { break; }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") { len = v.trim().parse().ok()?; }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).ok()?;
            let at = Instant::now();
            self.pause(if std::mem::take(&mut first) { 3 } else { 1 });
            let path = line.split(' ').nth(1).unwrap_or_default();
            let found = path.strip_prefix("/relay/send/").and_then(|k| {
                self.boxes.lock().unwrap().iter().enumerate().find(|(_, b)| hex::encode(b.0) == k).map(|(i, b)| (i, b.1.clone(), b.2.load(SeqCst)))
            });
            let (status, answer) = match found {
                None => ("404 Not Found", vec![]),
                Some((place, server, up)) => {
                    let what = Request::open(&body).map(|(q, _)| format!("{:?} {} {} {}", q.op, q.name, q.a, q.b)).unwrap_or("?".into());
                    self.asked.lock().unwrap().push(Asked { at, place, what });
                    let mute = || self.silent.load(SeqCst) >> place & 1 == 1;
                    while mute() && at.elapsed() < WAIT { std::thread::sleep(Duration::from_millis(20)); }
                    if mute() { ("504 Gateway Timeout", b"that box did not answer".to_vec()) } else if up { ("200 OK", server.handle(&body)) } else { ("502 Bad Gateway", b"that box is not connected".to_vec()) }
                }
            };
            let mut w = &s;
            write!(w, "HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n", answer.len()).ok()?;
            w.write_all(&answer).ok()?;
        }
    }

    pub fn up(&self, place: usize, up: bool) { self.boxes.lock().unwrap()[place].2.store(up, SeqCst); }
}

// a listener whose queue is full: a connect waits until its own limit
fn swallows() -> (String, TcpListener, TcpStream) {
    extern "C" { fn listen(fd: i32, backlog: i32) -> i32; }
    use std::os::fd::AsRawFd;
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    // SAFETY: a listening socket of ours, its queue made shorter
    assert_eq!(unsafe { listen(l.as_raw_fd(), 0) }, 0);
    let at = l.local_addr().unwrap();
    let full = TcpStream::connect(at).unwrap();
    (format!("http://{at}"), l, full)
}

// days since 1970 of the 15th of month `m` (1 to 12) of year `y`
fn mid_month(y: i64, m: i64) -> i64 {
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + 14 - 719_468
}

// the library up to `n` photos, each an entry of its own in storage and a
// month's tiles in packs, sent ten entries at a time; no INDEX
fn without_index(laptop: &Device, n: usize, months: usize) {
    use commonty_photos_core::{library::Item, pack};
    laptop.with_client_mut(|c| {
        let named = |c: &commonty_storage::client::Client, p: &str| c.list().into_iter().map(|l| l.name).find(|n| n.starts_with(p)).unwrap();
        let first: Item = serde_json::from_slice(&c.get(&named(c, "photos/e/")).unwrap()).unwrap();
        let tile = { let p = c.get(&named(c, "photos/p/g/")).unwrap(); p[pack::table(&p).unwrap()[0].1.clone()].to_vec() };
        let mut of: std::collections::BTreeMap<i64, Vec<[u8; 32]>> = Default::default();
        for i in 1..n {
            let back = (i % months) as i64 + 1;
            let (y, m) = ((2023 * 12 + 10 - back).div_euclid(12), (2023 * 12 + 10 - back).rem_euclid(12) + 1);
            let id = *blake3::hash(&i.to_le_bytes()).as_bytes();
            let item = Item { id, fp: id, taken: mid_month(y, m) * 86_400 + i as i64, name: format!("{i}.jpg"), ..first.clone() };
            c.put(&format!("photos/e/{}", hex::encode(id)), &serde_json::to_vec(&item).unwrap()).unwrap();
            of.entry(y * 100 + m).or_default().push(id);
            if i % 10 == 0 { c.flush().unwrap(); }
        }
        for (month, ids) in of {
            let tiles: Vec<([u8; 32], &[u8])> = ids.iter().map(|id| (*id, tile.as_slice())).collect();
            for size in ["g", "g2"] { c.put(&format!("photos/p/{size}/{month}-0"), &pack::build(&tiles)).unwrap(); }
        }
        c.flush().map_err(|e| e.to_string())?;
        Ok(())
    }).unwrap();
}

pub struct Away {
    pub w: World,
    pub relay: Arc<Relay>,
    recovery: String,
    _kept: Vec<Box<dyn std::any::Any + Send>>,
}

impl Away {
    /// Three boxes, and a laptop whose library has `n` photos over `months`
    /// (at `home` the boxes' own addresses answer)
    pub fn new(n: usize, months: usize, home: bool) -> Away { Away::with(n, months, home, true) }
    /// The same with no INDEX in storage: an account whose devices never wrote one
    pub fn unindexed(n: usize, months: usize) -> Away { Away::with(n, months, false, false) }

    fn with(n: usize, months: usize, home: bool, index: bool) -> Away {
        commonty_storage_net::relay_budget::init(commonty_storage_net::relay_budget::DEVICE_FOR_NOW);
        commonty_app_photos::register();
        let tmp = tempfile::tempdir().unwrap();
        let (admin, public) = ssh_key(tmp.path());
        std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
        std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [public] }).to_string()).unwrap();
        let owner = [3; 32];
        let (addr, _) = serve(Service::new(owner, vec![public.clone()])).unwrap();
        let url = format!("http://{addr}");
        let mut w = World { url: url.clone(), owner, admins: vec![public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
        let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
        let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
        let laptop = Arc::new(w.device("laptop"));
        laptop.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
        let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
        let mine = laptop.with_client(|c| Ok(c.owner())).unwrap();

        let (relay, at) = Relay::start();
        let mut kept: Vec<Box<dyn std::any::Any + Send>> = vec![];
        for i in 0..3u8 {
            let key = ed25519_dalek::SigningKey::from_bytes(&[20 + i; 32]);
            let public = key.verifying_key().to_bytes();
            let disk = Arc::new(commonty_storage::boxes::DirStore::create(&w.tmp.path().join(format!("box{i}"))).unwrap());
            let server = Arc::new(PieceServer::new(disk, key.clone(), &[mine], &[], &[], 1 << 30));
            relay.boxes.lock().unwrap().push((public, server.clone(), Arc::new(AtomicBool::new(true))));
            let own = if home {
                let (url, held) = at_home(server, key);
                kept.push(held);
                url
            } else {
                let (url, l, full) = swallows();
                kept.push(Box::new((l, full)));
                url
            };
            w.boxes.push(BoxRec { place: place_id(&public), path: spec(&public, &[Route::Direct(own), Route::Relay(at.clone())]), region: format!("r{i}"), home: format!("h{i}"), name: format!("box{i}") });
        }
        // a box takes nothing signed in the second it started
        std::thread::sleep(Duration::from_millis(1100));
        laptop.with_client_mut(|c| {
            for b in &w.boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            Ok(())
        }).unwrap();
        laptop.after_unlock();
        let up = laptop.clone();
        std::thread::spawn(move || up.upload_loop());
        let files = (0..if index { n } else { 1 }).map(|i| {
            let img = image::RgbImage::from_fn(160, 120, |x, y| image::Rgb([x as u8 ^ i as u8, y as u8, (i >> 3) as u8]));
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).unwrap();
            (format!("{i}.jpg"), jpeg, 1_700_000_000 - (i % months) as i64 * 2_700_000 - i as i64)
        }).collect();
        laptop.photos_add(files).unwrap();
        if index { commonty_app_photos::photos::read_again(&laptop); } else { without_index(&laptop, n, months); }
        let began = Instant::now();
        // the sender needs the client too, and a box takes only so many requests in
        // two minutes: looked at now and then, never in a tight loop
        loop {
            let left = laptop.with_client(|c| Ok(c.cat.bundles.values().filter(|b| b.state != commonty_storage::catalog::BundleState::Stored).count())).unwrap();
            if left == 0 { break; }
            println!("[set-up] {left} bundles to send after {} s", began.elapsed().as_secs());
            assert!(began.elapsed() < Duration::from_secs(400), "not all sent");
            std::thread::sleep(Duration::from_secs(3));
            laptop.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
        }
        laptop.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
        laptop.lock(Why::Asked);
        Away { w, relay, recovery, _kept: kept }
    }

    /// A phone that has the account's list and nothing of Photos, locked
    pub fn phone(&self, name: &str) {
        let phone = self.w.device(name);
        phone.sign_in(&SignIn::Recovery { name: "david".into(), key: Zeroizing::new(self.recovery.clone()), pin: pin() }).unwrap();
        phone.after_unlock();
        assert!(phone.read_copy().unwrap().list().iter().any(|l| l.name.starts_with("photos/e/")), "no list");
        phone.lock(Why::Asked);
    }
}
