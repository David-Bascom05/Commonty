//! An unlock while the users service is away, drops its answer or answers
//! late: what the device last knew is shown at once, the service is asked
//! again after a growing wait, and nothing disappears because a question
//! failed (app.md, How it works).
use crate::device::Device;
use crate::signin::Speak;
use crate::testing::*;
use commonty_accounts::users::Users;
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::SignIn;
use commonty_app_core::lock::Why;
use commonty_storage::keys::DeviceKey;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

const UP: u8 = 0;
const AWAY: u8 = 1;
const DROPS: u8 = 2;
const LATE: u8 = 3;
const FAILS: u8 = 4;
// the log alone gives no answer
const NO_LOG: u8 = 5;

struct Flaky {
    real: Http,
    mode: AtomicU8,
    released: (Mutex<bool>, Condvar),
}

impl Flaky {
    fn set(&self, mode: u8) {
        self.mode.store(mode, Ordering::SeqCst);
        *self.released.0.lock().unwrap() = mode != LATE;
        self.released.1.notify_all();
    }
}

impl Transport for Flaky {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        match self.mode.load(Ordering::SeqCst) {
            AWAY => return Err("connection refused".into()),
            // cut off part way through its answer
            DROPS => return Ok(Answer { status: 200, body: br#"{"entries":["#.to_vec() }),
            FAILS => return Ok(Answer { status: 503, body: br#"{"error":"try later"}"#.to_vec() }),
            NO_LOG if path.starts_with("/v1/log") => return Err("connection reset".into()),
            LATE => {
                let held = self.released.0.lock().unwrap();
                drop(self.released.1.wait_while(held, |r| !*r).unwrap());
            }
            _ => {}
        }
        self.real.call(method, path, body)
    }
}

// what Home and Settings are drawn from
#[track_caller]
fn all_there(d: &Device) {
    let s = d.status();
    let a = s.account.expect("the account is still shown");
    assert_eq!(a.username, "david");
    assert_eq!(a.ways.len(), 1, "this device");
    assert!(a.admin);
    assert_eq!(s.username.as_deref(), Some("david"));
}

// an unlock as the window's: the service's answer not waited for
fn unlock(d: &Device) -> Arc<dyn DeviceKey> {
    let key = Mutex::new(None);
    d.unlock_now(Some(PIN), &|k| {
        *key.lock().unwrap() = Some(k);
        Ok(())
    })
    .unwrap();
    key.into_inner().unwrap().unwrap()
}

#[test]
fn an_unlock_without_the_users_service_shows_what_was_known_and_asks_again() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World {
        url: url.clone(),
        owner,
        admins: vec![admin_public],
        boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")),
        tmp,
    };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let net = Arc::new(Flaky { real: Http::new(&url), mode: AtomicU8::new(UP), released: (Mutex::new(true), Condvar::new()) });
    let open = || w.device_over("laptop", net.clone());

    let d = open();
    d.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    let shown = d.sign_in(&SignIn::Prepare).unwrap();
    d.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed_groups(&shown).to_string()) }).unwrap();
    all_there(&d);
    d.lock(Why::Asked);
    drop(d);

    // away and dropping: the app started again, so nothing is held but what
    // is on the device
    // a port nothing listens on
    let nobody = format!("http://{}", std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap());
    for mode in [AWAY, DROPS] {
        net.set(mode);
        let d = w.device_asking("laptop", net.clone(), Some(nobody.clone()));
        let before = d.users_answered();
        let key = unlock(&d);
        all_there(&d);
        d.check_standing(key.as_ref()).unwrap();
        all_there(&d);
        // asked again after a wait that doubles, until it answers
        let waits = Mutex::new(Vec::new());
        // a users service nothing listens for: the window is told it is
        // offline after the first wait, not at the hourly ask
        let said = Mutex::new(Vec::new());
        assert!(d.confirm_standing(before, &|wait| {
            let mut waits = waits.lock().unwrap();
            waits.push(wait.as_secs());
            all_there(&d);
            if waits.len() == 11 {
                net.set(UP);
            }
        }, &|down| said.lock().unwrap().push(down)));
        assert_eq!(said.into_inner().unwrap(), [true]);
        assert!(d.status().offline);
        assert_eq!(waits.into_inner().unwrap(), [2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300]);
        assert!(d.users_answered() > before);
        all_there(&d);
        d.lock(Why::Asked);
    }

    // late: shown while the question is still out, and its answer ends the
    // asking
    net.set(LATE);
    let d = open();
    let before = d.users_answered();
    let key = unlock(&d);
    std::thread::scope(|s| {
        let asking = s.spawn(|| d.check_standing(key.as_ref()));
        all_there(&d);
        assert_eq!(d.users_answered(), before);
        net.set(UP);
        asking.join().unwrap().unwrap();
    });
    let waits = Mutex::new(0);
    assert!(d.confirm_standing(before, &|_| *waits.lock().unwrap() += 1, &|_| {}));
    assert_eq!(*waits.lock().unwrap(), 1);
    all_there(&d);

    // a lock ends the asking
    d.lock(Why::Asked);
    net.set(AWAY);
    let before = d.users_answered();
    unlock(&d);
    assert!(!d.confirm_standing(before, &|wait: Duration| {
        assert_eq!(wait.as_secs(), 2);
        d.lock(Why::Asked);
    }, &|_| {}));
}

