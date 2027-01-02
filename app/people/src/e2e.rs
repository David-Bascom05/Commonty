//! Friends from end to end, headless: the users service's logic over HTTP,
//! two boxes with their inboxes, and people's app devices. Asking, saying yes,
//! declining, taking back, removing, blocking, a link, and what another
//! device of the same person chose; and that nobody is told a no.
use crate::{Ask, PeopleExt};
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::signin::DEVICE;
use commonty_accounts_worker::allowance::{self as al, Token, STAMP};
use commonty_accounts_worker::local::serve_ahead;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_device::device::{now, Device};
use commonty_app_device::signin::{Config, Speak};
use commonty_app_keystore::FileStore;
use commonty_people::item::{Item, Pass, Say, SEALED};
use commonty_people::list::{State, Who};
use commonty_people::servers::Shown;
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage_net::allowance::BoxEntry;
use commonty_storage_net::people::{Door, Inboxes, Named, INBOX, PASSES};
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::server::PieceServer;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use commonty_storage::keys::Keys;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

mod whole;

const SEED: [u8; 32] = [44; 32];
const OWNER: [u8; 32] = [5; 32];

struct Box {
    key: SigningKey,
    store: Arc<DirStore>,
    people: Arc<Inboxes>,
    spec: String,
    // moves on a minute at each check, as the box's clock would
    checks: std::sync::atomic::AtomicU64,
    // what is lost on the way between it and the devices
    loses: Arc<AtomicU8>,
}

// a device's way to the users service, which a test cuts
struct Cut {
    http: Http,
    down: Arc<AtomicBool>,
    // whose published keys the device asked for
    keys: Arc<Mutex<Vec<String>>>,
}

impl Transport for Cut {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if let Some(who) = path.strip_prefix("/v1/mail-key/") {
            self.keys.lock().unwrap().push(who.into());
        }
        if self.down.load(Ordering::SeqCst) {
            return Err("the users service did not answer: no network".into());
        }
        self.http.call(method, path, body)
    }
}

struct World {
    down: Mutex<BTreeMap<String, Arc<AtomicBool>>>,
    keys: Mutex<BTreeMap<String, Arc<Mutex<Vec<String>>>>>,
    // how far on the users service's clock is
    ahead: Arc<std::sync::atomic::AtomicU64>,
    tmp: tempfile::TempDir,
    url: String,
    admin: String,
    names_key: [u8; 32],
    boxes: Vec<Box>,
    users: Users,
    david: [u8; 32],
    laptop: SigningKey,
    // each one's recovery key, as it was shown
    recovery: Mutex<BTreeMap<String, String>>,
    spent: std::sync::Mutex<std::collections::BTreeMap<String, usize>>,
    _rt: tokio::runtime::Runtime,
}

// `inbox`: without it the box answers as one of before Friends
fn a_box(rt: &tokio::runtime::Runtime, dir: &Path, n: u8, accounts: &[[u8; 32]], inbox: bool) -> Box {
    let key = SigningKey::from_bytes(&[n; 32]);
    let store = Arc::new(DirStore::create(&dir.join(format!("disk{n}"))).unwrap());
    let server = PieceServer::new(store.clone(), key.clone(), accounts, &[], &[], 1 << 30);
    let state = dir.join(format!("state{n}"));
    std::fs::create_dir_all(&state).unwrap();
    let people = Arc::new(Inboxes::at(&state, store.clone()).unwrap());
    if inbox {
        let _ = server.people.set(people.clone());
    }
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    rt.spawn(commonty_storage_net::service::direct_with(listener, Arc::new(server), key.clone(), commonty_storage_net::resource::per_server()));
    let loses = Arc::new(AtomicU8::new(NOTHING));
    let spec = spec(&key.verifying_key().to_bytes(), &[Route::Direct(format!("http://{}", between(addr, loses.clone())))]);
    Box { key, store, people, spec, checks: 0.into(), loses }
}

const NOTHING: u8 = 0;
const ANSWERS: u8 = 1;
const ITEMS: u8 = 2;

// What stands between a box and the devices, and loses the items they send, or
// only the box's answers to them
fn between(to: std::net::SocketAddr, loses: Arc<AtomicU8>) -> std::net::SocketAddr {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for from in l.incoming().map_while(Result::ok) {
            let Ok(there) = TcpStream::connect(to) else { continue };
            // sent since the box last answered
            let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let pass = |mut a: TcpStream, mut b: TcpStream, answers: bool| {
                let (sent, loses) = (sent.clone(), loses.clone());
                std::thread::spawn(move || {
                    let mut buf = [0; 16 * 1024];
                    while let Ok(n @ 1..) = a.read(&mut buf) {
                        let (size, what) = if answers { (sent.swap(0, Ordering::SeqCst), ANSWERS) } else { (sent.fetch_add(n, Ordering::SeqCst) + n, ITEMS) };
                        if size > SEALED && loses.load(Ordering::SeqCst) == what {
                            break;
                        }
                        if b.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                    let _ = (a.shutdown(Shutdown::Both), b.shutdown(Shutdown::Both));
                })
            };
            pass(from.try_clone().unwrap(), there.try_clone().unwrap(), false);
            pass(there, from, true);
        }
    });
    addr
}

impl World {
    /// `names` signed up, each on a device; the boxes serve them all
    fn new(names: &[&str]) -> (World, Vec<Device>) {
        let (w, people) = World::not_live(names, true);
        w.live();
        (w, people)
    }

    // the boxes read this month's stamp key from the users service
    fn live(&self) {
        let month = al::month_of(now());
        for b in &self.boxes {
            b.people.take_key(month, al::month_key(&STAMP, &SEED, month).unwrap(), now()).unwrap();
        }
    }

    // the same, before the users service gives stamps
    fn not_live(names: &[&str], inboxes: bool) -> (World, Vec<Device>) {
        let tmp = tempfile::tempdir().unwrap();
        let (admin_file, admin) = commonty_app_device::testing::ssh_key(tmp.path());
        let names_signer = SigningKey::from_bytes(&[77; 32]);
        let names_key = Speaker::public(&names_signer);
        let mut service = Service::new(OWNER, vec![admin.clone()]);
        service.set_names_key(names_signer);
        service.set_allowance(Some(SEED), Some([9; 32]));
        let (addr, _svc, ahead) = serve_ahead(service).unwrap();
        let url = format!("http://{addr}");
        let users = Users::http(&url, OWNER, vec![admin.clone()]);
        let first = invite_key(&new_secret().unwrap());
        commonty_app_device::testing::first_invite(&users, &admin_file, Speaker::public(&first));
        users.hold(&first, "david").unwrap();
        let laptop = SigningKey::from_bytes(&[6; 32]);
        let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let mut w = World { tmp, url, admin, names_key, boxes: vec![], users, david, laptop, recovery: Default::default(), spent: Default::default(), down: Default::default(), keys: Default::default(), ahead, _rt: rt };
        // signed up before there are boxes: whom they serve is known then
        let people: Vec<Device> = names.iter().map(|n| w.sign_up(n)).collect();
        let accounts: Vec<[u8; 32]> = people.iter().map(|d| d.with_client(|c| Ok(c.owner())).unwrap()).collect();
        w.boxes = [31, 32].iter().map(|n| a_box(&w._rt, w.tmp.path(), *n, &accounts, inboxes)).collect();
        for d in &people {
            w.reach(d);
        }
        (w, people)
    }

