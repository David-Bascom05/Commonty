//! Two devices of one account, driven only as the app drives them
//! (docs/design/testing/storage-devices.md). The users service, a box with its
//! change feed, and two `Device`s run in this process over the loopback
//! network. A story does what a person or a program does (save, delete, lock,
//! unlock, let time pass, lose the box) and never calls `sync`, `flush` or the
//! storage client's own calls: what reaches the other device is what the app
//! itself would send.
//!
//! What the app does without being asked is here as app/tauri does it:
//! after_unlock behind an unlock (commands.rs, unlock), and the feed's and
//! the timer's loops (lib.rs). If those change, change `App`.
//!
//! The uploader is the one part a story schedules itself: `upload_loop` runs
//! once in a process, sleeps five seconds between looks and backs off up to
//! five minutes from a box that is away. `App::upload` is one pass of its
//! body; one story below runs the loop itself.
use crate::device::Device;
use crate::signin::Config;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_keystore::FileStore;
use commonty_storage::boxes::DirStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage_net::config::place_id;
use commonty_storage_net::link::{serve_with, BoxTrust, ALPN};
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::direct;
use commonty_transport::iroh::{Config as TransportConfig, IrohTransport};
use commonty_transport::{NodeKey, Roster};
use ed25519_dalek::SigningKey;
use std::collections::BTreeMap;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const PIN: &str = "654321";
/// An hour and the most jitter: the clock's sync of a device that follows a
/// box is due for certain (app/core's sync.rs)
const AN_HOUR: u64 = commonty_app_core::sync::SAFETY_EVERY + commonty_app_core::sync::SYNC_JITTER;
/// The most a story waits for something the app should do by itself
const SOON: Duration = Duration::from_secs(10);

fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(PIN.into()))
}

/// Waits for `what`, failing with its name. Nothing here depends on how long
/// it takes, only that it comes
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < SOON, "not within {SOON:?}: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The box's address, which can be taken away: while `down`, what is open is
/// cut and what comes is closed, as a box that lost power or a device that
/// lost its network sees it
struct Door {
    url: String,
    down: Arc<AtomicBool>,
    open: Arc<Mutex<Vec<TcpStream>>>,
}

impl Door {
    fn to(service: std::net::SocketAddr) -> Door {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let down = Arc::new(AtomicBool::new(false));
        let open: Arc<Mutex<Vec<TcpStream>>> = Default::default();
        let (d, o) = (down.clone(), open.clone());
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                if d.load(Ordering::SeqCst) {
                    continue;
                }
                let Ok(server) = TcpStream::connect(service) else { continue };
                // small requests and answers go at once, as on a real link
                let _ = (client.set_nodelay(true), server.set_nodelay(true));
                o.lock().unwrap().extend([client.try_clone().unwrap(), server.try_clone().unwrap()]);
                for (mut from, mut to) in [(client.try_clone().unwrap(), server.try_clone().unwrap()), (server, client)] {
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from, &mut to);
                        let _ = to.shutdown(Shutdown::Both);
                    });
                }
            }
        });
        Door { url, down, open }
    }

    fn set_down(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
        if down {
            for s in self.open.lock().unwrap().drain(..) {
                let _ = s.shutdown(Shutdown::Both);
            }
        }
    }
}

/// How the devices reach the box
#[derive(Clone, Copy, PartialEq)]
enum Reached {
    /// over the transport, with the change feed: signals arrive
    Feed,
    /// by its house address alone, through a door that can be shut: no
    /// signals, so only the app's clock brings changes
    Door,
}

struct World {
    tmp: tempfile::TempDir,
    url: String,
    owner: [u8; 32],
    admins: Vec<String>,
    boxes: Vec<BoxRec>,
    door: Option<Door>,
    /// the account's recovery key, once signed up
    recovery: std::cell::RefCell<String>,
    _rt: tokio::runtime::Runtime,
}