// Another read of the log (the sync behind Home) answered between the
// unlock's question, which failed, and the next one asked: it is not an
// answer about this device, which is still asked about, and locks
#[test]
fn another_reads_answer_is_not_an_answer_about_this_device() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World {
        url: url.clone(),
        owner,
        admins: vec![admin_public],
        boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")),
        tmp,
    };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let net = Arc::new(Flaky { real: Http::new(&url), mode: AtomicU8::new(UP), released: (Mutex::new(true), Condvar::new()) });
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    let shown = laptop.sign_in(&SignIn::Prepare).unwrap();
    laptop.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed_groups(&shown).to_string()) }).unwrap();

    let phone = w.device_over("phone", net.clone());
    phone.sign_in(&SignIn::Hold { invite: laptop.test_invite(None), name: "ann".into() }).unwrap();
    let shown = phone.sign_in(&SignIn::Prepare).unwrap();
    phone.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed_groups(&shown).to_string()) }).unwrap();
    let ann = phone.account_key().unwrap();
    phone.lock(Why::Asked);

    // ann is removed from the fleet
    let me = laptop.with_client(|c| Ok(c.device_key())).unwrap();
    laptop.users().unwrap().remove_member(&laptop.account_key().unwrap(), &Speak(me.as_ref()), &ann).unwrap();

    // ann's phone, started with the users service away: shown, and asking
    net.set(AWAY);
    drop(phone);
    let phone = w.device_over("phone", net.clone());
    let lefts = |d: &Device| d.lefts.load(Ordering::SeqCst);
    let before = phone.users_answered();
    // no answer, one cut off, a service that fails: nothing the device keeps goes
    for mode in [DROPS, FAILS, AWAY] {
        net.set(mode);
        phone.lock(Why::Asked);
        phone.unlock_now(Some(PIN), &|k| phone.check_standing(k.as_ref())).unwrap();
        assert_eq!(lefts(&phone), 0, "not reachable: nothing deleted ({mode})");
    }
    // a member's mail key is answered and the log is not: that says nothing
    // of this device, which is asked about until the log is read
    net.set(NO_LOG);
    let david = laptop.account_key().unwrap();
    let key = || phone.users().unwrap().verified_mail_key(&laptop.fresh_state().unwrap(), &david);
    assert!(!key().is_err_and(|e| Users::unreachable(&e)), "answered, whatever it says");
    let waits = Mutex::new(0);
    let asked = phone.confirm_standing(before, &|_| {
        let mut waits = waits.lock().unwrap();
        *waits += 1;
        if *waits == 4 {
            phone.lock(Why::Asked);
        }
    }, &|_| {});
    assert_eq!((asked, *waits.lock().unwrap()), (false, 4), "asked on");
    assert_eq!((phone.users_answered(), lefts(&phone)), (before, 0));
    net.set(AWAY);
    assert!(key().is_err_and(|e| Users::unreachable(&e)), "no answer is told apart");
    phone.unlock_now(Some(PIN), &|k| phone.check_standing(k.as_ref())).unwrap();
    // the service is back, and the first to hear from it is not the asking
    net.set(UP);
    phone.fresh_state().unwrap();
    assert!(phone.users_answered() > before);
    assert!(!phone.confirm_standing(before, &|_| {}, &|_| {}), "a removed device is found removed");
    assert!(phone.session().is_none(), "a removed device locks");
    assert_eq!(lefts(&phone), 1, "the late answer: what it kept goes");
    // found at the unlock itself, with no sync at all
    drop(phone);
    let phone = w.device_over("phone", net.clone());
    assert!(phone.unlock_now(Some(PIN), &|k| phone.check_standing(k.as_ref())).unwrap_err().contains("removed"));
    assert_eq!((lefts(&phone), phone.session()), (1, None));
    assert_eq!(lefts(&laptop), 1, "its own setting up, and nothing since");
}