    fn sign_up(&self, name: &str) -> Device {
        let dir = self.tmp.path().join(name);
        let down = Arc::new(AtomicBool::new(false));
        self.down.lock().unwrap().insert(name.into(), down.clone());
        let keys = Arc::new(Mutex::new(vec![]));
        self.keys.lock().unwrap().insert(name.into(), keys.clone());
        let d = Device::with_parts(
            &dir,
            std::boxed::Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            Config {
                transport: Arc::new(Cut { http: Http::new(&self.url), down, keys }),
                owner: Some(OWNER),
                admins: vec![self.admin.clone()],
                boxes: vec![],
                mail_url: None,
                mail_keys: vec![],
                names_key: Some(self.names_key),
                users_url: None,
                storage_url: None,
                storage_key: None,
                transport_relays: Vec::new(),
                domain: "commonty.org".into(),
            },
            None,
            None,
        );
        let secret = new_secret().unwrap();
        self.users.invite(&self.david, &self.laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        let shown = d.test_sign_up(Some(Zeroizing::new("654321".into()))).unwrap().recovery.unwrap();
        self.recovery.lock().unwrap().insert(name.into(), shown.to_string());
        d.with_client(|c| {
            d.publish_mail_key(c);
            Ok(())
        })
        .unwrap();
        d
    }

    fn lose(&self, what: u8) {
        self.boxes.iter().for_each(|b| b.loses.store(what, Ordering::SeqCst));
    }

    // what waits at the boxes in the inbox of `of` that came by `door`
    fn left(&self, of: &Device, door: &str) -> usize {
        let space = format!("{}people/", owner_prefix(&of.with_client(|c| Ok(c.owner())).unwrap()));
        let is = |n: &String| n.starts_with(&format!("{space}in/{door}.")) || (door == "a" && n.starts_with(&format!("{space}new/")));
        self.boxes.iter().map(|b| b.store.list("").unwrap().iter().filter(|n| is(n)).count()).sum()
    }

    fn cut(&self, name: &str, down: bool) {
        self.down.lock().unwrap()[name].store(down, Ordering::SeqCst);
    }

    // how often the device of `name` has asked the users service for `of`'s key
    fn asked_key(&self, name: &str, of: &Device) -> usize {
        self.keys.lock().unwrap()[name].lock().unwrap().iter().filter(|k| **k == id(of)).count()
    }

    // straight into `to`'s inbox on the first box, as if written with `pass`
    fn put(&self, to: &Device, pass: &Pass, which: &str, bytes: &[u8]) -> String {
        let named = Named { door: Door::Pass, from: hex::encode(pass.public()), which: which.into(), at: now() };
        let name = format!("{}{INBOX}/{}", owner_prefix(&to.with_client(|c| Ok(c.owner())).unwrap()), named.file());
        self.boxes[0].store.put(&name, bytes).unwrap();
        name
    }

    fn there(&self, name: &str) -> bool {
        self.boxes[0].store.exists(name).unwrap()
    }

    // the boxes in the device's catalog, and connected
    fn reach(&self, d: &Device) {
        d.with_client_mut(|c| {
            for (n, b) in self.boxes.iter().enumerate() {
                let place = commonty_app_device::testing::place_id(&b.key.verifying_key().to_bytes());
                if c.cat.boxes.iter().all(|b| b.place != place) {
                    c.cat.boxes.push(BoxRec { place, path: b.spec.clone(), region: "r".into(), home: format!("home{n}"), name: format!("box{n}") });
                }
            }
            d.net.connect(c);
            Ok(())
        })
        .unwrap();
    }

    /// Each box checks the stamps it holds, as with the users Worker
    fn check(&self) {
        for (i, b) in self.boxes.iter().enumerate() {
            let entry = BoxEntry { name: format!("box{i}"), key: b.key.verifying_key().to_bytes(), at: 1, sig: [0; 64] };
            let t = now() + 60 * b.checks.load(std::sync::atomic::Ordering::SeqCst);
            b.people
                .check_with(t, &b.key, &entry, &mut |body| {
                    b.checks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let v: Value = serde_json::from_slice(&body).unwrap();
                    let mut spent = self.spent.lock().unwrap();
                    let good = |e: &Value| {
                        let e = e.as_str().unwrap();
                        al::valid(&STAMP, &SEED, &Token::parse(e).unwrap()) && *spent.entry(e.to_string()).or_insert(i) == i
                    };
                    let verdicts: Vec<bool> = v["entries"].as_array().unwrap().iter().map(good).collect();
                    Ok((200, json!({ "verdicts": verdicts }).to_string()))
                })
                .unwrap();
        }
    }

    /// Rounds of post on every device until `done`; the boxes check between
    fn until(&self, all: &[&Device], what: &str, done: impl Fn() -> bool) {
        let began = Instant::now();
        while !done() {
            if began.elapsed() > Duration::from_secs(60) {
                let lists: Vec<String> = all.iter().map(|d| list(d).to_string()).collect();
                let stored: Vec<Vec<String>> = self.boxes.iter().map(|b| b.store.list("").unwrap().into_iter().filter(|n| n.contains("/people/")).collect()).collect();
                panic!("never: {what}\n{}\n{stored:?}\n{}", lists.join("\n"), all.iter().map(|d| waiting(d)).collect::<Vec<_>>().join("\n"));
            }
            for d in all {
                d.people_post();
            }
            self.check();
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn list(d: &Device) -> Value {
    d.people(&Ask::List).unwrap()
}
// as an open screen reads it
fn list_here(d: &Device) -> Value {
    d.people(&Ask::ListAgain).unwrap()
}
fn names(d: &Device, which: &str) -> Vec<String> {
    list(d)[which].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).collect()
}
fn id(d: &Device) -> String {
    hex::encode(d.account_key().unwrap())
}
fn sent(d: &Device) -> bool {
    list(d)["unsent"] == 0
}

#[test]
fn asked_by_name_answered_yes_and_ended() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    // the whole name or nobody: no part of one, and no list
    for part in ["be", "benn", "", "%", "*"] {
        assert!(ann.people(&Ask::Find { name: part.into(), here: false }).is_err(), "{part}");
    }
    // Home's search asks the names this device has
    assert_eq!(ann.people(&Ask::Find { name: "ben".into(), here: true }).unwrap()["id"], id(ben));
    assert!(ann.people(&Ask::Find { name: "lake".into(), here: true }).is_err());
    let found = ann.people(&Ask::Find { name: " @Ben ".into(), here: false }).unwrap();
    assert_eq!((found["id"].as_str(), found["state"].as_str()), (Some(id(ben).as_str()), Some("nothing")));
    assert!(ann.people(&Ask::Ask { person: id(ann) }).is_err(), "herself");
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    assert_eq!(names(ann, "asked"), ["ben"]);
    assert!(ann.people(&Ask::Ask { person: id(ben) }).is_err(), "asked twice");
    w.until(&[ann, ben], "the ask comes", || names(ben, "asks") == ["ann"]);
    assert_eq!(ben.people(&Ask::Count).unwrap()["count"], 1);
    // what the boxes hold says nothing of who asked whom
    for b in &w.boxes {
        for n in b.store.list("").unwrap() {
            if n.contains("/people/in/") {
                let bytes = b.store.get(&n).unwrap();
                assert!(!n.contains(&id(ann)) && !n.contains(&hex::encode(ann.with_client(|c| Ok(c.owner())).unwrap())) && !bytes.windows(32).any(|x| x == ann.account_key().unwrap()));
            }
        }
    }
    ben.people(&Ask::Accept { person: id(ann) }).unwrap();
    assert_eq!((names(ben, "friends"), ben.people(&Ask::Count).unwrap()["count"].clone()), (vec!["ann".to_string()], json!(0)));
    w.until(&[ann, ben], "the yes comes", || names(ann, "friends") == ["ben"] && sent(ben));
    assert!(names(cat, "friends").is_empty());
    // removed: gone from both, and ann may be asked again
    ben.people(&Ask::Remove { person: id(ann) }).unwrap();
    w.until(&[ann, ben], "the end comes", || names(ann, "friends").is_empty());
    assert!(names(ben, "friends").is_empty());
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&[ann, ben], "asked again", || names(ben, "asks") == ["ann"]);
}

// before the users service and the boxes can take an ask the window has no
// Friends at all, and nothing is left on a box; then it comes by itself, and
// stays when no box is in reach
#[test]
fn nothing_of_friends_shows_until_an_ask_can_be_taken() {
    let nothing = |w: &World, d: &Device| {
        rounds(d);
        assert_eq!(d.people(&Ask::Count).unwrap()["count"], Value::Null);
        assert_eq!(d.people(&Ask::Servers).unwrap()["live"], false);
        assert_eq!(list(d)["unsent"], 0);
        assert!(!crate::post::live(d));
        assert!(w.boxes.iter().all(|b| b.store.list("").unwrap().iter().all(|n| !n.contains("/people/"))));
    };
    // the service gives stamps, the boxes are of before
    let (w, p) = World::not_live(&["ann"], false);
    nothing(&w, &p[0]);
    w.live();
    nothing(&w, &p[0]);
    // the boxes have the inbox, the service gives no stamps
    let (w, p) = World::not_live(&["ann"], true);
    let ann = &p[0];
    nothing(&w, ann);
    let count = || ann.people(&Ask::Count).unwrap()["count"].clone();
    w.live();
    let again = || {
        ann.lock(commonty_app_core::lock::Why::Asked);
        ann.unlock(Some("654321")).unwrap();
    };
    again();
    w.reach(ann);
    w.until(&[ann], "it is there", || count() == 0);
    assert_eq!(ann.people(&Ask::Servers).unwrap()["live"], true);
    w._rt.shutdown_background();
    again();
    assert_eq!(count(), 0);
}

#[test]
fn a_no_or_a_block_looks_like_no_answer_and_an_ask_can_be_taken_back() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    for d in [ann, cat] {
        d.people(&Ask::Ask { person: id(ben) }).unwrap();
    }
    w.until(&[ann, ben, cat], "both asks come", || names(ben, "asks") == ["ann", "cat"]);
    ben.people(&Ask::Decline { person: id(ann) }).unwrap();
    ben.people(&Ask::Block { person: id(cat) }).unwrap();
    for _ in 0..5 {
        [ann, ben, cat].iter().for_each(|d| d.people_post());
        w.check();
        std::thread::sleep(Duration::from_millis(100));
    }
    // both askers see the same thing: asked, and nothing more
    assert_eq!((names(ann, "asked"), names(cat, "asked")), (vec!["ben".to_string()], vec!["ben".to_string()]));
    assert!(names(ben, "asks").is_empty());
    assert_eq!(names(ben, "blocked"), ["cat"]);
    assert_eq!(ben.people_blocked().unwrap(), [cat.account_key().unwrap()]);
    assert!(cat.people_blocked().unwrap().is_empty());
    // taken back and asked anew: still nothing for ben, declined or blocked
    for d in [ann, cat] {
        d.people(&Ask::Withdraw { person: id(ben) }).unwrap();
        d.people(&Ask::Ask { person: id(ben) }).unwrap();
    }
    w.until(&[ann, cat], "sent", || sent(ann) && sent(cat));
    for _ in 0..5 {
        w.check();
        ben.people_post();
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(names(ben, "asks").is_empty());
    // ben asks ann after all, a moment later (what is dated up to the second
    // she took her ask back counts no more): she had asked, so they are friends
    std::thread::sleep(Duration::from_secs(2));
    ben.people(&Ask::Ask { person: id(ann) }).unwrap();
    w.until(&[ann, ben], "friends after all", || names(ann, "friends") == ["ben"] && names(ben, "friends") == ["ann"]);
}

#[test]
fn a_link_makes_one_friend_and_who_may_ask_is_kept_to() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    ann.people(&Ask::Who { who: Who::Link }).unwrap();
    let made = ann.people(&Ask::Link).unwrap()["made"].clone();
    let link = made["address"].as_str().unwrap().to_string();
    assert!(link.starts_with("https://commonty.org/friend#") && !made["qr"].as_array().unwrap().is_empty());
    // by name: dropped, and cat sees no difference
    cat.people(&Ask::Ask { person: id(ann) }).unwrap();
    w.until(&[ann, cat], "sent", || sent(cat) && w.boxes.iter().any(|b| b.store.list("").unwrap().iter().any(|n| n.contains("/people/links/"))));
    // whose it is, shown before it is opened
    let whose = ben.people(&Ask::Look { link: link.clone() }).unwrap();
    assert_eq!((whose["name"].as_str(), whose["state"].as_str()), (Some("ann"), Some("nothing")));
    assert!(ben.people(&Ask::Look { link: "https://commonty.org/friend#x".into() }).is_err());
    ben.people(&Ask::Open { link: link.clone() }).unwrap();
    w.until(&[ann, ben], "the link is answered", || names(ann, "friends") == ["ben"] && names(ben, "friends") == ["ann"]);
    assert!(list(ann)["links"].as_array().unwrap().is_empty(), "used");
    // another holder of the same link: no friend, once the boxes said so
    cat.people(&Ask::Open { link }).unwrap();
    w.until(&[ann, ben, cat], "refused", || names(cat, "friends").is_empty() && sent(cat));
    assert_eq!(names(ann, "friends"), ["ben"]);
    assert!(names(ann, "asks").is_empty());
    // nobody: no link either
    ann.people(&Ask::Who { who: Who::Nobody }).unwrap();
    assert!(ann.people(&Ask::Link).is_err());
}

#[test]
fn an_ask_waits_for_the_boxes_and_a_lock_loses_nothing() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    // ben let nothing be known of where he can be written to: his key is not
    // the matter, so ann's ask waits rather than fail
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    ann.lock(commonty_app_core::lock::Why::Asked);
    assert!(ann.people(&Ask::List).is_err(), "locked");
    ann.unlock(Some("654321")).unwrap();
    w.reach(ann);
    assert_eq!(names(ann, "asked"), ["ben"]);
    w.until(&[ann, ben], "the ask comes after the lock", || names(ben, "asks") == ["ann"]);
    assert!(sent(ann));
}

// Whose servers' networks a device is on (games.md): a friend's at once,
// anybody else's after a yes, which all the person's devices know and which
// begins nothing in Friends; and none of somebody blocked
#[test]
fn a_strangers_server_is_joined_after_a_yes_and_a_friends_at_once() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    let thing = |d: &Device| commonty_accounts_guests::game_thing(&d.account_key().unwrap(), "craft");
    let invites = |owner: &Device| {
        placed(&w, ann, owner, "craft");
        placed(&w, owner, owner, "craft");
        let key = owner.with_client(|c| Ok(c.device_key())).unwrap();
        owner.privnet.sign_invites(&owner.account_key().unwrap(), "craft", &[ann.account_key().unwrap()], &[], key.as_ref()).unwrap();
        for d in [owner, ann] {
            d.fresh_state().unwrap();
            d.offer_records();
        }
        let chain = |d: &Device| d.with_client(|c| Ok(commonty_network::kept::chain_record(c.account()))).unwrap();
        // (what ann holds already is refused as stale)
        ann.privnet.held().unwrap().take(&[owner.feed.offered(), vec![chain(owner), chain(ann)]].concat(), now());
        assert!(ann.privnet.server_list(&owner.account_key().unwrap(), "craft").is_some(), "the list is with ann");
    };
    // the game networks ann's device would be on, by their owners
    let me = ann.with_client(|c| Ok(c.device_key().public())).unwrap();
    let on = || {
        let nets = ann.privnet.held().unwrap().networks(now());
        let games = nets.iter().filter(|n| n.kind == commonty_network::rules::Kind::Game && n.nodes.iter().any(|x| x.carrier.0 == me));
        games.map(|n| n.label.clone()).collect::<BTreeSet<_>>()
    };
    let of = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
    invites(ben);
    invites(cat);
    assert_eq!(on(), of(&[]), "nothing read yet");
    ann.people_blocked().unwrap();
    assert_eq!(on(), of(&[]), "before the yes");
    assert!(ann.server_agreed("game:craft").is_err());
    ann.server_agreed(&thing(cat)).unwrap();
    assert_eq!(on(), of(&["cat"]));
    assert!(crate::kept::read(ann).unwrap().all.settings.is_none(), "it begins nothing in Friends");
    befriend(&w, ann, ben, &[ann, ben]);
    assert_eq!(on(), of(&["ben", "cat"]), "a friend's needs no yes");
    ann.people(&Ask::Remove { person: id(ben) }).unwrap();
    assert_eq!(on(), of(&["cat"]), "no friend any more");
    // after a lock nothing, until it is known again
    ann.lock(commonty_app_core::lock::Why::Asked);
    assert_eq!(on(), of(&[]), "locked");
    ann.unlock(Some("654321")).unwrap();
    ann.people_blocked().unwrap();
    assert_eq!(on(), of(&["cat"]), "a yes is kept");
    let other = serde_json::json!({ "agreed": { thing(ben): now() } }).to_string();
    ann.save_file(&format!("{}{}", crate::kept::FOLDER, "ab".repeat(32)), other.as_bytes()).unwrap();
    ann.people_blocked().unwrap();
    assert_eq!(on(), of(&["ben", "cat"]), "said on another device");
    ann.people(&Ask::Block { person: id(cat) }).unwrap();
    assert_eq!(on(), of(&["ben"]), "blocked");
    // which ends the yes, also one of another device that this one had not
    // heard of when it blocked; a new yes counts, within the same second too
    ann.save_file(&format!("{}{}", crate::kept::FOLDER, "cd".repeat(32)), serde_json::json!({ "agreed": { thing(cat): now() - 1 } }).to_string().as_bytes()).unwrap();
    ann.people(&Ask::Unblock { person: id(cat) }).unwrap();
    assert_eq!(on(), of(&["ben"]), "asked about anew");
    ann.server_agreed(&thing(cat)).unwrap();
    assert_eq!(on(), of(&["ben", "cat"]), "a yes after the block");
}

