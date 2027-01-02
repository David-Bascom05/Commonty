//! Recovery contacts from end to end, headless: the users service's logic over
//! HTTP, three boxes with their own count of the wait, ann's app and bob's.
//! Friends' inbox is a stand-in here (app/people has its own tests), and so is
//! the app whose things go in.
use crate::{Ask, RecoveryExt};
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::{Answer as Said, Http, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_contacts::decide::{Answer, App, Thing};
use commonty_accounts_contacts::facts::{Facts, WHOLE};
use commonty_accounts_worker::local::serve_ahead;
use commonty_accounts_worker::recovery_contacts::{DAY, WEEK};
use commonty_accounts_worker::service::{Service as Worker, State};
use commonty_app_core::commands::SignIn;
use commonty_app_device::device::{now, Device};
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::signin::Config;
use commonty_app_device::testing::{first_invite, place_id, ssh_key};
use commonty_app_keystore::FileStore;
use commonty_storage::boxes::DirStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::time_evidence::{fake, Evidence, Policy};
use commonty_storage_net::closed::TimeSource;
use commonty_storage_net::contacts::{Contacts, Log};
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::server::PieceServer;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

const OWNER: [u8; 32] = [5; 32];
const PIN: &str = "654321";

fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(PIN.into()))
}

// a friend's inbox: whom it is from, for whom, and the words
type Letters = Vec<([u8; 32], [u8; 32], String)>;
static POST: Mutex<Letters> = Mutex::new(vec![]);
struct Friends;
impl Service for Friends {
    fn forget(&self, _: &Device, _: u64) {}
    fn friends(&self, _: &Device) -> Option<Result<Vec<[u8; 32]>, String>> {
        Some(Ok(FRIENDS.lock().unwrap().iter().copied().collect()))
    }
    fn write_friend(&self, d: &Device, to: &[u8; 32], text: &str) -> Option<Result<(), String>> {
        POST.lock().unwrap().push((d.account_key().unwrap(), *to, text.into()));
        Some(Ok(()))
    }
}
static FRIENDS: Mutex<BTreeSet<[u8; 32]>> = Mutex::new(BTreeSet::new());

// pictures of each device's person, by the device's folder, and which are hidden
static HIDDEN: Mutex<BTreeMap<PathBuf, BTreeMap<String, bool>>> = Mutex::new(BTreeMap::new());
struct Pictures;
struct Library(BTreeMap<String, bool>, PathBuf);
// what the app makes for a contact, a part each time it is asked: picture 9 is
// there once it was asked twice
static MADE: Mutex<BTreeMap<PathBuf, u8>> = Mutex::new(BTreeMap::new());
fn made(d: &Device) -> Option<u8> { MADE.lock().unwrap().get(&d.dir).copied() }
// done once, as the app named is asked for its things
type Meanwhile = (PathBuf, std::boxed::Box<dyn FnOnce() + Send>);
static MEANWHILE: Mutex<Vec<Meanwhile>> = Mutex::new(vec![]);
impl App for Library {
    fn name(&self) -> &str { "photos" }
    fn answers(&self) -> bool { true }
    fn folders(&self) -> Vec<String> { vec!["photos/o".into()] }
    fn prepare(&self) -> Result<bool, String> {
        let mut all = MADE.lock().unwrap();
        let n = all.entry(self.1.clone()).or_default();
        *n = n.saturating_add(1);
        Ok(*n < 2)
    }
    fn nobody(&self) -> Result<(), String> {
        MADE.lock().unwrap().remove(&self.1);
        Ok(())
    }
    fn things(&self) -> Result<Vec<String>, String> {
        let there = MADE.lock().unwrap().get(&self.1).is_some_and(|n| *n >= 2);
        Ok(self.0.keys().filter(|k| there || **k != name(9)).cloned().collect())
    }
    fn says(&self, t: &str) -> Result<Answer, String> { Ok(if self.0[t] { Answer::Out } else { Answer::In }) }
    fn thing(&self, t: &str) -> Result<Thing, String> {
        let facts = Facts { title: format!("{}.jpg", &t[..2]), kind: "image/jpeg".into(), ..Default::default() };
        Ok(Thing { facts: facts.encode(), files: vec![(WHOLE.into(), format!("photos/o/{t}"))] })
    }
}
impl Service for Pictures {
    fn forget(&self, _: &Device, _: u64) {}
    fn contact_app(&self, d: &Device) -> Option<std::boxed::Box<dyn App>> {
        let all = HIDDEN.lock().unwrap().get(&d.dir).cloned().unwrap_or_default();
        let then = {
            let mut m = MEANWHILE.lock().unwrap();
            m.iter().position(|x| x.0 == d.dir).map(|i| m.remove(i).1)
        };
        if let Some(f) = then {
            f();
        }
        Some(std::boxed::Box::new(Library(all, d.dir.clone())))
    }
}