// A sync under a service that gives no answer, in each way it can: with the log
// read this run the device goes on; started again with no head of the log to
// date it, it decides nothing, says the service was not read (not that the
// account may only export), and goes on once it answers. Nothing shown is lost
#[test]
fn a_service_that_fails_takes_nothing_away_and_is_not_read_as_export_only() {
    use commonty_accounts_core::policy::Purpose;
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World {
        url: url.clone(),
        owner,
        admins: vec![admin_public],
        boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")),
        tmp,
    };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let net = Arc::new(Flaky { real: Http::new(&url), mode: AtomicU8::new(UP), released: (Mutex::new(true), Condvar::new()) });
    let open = || w.device_over("laptop", net.clone());

    let d = open();
    d.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    let shown = d.sign_in(&SignIn::Prepare).unwrap();
    d.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed_groups(&shown).to_string()) }).unwrap();

    for mode in [AWAY, DROPS, FAILS] {
        net.set(UP);
        d.require_account_purpose(Purpose::ContentWrite).unwrap();
        net.set(mode);
        d.after_unlock();
        all_there(&d);
        let read = d.require_account_purpose(Purpose::ContentWrite);
        assert_eq!(read, Ok(()), "mode {mode}: the log read just before stands");
    }
    d.lock(Why::Asked);
    drop(d);

    for mode in [AWAY, DROPS, FAILS] {
        net.set(mode);
        let d = open();
        unlock(&d);
        d.after_unlock();
        all_there(&d);
        let why = d.require_account_purpose(Purpose::ContentWrite).unwrap_err();
        assert!(!why.contains("export-only"), "mode {mode}: {why}");
        net.set(UP);
        d.require_account_purpose(Purpose::ContentWrite).unwrap();
        all_there(&d);
        d.lock(Why::Asked);
    }
}