// A person's own servers, and those of an organisation they founded, wait
// neither for a yes nor for the Friends files; those of one somebody added them
// to are asked about as anybody's, whatever they are in it
#[test]
fn ones_own_servers_are_asked_about_never_and_an_organisations_as_anybodys() {
    use commonty_accounts_core::access::Kind;
    let (w, p) = World::new(&["ann", "cat"]);
    let (ann, cat) = (&p[0], &p[1]);
    let me = ann.with_client(|c| Ok(c.device_key().public())).unwrap();
    let users = cat.users().unwrap();
    let key = cat.with_client(|c| Ok(c.device_key())).unwrap();
    let (boss, by) = (cat.account_key().unwrap(), commonty_app_device::signin::Speak(key.as_ref()));
    let who = id(ann);
    let guild = {
        let key = ann.with_client(|c| Ok(c.device_key())).unwrap();
        let (me, by) = (ann.account_key().unwrap(), commonty_app_device::signin::Speak(key.as_ref()));
        let org = ann.users().unwrap().found(&me, &by, "guild").unwrap();
        let id = ann.users().unwrap().access_create(&me, &by, &org, Kind::Work).unwrap();
        ann.users().unwrap().access_read(&id, &me, &by).unwrap();
        org
    };
    let founded = |name: &str, role: &str| {
        let org = users.found(&boss, &by, name).unwrap();
        let id = users.access_create(&boss, &by, &org, Kind::Work).unwrap();
        let at = || users.access_read(&id, &boss, &by).unwrap().changes.len() as u64;
        users.access_change(&id, at(), &boss, &by, &json!({ "do": "add", "key": who, "role": role })).unwrap();
        at();
        org
    };
    let orgs = [founded("acme", "member"), founded("club", "guest")];
    let t = now();
    let controller = SigningKey::from_bytes(&[88; 32]);
    let place = |owner: [u8; 32], name: &str| {
        let p = commonty_network::book::Placement {
            owner: hex::encode(owner), name: name.into(), kind: "game-server".into(), carrier: hex::encode([31; 32]),
            thing: commonty_accounts_guests::game_thing(&owner, name), until: t + 3600, seq: 1, gone: false,
        };
        commonty_network::kept::Rec::Placement(commonty_network::book::sign(&controller, &p)).encode()
    };
    let keeper = ann.privnet.keeper(&ann.dir, Some(signers(&w))).unwrap();
    cat.fresh_state().unwrap();
    cat.offer_records();
    ann.offer_records();
    let chain = |d: &Device| d.with_client(|c| Ok(commonty_network::kept::chain_record(c.account()))).unwrap();
    keeper.take(&[cat.feed.offered(), ann.feed.offered(), vec![chain(ann), chain(cat), place(ann.account_key().unwrap(), "home"), place(orgs[0], "work"), place(orgs[1], "play"), place(guild, "hall")]].concat(), t);
    let on = || {
        let nets = keeper.networks(t);
        let games = nets.iter().filter(|n| n.kind == commonty_network::rules::Kind::Game && n.nodes.iter().any(|x| x.carrier.0 == me));
        games.map(|n| n.label.clone()).collect::<BTreeSet<_>>()
    };
    let of = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
    // the Friends files cannot be read
    ann.save_file(&format!("{}{}", crate::kept::FOLDER, "ab".repeat(32)), b"{\"people\": 7}").unwrap();
    assert!(ann.people_blocked().is_err() && !ann.privnet.lets_known());
    ann.privnet.mine(ann.account_key().unwrap());
    assert_eq!(on(), of(&["ann", "guild"]));
    // she says yes to one
    let work = commonty_accounts_guests::game_thing(&orgs[0], "work");
    ann.privnet.let_in(commonty_app_device::privnet::LetIn { things: [work].into(), ..Default::default() });
    assert_eq!(on(), of(&["acme", "ann", "guild"]));
    // (that it is the missing yes that keeps her off the last, not the records)
    ann.privnet.let_in(commonty_app_device::privnet::LetIn { all: true, ..Default::default() });
    assert_eq!(on(), of(&["acme", "ann", "club", "guild"]));
}

// An organisation somebody added a person to: their devices take part in its
// network, and join its game servers, by their own yes and until they are out
// of it; added again, they are asked again. Their founder is never asked
#[test]
fn an_organisation_is_joined_by_the_persons_own_yes() {
    use commonty_accounts_core::access::Kind;
    let (w, p) = World::new(&["ann", "cat"]);
    let (ann, cat) = (&p[0], &p[1]);
    let me = ann.with_client(|c| Ok(c.device_key().public())).unwrap();
    let found = |d: &Device, name: &str| {
        let key = d.with_client(|c| Ok(c.device_key())).unwrap();
        let (who, by, users) = (d.account_key().unwrap(), commonty_app_device::signin::Speak(key.as_ref()), d.users().unwrap());
        let org = users.found(&who, &by, name).unwrap();
        let id = users.access_create(&who, &by, &org, Kind::Work).unwrap();
        users.access_read(&id, &who, &by).unwrap();
        (org, id)
    };
    let ((acme, record), _) = (found(cat, "acme"), found(ann, "guild"));
    let change = |op: Value| {
        let key = cat.with_client(|c| Ok(c.device_key())).unwrap();
        let (who, by, users) = (cat.account_key().unwrap(), commonty_app_device::signin::Speak(key.as_ref()), cat.users().unwrap());
        let at = || users.access_read(&record, &who, &by).unwrap().changes.len() as u64;
        users.access_change(&record, at(), &who, &by, &op).unwrap();
        at();
    };
    let t = now();
    let work = commonty_accounts_guests::game_thing(&acme, "work");
    let placed = commonty_network::book::Placement {
        owner: hex::encode(acme), name: "work".into(), kind: "game-server".into(), carrier: hex::encode([31; 32]), thing: work, until: t + 3600, seq: 1, gone: false,
    };
    let placed = commonty_network::kept::Rec::Placement(commonty_network::book::sign(&SigningKey::from_bytes(&[88; 32]), &placed)).encode();
    let keeper = ann.privnet.keeper(&ann.dir, Some(signers(&w))).unwrap();
    let chain = |d: &Device| d.with_client(|c| Ok(commonty_network::kept::chain_record(c.account()))).unwrap();
    let hear = || {
        for d in [ann, cat] {
            d.fresh_state().unwrap();
            d.offer_records();
        }
        keeper.take(&[cat.feed.offered(), ann.feed.offered(), vec![chain(ann), chain(cat), placed.clone()]].concat(), now());
    };
    let on = |kind| {
        let nets = keeper.networks(now());
        nets.iter().filter(|n| n.kind == kind && n.nodes.iter().any(|x| x.carrier.0 == me)).map(|n| n.label.clone()).collect::<Vec<_>>()
    };
    let both = || (on(commonty_network::rules::Kind::Org), on(commonty_network::rules::Kind::Game));
    let of = |orgs: &[&str], games: &[&str]| -> (Vec<String>, Vec<String>) { (orgs.iter().map(|s| s.to_string()).collect(), games.iter().map(|s| s.to_string()).collect()) };
    let sorted = || { let (mut a, b) = both(); a.sort(); (a, b) };
    change(json!({ "do": "add", "key": id(ann), "role": "member" }));
    hear();
    ann.privnet.mine(ann.account_key().unwrap());
    assert_eq!(sorted(), of(&["guild"], &[]), "before her files were read");
    assert!(ann.orgs_agreed().unwrap().is_empty());
    assert_eq!(sorted(), of(&["guild"], &[]), "not asked yet");
    let yes = || ann.people(&Ask::AcceptOrg { org: hex::encode(record) }).unwrap();
    yes();
    assert_eq!(sorted(), of(&["acme", "guild"], &["acme"]));
    // on her other devices too, which read the same files; and a role changed asks nothing
    ann.privnet.stop();
    ann.privnet.mine(ann.account_key().unwrap());
    assert_eq!(ann.orgs_agreed().unwrap(), [record].into());
    change(json!({ "do": "setRole", "key": id(ann), "role": "admin" }));
    hear();
    assert_eq!((ann.orgs_agreed().unwrap(), sorted()), ([record].into(), of(&["acme", "guild"], &["acme"])));
    // taken out, and added again
    change(json!({ "do": "remove", "key": id(ann) }));
    hear();
    assert!(ann.orgs_agreed().unwrap().is_empty());
    change(json!({ "do": "add", "key": id(ann), "role": "member" }));
    hear();
    assert!(ann.orgs_agreed().unwrap().is_empty());
    assert_eq!(sorted(), of(&["guild"], &[]), "added again");
    // a yes within the same second counts, and leaving ends it
    yes();
    assert_eq!(sorted(), of(&["acme", "guild"], &["acme"]));
    ann.org_agreed(&hex::encode(record), false).unwrap();
    assert_eq!(sorted(), of(&["guild"], &[]), "left");
}

// An app put back to an older version writes the file with what it knows, and
// leaves the rest as the newer one had it
#[test]
fn what_a_newer_app_wrote_is_kept_when_an_older_one_writes() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    ann.people(&Ask::Block { person: id(ben) }).unwrap();
    let name = format!("{}{}", crate::kept::FOLDER, hex::encode(ann.with_client(|c| Ok(c.device_key().public())).unwrap()));
    let file = || serde_json::from_slice::<Value>(&ann.get_file(&name).unwrap()).unwrap();
    let mut v = file();
    v["later"] = json!({ "game:ab:craft": 1_800_000_000u64, "deep": [{ "a": null }] });
    ann.by("people").save_file(&name, v.to_string().as_bytes()).unwrap();
    ann.people(&Ask::Unblock { person: id(ben) }).unwrap();
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&[ann, ben], "the ask comes", || names(ben, "asks") == ["ann"]);
    assert_eq!(file()["later"], v["later"]);
    assert_ne!(file()["people"], v["people"], "it was written");
}

// what a person's other device chose counts on this one, and a list that
// cannot be read is an error: taken for empty, it would let a blocked person in
#[test]
fn another_devices_choice_counts_and_a_damaged_list_is_no_empty_one() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&[ann, ben], "the ask comes", || names(ben, "asks") == ["ann"]);
    // ben's phone blocks ann
    let here = crate::kept::read(ben).unwrap();
    let them = ann.account_key().unwrap();
    let pair = here.pair(ben.account_key().unwrap(), them);
    let mut phone = crate::kept::Kept::default();
    phone.people.insert(id(ann), here.all.of(&them).block(pair, now() + 1).unwrap().record);
    let file = format!("{}{}", crate::kept::FOLDER, "ab".repeat(32));
    ben.save_file(&file, &serde_json::to_vec(&phone).unwrap()).unwrap();
    assert_eq!((names(ben, "blocked"), names(ben, "asks")), (vec!["ann".to_string()], vec![]));
    assert!(ben.people(&Ask::Accept { person: id(ann) }).is_err());
    ben.save_file(&file, b"{\"people\": 7}").unwrap();
    assert!(ben.people(&Ask::List).is_err() && ben.people(&Ask::Who { who: Who::Nobody }).is_err());
}

