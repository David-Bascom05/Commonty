//! A device let in from outside the house, where the storage Worker's relay is
//! the only way to the boxes, and a sign-in the app is closed in the middle of
//! (docs/design/accounts.md, Adding a device)
use crate::account::CRASH_AT;
use crate::device::Device;
use crate::signin::{read_bound, write_bound};
use crate::testing::*;
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::{Joining, Manage, SignIn, Status};
use commonty_storage::account::Account;
use commonty_storage::boxes::DirStore;
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::server::PieceServer;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

/// The storage Worker as the relay of one box: it passes on what a device of
/// the account it was told of signs, and refuses everyone else
#[derive(Default)]
struct Relay {
    known: Mutex<Vec<Key>>,
    deaf: AtomicBool,
}

impl Relay {
    fn answer(&self, server: &PieceServer, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
        if path == "/storage/account" {
            if self.deaf.load(Ordering::SeqCst) {
                return (503, b"away".to_vec());
            }
            let v: serde_json::Value = serde_json::from_slice(body).unwrap();
            let account = Account::decode(&hex::decode(v["account"].as_str().unwrap()).unwrap()).unwrap();
            *self.known.lock().unwrap() = account.devices().iter().map(|d| d.sign).chain([account.root()]).collect();
            return (200, b"{}".to_vec());
        }
        match commonty_storage_net::wire::Request::open(body) {
            Ok((r, _)) if self.known.lock().unwrap().contains(&r.from) => (200, commonty_storage_net::disks::Handle::handle(server, body)),
            _ => (403, b"not a signed request for a box of the fleet".to_vec()),
        }
    }
}

// the box at `dir`, reached through the relay alone: its address
fn relayed(dir: &std::path::Path, owner: Key) -> (Arc<Relay>, String) {
    let key = ed25519_dalek::SigningKey::from_bytes(&[11; 32]);
    let server = Arc::new(PieceServer::new(Arc::new(DirStore::create(dir).unwrap()), key.clone(), &[owner], &[], &[], 1 << 30));
    let relay = Arc::new(Relay::default());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = spec(&key.verifying_key().to_bytes(), &[Route::Relay(format!("http://{}", listener.local_addr().unwrap()))]);
    let passes = relay.clone();
    std::thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            let (relay, server) = (passes.clone(), server.clone());
            std::thread::spawn(move || {
                let (mut head, mut b) = (Vec::new(), [0u8; 1]);
                while !head.ends_with(b"\r\n\r\n") && c.read(&mut b).unwrap_or(0) == 1 {
                    head.push(b[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse().ok()));
                let mut body = Vec::new();
                let _ = (&mut c).take(length.unwrap_or(0)).read_to_end(&mut body);
                let (status, said) = relay.answer(&server, head.split(' ').nth(1).unwrap_or_default(), &body);
                let _ = write!(c, "HTTP/1.1 {status} -\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", said.len());
                let _ = c.write_all(&said);
            });
        }
    });
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    (relay, at)
}

/// The users service whose mailbox hangs on a delete, while `hangs`
struct Hanging {
    http: Http,
    hangs: Arc<AtomicBool>,
}

impl Transport for Hanging {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        while self.hangs.load(Ordering::SeqCst) && method == "DELETE" {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.http.call(method, path, body)
    }
}

// david signed up on his laptop, the users service at `w.url`
fn signed_up() -> (World, Device) {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32])), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    (w, laptop)
}

fn poll(d: &Device) -> Result<commonty_app_core::commands::Step, String> {
    d.sign_in(&SignIn::Poll { pin: None })
}

// the phone asks with the laptop's code, up to the press of Approve
fn asks(laptop: &Device, phone: &Device) {
    let code = laptop.manage(&Manage::Offer).unwrap().adding.unwrap().code;
    phone.sign_in(&SignIn::Add { code: Some(code), pin: pin() }).unwrap();
    laptop.manage(&Manage::Watch).unwrap();
    poll(phone).unwrap();
    assert_eq!(laptop.manage(&Manage::Watch).unwrap().adding.unwrap().state, "ready");
}