// a device's way to the users service, which a test cuts
struct Cut(Http, Arc<AtomicBool>);
impl Transport for Cut {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Said, String> {
        if self.1.load(Ordering::SeqCst) {
            return Err("the users service did not answer: no network".into());
        }
        self.0.call(method, path, body)
    }
}

// the log as a box reads it
struct Read(Users);
impl Log for Read {
    fn state(&self) -> Result<State, String> {
        self.0.state_now()
    }
}
struct Clock(Arc<AtomicU64>);
impl TimeSource for Clock {
    fn evidence(&self, _: &Policy, nonce: &[u8; 32]) -> std::io::Result<Evidence> {
        Ok(fake::evidence(60, nonce, now() + self.0.load(Ordering::SeqCst)))
    }
}

struct World {
    tmp: tempfile::TempDir,
    url: String,
    admin: String,
    names_key: [u8; 32],
    users: Users,
    david: [u8; 32],
    laptop: SigningKey,
    down: Arc<AtomicBool>,
    ahead: Arc<AtomicU64>,
    contacts: Vec<Arc<Contacts>>,
    _rt: tokio::runtime::Runtime,
}

impl World {
    fn new(open: bool) -> (World, Device, Device) {
        hooks::register("people", &Friends);
        hooks::register("photos", &Pictures);
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let (admin_file, admin) = ssh_key(tmp.path());
        let names = SigningKey::from_bytes(&[77; 32]);
        let names_key = Speaker::public(&names);
        let mut service = Worker::new(OWNER, vec![admin.clone()]);
        service.set_names_key(names);
        service.set_contacts(open);
        let (addr, _svc, ahead) = serve_ahead(service).unwrap();
        let url = format!("http://{addr}");
        let users = Users::http(&url, OWNER, vec![admin.clone()]);
        let first = invite_key(&new_secret().unwrap());
        first_invite(&users, &admin_file, Speaker::public(&first));
        users.hold(&first, "david").unwrap();
        let laptop = SigningKey::from_bytes(&[6; 32]);
        let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let mut w = World { tmp, url, admin, names_key, users, david, laptop, down: Default::default(), ahead, contacts: vec![], _rt: rt };
        let (ann, bob) = (w.sign_up("ann"), w.sign_up("bob"));
        let owners: Vec<[u8; 32]> = [&ann, &bob].iter().map(|d| d.with_client(|c| Ok(c.owner())).unwrap()).collect();
        let boxes: Vec<BoxRec> = (31..34u8).enumerate().map(|(i, n)| w.a_box(i, n, &owners)).collect();
        for d in [&ann, &bob] {
            FRIENDS.lock().unwrap().insert(d.account_key().unwrap());
            d.with_client_mut(|c| {
                c.cat.boxes.extend(boxes.iter().cloned());
                d.net.connect(c);
                Ok(())
            })
            .unwrap();
        }
        (w, ann, bob)
    }

    fn a_box(&mut self, i: usize, n: u8, owners: &[[u8; 32]]) -> BoxRec {
        let key = SigningKey::from_bytes(&[n; 32]);
        let state = self.tmp.path().join(format!("box{n}"));
        std::fs::create_dir_all(&state).unwrap();
        let store = Arc::new(DirStore::create(&state.join("disk")).unwrap());
        let server = PieceServer::new(store, key.clone(), owners, &[], &[], 1 << 30);
        server.restarted_at(now() - 60);
        let log = Read(Users::http(&self.url, OWNER, vec![self.admin.clone()]));
        let contacts = Arc::new(Contacts::load(&state, Arc::new(log), fake::policy(60), std::boxed::Box::new(Clock(self.ahead.clone()))).unwrap());
        let _ = server.contacts.set(contacts.clone());
        self.contacts.push(contacts);
        let listener = self._rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let addr = listener.local_addr().unwrap();
        self._rt.spawn(commonty_storage_net::service::direct_with(listener, Arc::new(server), key.clone(), commonty_storage_net::resource::per_server()));
        let public = key.verifying_key().to_bytes();
        BoxRec { place: place_id(&public), path: spec(&public, &[Route::Direct(format!("http://{addr}"))]), region: "r".into(), home: format!("home{i}"), name: format!("box{i}") }
    }