// An ending is kept for as long as another device's file may say what it ended:
// that device writes its file only when something changes there
#[test]
fn an_end_and_an_unblock_stand_when_another_devices_file_is_older() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&[ann, ben], "the ask comes", || names(ben, "asks") == ["ann"]);
    ben.people(&Ask::Accept { person: id(ann) }).unwrap();
    ben.people(&Ask::Block { person: id(cat) }).unwrap();
    // so that cat's name shows, had she still been blocked
    ben.fresh_state().unwrap();
    // ben's phone took both in, and wrote nothing since
    let phone = crate::kept::read(ben).unwrap().mine;
    ben.save_file(&format!("{}{}", crate::kept::FOLDER, "ab".repeat(32)), &serde_json::to_vec(&phone).unwrap()).unwrap();
    ben.people(&Ask::Remove { person: id(ann) }).unwrap();
    ben.people(&Ask::Unblock { person: id(cat) }).unwrap();
    assert!(names(ben, "friends").is_empty() && names(ben, "blocked").is_empty());
    // 91 days on, this device saves something
    in_line(ben, || {
        let mut mine = crate::kept::read(ben).unwrap().mine;
        crate::kept::write(ben, &mut mine, now() + 91 * commonty_people::DAY).unwrap();
    });
    assert_eq!((names(ben, "friends"), names(ben, "blocked")), (vec![], vec![]));
}

// ben's second device, as far as others see it: a key that signs for him
struct Phone {
    key: SigningKey,
    // as ann's ask has it
    pass: Pass,
    ask: [u8; 16],
    to: ([u8; 32], [u8; 32]),
    me: [u8; 32],
}

impl Phone {
    // ann asked ben
    fn of(ben: &Device, ann: &Device) -> Phone {
        let (me, them) = (ben.account_key().unwrap(), ann.account_key().unwrap());
        let asked = crate::kept::read(ben).unwrap().all.of(&them);
        let (_, key) = ben.users().unwrap().verified_mail_key(&ben.fresh_state().unwrap(), &them).unwrap();
        Phone { key: SigningKey::from_bytes(&[55; 32]), pass: Pass(asked.theirs.unwrap()), ask: asked.id, to: (them, key), me }
    }
    fn on(&self, ben: &Device) {
        let signer = ben.with_client(|c| Ok(c.device_key())).unwrap();
        ben.users().unwrap().add_way(&self.me, &Speak(signer.as_ref()), &self.key, DEVICE, None).unwrap();
    }
    // asked, and done once its day is over
    fn off(&self, w: &World, ben: &Device) {
        for _ in 0..2 {
            self.ask_off(ben);
            w.ahead.fetch_add(commonty_people::DAY + 60, Ordering::SeqCst);
        }
    }
    fn ask_off(&self, ben: &Device) {
        let signer = ben.with_client(|c| Ok(c.device_key())).unwrap();
        ben.users().unwrap().remove_way(&self.me, &Speak(signer.as_ref()), &self.key.verifying_key().to_bytes()).unwrap();
    }
    fn says(&self, say: Say) -> Vec<u8> {
        self.says_with(say, b"")
    }
    fn says_with(&self, say: Say, text: &[u8]) -> Vec<u8> {
        let item = Item { from: self.me, to: self.to.0, id: self.ask, at: now() + 1, say };
        item.seal_with(text, &self.to.1, &self.key.verifying_key().to_bytes(), &|m| ed25519_dalek::Signer::sign(&self.key, m).to_bytes()).unwrap()
    }
}

fn waiting(d: &Device) -> String {
    let (r, t) = (crate::kept::read(d).unwrap(), now() as i64);
    let ago = |at: u64| format!("{}s ago", t - at as i64);
    let out: Vec<String> = r.mine.out.iter().map(|o| format!("{} to {} made {}, key unknown since {:?}", format!("{:?}", o.send.item.say).chars().take(12).collect::<String>(), &hex::encode(o.send.item.to)[..6], ago(o.send.item.at), o.unknown_since.map(ago))).collect();
    let looked = std::fs::read_to_string(d.dir.join("friends-looked")).ok().and_then(|t| t.parse().ok()).map(ago);
    format!("{} waits to send {out:?}; inbox read {looked:?}", d.username().unwrap())
}

fn rounds(d: &Device) {
    for _ in 0..8 {
        d.people_post();
        std::thread::sleep(Duration::from_millis(100));
    }
}

// A box that ann's device has not reached since it made a pass or a link has an
// older list, and nobody on it ends anything by what it does not know
#[test]
fn a_yes_at_a_box_with_an_older_list_waits_and_ends_nothing() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    let link = ann.people(&Ask::Link).unwrap()["made"]["address"].as_str().unwrap().to_string();
    let space = owner_prefix(&ann.with_client(|c| Ok(c.owner())).unwrap());
    let there = |what: &str| -> Vec<String> { w.boxes[0].store.list("").unwrap().into_iter().filter(|n| n.starts_with(&format!("{space}{what}"))).collect() };
    w.until(&[ann], "a list is there", || !there("people/passes").is_empty() && !there("people/links/").is_empty());
    let older = w.boxes[0].store.get(&there("people/passes")[0]).unwrap();
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&[ann, ben], "the ask comes", || names(ben, "asks") == ["ann"]);
    // both boxes as they were before the ask and the link
    for b in &w.boxes {
        b.store.put(&format!("{space}people/passes"), &older).unwrap();
        for l in b.store.list("").unwrap().iter().filter(|n| n.starts_with(&format!("{space}people/links/"))) {
            b.store.delete(l).unwrap();
        }
    }
    ben.people(&Ask::Accept { person: id(ann) }).unwrap();
    cat.people(&Ask::Open { link }).unwrap();
    rounds(ben);
    rounds(cat);
    assert_eq!((names(ben, "friends"), names(cat, "friends")), (vec!["ann".to_string()], vec!["ann".to_string()]));
    assert!(sent(ben) && sent(cat), "nothing a person can do anything about");
    // ann's device reaches the boxes again
    ann.lock(commonty_app_core::lock::Why::Asked);
    ann.unlock(Some("654321")).unwrap();
    w.reach(ann);
    w.until(&[ann, ben, cat], "both yes come", || names(ann, "friends") == ["ben", "cat"]);
    let out = |d: &Device| crate::kept::read(d).unwrap().mine.out.len();
    w.until(&[ann, ben, cat], "and are done with", || out(ben) + out(cat) == 0);
}

// a yes no box knew the key of, for as long as a box keeps an item since the first
// that said so, was for something over: ended here too. Its own date says nothing,
// and one that waits for another reason ends nothing
#[test]
fn a_yes_never_known_ends_when_its_time_is_over() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&[ann, ben], "the ask comes", || names(ben, "asks") == ["ann"]);
    let ann_key = ann.account_key().unwrap();
    let mut r = crate::kept::read(ben).unwrap();
    let yes = r.all.of(&ann_key).accept(r.pair(ben.account_key().unwrap(), ann_key), now()).unwrap();
    r.keep(&ann_key, yes, None).unwrap();
    let mut o = r.mine.out.pop().unwrap();
    let month = commonty_people::list::ASK_LIFE;
    let first = o.send.item.at + 20 * commonty_people::DAY;
    for (since, at, state) in [(None, first + month, State::Friend), (Some(first), first + month - 1, State::Friend), (Some(first), first + month, State::Nothing)] {
        o.unknown_since = since;
        r.mine.out = vec![o.clone()];
        r.unknown(&o, at);
        assert_eq!((r.all.of(&ann_key).state, r.mine.out.is_empty()), (state, state == State::Nothing));
        // kept with nobody asked: nothing ends by the time alone
        if since.is_some() && state == State::Friend {
            crate::kept::write(ben, &mut r.mine, at + 2 * month).unwrap();
            assert!(r.mine.out.len() == 1 && r.all.of(&ann_key).state == State::Friend);
        }
    }
}

// what came is judged by the names log as it is now: one that cannot be read
// decides nothing, and what came waits for it
#[test]
fn an_answer_from_a_new_device_waits_for_the_names_log() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&[ann, ben], "the ask comes", || names(ben, "asks") == ["ann"]);
    let phone = Phone::of(ben, ann);
    // ann is cut off; ben gets a phone, and it says yes
    w.cut("ann", true);
    phone.on(ben);
    let yes = w.put(ann, &phone.pass, &"1".repeat(32), &phone.says(Say::Yes(Pass([8; 32]))));
    let junk = w.put(ann, &phone.pass, &"2".repeat(32), &[7; SEALED]);
    rounds(ann);
    assert_eq!((w.there(&yes), names(ann, "asked")), (true, vec!["ben".to_string()]), "it waits");
    w.cut("ann", false);
    w.until(&[ann], "the yes counts", || names(ann, "friends") == ["ben"]);
    w.until(&[ann], "and is done with", || !w.there(&yes));
    // what no key here opens may be for one this device has yet to get
    assert!(w.there(&junk));
}

// a device lost and taken off: what it still writes counts for nothing, also
// where the names log held is from before
#[test]
fn a_device_taken_off_counts_no_more_and_none_does_while_that_is_not_known() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&[ann, ben], "the ask comes", || names(ben, "asks") == ["ann"]);
    let phone = Phone::of(ben, ann);
    ben.people(&Ask::Accept { person: id(ann) }).unwrap();
    w.until(&[ann, ben], "the yes comes", || names(ann, "friends") == ["ben"] && sent(ben));
    phone.on(ben);
    ann.fresh_state().unwrap();
    phone.off(&w, ben);
    let end = w.put(ann, &phone.pass, &"3".repeat(32), &phone.says(Say::Ended));
    w.until(&[ann], "it is judged", || !w.there(&end));
    assert_eq!(names(ann, "friends"), ["ben"]);
    w.cut("ann", true);
    let end = w.put(ann, &phone.pass, &"4".repeat(32), &phone.says(Say::Ended));
    rounds(ann);
    assert_eq!((w.there(&end), names(ann, "friends")), (true, vec!["ben".to_string()]), "it waits");
}

fn signers(w: &World) -> commonty_network::kept::Signers {
    let controller = SigningKey::from_bytes(&[88; 32]).verifying_key().to_bytes();
    commonty_network::kept::Signers { owner: OWNER, admins: vec![w.admin.clone()], names: w.names_key, controller }
}
// whom the newest invite list among `records` lets in
fn lets_in(records: &[Vec<u8>]) -> Vec<String> {
    use commonty_network::kept::{Invites, Rec};
    let lists = records.iter().filter_map(|r| match Rec::decode(r) {
        Some(Rec::Invites { body, .. }) => serde_json::from_str::<Invites>(&body).ok(),
        _ => None,
    });
    lists.max_by_key(|l| l.version).map(|l| l.invited).unwrap_or_default()
}

// `d` knows of ann's server as the controller placed it
fn placed(w: &World, d: &Device, ann: &Device, name: &str) {
    use commonty_network::{book, kept};
    let controller = SigningKey::from_bytes(&[88; 32]);
    let keeper = d.privnet.keeper(&d.dir, Some(signers(w))).unwrap();
    let owner = ann.account_key().unwrap();
    let p = book::Placement {
        owner: hex::encode(owner), name: name.into(), kind: "game-server".into(), carrier: hex::encode([31; 32]),
        thing: commonty_accounts_guests::game_thing(&owner, name), until: now() + 3600, seq: 1, gone: false,
    };
    keeper.take(&[kept::Rec::Placement(book::sign(&controller, &p)).encode()], now());
    assert!(d.privnet.has_server(&owner, name));
}
fn on_list(ann: &Device, who: &Device) -> bool {
    let list = ann.privnet.server_list(&ann.account_key().unwrap(), "midgard");
    list.is_some_and(|l| l.invited.contains(&who.account_key().unwrap()))
}
fn seen(d: &Device) -> Vec<String> {
    let v = d.people(&Ask::Servers).unwrap();
    let of = |s: &Value| format!("{} {} {} {}", s["owner"].as_str().unwrap(), s["name"].as_str().unwrap(), s["game"].as_str().unwrap(), s["asked"]);
    v["theirs"].as_array().unwrap().iter().map(of).collect()
}
fn show(ann: &Device, on: bool) {
    ann.people(&Ask::ShowServer { server: "midgard".into(), game: "valheim".into(), on }).unwrap();
}
fn join(d: &Device) {
    let v = d.people(&Ask::Servers).unwrap();
    d.people(&Ask::JoinServer { id: v["theirs"][0]["id"].as_str().unwrap().into() }).unwrap();
}
fn befriend(w: &World, a: &Device, b: &Device, all: &[&Device]) {
    a.people(&Ask::Ask { person: id(b) }).unwrap();
    let is = |d: &Device, which: &str, other: &Device| list(d)[which].as_array().unwrap().iter().any(|p| p["id"] == id(other).as_str());
    w.until(all, "the ask comes", || is(b, "asks", a));
    b.people(&Ask::Accept { person: id(a) }).unwrap();
    w.until(all, "the yes comes", || is(a, "friends", b));
}

