//! Pages stay as they are when a device leaves the account: what it wrote before is read by
//! every device that stays or comes after, whether or not that one had opened Pages before.
//! The real way in (docs/design/accounts.md, Losing things) with real boxes on the loopback
//! network, which follow the users log
use crate::prelude::*;
use commonty_accounts::transport::Http;
use commonty_accounts_core::log::Key;
use commonty_accounts_core::signin::{self as rules, ASK_EVERY, WAIT};
use commonty_accounts_worker::local::serve_ahead;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::saves::folder;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::{commonty, pin, runtime, ssh_key, PIN};
use commonty_app_keystore::FileStore;
use commonty_storage::{boxes::DirStore, catalog::BoxRec};
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::removed::{RootGate, UsersLog};
use commonty_storage_net::{server::PieceServer, service::direct};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

const PASSWORD: &str = "violet-tractor-unwinds-slowly-42";

struct World {
    tmp: tempfile::TempDir,
    url: String,
    admins: Vec<String>,
    boxes: Vec<BoxRec>,
    service: Arc<Mutex<Service>>,
    ahead: Arc<AtomicU64>,
    _rt: tokio::runtime::Runtime,
}
const OWNER: Key = [5; 32];

impl World {
    fn new() -> World {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let (_, admin) = ssh_key(tmp.path());
        std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
        std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin] }).to_string()).unwrap();
        let admins = vec![admin];
        let mut users = Service::new(OWNER, admins.clone());
        users.set_root_ask(true);
        let (addr, service, ahead) = serve_ahead(users).unwrap();
        let url = format!("http://{addr}");
        let rt = runtime();
        let boxes = (0..2u8).map(|i| {
            let key = SigningKey::from_bytes(&[40 + i; 32]);
            let disk = Arc::new(DirStore::create(&tmp.path().join(format!("box{i}"))).unwrap());
            let log = Arc::new(UsersLog::new(&url, OWNER, admins.clone()).every(0));
            let server = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30).with_roots(Arc::new(RootGate::new(Box::new(log), 0))));
            let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            let at = listener.local_addr().unwrap();
            rt.spawn(direct(listener, server, key.clone()));
            let public = key.verifying_key().to_bytes();
            BoxRec { place: place_id(&public), path: spec(&public, &[Route::Direct(format!("http://{at}"))]), region: format!("r{i}"), home: format!("h{i}"), name: format!("box{i}") }
        }).collect();
        // a box takes nothing signed in the second it started
        std::thread::sleep(std::time::Duration::from_millis(1100));
        World { tmp, url, admins, boxes, service, ahead, _rt: rt }
    }
    fn device(&self, name: &str) -> Device {
        let dir = self.tmp.path().join(name);
        Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Http::new(&self.url)), owner: Some(OWNER), admins: self.admins.clone(), boxes: self.boxes.clone(),
            mail_url: None, mail_keys: vec![], names_key: None, users_url: None, storage_url: None, storage_key: None,
            transport_relays: Vec::new(), domain: "commonty.org".into(),
        }, None, None)
    }
    // the account's first device, with a password, a page on the boxes, and the recovery key
    fn laptop(&self) -> (Device, String, String) {
        let d = self.device("laptop");
        let said = commonty(self.tmp.path(), &self.url, &self.tmp.path().join("admin"), &["account", "first-invite", "--owner", &hex::encode(OWNER)]);
        let invite = said.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
        d.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
        let recovery = d.test_sign_up(pin()).unwrap().recovery.unwrap();
        d.manage(&Manage::SetPassword { password: Zeroizing::new(PASSWORD.into()), pin: pin() }).unwrap();
        let page = d.pages(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        d.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": "Recipe" }, { "do": "add_block", "after": null, "new": "b", "type": "text" }, { "do": "set_text", "block": "b", "text": "Flour" }] })).unwrap();
        // and a file, by which the boxes are seen to have what the account stored
        d.save_locked("notes.txt", b"notes").unwrap();
        d.lock(Why::Asked);
        d.unlock(Some(PIN)).unwrap();
        // (what is still being typed goes to storage two seconds later)
        d.with_client_mut(|c| Ok(folder(&d.storage_dir()).give(c, true))).unwrap();
        sync(&d);
        assert!(d.with_client(|c| Ok(c.list().iter().any(|l| l.path.starts_with(".commonty/pages/")))).unwrap(), "the page is stored");
        (d, page, recovery)
    }
    // the way in is taken away, with the week's wait where there is one
    fn remove(&self, by: &Device, gone: &Key) { self.remove_by(by, gone, pin()) }
    fn remove_by(&self, by: &Device, gone: &Key, pin: Option<Zeroizing<String>>) {
        let account = by.bound().and_then(|b| b.key()).unwrap();
        self.ahead.fetch_add(ASK_EVERY + 1, Ordering::SeqCst);
        let ask = || by.manage(&Manage::Revoke { key: hex::encode(gone), pin: pin.clone() }).unwrap();
        ask();
        let ways = || { let st = self.service.lock().unwrap().state().clone(); st.signin.accounts[rules::find(&st.signin, &account).unwrap()].clone() };
        if rules::pending_of(&ways().pending, gone).is_some() {
            self.ahead.fetch_add(WAIT + 1, Ordering::SeqCst);
            ask();
        }
        assert!(!rules::listed(&ways().ways, gone), "it is removed");
        sync(by);
        assert!(!lists(by, gone), "and the account's devices are without it");
    }
}
// a sync of its own: while another has the client there is none
fn sync(d: &Device) {
    for _ in 0..400 {
        if let Some(done) = d.sync_now() { return done.unwrap(); }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("the client never came back");
}
fn key(d: &Device) -> Key { d.with_client(|c| Ok(c.device_key().public())).unwrap() }
fn lists(d: &Device, k: &Key) -> bool { d.with_client(|c| Ok(c.account().links.last().is_some_and(|l| l.devices.iter().any(|x| x.sign == *k)))).unwrap() }
// what this device shows of the page: its title and its words
fn shown(d: &Device, page: &str) -> Option<(String, String)> {
    assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("notes"), "the boxes answer it");
    // (what the device that left wrote is written down behind a sync)
    let tree = || d.pages(&json!({ "do": "open" })).unwrap()["tree"].as_array().unwrap().clone();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < end {
        sync(d);
        if tree().iter().any(|n| n["id"] == *page && n["title"] != "") { break; }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let tree = tree();
    // whatever is shown, nothing that was stored is gone
    assert!(d.with_client(|c| Ok(c.list().iter().any(|l| l.path.starts_with(&format!(".commonty/pages/{page}/"))))).unwrap(), "the page's objects are stored");
    let n = tree.iter().find(|n| n["id"] == *page)?;
    let r = d.pages(&json!({ "do": "read", "page": page })).unwrap();
    let words = |b: &Value| b["text"].as_str().unwrap_or_default().to_string();
    Some((n["title"].as_str()?.to_string(), r["blocks"].as_array()?.iter().map(words).find(|t| !t.is_empty())?))
}
fn all() -> Option<(String, String)> { Some(("Recipe".into(), "Flour".into())) }

// the only device is lost, and removed from the new one before Pages was opened there
#[test]
fn the_only_device_is_lost_and_removed_first() {
    let w = World::new();
    let (laptop, page, recovery) = w.laptop();
    let gone = key(&laptop);
    drop(laptop);
    let found = w.device("found");
    found.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    w.remove(&found, &gone);
    assert_eq!(shown(&found, &page), all());
}

// the same with Pages opened, and stored, before the removal: so it is well today
#[test]
fn the_only_device_is_lost_and_removed_after_pages_was_read() {
    let w = World::new();
    let (laptop, page, recovery) = w.laptop();
    let gone = key(&laptop);
    drop(laptop);
    let found = w.device("found");
    found.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    assert_eq!(shown(&found, &page), all());
    w.remove(&found, &gone);
    assert_eq!(shown(&found, &page), all());
}

// a second device that never opened Pages removes the first
#[test]
fn a_second_device_that_never_opened_pages_removes_the_first() {
    let w = World::new();
    let (laptop, page, _) = w.laptop();
    let phone = w.device("phone");
    phone.sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new(PASSWORD.into()), pin: pin() }).unwrap();
    sync(&phone);
    w.remove(&phone, &key(&laptop));
    assert_eq!(shown(&phone, &page), all());
}