impl World {
    fn new(reached: Reached) -> World {
        let tmp = tempfile::tempdir().unwrap();
        let (_, admin_public) = crate::testing::ssh_key(tmp.path());
        let owner = [8; 32];
        let admins = vec![admin_public];
        let (addr, _service) = serve(Service::new(owner, admins.clone())).unwrap();
        let url = format!("http://{addr}");
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let key = SigningKey::from_bytes(&[80; 32]);
        let me = key.verifying_key().to_bytes();
        let disk = Arc::new(DirStore::create(&tmp.path().join("box")).unwrap());
        // the box takes the account's owner once the account is made: its
        // storage key is not known before
        let users = Arc::new(commonty_storage_net::removed::UsersLog::new(&url, owner, admins.clone()).every(0));
        let gate = Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(users), 0));
        let server = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30).with_roots(gate));
        // not just started: nothing to wait out before it takes requests
        server.restarted_at(0);
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let house = listener.local_addr().unwrap();
        let mut routes = Vec::new();
        let mut door = None;
        if reached == Reached::Feed {
            let hub = commonty_feed::Hub::new(NodeKey(me), Arc::new(commonty_storage_net::feed::BoxGate { servers: vec![server.clone()] }), None, None);
            server.set_feed(hub.clone());
            let mut c = TransportConfig::new(key.to_bytes(), Arc::new(BoxTrust { boxes: Roster::new(), servers: vec![server.clone()] }));
            c.alpns = vec![ALPN.to_vec(), commonty_feed::ALPN.to_vec()];
            c.bind = vec!["127.0.0.1:0".parse().unwrap()];
            let on_box = rt.block_on(IrohTransport::bind(c)).unwrap();
            routes.push(Route::Net(commonty_transport::Transport::addr(on_box.as_ref())));
            routes.push(Route::Direct(format!("http://{house}")));
            rt.spawn(serve_with(on_box, server.clone(), None, Some(hub)));
        } else {
            let d = Door::to(house);
            routes.push(Route::Direct(d.url.clone()));
            door = Some(d);
        }
        rt.spawn(direct(listener, server, key));
        let boxes = vec![BoxRec {
            place: place_id(&me),
            path: spec(&me, &routes),
            region: "r".into(),
            home: "h".into(),
            name: "box".into(),
        }];
        World { tmp, url, owner, admins, boxes, door, recovery: Default::default(), _rt: rt }
    }

    fn device(&self, name: &str) -> Arc<Device> {
        let dir = self.tmp.path().join(name);
        Arc::new(Device::with_parts(
            &dir,
            // the PIN file's Argon2 cheap, as the device's other tests have it
            Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            Config {
                transport: Arc::new(Http::new(&self.url)),
                owner: Some(self.owner),
                admins: self.admins.clone(),
                boxes: self.boxes.clone(),
                mail_url: None,
                mail_keys: vec![],
                names_key: None,
                users_url: None,
                storage_url: None,
                storage_key: None,
                transport_relays: Vec::new(),
                domain: "commonty.org".into(),
            },
            None,
            None,
        ))
    }

    /// A laptop that signed up with the fleet's first invite, and a phone it
    /// let into the account; both open
    fn two_devices(&self) -> (App, App) {
        self.two_devices_with(false)
    }

    fn two_devices_with(&self, laptop_loop: bool) -> (App, App) {
        let users = Users::http(&self.url, self.owner, self.admins.clone());
        let secret = new_secret().unwrap();
        crate::testing::first_invite(&users, &self.tmp.path().join("admin"), Speaker::public(&invite_key(&secret)));
        let laptop = self.device("laptop");
        laptop.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: "ann".into() }).unwrap();
        *self.recovery.borrow_mut() = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
        let laptop = App::open(laptop, laptop_loop);
        let phone = self.device("phone");
        let joining = phone.sign_in(&SignIn::Join { name: "ann".into(), pin: pin() }).unwrap().joining.unwrap();
        laptop.d.manage(&Manage::Approve { code: joining.code }).unwrap();
        assert!(phone.sign_in(&SignIn::Poll { pin: pin() }).unwrap().done);
        (laptop, App::open(phone, false))
    }
}

/// The app around a device: what it does by itself while it is open
struct App {
    d: Arc<Device>,
    quit: Arc<AtomicBool>,
    /// the story runs `upload_loop` itself, not `upload`
    real_loop: bool,
}

impl Drop for App {
    fn drop(&mut self) {
        if !self.quit.load(Ordering::SeqCst) {
            self.close();
        }
    }
}

impl App {
    fn open(d: Arc<Device>, real_loop: bool) -> App {
        let quit: Arc<AtomicBool> = Default::default();
        // lib.rs: a signal syncs what changed at once
        let (dev, q) = (d.clone(), quit.clone());
        std::thread::spawn(move || {
            while !q.load(Ordering::SeqCst) {
                let p = dev.feed.wait(Duration::from_millis(100));
                dev.sync_on_signal(&p, &|| {});
            }
        });
        let app = App { d, quit, real_loop };
        // locked, the loops find nothing to do until `unlock`
        if app.d.status().unlocked {
            app.uploader_on();
            app.timer();
        }
        app
    }