#[test]
fn a_server_shows_to_friends_only_when_chosen_and_who_joins_is_let_in() {
    let (w, p) = World::new(&["ann", "ben", "cat", "dan"]);
    let (ann, ben, cat, dan) = (&p[0], &p[1], &p[2], &p[3]);
    let all = [ann, ben, cat, dan];
    placed(&w, ann, ann, "midgard");
    placed(&w, ann, ann, "secret");
    // which devices are ann's, as her box tells it
    ann.fresh_state().unwrap();
    ann.offer_records();
    let chain = ann.with_client(|c| Ok(commonty_network::kept::chain_record(c.account()))).unwrap();
    let told = [ann.feed.offered(), vec![chain]].concat();
    assert_eq!(ann.privnet.held().unwrap().take(&told, now()).1, []);
    befriend(&w, ben, ann, &all);
    befriend(&w, cat, ann, &all);
    rounds(ann);
    rounds(ben);
    assert!(seen(ben).is_empty(), "a friend is told nothing by itself");
    show(ann, true);
    assert_eq!(ann.people(&Ask::Servers).unwrap()["mine"], json!(["midgard"]));
    w.until(&all, "both friends see it", || [ben, cat].iter().all(|d| seen(d) == ["ann midgard valheim false"]));
    assert!(seen(dan).is_empty(), "no friend");
    assert!(ann.privnet.server_list(&ann.account_key().unwrap(), "midgard").is_none(), "seeing it puts nobody on its list");
    join(ben);
    assert_eq!(seen(ben), ["ann midgard valheim true"]);
    w.until(&all, "ben is let in", || on_list(ann, ben));
    assert!(!on_list(ann, cat), "cat did not ask, and ben hears nothing of cat");
    // the box is handed the list as it is signed, by no sync, and again by an
    // app that was closed before a box took it
    let began = Instant::now();
    while lets_in(&ann.feed.offered()) != [id(ben)] {
        assert!(began.elapsed() < Duration::from_secs(10), "the list is signed, and never handed over");
        std::thread::sleep(Duration::from_millis(10));
    }
    let again = commonty_app_device::privnet::Privnet::default();
    again.keeper(&ann.dir, Some(signers(&w))).unwrap();
    let me = ann.with_client(|c| Ok(c.device_key().public())).unwrap();
    assert_eq!(lets_in(&again.offered(&me, &[], None, &[])), [id(ben)]);
    // once ben's device has the list, the server is among his own
    placed(&w, ben, ann, "midgard");
    let invited = ann.privnet.server_list(&ann.account_key().unwrap(), "midgard").unwrap().invited;
    ben.privnet.sign_invites(&ann.account_key().unwrap(), "midgard", &invited, &[], ben.with_client(|c| Ok(c.device_key())).unwrap().as_ref()).unwrap();
    assert!(seen(ben).is_empty());
    let v = ben.people(&Ask::Servers).unwrap();
    assert_eq!((&v["joined"], &v["friends"]), (&serde_json::json!(1), &serde_json::json!(1)), "Games says why none is left");
    // cat joins too; then ann ends it with ben alone, and ben is off at once
    join(cat);
    w.until(&all, "cat is let in", || on_list(ann, cat));
    ann.people(&Ask::Remove { person: id(ben) }).unwrap();
    assert!(!on_list(ann, ben) && on_list(ann, cat));
    assert_eq!(lets_in(&ann.feed.offered()), [id(cat)]);
    // taken off by hand: not let in by it again, and told no more
    ann.server_kept_from("midgard", &id(cat)).unwrap();
    let signer = ann.with_client(|c| Ok(c.device_key())).unwrap();
    ann.privnet.sign_invites(&ann.account_key().unwrap(), "midgard", &[], &[], signer.as_ref()).unwrap();
    w.until(&all, "cat sees it no more", || seen(cat).is_empty());
    rounds(ann);
    assert!(!on_list(ann, cat));
}

// Another device of ann's signs lists of its own, without having heard of this
// one's: the later list wins at the box, and this device makes it whole again
#[test]
fn two_devices_of_the_owner_that_change_the_list_at_once_both_count() {
    use commonty_app_device::invites::{Change, Changes, Stand, FOLDER};
    use commonty_network::kept;
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    let all = [ann, ben, cat];
    placed(&w, ann, ann, "midgard");
    befriend(&w, ben, ann, &all);
    show(ann, true);
    w.until(&all, "ben sees it", || seen(ben).len() == 1);
    join(ben);
    w.until(&all, "ben is let in", || on_list(ann, ben));
    let laptop = SigningKey::from_bytes(&[64; 32]);
    let by = laptop.verifying_key().to_bytes();
    let me = ann.account_key().unwrap();
    // a list of the laptop's: who is on it, what it changed, what it knew of
    let signs = |on: &[&Device], who: &Device, stand: Stand, knew: BTreeMap<String, u64>| {
        let version = ann.privnet.newest_list(&me, "midgard").unwrap().version + 1;
        let invited = on.iter().map(|d| hex::encode(d.account_key().unwrap())).collect();
        let list = kept::Invites { thing: commonty_accounts_guests::game_thing(&me, "midgard"), version, managers: vec![], invited };
        let rec = kept::sign_invites_with(by, |m| laptop.sign(m), &list);
        ann.privnet.set_invites(rec.encode());
        let id = ann.privnet.newest_list(&me, "midgard").unwrap().id;
        let change = Change { version, knew, set: [(hex::encode(who.account_key().unwrap()), stand)].into(), over: Default::default(), fresh: false };
        (id, change)
    };
    let file = format!("{FOLDER}{}", hex::encode(by));
    let mut notes = Changes::new();
    let mut note = |(id, change): (String, Change)| {
        notes.insert(id, change);
        ann.save_file(&file, &serde_json::to_vec(&BTreeMap::from([("midgard", &notes)])).unwrap()).unwrap();
    };
    // cat let in there: until the laptop's note is here, nobody it left out is let in again
    let cat_in = signs(&[cat], cat, Stand::Invited, BTreeMap::new());
    rounds(ann);
    assert!(!on_list(ann, ben) && on_list(ann, cat));
    note(cat_in);
    rounds(ann);
    assert!(on_list(ann, ben) && on_list(ann, cat), "both are on it");
    assert_eq!(lets_in(&ann.feed.offered()).len(), 2, "and the box is told");
    let whole = ann.privnet.newest_list(&me, "midgard").unwrap();
    rounds(ann);
    assert_eq!(ann.privnet.newest_list(&me, "midgard").unwrap(), whole, "once");
    // ben taken off there, and this device lets somebody in without knowing of it
    let off = signs(&[cat], ben, Stand::Off, BTreeMap::from([(whole.id.clone(), whole.version)]));
    note(off);
    rounds(ann);
    assert!(!on_list(ann, ben) && on_list(ann, cat), "a removal stands");
    // let in there offline, and the server is deleted here meanwhile: on no new one
    ann.server_deleted("midgard").unwrap();
    let old = signs(&[cat, ben], ben, Stand::Invited, BTreeMap::from([(whole.id.clone(), whole.version)]));
    signs(&[cat], cat, Stand::Invited, BTreeMap::new());
    note(old);
    rounds(ann);
    assert!(!on_list(ann, ben) && on_list(ann, cat), "an old invitation opens no new server");
}

#[test]
fn turned_off_or_deleted_or_ended_from_the_other_side_everyone_let_in_is_off() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    let all = [ann, ben, cat];
    placed(&w, ann, ann, "midgard");
    befriend(&w, ben, ann, &all);
    // cat was invited by name, which has nothing to do with it
    let signer = ann.with_client(|c| Ok(c.device_key())).unwrap();
    ann.privnet.sign_invites(&ann.account_key().unwrap(), "midgard", &[cat.account_key().unwrap()], &[], signer.as_ref()).unwrap();
    let in_again = || {
        show(ann, true);
        w.until(&all, "it shows", || seen(ben) == ["ann midgard valheim false"]);
        join(ben);
        w.until(&all, "let in", || on_list(ann, ben));
    };
    in_again();
    show(ann, false);
    assert!(!on_list(ann, ben) && on_list(ann, cat));
    w.until(&all, "it is gone", || seen(ben).is_empty());
    in_again();
    ann.server_deleted("midgard").unwrap();
    assert!(!on_list(ann, ben));
    assert_eq!(ann.people(&Ask::Servers).unwrap()["mine"], json!([]));
    w.until(&all, "it is gone too", || seen(ben).is_empty());
    in_again();
    ben.people(&Ask::Remove { person: id(ann) }).unwrap();
    assert!(seen(ben).is_empty());
    w.until(&all, "the end comes", || !on_list(ann, ben));
    assert!(on_list(ann, cat));
}

#[test]
fn letting_a_friend_in_does_not_bring_back_whom_the_owner_takes_off_at_that_moment() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    let all = [ann, ben, cat];
    let me = ann.account_key().unwrap();
    placed(&w, ann, ann, "midgard");
    befriend(&w, ben, ann, &all);
    let signer = ann.with_client(|c| Ok(c.device_key())).unwrap();
    let sign = |who: &[[u8; 32]]| ann.privnet.sign_invites(&me, "midgard", who, &[], signer.as_ref()).unwrap();
    sign(&[cat.account_key().unwrap()]);
    show(ann, true);
    w.until(&all, "it shows", || seen(ben).len() == 1);
    std::thread::scope(|s| {
        // the owner's change is under way before ben joins: the list is read, and
        // not signed yet
        let one = ann.privnet.one_list();
        join(ben);
        rounds(ben);
        let other = s.spawn(|| rounds(ann));
        std::thread::sleep(Duration::from_millis(700));
        assert!(!on_list(ann, ben), "the round waits for it");
        sign(&[]);
        drop(one);
        other.join().unwrap();
    });
    w.until(&all, "ben is let in", || on_list(ann, ben));
    assert!(!on_list(ann, cat));
}

// What a box's signal does, and what an open screen does with no box
// followed: nobody runs a round by hand here
#[test]
fn what_a_friend_sends_is_found_on_a_signal_and_by_an_open_screen() {
    crate::register();
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    let waits = |what: &str, done: &dyn Fn() -> bool| {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(40), "never: {what}");
            w.check();
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let anns = format!("o/{}/people/in/", ann.with_client(|c| Ok(hex::encode(c.owner()))).unwrap());
    let at_a_box = |part: &str| w.boxes.iter().any(|b| b.store.list("").unwrap().iter().any(|n| n.contains(part)));
    let here = |d: &Device, which: &str| list_here(d)[which].as_array().unwrap().len();
    // counting reads what is here and asks no box
    let asks = || ann.people(&Ask::Count).unwrap()["count"].clone();
    rounds(ann);
    ben.people(&Ask::Ask { person: id(ann) }).unwrap();
    waits("the ask is at a box", &|| at_a_box(&anns));
    assert_eq!(asks(), 0);
    let told = commonty_app_device::feed::Pending { topics: [commonty_feed::Topic::Notice as u8].into(), ..Default::default() };
    assert!(ann.sync_on_signal(&told, &|| ()));
    waits("the signal brings it", &|| asks() == 1);
    ann.people(&Ask::Accept { person: id(ben) }).unwrap();
    // ben's open screen, with no box followed
    waits("the open screen finds the yes", &|| here(ben, "friends") == 1);
    placed(&w, ann, ann, "midgard");
    show(ann, true);
    waits("the open Games screen finds the server", &|| seen(ben) == ["ann midgard valheim false"]);
    // one signal, and no list yet: let in once none can be on its way
    join(ben);
    waits("the join is at a box", &|| at_a_box(&format!("{anns}p.")));
    assert!(ann.sync_on_signal(&told, &|| ()));
    waits("ben is let in with nothing more", &|| on_list(ann, ben));
}

