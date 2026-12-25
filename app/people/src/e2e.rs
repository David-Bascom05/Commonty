//! Friends from end to end, headless: the users service's logic over HTTP,
//! two boxes with their inboxes, and people's app devices. Asking, saying yes,
//! declining, taking back, removing, blocking, a link, and what another
//! device of the same person chose; and that nobody is told a no.
use crate::{Ask, PeopleExt};
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::allowance::{self as al, Token, STAMP};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_device::device::{now, Device};
use commonty_app_device::signin::Config;
use commonty_app_keystore::FileStore;
use commonty_people::list::Who;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage_net::allowance::BoxEntry;
use commonty_storage_net::people::Inboxes;
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::server::PieceServer;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const SEED: [u8; 32] = [44; 32];
const OWNER: [u8; 32] = [5; 32];

struct Box {
    key: SigningKey,
    store: Arc<DirStore>,
    people: Arc<Inboxes>,
    spec: String,
    // moves on a minute at each check, as the box's clock would
    checks: std::sync::atomic::AtomicU64,
}

struct World {
    tmp: tempfile::TempDir,
    url: String,
    admin: String,
    names_key: [u8; 32],
    boxes: Vec<Box>,
    users: Users,
    david: [u8; 32],
    laptop: SigningKey,
    spent: std::sync::Mutex<std::collections::BTreeMap<String, usize>>,
    _rt: tokio::runtime::Runtime,
}

fn a_box(rt: &tokio::runtime::Runtime, dir: &Path, n: u8, accounts: &[[u8; 32]]) -> Box {
    let key = SigningKey::from_bytes(&[n; 32]);
    let store = Arc::new(DirStore::create(&dir.join(format!("disk{n}"))).unwrap());
    let server = PieceServer::new(store.clone(), key.clone(), accounts, &[], &[], 1 << 30);
    let state = dir.join(format!("state{n}"));
    std::fs::create_dir_all(&state).unwrap();
    let people = Arc::new(Inboxes::at(&state, store.clone()).unwrap());
    people.take_key(al::month_of(now()), al::month_key(&STAMP, &SEED, al::month_of(now())).unwrap(), now()).unwrap();
    let _ = server.people.set(people.clone());
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    rt.spawn(commonty_storage_net::service::direct(listener, Arc::new(server), key.clone()));
    let spec = spec(&key.verifying_key().to_bytes(), &[Route::Direct(format!("http://{addr}"))]);
    Box { key, store, people, spec, checks: 0.into() }
}

impl World {
    /// `names` signed up, each on a device; the boxes serve them all
    fn new(names: &[&str]) -> (World, Vec<Device>) {
        let tmp = tempfile::tempdir().unwrap();
        let (admin_file, admin) = commonty_app_device::testing::ssh_key(tmp.path());
        let names_signer = SigningKey::from_bytes(&[77; 32]);
        let names_key = Speaker::public(&names_signer);
        let mut service = Service::new(OWNER, vec![admin.clone()]);
        service.set_names_key(names_signer);
        service.set_allowance(Some(SEED), Some([9; 32]));
        let (addr, _svc) = serve(service).unwrap();
        let url = format!("http://{addr}");
        let users = Users::http(&url, OWNER, vec![admin.clone()]);
        let first = invite_key(&new_secret().unwrap());
        commonty_app_device::testing::first_invite(&users, &admin_file, Speaker::public(&first));
        users.hold(&first, "david").unwrap();
        let laptop = SigningKey::from_bytes(&[6; 32]);
        let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let mut w = World { tmp, url, admin, names_key, boxes: vec![], users, david, laptop, spent: Default::default(), _rt: rt };
        // signed up before there are boxes: whom they serve is known then
        let people: Vec<Device> = names.iter().map(|n| w.sign_up(n)).collect();
        let accounts: Vec<[u8; 32]> = people.iter().map(|d| d.with_client(|c| Ok(c.owner())).unwrap()).collect();
        w.boxes = [31, 32].iter().map(|n| a_box(&w._rt, w.tmp.path(), *n, &accounts)).collect();
        for d in &people {
            w.reach(d);
        }
        (w, people)
    }

    fn sign_up(&self, name: &str) -> Device {
        let dir = self.tmp.path().join(name);
        let d = Device::with_parts(
            &dir,
            std::boxed::Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            Config {
                transport: Arc::new(Http::new(&self.url)),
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
        d.test_sign_up(Some(Zeroizing::new("654321".into()))).unwrap();
        d.with_client(|c| {
            d.publish_mail_key(c);
            Ok(())
        })
        .unwrap();
        d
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
                panic!("never: {what}\n{}\n{stored:?}", lists.join("\n"));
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
        assert!(ann.people(&Ask::Find { name: part.into() }).is_err(), "{part}");
    }
    let found = ann.people(&Ask::Find { name: " @Ben ".into() }).unwrap();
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