    fn sign_up(&self, name: &str) -> Device {
        let dir = self.tmp.path().join(name);
        let transport = Arc::new(Cut(Http::new(&self.url), self.down.clone()));
        let config = Config {
            transport, owner: Some(OWNER), admins: vec![self.admin.clone()], boxes: vec![], mail_url: None, mail_keys: vec![],
            names_key: Some(self.names_key), users_url: None, storage_url: None, storage_key: None, transport_relays: vec![], domain: "commonty.org".into(),
        };
        let d = Device::with_parts(&dir, std::boxed::Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), config, None, None);
        let secret = new_secret().unwrap();
        self.users.invite(&self.david, &self.laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        d
    }

    // the time of the services and of the boxes' clocks moves on
    fn later(&self, secs: u64) {
        self.ahead.fetch_add(secs, Ordering::SeqCst);
        self.pass();
    }

    // each box's round over the log
    fn pass(&self) {
        self.contacts.iter().for_each(|c| c.pass(&|_| true).unwrap());
    }

    // what waits for `d` in its friends' inbox, and its app's rounds
    fn round(&self, d: &Device) {
        d.sync_now().unwrap().unwrap();
        let me = d.account_key().unwrap();
        let mine: Letters = POST.lock().unwrap().extract_if(.., |l| l.1 == me).collect();
        for (from, _, text) in mine {
            hooks::contact_letter(d, &from, text.as_bytes()).unwrap();
        }
        d.recovery_turn().unwrap();
    }

    // rounds of both until `done`: what one writes, the next sends
    fn until(&self, all: &[&Device], what: &str, done: impl Fn() -> bool) {
        for _ in 0..60 {
            if done() {
                return;
            }
            all.iter().for_each(|d| self.round(d));
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("never: {what}\n{}", all.iter().map(|d| list(d).to_string()).collect::<Vec<_>>().join("\n"));
    }
}

fn list(d: &Device) -> Value {
    d.recovery(&Ask::List).unwrap()
}
fn id(d: &Device) -> String {
    hex::encode(d.account_key().unwrap())
}
fn state(d: &Device) -> String {
    list(d)["contact"]["state"].as_str().unwrap_or_default().into()
}
fn photos(d: &Device) -> Value {
    list(d)["apps"].as_array().unwrap().iter().find(|a| a["app"] == "photos").unwrap().clone()
}
fn picture(i: u8) -> Vec<u8> {
    vec![i; 5_000 + i as usize]
}
fn name(i: u8) -> String {
    hex::encode([i; 32])
}
fn hide(d: &Device, i: u8, hidden: bool) {
    HIDDEN.lock().unwrap().entry(d.dir.clone()).or_default().insert(name(i), hidden);
    hooks::contact_things_changed(d, "photos");
}
fn look(d: &Device, of: &Device) -> Result<Vec<String>, String> {
    let v = d.recovery(&Ask::Look { person: id(of), app: "photos".into(), from: 0, count: 0 })?;
    Ok(v["things"].as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap().into()).collect())
}

// with three pictures, the third hidden, and bob named and in
fn named() -> (World, Device, Device) {
    let (w, ann, bob) = World::new(true);
    for i in 1..=3u8 {
        ann.save_file(&format!("photos/o/{}", name(i)), &picture(i)).unwrap();
        hide(&ann, i, i == 3);
    }
    ann.recovery(&Ask::Name { person: id(&bob), days: 30, pin: pin() }).unwrap();
    ann.recovery(&Ask::App { app: "photos".into(), on: true }).unwrap();
    w.until(&[&ann, &bob], "bob in, and the pictures kept", || photos(&ann)["state"] == "kept" && state(&ann) == "named");
    (w, ann, bob)
}