// What a friend shows comes with their yes, in no order: read before it, it is
// neither lost nor shown
#[test]
fn what_comes_before_the_yes_it_belongs_to_waits_for_it() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&[ann, ben], "the ask comes", || names(ben, "asks") == ["ann"]);
    let phone = Phone::of(ben, ann);
    phone.on(ben);
    let shows = |name: &str, id: &str| {
        let text = commonty_people::servers::text(&[Shown { name: name.into(), game: "valheim".into(), id: id.repeat(32) }]).unwrap();
        phone.says_with(Say::Servers(*blake3::hash(&text).as_bytes()), &text)
    };
    let early = w.put(ann, &phone.pass, &"1".repeat(32), &shows("midgard", "ab"));
    rounds(ann);
    let named = br#"{"name":"Ben"}"#;
    let name = phone.says_with(Say::Face(*blake3::hash(named).as_bytes()), named);
    w.put(ann, &phone.pass, &"0".repeat(32), &name);
    rounds(ann);
    assert_eq!((w.there(&early), seen(ann)), (true, vec![]), "it waits, and shows nothing");
    // the yes is read after it, in the same round
    w.put(ann, &phone.pass, &"2".repeat(32), &phone.says(Say::Yes(Pass([8; 32]))));
    w.until(&[ann], "it counts", || seen(ann) == ["ben midgard valheim false"] && face(ann, ben)["name"] == "Ben");
    w.until(&[ann], "and is done with", || !w.there(&early));
    // no friend any more: nothing of theirs waits
    ann.people(&Ask::Block { person: id(ben) }).unwrap();
    let late = w.put(ann, &phone.pass, &"3".repeat(32), &shows("asgard", "cd"));
    w.until(&[ann], "it is thrown away", || !w.there(&late));
    assert!(seen(ann).is_empty());
}

// where a friend's words to another app go (app/recovery in the app)
struct Takes;
// (whose device, from whom, the words)
type Taken = (std::path::PathBuf, [u8; 32], Vec<u8>);
static TAKEN: Mutex<Vec<Taken>> = Mutex::new(vec![]);
static REFUSES: AtomicBool = AtomicBool::new(false);
impl commonty_app_device::hooks::Service for Takes {
    fn forget(&self, _: &Device, _: u64) {}
    fn contact_letter(&self, d: &Device, from: &[u8; 32], text: &[u8]) -> Option<Result<(), String>> {
        if REFUSES.load(Ordering::SeqCst) {
            return Some(Err("not now".into()));
        }
        TAKEN.lock().unwrap().push((d.dir.clone(), *from, text.to_vec()));
        Some(Ok(()))
    }
}

// a recovery contact's invitation (docs/design/recovery-contacts.md)
#[test]
fn an_invitation_reaches_a_friend_s_app_once_and_a_stranger_s_never() {
    use commonty_app_device::hooks;
    crate::register();
    hooks::register("takes", &Takes);
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    let me = |d: &Device| d.account_key().unwrap();
    let got = |d: &Device| TAKEN.lock().unwrap().iter().filter(|t| t.0 == d.dir).map(|t| (t.1, t.2.clone())).collect::<Vec<_>>();
    assert!(hooks::write_friend(ann, &me(ben), "no friend yet").is_err());
    befriend(&w, ann, ben, &[ann, ben]);
    assert_eq!(hooks::friends(ann).unwrap(), [me(ben)]);
    // where it can't be kept it stays in the inbox, and comes again
    REFUSES.store(true, Ordering::SeqCst);
    hooks::write_friend(ann, &me(ben), "answer me").unwrap();
    w.until(&[ann], "it went", || crate::kept::read(ann).unwrap().mine.out.is_empty());
    rounds(ben);
    assert_eq!(got(ben), []);
    REFUSES.store(false, Ordering::SeqCst);
    w.until(&[ben], "it is there", || !got(ben).is_empty());
    rounds(ben);
    assert_eq!(got(ben), [(me(ann), b"answer me".to_vec())]);
    // whoever is no friend gets nothing in, though they have a pass: an ask gives one
    cat.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&[cat, ben], "the ask comes", || names(ben, "asks") == ["cat"]);
    let phone = Phone::of(ben, cat);
    phone.on(ben);
    let text = b"let me in";
    let put = w.put(cat, &phone.pass, &"4".repeat(32), &phone.says_with(Say::Contact(*blake3::hash(text).as_bytes()), text));
    rounds(cat);
    assert_eq!((w.there(&put), got(cat)), (true, vec![]), "it waits for the yes it may belong to");
    cat.people(&Ask::Withdraw { person: id(ben) }).unwrap();
    w.until(&[cat], "it is thrown away", || !w.there(&put));
    assert_eq!(got(cat), []);
}

// A JPEG of 96 by 96
const PICTURE: &str = "/9j/4AAQSkZJRgABAQAAAAAAAAD/2wBDABQODxIPDRQSEBIXFRQYHjIhHhwcHj0sLiQySUBMS0dARkVQWnNiUFVtVkVGZIhlbXd7gYKBTmCNl4x9lnN+gXz/2wBDARUXFx4aHjshITt8U0ZTfHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHz/wAARCABgAGADASIAAhEBAxEB/8QAFwABAQEBAAAAAAAAAAAAAAAAAAIBBf/EABUQAQEAAAAAAAAAAAAAAAAAAAAR/8QAFgEBAQEAAAAAAAAAAAAAAAAAAAQG/8QAFREBAQAAAAAAAAAAAAAAAAAAABL/2gAMAwEAAhEDEQA/AOVSppUkNZSqVNKQUqlTSkFKpU0pBSqVNKQUqlTSkFMpU0quE1qpU0pBaqVNKQWqlTSkFqpU0pBaqVNKQWmlZSq4S02lZSkFNpWUpBTaVlKQU2lZSkFNpWUpBSaVgrhNTaVgQU2lYEFNpWBBTaVgQU2lYEFJpU0qqEtKpU0pBSqVNKQUqlTSkFKpU0pBSqVNKQUylTSq4TUqlTSkFKpU0pBSqVNKQUqlTSkFKpU0pBT/2Q==";

fn face(d: &Device, of: &Device) -> Value {
    let who = id(of);
    list(d)["friends"].as_array().unwrap().iter().find(|p| p["id"] == who.as_str()).map(|p| p["face"].clone()).unwrap_or(Value::Null)
}

// Friends see a name and picture once they are set, whoever became a friend
// later too, nobody else does, and both can be taken away again
#[test]
fn a_name_and_picture_show_to_friends_alone_and_only_once_set() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    let all = [ann, ben, cat];
    befriend(&w, ben, ann, &all);
    rounds(ann);
    rounds(ben);
    assert_eq!((face(ben, ann), list(ann)["face"].clone()), (json!({}), json!({})), "nothing by itself");
    assert!(ann.people(&Ask::SetPicture { pictures: vec!["iVBORw0KGgo=".into()] }).is_err());
    let mine = ann.people(&Ask::SetName { name: " Ann  Lee ".into() }).unwrap()["face"].clone();
    assert_eq!(mine, json!({ "name": "Ann Lee" }));
    let mine = ann.people(&Ask::SetPicture { pictures: vec![PICTURE.into()] }).unwrap()["face"].clone();
    assert!(mine["name"] == "Ann Lee" && mine["picture"].as_str().unwrap().len() > 100);
    w.until(&all, "ben sees both", || face(ben, ann) == mine);
    // one who asks is told nothing yet, and a friend from then on is
    cat.people(&Ask::Ask { person: id(ann) }).unwrap();
    w.until(&all, "cat asks", || names(ann, "asks") == ["cat"]);
    rounds(ann);
    rounds(cat);
    assert!(!list(cat).to_string().contains("Ann Lee"));
    ann.people(&Ask::Accept { person: id(cat) }).unwrap();
    w.until(&all, "cat sees both", || face(cat, ann) == mine);
    // what the boxes hold says none of it
    for b in &w.boxes {
        assert!(b.store.list("").unwrap().iter().all(|n| !b.store.get(n).unwrap().windows(7).any(|x| x == b"Ann Lee")));
    }
    // no friend any more: ben's device keeps none of it, and hears no more
    ann.people(&Ask::Remove { person: id(ben) }).unwrap();
    w.until(&all, "the end comes", || names(ben, "friends").is_empty());
    rounds(ben);
    let kept = ben.with_client(|c| Ok(c.list().into_iter().map(|l| l.name).filter(|n| n.starts_with(".commonty/people-faces/")).collect::<Vec<_>>())).unwrap();
    assert!(kept.iter().all(|n| !String::from_utf8(ben.get_file(n).unwrap()).unwrap().contains("Ann Lee")));
    // taken away again, one and then the other
    ann.people(&Ask::SetPicture { pictures: vec![] }).unwrap();
    w.until(&all, "the picture is gone", || face(cat, ann) == json!({ "name": "Ann Lee" }));
    ann.people(&Ask::SetName { name: "  ".into() }).unwrap();
    w.until(&all, "the name too", || face(cat, ann) == json!({}));
    // friends again: nothing old shows
    befriend(&w, ben, ann, &all);
    rounds(ann);
    rounds(ben);
    assert_eq!(face(ben, ann), json!({}));
}

// What another device of the same person set counts, and names and pictures
// that cannot be read stop neither the list nor what else is sent
#[test]
fn another_devices_name_is_told_and_a_damaged_file_stops_nothing_else() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    let all = [ann, ben, cat];
    befriend(&w, ben, ann, &all);
    ann.people(&Ask::SetName { name: "Ann".into() }).unwrap();
    w.until(&all, "ben sees it", || face(ben, ann) == json!({ "name": "Ann" }));
    let file = format!(".commonty/people-faces/{}", "ab".repeat(32));
    ann.save_file(&file, &serde_json::to_vec(&json!({ "mine": { "at": now() + 9, "what": { "name": "Annie" } } })).unwrap()).unwrap();
    assert_eq!(list(ann)["face"], json!({ "name": "Annie" }));
    w.until(&all, "the phone's is told", || face(ben, ann) == json!({ "name": "Annie" }));
    ann.save_file(&file, b"{\"mine\": 7}").unwrap();
    assert!(ann.people(&Ask::SetName { name: "Eve".into() }).is_err());
    assert_eq!(names(ann, "friends"), ["ben"]);
    ann.people(&Ask::Ask { person: id(cat) }).unwrap();
    w.until(&all, "an ask still goes", || names(cat, "asks") == ["ann"]);
}

// `days` go by for `d`: what it keeps of people is that much older, and so is
// when it last read its inbox; it is off and on again
fn days_later(d: &Device, days: u64) {
    // A round still under way has read the lists already, and would save them as
    // they were before these days: it ends first, in the line of all changes, and
    // one that waits there finds its sitting over
    in_line(d, || {
        d.lock(commonty_app_core::lock::Why::Asked);
        d.unlock(Some("654321")).unwrap();
        age(d, days);
    });
}

// `f` in the line of all changes to what `d` keeps of people: none of the app's
// is half done meanwhile
fn in_line<T>(d: &Device, f: impl FnOnce() -> T) -> T {
    let line = |h: &mut crate::Held| (h.line.clone(), h.faces.clone());
    let (lists, faces) = d.this_sitting().unwrap().memory(line).unwrap();
    let _one = (lists.lock().unwrap(), faces.lock().unwrap());
    f()
}

fn age(d: &Device, days: u64) {
    fn older(v: &mut Value, by: u64) {
        match v {
            Value::Object(o) => o.iter_mut().for_each(|(k, v)| match v.as_u64() {
                Some(t) if ["at", "chosen", "floor", "made", "since", "unknown_since"].contains(&k.as_str()) => *v = json!(t.saturating_sub(by)),
                _ => older(v, by),
            }),
            Value::Array(a) => a.iter_mut().for_each(|v| older(v, by)),
            _ => {}
        }
    }
    let by = days * commonty_people::DAY;
    let kept: Vec<String> = d.with_client(|c| Ok(c.list().into_iter().map(|l| l.name).filter(|n| n.starts_with(".commonty/people")).collect())).unwrap();
    for n in kept {
        let mut v: Value = serde_json::from_slice(&d.get_file(&n).unwrap()).unwrap();
        older(&mut v, by);
        d.save_file(&n, &serde_json::to_vec(&v).unwrap()).unwrap();
    }
    let looked = d.dir.join("friends-looked");
    if let Some(t) = std::fs::read_to_string(&looked).ok().and_then(|t| t.parse::<u64>().ok()) {
        std::fs::write(looked, t.saturating_sub(by).to_string()).unwrap();
    }
}