    /// The app quits: its loops end, and what it held in memory goes with it
    fn close(&self) {
        self.quit.store(true, Ordering::SeqCst);
        self.d.lock(Why::Asked);
    }

    /// Quit and started again over the same folder; locked stays locked
    fn restart(&mut self, w: &World, name: &str) {
        let locked = !self.d.status().unlocked;
        self.close();
        let d = w.device(name);
        if !locked {
            d.unlock_now(Some(PIN), &|k| d.check_standing(k.as_ref())).unwrap();
            d.after_unlock();
        }
        *self = App::open(d, self.real_loop);
    }

    /// The uploader started, as the app's is: from then on a sync leaves
    /// uploads to it
    fn uploader_on(&self) {
        if self.real_loop {
            let d = self.d.clone();
            std::thread::spawn(move || d.upload_loop());
            until("the uploader has the client", || self.d.with_client_mut_bg(|c| Ok(c.upload_elsewhere)).unwrap());
        } else {
            self.d.with_client_mut_bg(|c| {
                c.upload_elsewhere = true;
                Ok(())
            })
            .unwrap();
        }
    }

    /// One pass of `upload_loop`'s body over everything waiting; a box away
    /// leaves the rest for the next pass
    fn upload(&self) {
        self.upload_while(|| {});
    }

    /// The same, with `sending` run while a bundle's pieces are on their way
    /// and the client is free: what the other loops may do meanwhile. The
    /// steps of send.rs's `send_round`, in its order: seal, upload, tell
    fn upload_while(&self, sending: impl Fn()) {
        assert!(!self.real_loop);
        let Ok(count) = self.d.with_client_mut_bg(|c| {
            c.seal_open().map_err(|e| e.to_string())?;
            Ok(c.writes().now().count)
        }) else {
            return;
        };
        let mut uploaded = false;
        while let Ok(Some(job)) = self.d.with_client_mut_bg(|c| Ok(c.take_upload_after(None))) {
            let step = || -> Result<(), String> {
                let p = job.prepare().map_err(|e| e.to_string())?;
                if !self.d.with_client_mut_bg(|c| c.start_upload(&p).map_err(|e| e.to_string()))? {
                    return Ok(());
                }
                p.send().map_err(|e| e.to_string())?;
                sending();
                self.d.with_client_mut_bg(|c| c.finish_upload(p).map_err(|e| e.to_string())).map(|_| ())
            };
            if step().is_err() {
                return;
            }
            uploaded = true;
        }
        self.d.with_client_away(|c| {
            // nothing to upload (a delete): a flush commits it
            if !uploaded {
                let _ = c.flush();
            }
            let _ = c.send_catalog(count);
        });
    }

    fn waiting(&self) -> usize {
        self.d.with_client_mut_bg(|c| Ok(c.waiting_uploads())).unwrap()
    }

    /// One turn of lib.rs's 15-second loop: the idle lock and the clock's
    /// sync if due
    fn timer(&self) {
        self.d.tick();
        self.d.sync_if_due(crate::net::network_now());
    }

    /// Everything saved here up on the box and the others told where, by the
    /// uploader alone
    fn send(&self) {
        self.upload();
        assert_eq!(self.waiting(), 0, "not uploaded");
    }

    /// The window in front for another hour: the clock's sync, run. A turn
    /// that finds the client out (a signal's sync) leaves it due, and the
    /// next turn takes it, as the app's loop does 15 seconds on
    fn an_hour_passes(&self) {
        {
            let mut inner = self.d.inner();
            inner.synced = inner.synced.saturating_sub(AN_HOUR);
        }
        until("the clock's sync", || {
            self.d.tick();
            self.d.sync_if_due(crate::net::network_now())
        });
    }

    /// The network lost and found: the app's loop sees another network
    fn network_changes(&self, to: &str) {
        self.d.tick();
        self.d.sync_if_due(Some(to.into()));
    }

    fn lock(&self) {
        self.d.lock(Why::Asked);
    }

    /// The window's unlock (commands.rs)
    fn unlock(&self) {
        let d = &self.d;
        d.unlock_now(Some(PIN), &|k| d.check_standing(k.as_ref())).unwrap();
        self.uploader_on();
        d.after_unlock();
        self.timer();
    }

    /// A program's `commonty files put` (app/tauri's agent.rs)
    fn put(&self, name: &str, bytes: &[u8]) {
        self.d
            .with_client_mut(|c| {
                c.put(name, bytes).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            })
            .unwrap();
    }