#[test]
fn bob_asks_waits_looks_and_saves_and_a_hidden_picture_is_never_there() {
    let (w, ann, bob) = named();
    assert_eq!(photos(&ann)["inside"], 2);
    let v = list(&bob);
    assert_eq!((v["theirs"][0]["name"].as_str(), v["theirs"][0]["state"].as_str()), (Some("ann"), Some("named")));
    // not before the week is over, nor before he asked and waited
    assert!(bob.recovery(&Ask::AskThem { person: id(&ann) }).is_err());
    w.later(WEEK + 60);
    assert!(look(&bob, &ann).is_err());
    bob.recovery(&Ask::AskThem { person: id(&ann) }).unwrap();
    w.pass();
    assert!(look(&bob, &ann).is_err());
    // every device of hers shows it, from the log alone
    w.round(&ann);
    let asks = ann.account_view().unwrap().contact.unwrap();
    assert_eq!((asks.state.as_str(), asks.by_me), ("asks", true));
    w.later(30 * DAY - 600);
    assert!(look(&bob, &ann).is_err(), "ten minutes early");
    w.later(1200);
    w.pass();
    // the first look opens it at the Worker; the boxes hear of it at their next round
    let _ = look(&bob, &ann);
    w.pass();
    assert_eq!(look(&bob, &ann).unwrap(), ["01.jpg", "02.jpg"]);
    let thing = bob.recovery(&Ask::Thing { person: id(&ann), app: "photos".into(), thing: name(2) }).unwrap();
    assert_eq!(base64::Engine::decode(&base64::engine::general_purpose::STANDARD, thing["picture"].as_str().unwrap()).unwrap(), picture(2));
    let saved = bob.recovery(&Ask::Save { person: id(&ann), app: "photos".into(), things: vec![name(1)] }).unwrap();
    assert_eq!(saved, json!({ "saved": ["From ann/01.jpg"] }));
    assert_eq!(bob.get_file("From ann/01.jpg").unwrap(), picture(1));
    assert!(bob.recovery(&Ask::Save { person: id(&ann), app: "photos".into(), things: vec![name(3)] }).is_err());

    // a program of his reads the same, by her name, and nothing of anybody else's
    use commonty_agent::proto::Request;
    let of = |person: &str| Request::RecoveryThings { person: person.into(), app: "photos".into(), from: 0 };
    assert_eq!(bob.recovery_agent(Request::RecoveryList).unwrap()["theirs"][0]["name"], "ann");
    assert_eq!(bob.recovery_agent(of("ann")).unwrap()["all"], 2);
    assert!(bob.recovery_agent(of("bob")).unwrap_err().contains("not the recovery contact"));
    assert!(ann.recovery_agent(of("bob")).unwrap_err().contains("not the recovery contact"));

    // another is hidden while he looks: closed once ann's app says so, though
    // what he read a moment ago still names it
    assert_eq!(look(&bob, &ann).unwrap(), ["01.jpg", "02.jpg"]);
    hide(&ann, 2, true);
    w.until(&[&ann], "one picture in", || photos(&ann)["inside"] == 1 && photos(&ann)["state"] == "kept");
    assert_eq!(bob.recovery(&Ask::Save { person: id(&ann), app: "photos".into(), things: vec![name(2)] }), Err("That is no longer there.".into()));
    assert_eq!(look(&bob, &ann).unwrap(), ["01.jpg"]);
    // what he saved stays his
    assert_eq!(bob.get_file("From ann/01.jpg").unwrap(), picture(1));

    // and ann closes it all
    ann.recovery(&Ask::No).unwrap();
    bob.recovery(&Ask::Save { person: id(&ann), app: "photos".into(), things: vec![name(1)] }).unwrap_err();
    assert!(look(&bob, &ann).is_err());
    assert!(ann.account_view().unwrap().contact.unwrap().state != "open");
    assert!(bob.recovery(&Ask::AskThem { person: id(&ann) }).unwrap_err().contains("can't ask yet"), "only after as long a wait");
}

// the app has looked, and then the person hides one: the space is not as it
// should be when that round ends, and the next one sees to it
#[test]
fn what_is_hidden_while_the_space_is_kept_is_seen_to_after() {
    let (w, ann, _bob) = named();
    // what is still on its way of the last change would have it looked at again anyway
    (0..3).for_each(|_| w.round(&ann));
    // all is as it should be, and is looked at once more
    hooks::contact_things_changed(&ann, "photos");
    let d = ann.clone();
    MEANWHILE.lock().unwrap().push((ann.dir.clone(), std::boxed::Box::new(move || hide(&d, 2, true))));
    w.round(&ann);
    assert!(!MEANWHILE.lock().unwrap().iter().any(|m| m.0 == ann.dir), "it was asked");
    w.until(&[&ann], "picture 2 out again", || photos(&ann)["inside"] == 1 && photos(&ann)["state"] == "kept");
}