fn notes(d: &Device) {
    let save = |c: &mut commonty_storage::client::Client| c.put("notes.txt", b"david's notes").and_then(|_| c.sync()).map(|_| ()).map_err(|e| e.to_string());
    d.with_client_mut(save).unwrap();
}

fn joining(s: Status) -> Joining {
    s.joining.expect("still joining")
}

#[test]
fn a_device_joins_through_the_relay_alone_and_carries_on_after_a_restart() {
    let (w, laptop) = signed_up();
    let (relay, at) = relayed(&w.tmp.path().join("box"), laptop.test_storage_root());
    laptop.test_add_box_at(&at).unwrap();
    notes(&laptop);
    assert_eq!(relay.known.lock().unwrap().len(), 2, "the laptop's account was told");

    // the Worker hears of the phone with the approval, from an app that told
    // it of the account long before
    let phone = w.device("phone");
    asks(&laptop, &phone);
    laptop.manage(&Manage::Allow).unwrap();
    assert!(poll(&phone).unwrap().done);
    assert_eq!(phone.status().account.unwrap().username, "david");
    // the page goes on before the first sync, which takes what there is behind it
    assert!(phone.view("notes.txt").is_err());
    phone.sync_now().unwrap().unwrap();
    assert_eq!(phone.view("notes.txt").unwrap().text.as_deref(), Some("david's notes"));

    // it does not answer then: the new device is in, and says what it waits for
    relay.deaf.store(true, Ordering::SeqCst);
    let tablet = w.device("tablet");
    asks(&laptop, &tablet);
    laptop.manage(&Manage::Allow).unwrap();
    assert!(!poll(&tablet).unwrap().done);
    let j = joining(tablet.status());
    assert_eq!((j.approved, j.waits.as_deref(), j.kept), (true, Some("unheard"), false));
    // however long that takes
    tablet.test_expire_codes();
    assert!(!poll(&tablet).unwrap().done);
    // and after the app was closed, the mailbox empty by then
    drop(tablet);
    let tablet = w.device("tablet");
    let j = joining(tablet.status());
    assert_eq!((j.name.as_str(), j.kept), ("david", true));
    assert!(!tablet.sign_in(&SignIn::Poll { pin: pin() }).unwrap().done);
    assert!(joining(tablet.status()).approved);
    relay.deaf.store(false, Ordering::SeqCst);
    laptop.test_tell();
    assert!(poll(&tablet).unwrap().done, "the PIN is asked once");
}

#[test]
fn after_cancel_the_next_try_has_a_new_key() {
    let (w, laptop) = signed_up();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    let phone = w.device("phone");
    asks(&laptop, &phone);
    laptop.manage(&Manage::Allow).unwrap();
    phone.sign_in(&SignIn::Stop).unwrap();
    assert!(phone.status().joining.is_none());
    asks(&laptop, &phone);
    laptop.manage(&Manage::Allow).unwrap();
    assert!(poll(&phone).unwrap().done);
    // taken back before the press: nobody is let in
    let other = w.device("other");
    asks(&laptop, &other);
    other.sign_in(&SignIn::Stop).unwrap();
    assert!(laptop.manage(&Manage::Allow).is_err());
}