    /// A program's `commonty files delete`
    fn delete(&self, name: &str) {
        self.d
            .with_client_mut(|c| {
                c.delete(name).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            })
            .unwrap();
    }

    /// A synced folder's or photo backup's save (Device::save_locked)
    fn capture(&self, name: &str, bytes: &[u8]) {
        self.d.save_locked(name, bytes).unwrap();
    }

    /// The files screen: every name with its bytes, read as the window reads
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        self.d
            .things()
            .unwrap_or_default()
            .into_iter()
            .filter(|t| !t.name.starts_with('.'))
            .filter_map(|t| self.d.get_file(&t.name).ok().map(|b| (t.name, b)))
            .collect()
    }

    fn shows(&self, name: &str, bytes: &[u8]) -> bool {
        self.d.get_file(name).is_ok_and(|b| b == bytes)
    }
}

/// Both screens list the same files with the same bytes, and they are these
#[track_caller]
fn both_show(a: &App, b: &App, want: &[(&str, &[u8])]) {
    let want: BTreeMap<String, Vec<u8>> = want.iter().map(|(n, b)| (n.to_string(), b.to_vec())).collect();
    assert_eq!(a.files(), want, "the laptop");
    assert_eq!(b.files(), want, "the phone");
}

// The uploader sends a save by itself: no sync on the device that made it
#[test]
fn a_save_is_sent_with_no_sync_of_its_own() {
    let w = World::new(Reached::Door);
    let (laptop, phone) = w.two_devices();
    laptop.put("notes.txt", b"from the laptop");
    laptop.send();
    phone.an_hour_passes();
    both_show(&laptop, &phone, &[("notes.txt", b"from the laptop")]);
}

// A name is told elsewhere only with where its bytes are. The one story on the
// app's own upload_loop
#[test]
fn a_file_listed_elsewhere_can_be_opened() {
    let w = World::new(Reached::Door);
    let (laptop, phone) = w.two_devices_with(true);
    laptop.put("notes.txt", b"from the laptop");
    until("the laptop's save on the phone", || {
        phone.an_hour_passes();
        let listed = phone.d.things().unwrap().iter().any(|t| t.name == "notes.txt");
        assert_eq!(listed, phone.shows("notes.txt", b"from the laptop"), "listed and not openable");
        listed
    });
}

// What waits in the inbox is applied in the order it was saved, however many
// saves one second holds
#[test]
fn saves_in_one_second_are_taken_in_in_their_order() {
    let w = World::new(Reached::Door);
    let (laptop, phone) = w.two_devices();
    laptop.lock();
    let dir = laptop.d.storage_dir();
    // one second for all, so no clock decides what this test sees
    for i in 0..24 {
        commonty_storage::inbox::save_locked(&dir, "order.txt", format!("save {i}").as_bytes(), 1).unwrap();
    }
    laptop.unlock();
    laptop.send();
    phone.an_hour_passes();
    both_show(&laptop, &phone, &[("order.txt", b"save 23")]);
}

// The uploader sends without holding the client, and a signal's sync runs
// meanwhile
#[test]
fn a_sync_during_an_upload_loses_nothing() {
    let w = World::new(Reached::Door);
    let (laptop, phone) = w.two_devices();
    laptop.put("notes.txt", b"from the laptop");
    let told = crate::feed::Pending { gap: true, ..Default::default() };
    let synced = std::cell::Cell::new(false);
    laptop.upload_while(|| synced.set(laptop.d.sync_on_signal(&told, &|| {})));
    assert!(synced.get(), "nothing was sent with a sync beside it");
    assert_eq!(laptop.waiting(), 0, "nothing is left waiting");
    phone.an_hour_passes();
    both_show(&laptop, &phone, &[("notes.txt", b"from the laptop")]);
}

// The same on the path an import takes (app/photos, `put_source`), whose bytes
// go from their source to the boxes
#[test]
fn a_sync_during_a_direct_upload_loses_nothing() {
    let w = World::new(Reached::Door);
    let (laptop, phone) = w.two_devices();
    let d = &laptop.d;
    let mut save = d.with_client(|c| c.direct_begin().map_err(|e| e.to_string())).unwrap();
    d.with_client(|c| c.direct_file(&mut save, "film.bin", 8).map_err(|e| e.to_string())).unwrap();
    let (_, full) = d.with_client_mut_bg(|c| c.direct_add_part(&mut save, b"the film").map_err(|e| e.to_string())).unwrap();
    assert!(full.is_none());
    let job = d.with_client_mut_bg(|c| Ok(c.direct_last(&mut save))).unwrap().expect("a last bundle");
    let p = job.prepare().unwrap();
    assert!(d.with_client_mut_bg(|c| c.start_upload(&p).map_err(|e| e.to_string())).unwrap());
    p.send().unwrap();
    assert!(d.sync_on_signal(&crate::feed::Pending { gap: true, ..Default::default() }, &|| {}));
    d.with_client_mut_bg(|c| c.finish_upload(p).map_err(|e| e.to_string())).unwrap();
    d.with_client_mut_bg(|c| c.direct_commit(save).map(|_| ()).map_err(|e| e.to_string())).expect("direct_commit succeeds");
    laptop.send();
    phone.an_hour_passes();
    both_show(&laptop, &phone, &[("film.bin", b"the film")]);
}