// what an app makes for a contact comes in as it is made, with nothing else
// changed; out again, or with no contact any more, none of it stays
#[test]
fn what_an_app_makes_for_a_contact_comes_in_by_itself_and_goes_with_it() {
    let (w, ann, bob) = World::new(true);
    ann.save_file(&format!("photos/o/{}", name(9)), &picture(9)).unwrap();
    hide(&ann, 9, false);
    ann.recovery(&Ask::Name { person: id(&bob), days: 30, pin: pin() }).unwrap();
    ann.recovery(&Ask::App { app: "photos".into(), on: true }).unwrap();
    w.until(&[&ann, &bob], "what was made is in", || photos(&ann)["inside"] == 1 && photos(&ann)["state"] == "kept");
    assert!(made(&ann) >= Some(2));
    ann.recovery(&Ask::App { app: "photos".into(), on: false }).unwrap();
    w.until(&[&ann], "gone with the switch", || made(&ann).is_none());
    ann.recovery(&Ask::App { app: "photos".into(), on: true }).unwrap();
    w.until(&[&ann], "made again", || made(&ann) >= Some(2));
    ann.recovery(&Ask::End).unwrap();
    w.until(&[&ann], "gone with the contact", || made(&ann).is_none());
}

#[test]
fn a_no_holds_with_the_users_service_away_and_reaches_the_log_after() {
    let (w, ann, bob) = named();
    w.later(WEEK + 60);
    bob.recovery(&Ask::AskThem { person: id(&ann) }).unwrap();
    w.pass();
    ann.fresh_state().unwrap();
    w.down.store(true, Ordering::SeqCst);
    // every box has it, and nothing says it is in the log
    ann.recovery(&Ask::No).unwrap();
    w.down.store(false, Ordering::SeqCst);
    assert_eq!(w.users.state_now().unwrap().contact(&ann.account_key().unwrap()).named.unwrap().due().map(|_| ()), Some(()));
    w.until(&[&ann], "the log has the no", || w.users.state_now().unwrap().contact(&ann.account_key().unwrap()).named.unwrap().due().is_none());
}

// while her device can't reach the users service, the number it signed the end
// with goes to bob's ask: the end is signed again
#[test]
fn an_end_overtaken_by_an_ask_still_ends_it() {
    let (w, ann, bob) = named();
    w.later(WEEK + 60);
    ann.fresh_state().unwrap();
    w.down.store(true, Ordering::SeqCst);
    ann.recovery(&Ask::End).unwrap();
    w.down.store(false, Ordering::SeqCst);
    bob.recovery(&Ask::AskThem { person: id(&ann) }).unwrap();
    let of = |d: &Device| w.users.state_now().unwrap().contact(&d.account_key().unwrap()).named;
    assert!(of(&ann).unwrap().due().is_some());
    w.until(&[&ann], "ended", || of(&ann).is_none());
}

// a friend's letter that says another's name, and one that is none
#[test]
fn a_letter_counts_only_for_who_sent_it() {
    let (w, ann, bob) = World::new(true);
    w.round(&bob);
    let l = |of: &[u8; 32]| json!({ "contact_of": hex::encode(of), "secret": "11".repeat(32), "salt": "22".repeat(32) }).to_string();
    let (a, d) = (ann.account_key().unwrap(), w.david);
    let held = || bob.with_client(|c| Ok(c.list().iter().filter(|l| l.name.starts_with(".commonty/recovery/for/")).count())).unwrap();
    for text in [l(&d), "hello".into(), l(&a).replace("2222", "zz22")] {
        hooks::contact_letter(&bob, &a, text.as_bytes()).unwrap();
    }
    w.round(&bob);
    assert_eq!(held(), 0);
    // the same one twice is one, and a hundred are a few
    for _ in 0..2 {
        hooks::contact_letter(&bob, &a, l(&a).as_bytes()).unwrap();
        w.round(&bob);
    }
    assert_eq!(held(), 1);
    for i in 0..20 {
        hooks::contact_letter(&bob, &a, l(&a).replace("1111", &format!("{i:04}")).as_bytes()).unwrap();
        w.round(&bob);
    }
    assert!(held() <= 8);
    // nor does it make him anybody's contact
    assert_eq!(list(&bob)["theirs"], json!([]));
}