// The users log kept here is damaged from its first record on, or cannot be
// read or put right, and there is no network: the app opens, shows the
// account, opens the files it has and keeps new ones; only what needs the
// log (members, uploads) is refused. With the service back all is as before
#[test]
fn a_damaged_users_log_and_no_network_leave_the_app_and_its_files() {
    use commonty_accounts_core::policy::Purpose;
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World {
        url: url.clone(),
        owner,
        admins: vec![admin_public],
        boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")),
        tmp,
    };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let net = Arc::new(Flaky { real: Http::new(&url), mode: AtomicU8::new(UP), released: (Mutex::new(true), Condvar::new()) });
    let open = || w.device_over("laptop", net.clone());

    let d = open();
    d.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    let shown = d.sign_in(&SignIn::Prepare).unwrap();
    d.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed_groups(&shown).to_string()) }).unwrap();
    d.save_locked("notes/old.txt", b"from before").unwrap();
    d.lock(Why::Asked);
    drop(d);

    let dir = w.tmp.path().join("laptop");
    let log = dir.join("users-log.jsonl");
    let whole = std::fs::read(&log).unwrap();
    let mut damaged = whole.clone();
    damaged[40] ^= 0x15;
    let read = |d: &Device, name: &str| d.with_client(|c| c.get(name).map_err(|e| e.to_string()));
    let mut kept = vec![("notes/old.txt".to_string(), b"from before".to_vec())];
    for (n, how) in ["damaged", "damaged, no room", "cannot be read"].into_iter().enumerate() {
        net.set(AWAY);
        std::fs::write(&log, &damaged).unwrap();
        let blocked = dir.join("users-log.bad");
        if n != 0 {
            let _ = std::fs::remove_file(&blocked);
            std::fs::create_dir(&blocked).unwrap();
        }
        if n == 2 {
            std::fs::remove_file(&log).unwrap();
            std::fs::create_dir(&log).unwrap();
        }
        let d = open();
        let before = d.users_answered();
        d.unlock(Some(PIN)).unwrap_or_else(|e| panic!("{how}: {e}"));
        let shown = |d: &Device| {
            let a = d.status().account.unwrap_or_else(|| panic!("{how}: no account shown"));
            (a.username, a.ways.iter().filter(|w| w.this_device).count(), a.ways.len())
        };
        assert_eq!(shown(&d), ("david".to_string(), 1, 1), "{how}");
        // saved as an app saves, and as a watched folder does
        let (app, folder) = (format!("notes/{n}.txt"), format!("photos/{n}.jpg"));
        d.with_client_mut(|c| c.put(&app, app.as_bytes()).and_then(|_| c.save()).map_err(|e| e.to_string())).unwrap();
        d.save_locked(&folder, folder.as_bytes()).unwrap();
        kept.push((app.clone(), app.into_bytes()));
        for (name, bytes) in &kept {
            assert_eq!(read(&d, name).as_ref(), Ok(bytes), "{how}: {name}");
        }
        kept.push((folder.clone(), folder.into_bytes()));
        // what the log decides is refused, and not as if the account were less
        let why = d.require_account_purpose(Purpose::ContentWrite).unwrap_err();
        assert!(!why.contains("export-only"), "{how}: {why}");
        assert!(d.fresh_state().is_err(), "{how}");
        d.sync_now().unwrap().unwrap();
        assert_eq!(shown(&d), ("david".to_string(), 1, 1), "{how}: after a sync");
        d.lock(Why::Asked);
        drop(d);

        // room, a file that can be read, and the service: as before
        if n == 2 {
            std::fs::remove_dir(&log).unwrap();
            std::fs::write(&log, &damaged).unwrap();
        }
        if n != 0 {
            std::fs::remove_dir(&blocked).unwrap();
        }
        net.set(UP);
        let d = open();
        d.unlock(Some(PIN)).unwrap();
        assert!(d.users_answered() > before);
        d.require_account_purpose(Purpose::ContentWrite).unwrap();
        all_there(&d);
        for (name, bytes) in &kept {
            assert_eq!(read(&d, name).as_ref(), Ok(bytes), "{how}, mended: {name}");
        }
        assert!(std::fs::read(&log).unwrap().starts_with(&whole), "{how}: whole again");
        d.lock(Why::Asked);
    }
}

// The network lost and found again with the app open: said at the next look,
// not at the hourly ask
#[test]
fn a_lost_network_is_said_at_the_next_look() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    // whether the service answers goes with the network
    let up = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let asked_at = format!("http://{}", listener.local_addr().unwrap());
    let answering = up.clone();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for mut s in listener.incoming().flatten() {
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            if answering.load(Ordering::SeqCst) {
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            }
        }
    });
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let d = w.device_asking("laptop", Arc::new(Http::new(&url)), Some(asked_at));
    d.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    let shown = d.sign_in(&SignIn::Prepare).unwrap();
    d.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed_groups(&shown).to_string()) }).unwrap();

    let home = || Some("home".to_string());
    assert_eq!(d.watch_online(home()), None, "all answering");
    up.store(false, Ordering::SeqCst);
    assert_eq!(d.watch_online(home()), None, "nothing changed that would ask");
    assert_eq!(d.watch_online(None), Some(true), "the network lost");
    assert!(d.status().offline);
    up.store(true, Ordering::SeqCst);
    assert_eq!(d.watch_online(Some("cafe".into())), Some(false), "back, on another network");
    assert!(!d.status().offline);

    // and the sitting's own look, told as it happens, ended by the lock
    let (tx, rx) = std::sync::mpsc::channel();
    up.store(false, Ordering::SeqCst);
    d.online.ask_soon(crate::device::now() + 3600);
    d.look_at_network(move |offline| tx.send(offline).unwrap());
    assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(10)), Ok(true));
    d.lock(Why::Asked);
    // the look ends, and lets go of what it was told with
    assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(10)), Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
}