// Something a person does while pieces are on their way: both devices end alike
#[test]
fn what_is_done_while_an_upload_is_sending_reaches_both_devices() {
    type Ends = &'static [(&'static str, &'static [u8])];
    type Case = (&'static str, fn(&App), Ends);
    let cases: [Case; 4] = [
        ("another save", |a| a.put("b.txt", b"two"), &[("a.txt", b"one"), ("b.txt", b"two")]),
        ("a save over it", |a| a.put("a.txt", b"newer"), &[("a.txt", b"newer")]),
        ("a delete", |a| a.delete("a.txt"), &[]),
        ("a lock", |a| a.lock(), &[("a.txt", b"one")]),
    ];
    for (what, meanwhile, ends) in cases {
        let w = World::new(Reached::Door);
        let (laptop, phone) = w.two_devices();
        laptop.put("a.txt", b"one");
        let done = std::cell::Cell::new(false);
        laptop.upload_while(|| {
            if !done.replace(true) {
                meanwhile(&laptop);
            }
        });
        assert!(done.get(), "{what}: nothing was sent");
        if what == "a lock" {
            laptop.unlock();
        }
        laptop.send();
        phone.an_hour_passes();
        for app in [&laptop, &phone] {
            let want: BTreeMap<String, Vec<u8>> = ends.iter().map(|(n, b)| (n.to_string(), b.to_vec())).collect();
            assert_eq!(app.files(), want, "{what}");
            assert_eq!(app.d.things().unwrap().iter().filter(|t| !t.name.starts_with('.')).count(), want.len(), "{what}: a file listed that does not open");
        }
    }
}

// Something a person does between a sync's two steps, the other device's
// changes taken in and the client free: both devices end alike
#[test]
fn what_is_done_between_a_syncs_steps_reaches_both_devices() {
    type Ends = &'static [(&'static str, &'static [u8])];
    type Case = (&'static str, fn(&App), Ends);
    let cases: [Case; 6] = [
        ("another save", |a| a.put("mine.txt", b"mine"), &[("a.txt", b"one"), ("mine.txt", b"mine"), ("new.txt", b"new")]),
        ("a save over what just came", |a| a.put("new.txt", b"newer"), &[("a.txt", b"one"), ("new.txt", b"newer")]),
        ("a delete", |a| a.delete("a.txt"), &[("new.txt", b"new")]),
        (
            "a send",
            |a| {
                a.put("mine.txt", b"mine");
                a.send();
            },
            &[("a.txt", b"one"), ("mine.txt", b"mine"), ("new.txt", b"new")],
        ),
        ("a lock", |a| a.lock(), &[("a.txt", b"one"), ("new.txt", b"new")]),
        (
            "a lock, a capture and an unlock",
            |a| {
                a.lock();
                a.capture("locked.txt", b"locked");
                a.unlock();
            },
            &[("a.txt", b"one"), ("locked.txt", b"locked"), ("new.txt", b"new")],
        ),
    ];
    for (what, meanwhile, ends) in cases {
        let w = World::new(Reached::Door);
        let (laptop, phone) = w.two_devices();
        laptop.put("a.txt", b"one");
        laptop.send();
        phone.an_hour_passes();
        phone.put("new.txt", b"new");
        phone.send();

        let done = std::cell::Cell::new(false);
        let told = crate::feed::Pending { gap: true, ..Default::default() };
        laptop.d.sync_on_signal(&told, &|| {
            meanwhile(&laptop);
            done.set(true);
        });
        assert!(done.get(), "{what}: the sync took nothing in");
        if what == "a lock" {
            laptop.unlock();
        }
        laptop.send();
        laptop.an_hour_passes();
        phone.an_hour_passes();
        let want: BTreeMap<String, Vec<u8>> = ends.iter().map(|(n, b)| (n.to_string(), b.to_vec())).collect();
        for (who, app) in [("laptop", &laptop), ("phone", &phone)] {
            assert_eq!(app.files(), want, "{what}: the {who}");
        }
    }
}

#[test]
fn unsent_work_survives_a_quit() {
    let w = World::new(Reached::Door);
    let (mut laptop, phone) = w.two_devices();
    laptop.put("open.txt", b"saved open");
    laptop.lock();
    laptop.capture("locked.txt", b"saved locked");
    laptop.restart(&w, "laptop");
    laptop.unlock();
    laptop.send();
    phone.an_hour_passes();
    both_show(&laptop, &phone, &[("locked.txt", b"saved locked"), ("open.txt", b"saved open")]);
}

#[test]
fn an_upload_a_quit_cut_off_is_sent_again() {
    let w = World::new(Reached::Door);
    let (mut laptop, phone) = w.two_devices();
    laptop.put("notes.txt", b"from the laptop");
    // the uploader's steps up to the last: the pieces are on the box, unrecorded
    laptop.d.with_client_mut_bg(|c| c.seal_open().map_err(|e| e.to_string())).unwrap();
    let job = laptop.d.with_client_mut_bg(|c| Ok(c.take_upload_after(None))).unwrap().expect("sealed");
    let p = job.prepare().unwrap();
    assert!(laptop.d.with_client_mut_bg(|c| c.start_upload(&p).map_err(|e| e.to_string())).unwrap());
    p.send().unwrap();
    drop(p);
    laptop.restart(&w, "laptop");
    laptop.send();
    phone.an_hour_passes();
    both_show(&laptop, &phone, &[("notes.txt", b"from the laptop")]);
}

// The laptop is lost and a new one is set up from the recovery key, while the
// phone still holds a save it never sent
#[test]
fn a_new_device_from_the_recovery_key_gets_what_was_sent_and_what_comes_after() {
    let w = World::new(Reached::Door);
    let (laptop, phone) = w.two_devices();
    laptop.put("sent.txt", b"sent");
    laptop.send();
    drop(laptop);
    phone.put("waiting.txt", b"not yet sent");

    let d = w.device("new laptop");
    let key = Zeroizing::new(w.recovery.borrow().clone());
    assert!(d.sign_in(&SignIn::Recovery { name: "ann".into(), key, pin: pin() }).unwrap().done);
    let new = App::open(d, false);
    both_show(&new, &new, &[("sent.txt", b"sent")]);
    phone.send();
    // the phone hears of the first save by its clock, the new laptop of the
    // phone's
    phone.an_hour_passes();
    new.an_hour_passes();
    both_show(&new, &phone, &[("sent.txt", b"sent"), ("waiting.txt", b"not yet sent")]);
}

// Signals: what one device sends, the box tells the other, which syncs and
// shows it with nothing done on it
#[test]
fn a_save_and_a_delete_reach_the_other_device_on_its_signal() {
    let w = World::new(Reached::Feed);
    let (laptop, phone) = w.two_devices();
    until("both follow the box", || laptop.d.feed.following().is_some() && phone.d.feed.following().is_some());

    laptop.put("notes.txt", b"from the laptop");
    laptop.send();
    until("the laptop's save on the phone", || phone.shows("notes.txt", b"from the laptop"));

    phone.put("reply.txt", b"from the phone");
    phone.send();
    until("the phone's save on the laptop", || laptop.shows("reply.txt", b"from the phone"));

    laptop.delete("notes.txt");
    laptop.send();
    until("the delete on the phone", || phone.d.get_file("notes.txt").is_err());
    both_show(&laptop, &phone, &[("reply.txt", b"from the phone")]);
}

// Locked before anything was sent, saved while locked, and unlocked again:
// all of it arrives
#[test]
fn work_not_yet_sent_at_a_lock_arrives_after_the_unlock() {
    let w = World::new(Reached::Door);
    let (laptop, phone) = w.two_devices();
    laptop.put("before-lock.txt", b"saved, then locked at once");
    laptop.lock();
    laptop.capture("while-locked.txt", b"captured while locked");
    laptop.unlock();
    laptop.send();
    phone.an_hour_passes();
    both_show(
        &laptop,
        &phone,
        &[("before-lock.txt", b"saved, then locked at once"), ("while-locked.txt", b"captured while locked")],
    );
}

// The box away while both devices go on, and both save the same name: once it
// is back both show the same files, and neither save is gone
#[test]
fn saves_made_while_the_box_is_away_all_survive_on_both() {
    let w = World::new(Reached::Door);
    let (laptop, phone) = w.two_devices();
    laptop.put("shared.txt", b"first");
    laptop.send();
    phone.an_hour_passes();
    both_show(&laptop, &phone, &[("shared.txt", b"first")]);

    let door = w.door.as_ref().unwrap();
    door.set_down(true);
    laptop.put("shared.txt", b"the laptop's edit");
    phone.put("shared.txt", b"the phone's edit");
    laptop.put("laptop-only.txt", b"offline on the laptop");
    for app in [&laptop, &phone] {
        app.upload();
        app.an_hour_passes();
        assert!(app.waiting() > 0, "nothing can have gone while the box is away");
    }
    assert!(laptop.shows("laptop-only.txt", b"offline on the laptop"), "its own save shows while away");

    door.set_down(false);
    for app in [&laptop, &phone] {
        app.network_changes("back");
        app.send();
    }
    laptop.an_hour_passes();
    let (a, b) = (laptop.files(), phone.files());
    assert_eq!(a, b, "both show the same");
    let kept: Vec<&[u8]> = a.values().map(Vec::as_slice).collect();
    for save in [b"the laptop's edit".as_slice(), b"the phone's edit", b"offline on the laptop"] {
        assert!(kept.contains(&save), "{:?} is in no file: {:?}", String::from_utf8_lossy(save), a.keys());
    }
}

// The walk: two devices doing things in an order a seed picks. Every step is
// on this one thread (no feed, the uploader by `upload`), so a seed replays.
//
// What must hold once the box is back and both have synced: both screens show
// the same files, every one opens, and their contents are exactly those that
// nobody replaced or deleted after seeing them. A save over an unseen edit
// keeps both; a deletion takes only what its device showed.
//
// TWO_SEED=<n> walks that seed alone; TWO_SEEDS=<k> walks seeds 0..k

const NAMES: [&str; 2] = ["a.txt", "b.txt"];
const STEPS: usize = 30;
/// The seeds every run walks
const SEEDS: std::ops::Range<u64> = 0..4;

// splitmix64 (core/sim's Rng once it is in main)
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n
    }
}