#[test]
fn naming_asks_for_the_unlock_and_a_friend_and_ending_takes_all_away() {
    let (w, ann, bob) = World::new(true);
    let ask = |person: String, pin| ann.recovery(&Ask::Name { person, days: 30, pin });
    assert!(ask(id(&bob), None).is_err(), "no PIN");
    assert!(ask(id(&bob), Some(Zeroizing::new("111111".into()))).is_err(), "another PIN");
    assert!(ask(hex::encode([9; 32]), pin()).is_err(), "no friend");
    assert!(ask(id(&ann), pin()).is_err(), "oneself");
    assert!(ann.recovery(&Ask::Name { person: id(&bob), days: 1, pin: pin() }).is_err(), "a day's wait");
    assert!(ann.recovery(&Ask::App { app: "passwords".into(), on: true }).is_err(), "an app that can't say");
    assert_eq!(list(&ann)["contact"], Value::Null);
    ask(id(&bob), pin()).unwrap();
    ann.save_file(&format!("photos/o/{}", name(1)), &picture(1)).unwrap();
    hide(&ann, 1, false);
    ann.recovery(&Ask::App { app: "photos".into(), on: true }).unwrap();
    w.until(&[&ann, &bob], "kept", || photos(&ann)["inside"] == 1);
    let spaces = || ann.with_client(|c| Ok(c.list().iter().filter(|l| l.name.starts_with(commonty_accounts_contacts::keep::FOLDER)).count())).unwrap();
    assert!(spaces() > 0);
    // the account's switch: everything out, the contact stays
    ann.recovery(&Ask::Switch { on: false }).unwrap();
    w.until(&[&ann], "out", || spaces() == 0);
    assert_eq!(list(&ann)["contact"]["name"], "bob");
    ann.recovery(&Ask::End).unwrap();
    w.until(&[&ann, &bob], "nobody's contact", || list(&bob)["theirs"] == json!([]));
    assert_eq!(list(&ann)["contact"], Value::Null);
    assert!(bob.recovery(&Ask::AskThem { person: id(&ann) }).is_err());
}

// without a wait, which is for when she can't: her own unlock, each time
#[test]
fn ann_opens_it_at_once_with_her_unlock_alone() {
    let (w, ann, bob) = named();
    w.later(WEEK + 60);
    for wrong in [None, Some(Zeroizing::new("111111".into()))] {
        assert!(ann.recovery(&Ask::Open { pin: wrong }).is_err());
        w.pass();
        assert!(look(&bob, &ann).is_err() && state(&ann) != "open");
    }
    ann.recovery(&Ask::Open { pin: pin() }).unwrap();
    w.pass();
    assert_eq!(look(&bob, &ann).unwrap(), ["01.jpg", "02.jpg"]);
    // what he read is good for a minute, then it is what ann has in
    hide(&ann, 1, true);
    w.until(&[&ann], "one picture in", || photos(&ann)["inside"] == 1 && photos(&ann)["state"] == "kept");
    let sitting = bob.this_sitting().unwrap();
    sitting.memory(|k: &mut crate::Known| k.opened.values_mut().for_each(|o| Arc::get_mut(o).unwrap().older(61))).unwrap();
    assert_eq!(look(&bob, &ann).unwrap(), ["02.jpg"]);
    // no contact any more, and nothing made for one stays
    let spaces = || ann.with_client(|c| Ok(c.list().iter().filter(|l| l.name.starts_with(commonty_accounts_contacts::keep::FOLDER)).count())).unwrap();
    assert!(spaces() > 0);
    ann.recovery(&Ask::End).unwrap();
    bob.recovery(&Ask::Save { person: id(&ann), app: "photos".into(), things: vec![name(2)] }).unwrap_err();
    w.until(&[&ann], "the pages gone", || spaces() == 0);
}

#[test]
fn nothing_shows_and_nobody_is_named_while_the_switch_is_off() {
    let (w, ann, bob) = World::new(false);
    w.round(&ann);
    assert_eq!(ann.recovery(&Ask::Shows).unwrap(), json!({ "shows": false }));
    assert!(ann.recovery(&Ask::Name { person: id(&bob), days: 30, pin: pin() }).is_err());
    w.round(&ann);
    assert_eq!(list(&ann)["contact"], Value::Null);
    assert!(ann.with_client(|c| Ok(c.list().iter().all(|l| !l.name.starts_with(commonty_accounts_contacts::keep::FOLDER)))).unwrap());
}