// wherever the app is closed, it is in or still joining at the next start
#[test]
fn a_join_closed_in_the_middle_is_in_or_still_joining() {
    let (w, laptop) = signed_up();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    notes(&laptop);
    for (at, in_by_itself) in [("joined", false), ("bound", true)] {
        let phone = w.device(at);
        asks(&laptop, &phone);
        laptop.manage(&Manage::Allow).unwrap();
        CRASH_AT.with(|c| c.set(Some(at)));
        assert!(poll(&phone).unwrap_err().contains("test"));
        CRASH_AT.with(|c| c.set(None));
        drop(phone);
        let dir = w.tmp.path().join(at);
        assert_eq!(read_bound(&dir).unwrap().joining, !in_by_itself, "{at}");
        let phone = w.device(at);
        assert!(phone.set_up() && phone.status().joining.is_none());
        phone.unlock(Some(PIN)).unwrap();
        let s = phone.status();
        assert_eq!((s.username.as_deref(), s.account.map(|a| a.username).as_deref()), (Some("david"), Some("david")), "{at}");
        assert!(!read_bound(&dir).unwrap().joining);
        phone.sync_now().unwrap().unwrap();
        assert_eq!(phone.view("notes.txt").unwrap().text.as_deref(), Some("david's notes"), "it knows its boxes");
    }
    // the storage's catalog written and its account not yet: still joining
    let phone = w.device("early");
    asks(&laptop, &phone);
    laptop.manage(&Manage::Allow).unwrap();
    let (dir, before) = (w.tmp.path().join("early"), w.tmp.path().join("before"));
    std::fs::create_dir(&before).unwrap();
    std::fs::copy(dir.join("commonty/joining"), before.join("joining")).unwrap();
    let asked = read_bound(&dir).unwrap();
    CRASH_AT.with(|c| c.set(Some("joined")));
    assert!(poll(&phone).is_err());
    CRASH_AT.with(|c| c.set(None));
    drop(phone);
    std::fs::copy(before.join("joining"), dir.join("commonty/joining")).unwrap();
    std::fs::rename(dir.join("commonty/account"), before.join("account")).unwrap();
    write_bound(&dir, &asked).unwrap();
    let phone = w.device("early");
    assert!(joining(phone.status()).kept);
    assert!(phone.sign_in(&SignIn::Poll { pin: pin() }).unwrap().done);
}

// the users log alone says whose a half signed in device is
#[test]
fn a_half_signed_in_device_the_log_does_not_list_signs_in_again() {
    let (w, laptop) = signed_up();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    let password = || Zeroizing::new("violet-tractor-unwinds-slowly-42".to_string());
    laptop.manage(&Manage::SetPassword { password: password(), pin: pin() }).unwrap();
    let mut w = w;
    w.boxes = laptop.test_boxes();
    for (at, listed) in [("stored", false), ("listed", true)] {
        let cafe = w.device(at);
        CRASH_AT.with(|c| c.set(Some(at)));
        let way = SignIn::Password { name: "david".into(), password: password(), pin: pin() };
        assert!(cafe.sign_in(&way).unwrap_err().contains("test"));
        CRASH_AT.with(|c| c.set(None));
        drop(cafe);
        let cafe = w.device(at);
        assert_eq!(cafe.status().username.as_deref(), Some("david"));
        if !listed {
            assert!(cafe.unlock(Some(PIN)).unwrap_err().contains("sign in again"));
            assert!(read_bound(&w.tmp.path().join(at)).unwrap().joining);
            assert!(cafe.sign_in(&way).unwrap().done);
            continue;
        }
        cafe.unlock(Some(PIN)).unwrap();
        assert_eq!(cafe.status().account.unwrap().username, "david");
    }
}

#[test]
fn a_mailbox_that_hangs_on_a_delete_holds_up_no_home() {
    let (w, laptop) = signed_up();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    let hangs = Arc::new(AtomicBool::new(false));
    let phone = w.device_over("phone", Arc::new(Hanging { http: Http::new(&w.url), hangs: hangs.clone() }));
    asks(&laptop, &phone);
    laptop.manage(&Manage::Allow).unwrap();
    hangs.store(true, Ordering::SeqCst);
    // a sign-in waits so long for an answer before it goes on without one
    let limit = crate::account::SIGN_IN_WAIT;
    let (done, is_done) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        s.spawn(|| done.send(poll(&phone).unwrap().done).unwrap());
        let home = is_done.recv_timeout(limit);
        hangs.store(false, Ordering::SeqCst);
        assert_eq!(home, Ok(true));
    });
}