// The boxes keep an end for 30 days. A device off for longer never reads it,
// and learns of it all the same: the old name and picture are gone at once, and
// the friendship once no box knew its key for as long as a yes waits. A friend
// who is one still stays, and their name comes back
#[test]
fn a_device_off_for_longer_than_a_box_keeps_an_end_still_learns_of_it() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    let all = [ann, ben, cat];
    befriend(&w, ann, ben, &all);
    befriend(&w, cat, ben, &all);
    ann.people(&Ask::SetName { name: "Ann Lee".into() }).unwrap();
    ann.people(&Ask::SetPicture { pictures: vec![PICTURE.into()] }).unwrap();
    cat.people(&Ask::SetName { name: "Cat".into() }).unwrap();
    w.until(&all, "ben sees both names", || face(ben, ann)["picture"].is_string() && face(ben, cat) == json!({ "name": "Cat" }));
    // ben's phone, off for good, still says friend
    let phone = crate::kept::read(ben).unwrap().mine;
    ben.save_file(&format!("{}{}", crate::kept::FOLDER, "ab".repeat(32)), &serde_json::to_vec(&phone).unwrap()).unwrap();
    rounds(ben);
    // ben is off from here: ann ends it, and 31 days on no box has that any more
    ann.people(&Ask::Remove { person: id(ben) }).unwrap();
    w.until(&[ann], "the end is sent", || sent(ann));
    let inbox = format!("{}{INBOX}/", owner_prefix(&ben.with_client(|c| Ok(c.owner())).unwrap()));
    for b in &w.boxes {
        for n in b.store.list(&inbox).unwrap() {
            b.store.delete(&n).unwrap();
        }
    }
    for d in all {
        days_later(d, 31);
        w.reach(d);
    }
    assert_eq!(face(ben, ann), json!({}), "an old name and picture show no more");
    w.until(&all, "a friend's name is back", || face(ben, cat) == json!({ "name": "Cat" }));
    rounds(ben);
    assert_eq!(list(ben)["unsent"], 0, "nothing for ben to do or to see");
    // what is on its way gets no older with the days: cat has read it before they pass
    let to_cat = format!("{}{INBOX}/", owner_prefix(&cat.with_client(|c| Ok(c.owner())).unwrap()));
    w.until(&all, "cat reads what ben said", || {
        let told = crate::faces::faces(&ben.this_sitting().unwrap()).unwrap().told[&id(cat)].at;
        now() < told + commonty_people::DAY && sent(ben) && w.boxes.iter().all(|b| b.store.list(&to_cat).unwrap().is_empty())
    });
    // ten days on ben sets a name. What tells ann waits behind what no box took, and is nothing for
    // him to hear of; cat is told all the same
    for d in all {
        days_later(d, 10);
        w.reach(d);
    }
    ben.people(&Ask::SetName { name: "Ben".into() }).unwrap();
    w.until(&all, "cat is told", || face(cat, ben) == json!({ "name": "Ben" }));
    rounds(ben);
    let to_ann = crate::kept::read(ben).unwrap().mine.out.iter().filter(|o| hex::encode(o.send.item.to) == id(ann)).count();
    assert_eq!((to_ann, &list(ben)["unsent"]), (2, &json!(0)));
    // a box may have yet to hear of a key: it takes as long as for a yes
    days_later(ben, 21);
    w.reach(ben);
    w.until(&all, "ben hears of the end", || names(ben, "friends") == ["cat"]);
    rounds(ben);
    assert_eq!((names(ben, "friends"), face(ben, ann)), (vec!["cat".to_string()], Value::Null));
    assert_eq!(names(cat, "friends"), ["ben"]);
}

// A yes, an end or an opened link that no box had any more when it could be
// read, or that never left the device it was said on: neither goes on being a
// friend alone. Three times a month goes by, as nothing here is said more often
fn alone_with(what: impl Fn(&World, &Device, &Device)) {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    let all = [ann, ben];
    what(&w, ann, ben);
    assert_eq!((names(ann, "friends").len(), names(ben, "friends").len()), (0, 1));
    for b in &w.boxes {
        for n in b.store.list("").unwrap().iter().filter(|n| n.contains(INBOX)) {
            b.store.delete(n).unwrap();
        }
    }
    for _ in 0..3 {
        for d in all {
            days_later(d, 31);
            w.reach(d);
            // on all the while: not one that was away
            std::fs::write(d.dir.join("friends-looked"), now().to_string()).unwrap();
        }
        for d in all {
            rounds(d);
        }
    }
    w.until(&all, "ben is no friend alone", || names(ben, "friends").is_empty());
    assert!(names(ann, "friends").is_empty() && sent(ann) && sent(ben));
    // and they can be friends after all
    befriend(&w, ann, ben, &all);
}

#[test]
fn a_yes_nobody_read_leaves_no_friend_on_one_side() {
    alone_with(|w, ann, ben| {
        ann.people(&Ask::Ask { person: id(ben) }).unwrap();
        w.until(&[ann, ben], "the ask comes", || names(ben, "asks") == ["ann"]);
        ann.lock(commonty_app_core::lock::Why::Asked);
        ben.people(&Ask::Accept { person: id(ann) }).unwrap();
        w.until(&[ben], "the yes is sent", || sent(ben));
        ann.unlock(Some("654321")).unwrap();
    });
}

#[test]
fn an_end_that_never_left_its_device_is_learned_all_the_same() {
    alone_with(|w, ann, ben| {
        befriend(w, ann, ben, &[ann, ben]);
        // ann's device says it to nobody, and is off for a month
        w.cut("ann", true);
        ann.net.reset();
        ann.people(&Ask::Remove { person: id(ben) }).unwrap();
        in_line(ann, || {
            let mut mine = crate::kept::read(ann).unwrap().mine;
            crate::kept::write(ann, &mut mine, now() + 31 * commonty_people::DAY).unwrap();
        });
        w.cut("ann", false);
    });
}

#[test]
fn a_link_opened_and_never_answered_leaves_no_friend_on_one_side() {
    alone_with(|w, ann, ben| {
        let made = ann.people(&Ask::Link).unwrap()["made"].clone();
        rounds(ann);
        ann.lock(commonty_app_core::lock::Why::Asked);
        ben.people(&Ask::Open { link: made["address"].as_str().unwrap().into() }).unwrap();
        w.until(&[ben], "it is sent", || sent(ben));
        ann.unlock(Some("654321")).unwrap();
    });
}

// One box said once that it does not know the key, and the device was off for a
// month after that: it asks again before it ends anything, and by now the box knows
#[test]
fn a_device_back_after_one_unknown_answer_asks_again_before_it_ends_a_friendship() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    befriend(&w, ann, ben, &[ann, ben]);
    rounds(ben);
    // the boxes have a list of ben's from before ann, as ones put back would
    let list = format!("{}{PASSES}", owner_prefix(&ben.with_client(|c| Ok(c.owner())).unwrap()));
    let right: Vec<Vec<u8>> = w.boxes.iter().map(|b| b.store.get(&list).unwrap()).collect();
    for b in &w.boxes {
        b.store.put(&list, &[7; 64 * 32]).unwrap();
    }
    ann.people(&Ask::SetName { name: "Ann Lee".into() }).unwrap();
    let waits = || crate::kept::read(ann).unwrap().mine.out.iter().any(|o| o.unknown_since.is_some());
    w.until(&[ann], "a box does not know the key", waits);
    for (b, l) in w.boxes.iter().zip(&right) {
        b.store.put(&list, l).unwrap();
    }
    days_later(ann, 40);
    w.reach(ann);
    // a change of ann's own ends nothing before a box was asked
    ann.people(&Ask::Who { who: Who::Link }).unwrap();
    assert_eq!(names(ann, "friends"), ["ben"]);
    w.until(&[ann], "it is sent after all", || !waits());
    rounds(ann);
    assert_eq!(names(ann, "friends"), ["ben"]);
}

// The users Worker hears whom somebody writes to when their key is asked for: once
// for a friend, and again only when a device of theirs is taken off, until the key
// that follows is there, or when a box did not take what was sent
#[test]
fn a_friends_key_is_asked_for_once_and_again_only_when_it_may_have_changed() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    let all = [ann, ben];
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    w.until(&all, "the ask comes", || names(ben, "asks") == ["ann"]);
    // a device more changes no key
    let phone = Phone::of(ben, ann);
    phone.on(ben);
    // the helper looked it up itself
    let before = w.asked_key("ben", ann);
    ben.people(&Ask::Accept { person: id(ann) }).unwrap();
    w.until(&all, "the yes comes", || names(ann, "friends") == ["ben"]);
    let mut n = 0;
    let mut told = |what: &str| {
        n += 1;
        let name = format!("Ann {n}");
        ann.people(&Ask::SetName { name: name.clone() }).unwrap();
        w.until(&all, what, || face(ben, ann)["name"] == name.as_str());
        w.asked_key("ann", ben)
    };
    assert_eq!(told("a name"), 1);
    for _ in 0..3 {
        for d in all {
            days_later(d, 9);
            w.reach(d);
        }
        assert_eq!(told("a name again"), 1);
    }
    assert_eq!(w.asked_key("ben", ann), before + 1);
    // the phone is taken off: the key is asked for until the next one is there
    phone.off(&w, ben);
    assert_eq!(told("after the phone"), 2);
    assert_eq!(told("the same key still"), 3);
    let (key, gen, _) = ben.test_mail_key();
    ben.test_publish_mail_key(gen + 1, key);
    assert_eq!(told("the new key"), 4);
    assert_eq!(told("and no more"), 4);
    // what no box takes puts it in doubt
    not_taken(ann, ben);
    assert_eq!((told("after it was not taken"), told("and then no more")), (5, 5));
    // the friendship over, no key is kept; the end itself asked for none
    ann.people(&Ask::Remove { person: id(ben) }).unwrap();
    w.until(&all, "the end comes", || names(ben, "friends").is_empty());
    rounds(ann);
    assert_eq!(w.asked_key("ann", ben), 5);
    assert!(crate::kept::read(ann).unwrap().all.keys.is_empty());
}

// something ann said to ben, of which no box knew the key
fn not_taken(ann: &Device, ben: &Device) {
    in_line(ann, || {
        let r = crate::kept::read(ann).unwrap();
        let item = r.all.of(&ben.account_key().unwrap()).tell(r.pair(ann.account_key().unwrap(), ben.account_key().unwrap()), Say::Face([1; 32]), now()).unwrap();
        let mut mine = r.mine;
        let o = crate::kept::Out { send: item, link: None, stamp: None, text: None, sealed: None, unknown_since: None };
        mine.out.push(o.clone());
        let mut r = crate::kept::Read { all: r.all, mine };
        assert!(r.unknown(&o, now()));
        r.mine.out.clear();
        crate::kept::write(ann, &mut r.mine, now()).unwrap();
    });
}

// ann and ben are friends and ben takes `n` devices off: asked for, and not done yet.
// Then ann, what she says next, and the key she says it under
fn asked_off(n: u8, what: impl Fn(&World, &Device, &Device, &dyn Fn(u64), &dyn Fn() -> u64)) {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    befriend(&w, ann, ben, &[ann, ben]);
    let first = Phone::of(ben, ann);
    let more: Vec<Phone> = (0..n).map(|i| Phone { key: SigningKey::from_bytes(&[60 + i; 32]), pass: Pass(first.pass.0), ..first }).collect();
    more.iter().for_each(|m| m.on(ben));
    let said = std::cell::Cell::new(0);
    let gen = || {
        said.set(said.get() + 1);
        let name = format!("Ann {}", said.get());
        ann.people(&Ask::SetName { name: name.clone() }).unwrap();
        w.until(&[ann, ben], "ben reads it", || face(ben, ann)["name"] == name.as_str());
        crate::kept::read(ann).unwrap().all.keys[&id(ben)].gen
    };
    let (key, now, _) = ben.test_mail_key();
    assert_eq!(gen(), now);
    more.iter().for_each(|m| m.ask_off(ben));
    let moved = |by: u64| ben.test_publish_mail_key(now + by, key);
    what(&w, ann, ben, &moved, &|| gen() - now);
}

// A removal is done a day after it is asked, and the key moves when it is asked
#[test]
fn a_friends_new_key_is_used_while_the_removal_is_only_asked_for() {
    for n in [1, 2] {
        asked_off(n, |_, _, _, moved, says| {
            moved(1);
            assert_eq!(says(), 1, "{n} taken off");
        });
    }
}