// what a device shows under a name
enum Shown {
    Nothing,
    Is(Vec<u8>),
    // listed, its bytes not up yet: its person leaves it alone
    Unopened,
}

fn shown(app: &App, name: &str) -> Shown {
    match app.d.get_file(name) {
        Ok(b) => Shown::Is(b),
        Err(_) if app.d.things().unwrap().iter().any(|t| t.name == name) => Shown::Unopened,
        Err(_) => Shown::Nothing,
    }
}

struct Walker {
    app: App,
    called: &'static str,
    // while locked: what it showed at the lock or was captured since, which a
    // capture replaces
    locked: Option<Vec<Shown>>,
}

/// None when the walk held; else what did not, after the story
fn walk(seed: u64) -> Option<String> {
    let w = World::new(Reached::Door);
    let (laptop, phone) = w.two_devices();
    let door = w.door.as_ref().unwrap();
    let mut devices = [
        Walker { app: laptop, called: "laptop", locked: None },
        Walker { app: phone, called: "phone", locked: None },
    ];
    // the contents both screens owe
    let live: std::cell::RefCell<std::collections::BTreeSet<Vec<u8>>> = Default::default();
    let mut story = vec![format!("seed {seed}")];
    let mut rng = Rng(seed);
    let mut down = false;
    for step in 0..STEPS {
        let who = &mut devices[rng.below(2) as usize];
        let n = rng.below(NAMES.len() as u64) as usize;
        let name = NAMES[n];
        let new = format!("{} step {step}", who.called).into_bytes();
        let what = rng.below(15);
        let did = match (what, &mut who.locked) {
            // the box, whoever's turn it is
            (11, _) => {
                down = !down;
                door.set_down(down);
                if !down {
                    for d in devices.iter().filter(|d| d.locked.is_none()) {
                        d.app.network_changes(&format!("back {step}"));
                    }
                }
                story.push(format!("{step}: the box {}", if down { "goes away" } else { "is back" }));
                continue;
            }
            (12, _) => {
                who.app.restart(&w, who.called);
                "quits and starts again".into()
            }
            (0..=2, None) => match shown(&who.app, name) {
                Shown::Unopened => continue,
                was => {
                    if let Shown::Is(old) = was {
                        live.borrow_mut().remove(&old);
                    }
                    who.app.put(name, &new);
                    live.borrow_mut().insert(new);
                    format!("saves {name}")
                }
            },
            (3, None) => match shown(&who.app, name) {
                Shown::Is(old) => {
                    who.app.delete(name);
                    live.borrow_mut().remove(&old);
                    format!("deletes {name}")
                }
                _ => continue,
            },
            (4..=5, None) => {
                who.app.an_hour_passes();
                "syncs on the clock".into()
            }
            (6..=7, None) => {
                who.app.upload();
                "uploads".into()
            }
            // a signal's sync, with something done between its two steps (not
            // at all while the box is away)
            (13..=14, None) => {
                let then = rng.below(3);
                let did = std::cell::RefCell::new(None);
                let told = crate::feed::Pending { gap: true, ..Default::default() };
                who.app.d.sync_on_signal(&told, &|| {
                    let was = shown(&who.app, name);
                    *did.borrow_mut() = match (then, was) {
                        (0, Shown::Nothing) => {
                            who.app.put(name, &new);
                            live.borrow_mut().insert(new.clone());
                            Some(format!("saves {name}"))
                        }
                        (0, Shown::Is(old)) => {
                            who.app.put(name, &new);
                            live.borrow_mut().remove(&old);
                            live.borrow_mut().insert(new.clone());
                            Some(format!("saves over {name}"))
                        }
                        (1, Shown::Is(old)) => {
                            who.app.delete(name);
                            live.borrow_mut().remove(&old);
                            Some(format!("deletes {name}"))
                        }
                        (2, _) => {
                            who.app.upload();
                            Some("uploads".into())
                        }
                        _ => None,
                    };
                });
                match did.into_inner() {
                    Some(did) => format!("syncs on a signal, and between its steps {did}"),
                    None => "syncs on a signal".into(),
                }
            }
            (8, None) => {
                who.locked = Some(NAMES.iter().map(|n| shown(&who.app, n)).collect());
                who.app.lock();
                "locks".into()
            }
            // a capture replaces what showed at the lock, or the capture before
            (0..=5, Some(was)) => {
                if matches!(was[n], Shown::Unopened) {
                    continue;
                }
                if let Shown::Is(old) = &was[n] {
                    live.borrow_mut().remove(old);
                }
                was[n] = Shown::Is(new.clone());
                who.app.capture(name, &new);
                live.borrow_mut().insert(new);
                format!("locked, captures {name}")
            }
            (_, Some(_)) => {
                who.locked = None;
                who.app.unlock();
                "unlocks".into()
            }
            _ => continue,
        };
        story.push(format!("{step}: the {} {did}", who.called));
    }

    // the box back, both open, everything sent and heard
    door.set_down(false);
    for d in &mut devices {
        if d.locked.take().is_some() {
            d.app.unlock();
        }
        d.app.network_changes("settled");
    }
    for _ in 0..2 {
        for d in &devices {
            d.app.send();
            d.app.an_hour_passes();
        }
    }

    let fail = |what: String| Some(format!("{}\n{what}", story.join("\n")));
    let text = |m: &BTreeMap<String, Vec<u8>>| m.iter().map(|(n, b)| format!("{n}: {}", String::from_utf8_lossy(b))).collect::<Vec<_>>().join("; ");
    let (a, b) = (devices[0].app.files(), devices[1].app.files());
    if a != b {
        return fail(format!("the screens differ\n  laptop: {}\n  phone: {}", text(&a), text(&b)));
    }
    for d in &devices {
        let listed = d.app.d.things().unwrap().len();
        if listed != a.len() {
            return fail(format!("the {} lists {listed} files and opens {}", d.called, a.len()));
        }
    }
    let got: std::collections::BTreeSet<Vec<u8>> = a.values().cloned().collect();
    let lines = |s: Vec<&Vec<u8>>| s.iter().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>();
    let live = live.into_inner();
    if got != live {
        return fail(format!(
            "gone: {:?}\n  came back: {:?}\n  shown: {}",
            lines(live.difference(&got).collect()),
            lines(got.difference(&live).collect()),
            text(&a)
        ));
    }
    None
}

#[test]
fn any_order_of_work_on_two_devices_ends_with_the_same_files_and_none_lost() {
    let env = |n: &str| std::env::var(n).ok().and_then(|v| v.parse::<u64>().ok());
    let seeds = match (env("TWO_SEED"), env("TWO_SEEDS")) {
        (Some(s), _) => s..s + 1,
        (None, Some(k)) => 0..k,
        _ => SEEDS,
    };
    let failed: Vec<String> = seeds.filter_map(walk).collect();
    assert!(failed.is_empty(), "{} walk(s) failed; TWO_SEED=<n> replays one\n\n{}", failed.len(), failed.join("\n\n"));
}