// the same as the first, then as every later device meets it: one that joins afterwards
#[test]
fn a_device_that_joins_after_the_removal_reads_it_too() {
    let w = World::new();
    let (laptop, page, recovery) = w.laptop();
    let gone = key(&laptop);
    drop(laptop);
    let found = w.device("found");
    found.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    w.remove(&found, &gone);
    let next = w.device("next");
    next.sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new(PASSWORD.into()), pin: pin() }).unwrap();
    assert_eq!(shown(&next, &page), all());
}

// the PIN is forgotten: the same device signs in another way, under a new key. Its old
// entry stays until the person removes it (docs/design/accounts.md)
#[test]
fn the_pin_is_forgotten() {
    let w = World::new();
    let (laptop, page, _) = w.laptop();
    let was = key(&laptop);
    let new = || Some(Zeroizing::new("246801".to_string()));
    laptop.lock(Why::Asked);
    laptop.sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new(PASSWORD.into()), pin: new() }).unwrap();
    assert!(lists(&laptop, &was), "no entry goes by itself");
    assert_eq!(shown(&laptop, &page), all());
    w.remove_by(&laptop, &was, new());
    assert!(!lists(&laptop, &was));
    assert_eq!(shown(&laptop, &page), all());
}

// the device that wrote the line leaves in turn: the one that stays says it anew, for those to come
#[test]
fn the_device_that_wrote_it_down_leaves_too() {
    let w = World::new();
    let (laptop, page, _) = w.laptop();
    let with_password = |name: &str| {
        let d = w.device(name);
        d.sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new(PASSWORD.into()), pin: pin() }).unwrap();
        d
    };
    let phone = with_password("phone");
    sync(&phone);
    let gone = key(&laptop);
    drop(laptop);
    w.remove(&phone, &gone);
    assert_eq!(shown(&phone, &page), all());
    let tablet = with_password("tablet");
    sync(&tablet);
    let gone = key(&phone);
    drop(phone);
    w.remove(&tablet, &gone);
    assert_eq!(shown(&tablet, &page), all());
    drop(tablet);
    assert_eq!(shown(&with_password("next"), &page), all());
}