// However late the new key comes, and with two devices taken off, after the first
// new key the second: neither is missed. The users service is asked before each message
#[test]
fn a_friends_new_key_is_used_however_late_it_comes() {
    for n in [1, 2] {
        asked_off(n, |w, ann, ben, moved, says| {
            let asked = || w.asked_key("ann", ben);
            let week = || {
                for d in [ann, ben] {
                    days_later(d, 8);
                    w.reach(d);
                }
            };
            for by in 1..=u64::from(n) {
                assert_eq!(says(), by - 1);
                week();
                assert_eq!(says(), by - 1, "still the one before");
                let before = asked();
                assert_eq!((says(), asked()), (by - 1, before + 1), "asked for every one");
                not_taken(ann, ben);
                assert_eq!((says(), asked()), (by - 1, before + 2));
                moved(by);
                week();
                assert_eq!(says(), by, "{n} taken off");
            }
            // as many came as were taken off: that one stands
            let before = asked();
            week();
            assert_eq!((says(), asked()), (u64::from(n), before));
        });
    }
}

// The key read six days after a device was taken off is not the one of the day
// after it: no day passes on which it is used unasked
#[test]
fn a_key_that_may_have_moved_is_never_used_unasked() {
    asked_off(1, |w, ann, ben, moved, says| {
        let days = |n: u64| {
            for d in [ann, ben] {
                days_later(d, n);
                w.reach(d);
            }
        };
        assert_eq!(says(), 0);
        days(6);
        assert_eq!(says(), 0);
        moved(1);
        days(2);
        assert_eq!(says(), 1);
    });
}

// The users service is silent, for however long: what is said to a friend who took
// a device off waits, says so, and goes by itself once there is an answer
#[test]
fn without_an_answer_a_message_waits_for_the_newest_key_and_goes_by_itself() {
    asked_off(1, |w, ann, ben, moved, says| {
        assert_eq!(says(), 0);
        w.cut("ann", true);
        moved(1);
        ann.people(&Ask::SetName { name: "Waits".into() }).unwrap();
        let old = crate::kept::read(ann).unwrap().all.keys[&id(ben)].key.clone();
        for _ in 0..5 {
            rounds(ann);
            rounds(ben);
            assert_ne!(face(ben, ann)["name"], "Waits");
            let r = crate::kept::read(ann).unwrap();
            assert!(!r.mine.out.is_empty() && r.mine.out.iter().all(|o| o.sealed.is_none()), "nothing is sealed to {old}");
            assert_eq!((&list(ann)["unsent"], &list(ann)["noKey"], &list(ann)["away"]), (&json!(1), &json!(true), &json!(false)));
            for d in [ann, ben] {
                days_later(d, 8);
                w.reach(d);
            }
        }
        w.cut("ann", false);
        w.until(&[ann, ben], "it goes", || face(ben, ann)["name"] == "Waits" && sent(ann));
        assert_eq!((&list(ann)["noKey"], crate::kept::read(ann).unwrap().all.keys[&id(ben)].owed), (&json!(false), 0));
    });
}

// `d` says `ask`, the boxes take it, and `d` never hears so; then the key of `to`
// moves, `times` over, the answers to what is sent again being lost as well
fn lost_and_moved(w: &World, d: &Device, to: &Device, ask: Ask, door: &str, times: u8) {
    let extra: Vec<Phone> = (0..times).map(|i| Phone { key: SigningKey::from_bytes(blake3::hash(format!("{i} {}", id(to)).as_bytes()).as_bytes()), pass: Pass([0; 32]), ask: [0; 16], to: ([0; 32], [0; 32]), me: to.account_key().unwrap() }).collect();
    extra.iter().for_each(|p| p.on(to));
    let (own, gen, _) = to.test_mail_key();
    let waits = || crate::kept::read(d).unwrap().mine.out.first().and_then(|o| o.sealed.clone()).map(|s| s.to);
    w.lose(ANSWERS);
    d.people(&ask).unwrap();
    w.until(&[d], "a box has it", || w.left(to, door) > 0);
    assert!(waits().is_some(), "sent, and no answer heard");
    for i in 0..times {
        extra[usize::from(i)].ask_off(to);
        // of more than one the last is one they can read with
        let key = if i > 0 && i + 1 == times { own } else { [90 + i; 32] };
        to.test_publish_mail_key(gen + 1 + u64::from(i), key);
        // sent under the new key, or known to be there
        w.until(&[d], "it goes on", || waits().is_none_or(|k| k == hex::encode(key)));
    }
    w.lose(NOTHING);
    w.until(&[d], "it is done with", || crate::kept::read(d).unwrap().mine.out.is_empty());
}

// The answer to a link is at a box, whose own answer was lost, and the key it was
// sealed to moves: sealed anew the box calls the link used, which is by this one
#[test]
fn an_answer_a_box_has_already_ends_no_friendship_when_their_key_moves() {
    for times in [1, 2] {
        let (w, p) = World::new(&["ann", "ben"]);
        let (ann, ben) = (&p[0], &p[1]);
        let link = ann.people(&Ask::Link).unwrap()["made"]["address"].as_str().unwrap().to_string();
        rounds(ann);
        lost_and_moved(&w, ben, ann, Ask::Open { link }, "l", times);
        assert_eq!(names(ben, "friends"), ["ann"]);
        w.until(&[ann, ben], "ann has it", || names(ann, "friends") == ["ben"]);
        rounds(ben);
        assert_eq!((names(ann, "friends"), names(ben, "friends")), (vec!["ben".to_string()], vec!["ann".to_string()]));
    }
}

// An ask changes once at a box, and that is for taking it back
#[test]
fn an_ask_a_box_has_already_is_not_changed_when_their_key_moves() {
    let (w, p) = World::new(&["ann", "ben", "cat"]);
    let (ann, ben, cat) = (&p[0], &p[1], &p[2]);
    lost_and_moved(&w, ann, ben, Ask::Ask { person: id(ben) }, "a", 2);
    w.until(&[ann, ben], "ben is asked", || names(ben, "asks") == ["ann"]);
    ben.people(&Ask::Accept { person: id(ann) }).unwrap();
    w.until(&[ann, ben], "friends", || names(ann, "friends") == ["ben"] && names(ben, "friends") == ["ann"]);
    lost_and_moved(&w, ann, cat, Ask::Ask { person: id(cat) }, "a", 2);
    w.until(&[ann, cat], "cat is asked", || names(cat, "asks") == ["ann"]);
    ann.people(&Ask::Withdraw { person: id(cat) }).unwrap();
    w.until(&[ann, cat], "it is taken back", || names(cat, "asks").is_empty());
}

// Sealed and taken by no box yet, and a device taken off before it went: it is
// sealed anew, to the newest key
#[test]
fn what_waits_for_a_box_goes_under_the_newest_key() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    befriend(&w, ann, ben, &[ann, ben]);
    let phone = Phone::of(ben, ann);
    phone.on(ben);
    w.lose(ITEMS);
    ann.people(&Ask::Remove { person: id(ben) }).unwrap();
    let to = || crate::kept::read(ann).unwrap().mine.out.first().and_then(|o| o.sealed.clone()).map(|s| s.to);
    let (key, gen, _) = ben.test_mail_key();
    w.until(&[ann], "it is sealed", || to() == Some(hex::encode(key)));
    phone.ask_off(ben);
    let new = [9; 32];
    ben.test_publish_mail_key(gen + 1, new);
    w.until(&[ann], "and anew", || to() == Some(hex::encode(new)));
    // ben's own again, to read it with
    let other = Phone { key: SigningKey::from_bytes(&[61; 32]), ..phone };
    other.on(ben);
    w.ahead.fetch_add(3700, Ordering::SeqCst);
    other.ask_off(ben);
    ben.test_publish_mail_key(gen + 2, key);
    w.until(&[ann], "and once more", || to() == Some(hex::encode(key)));
    w.lose(NOTHING);
    w.until(&[ann, ben], "it goes", || names(ben, "friends").is_empty() && sent(ann));
}

// A removal asked for and called off is in no list any more, yet it moved the key:
// the next newer key may be that one's, not the one of the device then taken off.
// Asked by another device, or by the recovery key
#[test]
fn a_removal_called_off_does_not_pass_for_the_next_one() {
    for by_recovery in [false, true] {
        asked_off(0, |w, ann, ben, moved, says| {
            let first = Phone::of(ben, ann);
            let [lost, sold] = [70, 71].map(|k| Phone { key: SigningKey::from_bytes(&[k; 32]), pass: Pass(first.pass.0), ..first });
            let root = Keys::from_recovery(&w.recovery.lock().unwrap()["ben"]).unwrap();
            let (users, me) = (ben.users().unwrap(), first.me);
            let off = |p: &Phone| {
                let key = p.key.verifying_key().to_bytes();
                if by_recovery { users.remove_way(&me, &Speak(root.signer()), &key).unwrap() } else { p.ask_off(ben) }
                key
            };
            lost.on(ben);
            sold.on(ben);
            let gone = off(&lost);
            users.cancel_removal(&me, &Speak(root.signer()), &gone).unwrap();
            w.ahead.fetch_add(3700, Ordering::SeqCst);
            off(&sold);
            // ann wrote nothing meanwhile, and the key of the first is there
            moved(1);
            assert_eq!(says(), 1);
            for d in [ann, ben] {
                days_later(d, 8);
                w.reach(d);
            }
            moved(2);
            assert_eq!(says(), 2, "asked by the recovery key: {by_recovery}");
        });
    }
}

// The recovery key replaced moves the key too, and with it the names log forgets
// what was asked before: a removal called off before or after it is not missed
#[test]
fn a_removal_called_off_beside_a_new_recovery_key_is_not_missed() {
    for off_first in [true, false] {
        asked_off(0, |w, ann, ben, moved, says| {
            let first = Phone::of(ben, ann);
            let lost = Phone { key: SigningKey::from_bytes(&[72; 32]), pass: Pass(first.pass.0), ..first };
            let old = Keys::from_recovery(&w.recovery.lock().unwrap()["ben"]).unwrap();
            let new = SigningKey::from_bytes(&[73; 32]);
            let users = ben.users().unwrap();
            let me = ben.with_client(|c| Ok(c.device_key())).unwrap();
            lost.on(ben);
            let called_off = |root: &dyn Speaker| {
                lost.ask_off(ben);
                users.cancel_removal(&first.me, root, &lost.key.verifying_key().to_bytes()).unwrap();
            };
            if off_first {
                called_off(&Speak(old.signer()));
            }
            let step = users.rotate_root_signed(&first.me, &Speak(old.signer()), &new, &Speak(me.as_ref())).unwrap();
            users.send_signed(&step).unwrap();
            if !off_first {
                called_off(&new);
            }
            moved(1);
            assert_eq!(says(), 1);
            for d in [ann, ben] {
                days_later(d, 8);
                w.reach(d);
            }
            moved(2);
            assert_eq!(says(), 2, "called off first: {off_first}");
        });
    }
}

// A round reads the list, and the device is locked and unlocked before it saves:
// what was chosen meanwhile stands
#[test]
fn a_round_of_a_sitting_that_is_over_saves_nothing() {
    let (_w, p) = World::new(&["ann"]);
    let ann = &p[0];
    ann.people(&Ask::Who { who: Who::Nobody }).unwrap();
    let late = crate::changing(&ann.this_sitting().unwrap(), |_| {
        ann.lock(commonty_app_core::lock::Why::Asked);
        ann.unlock(Some("654321")).unwrap();
        ann.people(&Ask::Who { who: Who::Link })?;
        Ok(())
    });
    assert_eq!(late, Err("locked".into()));
    assert_eq!(list(ann)["who"], "link");
}

// The page says that something waits for a box only while there is none
#[test]
fn what_waits_is_said_to_wait_for_a_box_only_without_one() {
    let (w, p) = World::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    ann.lock(commonty_app_core::lock::Why::Asked);
    ann.unlock(Some("654321")).unwrap();
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    rounds(ann);
    assert_eq!((&list(ann)["unsent"], &list(ann)["away"]), (&json!(1), &json!(true)));
    w.reach(ann);
    assert_eq!(list(ann)["away"], false);
    w.until(&[ann, ben], "it goes", || names(ben, "asks") == ["ann"] && sent(ann));
}
