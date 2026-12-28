//! Getting back in, from end to end on the real path (docs/design/accounts.md,
//! Losing things): the app's devices, real boxes (piece servers over the
//! loopback network, taking an account only as their own read of the users
//! log allows) and the users Worker's own code (`local::serve_ahead`, its clock
//! moved on for the week's wait). The device keys are in a software TPM where
//! one can be started (Linux CI, `keystore/test-session.sh`), else in PIN files.
//!
//! - A forgotten PIN: the lock screen's "sign in another way" with the
//!   password; a new PIN, the files as before, the old key cut off.
//! - A cleared TPM: the key is gone, said so, and the recovery key sets the
//!   device up again.
//! - Every device lost: the recovery key on a new device, the lost ones
//!   asked away and removed after the week, the key replaced with the new
//!   device as witness, and every file read again from a device that starts
//!   from the new key alone.
// the software TPM runs on Linux only
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
use crate::device::Device;
use crate::signin::Config;
use commonty_accounts::transport::Http;
use commonty_accounts_core::log::Key;
use commonty_accounts_core::signin::{self as rules, ASK_EVERY, WAIT};
use commonty_accounts_worker::local::serve_ahead;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_keystore::{FileStore, KeyStore};
use commonty_storage::boxes::DirStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::keys::Keys;
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::removed::{RootGate, UsersLog};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::direct;
use ed25519_dalek::SigningKey;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

const PIN: &str = "135790";
const NEW_PIN: &str = "246801";
const THIRD_PIN: &str = "975310";
const PASSWORD: &str = "violet-tractor-unwinds-slowly-42";

fn z(s: &str) -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(s.into()))
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

// A software TPM of this test's own, on ports of its own: started fresh, it
// has a new seed, as a TPM cleared in the firmware does
pub(crate) struct Swtpm {
    child: Child,
    tcti: String,
    _state: tempfile::TempDir,
}

impl Drop for Swtpm {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn swtpm() -> Option<Swtpm> {
    None
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn tpm_store(_: &std::path::Path, _: &Swtpm) -> Box<dyn KeyStore> {
    unreachable!("no TPM store here")
}

#[cfg(target_os = "linux")]
pub(crate) fn tpm_store(dir: &std::path::Path, t: &Swtpm) -> Box<dyn KeyStore> {
    Box::new(commonty_app_keystore::TpmStore::with_tcti(dir.join("keys"), &t.tcti).unwrap())
}

#[cfg(target_os = "linux")]
pub(crate) fn swtpm() -> Option<Swtpm> {
    // only where the test session runs one (keystore/test-session.sh): swtpm is there
    std::env::var_os("COMMONTY_TEST_TCTI")?;
    let state = tempfile::tempdir().ok()?;
    // the swtpm TCTI talks to the control port just above the command port
    let port = (0..50)
        .map(|_| free_port())
        .find(|p| *p < u16::MAX && std::net::TcpListener::bind(("127.0.0.1", p + 1)).is_ok())?;
    let ctrl = port + 1;
    let child = Command::new("swtpm")
        .args(["socket", "--tpm2", "--tpmstate"])
        .arg(format!("dir={}", state.path().display()))
        .args(["--flags", "not-need-init,startup-clear", "--server"])
        .arg(format!("type=tcp,port={port}"))
        .arg("--ctrl")
        .arg(format!("type=tcp,port={ctrl}"))
        .spawn()
        .ok()?;
    let t = Swtpm { child, tcti: format!("swtpm:host=127.0.0.1,port={port}"), _state: state };
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Some(t);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    None
}

struct World {
    tmp: tempfile::TempDir,
    url: String,
    owner: Key,
    admins: Vec<String>,
    boxes: Vec<BoxRec>,
    servers: Vec<Arc<PieceServer>>,
    service: Arc<Mutex<Service>>,
    ahead: Arc<AtomicU64>,
    _rt: tokio::runtime::Runtime,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let (_, admin_public) = crate::testing::ssh_key(tmp.path());
        std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
        std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
        let owner = [5; 32];
        let admins = vec![admin_public];
        let mut users = Service::new(owner, admins.clone());
        users.set_root_ask(true);
        let (addr, service, ahead) = serve_ahead(users).unwrap();
        let url = format!("http://{addr}");
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let mut boxes = vec![];
        let mut servers = vec![];
        for i in 0..2u8 {
            let key = SigningKey::from_bytes(&[40 + i; 32]);
            let disk = Arc::new(DirStore::create(&tmp.path().join(format!("box{i}"))).unwrap());
            // whom it serves, and which root is in force, as its own read of the log says
            let log = Arc::new(UsersLog::new(&url, owner, admins.clone()).every(0));
            let gate = Arc::new(RootGate::new(Box::new(log), 0));
            let server = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30).with_roots(gate));
            let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            let at = listener.local_addr().unwrap();
            rt.spawn(direct(listener, server.clone(), key.clone()));
            let public = key.verifying_key().to_bytes();
            boxes.push(BoxRec {
                place: place_id(&public),
                path: spec(&public, &[Route::Direct(format!("http://{at}"))]),
                region: format!("r{i}"),
                home: format!("h{i}"),
                name: format!("box{i}"),
            });
            servers.push(server);
        }
        // a box takes nothing signed in the second it started
        std::thread::sleep(std::time::Duration::from_millis(1100));
        World { tmp, url, owner, admins, boxes, servers, service, ahead, _rt: rt }
    }

    fn device_with(&self, name: &str, store: Box<dyn KeyStore>) -> Device {
        let dir = self.tmp.path().join(name);
        Device::with_parts(
            &dir,
            store,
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
        )
    }

    fn file_device(&self, name: &str) -> Device {
        let dir = self.tmp.path().join(name);
        self.device_with(name, Box::new(FileStore::new(dir.join("keys"))))
    }

    // the users Worker's clock, moved on
    fn later(&self, secs: u64) {
        self.ahead.fetch_add(secs, Ordering::SeqCst);
    }

    fn ways(&self, account: &Key) -> rules::Ways {
        let st = self.service.lock().unwrap().state().clone();
        st.signin.accounts[rules::find(&st.signin, account).unwrap()].clone()
    }

    // every box takes this key for the account's storage, or none does
    fn boxes_take(&self, storage: &Key, key: &Key) -> bool {
        self.servers.iter().all(|s| s.signers(storage).accepts(key))
    }
}

fn account_of(d: &Device) -> Key {
    d.bound().and_then(|b| b.key()).unwrap()
}

fn key_of(d: &Device) -> Key {
    commonty_accounts::users::hex32(&d.test_device_key()).unwrap()
}

#[test]
fn a_forgotten_pin_a_cleared_tpm_and_every_device_lost_all_come_back() {
    let w = World::new();
    let tpm = swtpm();
    eprintln!("device keys: {}", if tpm.is_some() { "a software TPM" } else { "PIN files (no swtpm here)" });
    let laptop_dir = w.tmp.path().join("laptop");
    let laptop = match &tpm {
        Some(t) => w.device_with("laptop", tpm_store(&laptop_dir, t)),
        None => w.file_device("laptop"),
    };

    // the first account, its files on both boxes, a password set
    let invite = crate::testing::commonty(
        w.tmp.path(),
        &w.url,
        &w.tmp.path().join("admin"),
        &["account", "first-invite", "--owner", &hex::encode(w.owner)],
    );
    let invite = invite.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    laptop.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    let recovery = laptop.test_sign_up(z(PIN)).unwrap().recovery.unwrap();
    let account = account_of(&laptop);
    let storage = Keys::from_recovery(&recovery).unwrap().owner();
    laptop.save_locked("notes.txt", b"ann's notes").unwrap();
    laptop.manage(&Manage::SetPassword { password: Zeroizing::new(PASSWORD.into()), pin: z(PIN) }).unwrap();
    laptop.lock(Why::Asked);
    laptop.unlock(Some(PIN)).unwrap();
    let first_key = key_of(&laptop);
    assert!(w.boxes_take(&storage, &first_key), "the boxes serve the laptop's key");
    laptop.lock(Why::Asked);

    // -- a forgotten PIN --
    assert!(laptop.unlock(Some("000000")).is_err());
    assert!(!laptop.status().key_gone, "a wrong PIN is not a lost key");
    // signing in another way proves nothing with a wrong password, and the
    // install is as it was: no reset without a sign-in
    let wrong = laptop
        .sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new("not-the-password-at-all".into()), pin: z(NEW_PIN) })
        .unwrap_err();
    assert!(wrong.contains("wrong password"), "{wrong}");
    // another account's way never takes this device
    assert!(laptop
        .sign_in(&SignIn::Password { name: "bob".into(), password: Zeroizing::new(PASSWORD.into()), pin: z(NEW_PIN) })
        .unwrap_err()
        .contains("ann"));
    assert!(laptop.status().set_up && !laptop.status().unlocked);
    // what the device keeps for itself as the member's (Device::left) goes with
    // the old install, and not before the new one is in its place
    let lefts = || laptop.lefts.load(std::sync::atomic::Ordering::SeqCst);
    let before = lefts();
    let s = laptop
        .sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new(PASSWORD.into()), pin: z(NEW_PIN) })
        .unwrap();
    assert!(s.done, "{s:?}");
    assert!(laptop.status().unlocked);
    assert_eq!(lefts(), before + 1, "set up again");
    let second_key = key_of(&laptop);
    assert_ne!(second_key, first_key, "a new device key");
    assert_eq!(laptop.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    // the old key opens nothing at the boxes now, and its removal is asked
    assert!(!w.boxes_take(&storage, &first_key));
    assert!(w.boxes_take(&storage, &second_key));
    assert!(rules::pending_of(&w.ways(&account).pending, &first_key).is_some() || !rules::listed(&w.ways(&account).ways, &first_key));
    laptop.save_locked("after-pin.txt", b"written after").unwrap();
    laptop.lock(Why::Asked);
    assert!(laptop.unlock(Some(PIN)).is_err(), "the old PIN is gone with the old key");
    laptop.unlock(Some(NEW_PIN)).unwrap();
    assert_eq!(laptop.view("after-pin.txt").unwrap().text.as_deref(), Some("written after"));
    laptop.lock(Why::Asked);

    // -- a cleared TPM: the same folder, a TPM with a new seed --
    let mut kept = None;
    let laptop = match tpm {
        Some(old) => {
            drop(laptop);
            drop(old);
            let cleared = swtpm().unwrap();
            let d = w.device_with("laptop", tpm_store(&laptop_dir, &cleared));
            let e = d.unlock(Some(NEW_PIN)).unwrap_err();
            assert!(e.contains("gone"), "{e}");
            assert!(d.status().key_gone, "the lock screen says the key is gone");
            let s = d
                .sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery.clone()), pin: z(THIRD_PIN) })
                .unwrap();
            assert!(s.done);
            assert!(!d.status().key_gone);
            assert_eq!(d.view("after-pin.txt").unwrap().text.as_deref(), Some("written after"));
            assert!(!w.boxes_take(&storage, &second_key));
            d.lock(Why::Asked);
            d.unlock(Some(THIRD_PIN)).unwrap();
            d.lock(Why::Asked);
            kept = Some(cleared);
            d
        }
        None => laptop,
    };

    // -- every device lost --
    let laptop_key = key_of_locked(&laptop);
    drop(laptop);
    let found = w.file_device("found");
    found
        .sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery.clone()), pin: z(PIN) })
        .unwrap();
    assert_eq!(found.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"), "the recovery key opens the files at once");
    // the lost ways asked away: a week, as the recovery key's own asks are
    let lost: Vec<Key> = w
        .ways(&account)
        .ways
        .iter()
        .map(|x| x.key)
        .filter(|k| *k != key_of(&found))
        .collect();
    assert!(lost.contains(&laptop_key));
    let me = key_of(&found);
    for k in &lost {
        // an ask a lost device made is the recovery key's to call off; then the
        // found device asks itself (a way no device approved goes at once)
        if rules::pending_of(&w.ways(&account).pending, k).is_some_and(|p| p.by != me) {
            found
                .manage(&Manage::DecideRemoval { key: hex::encode(k), recovery: Zeroizing::new(recovery.clone()), remove: false, pin: z(PIN) })
                .unwrap();
        }
        // an unvouched way asks at most once an hour (the new key the forgotten
        // PIN made asked the first key's removal not long ago)
        w.later(ASK_EVERY + 1);
        found.manage(&Manage::Revoke { key: hex::encode(k), pin: z(PIN) }).unwrap();
    }
    // the approved ones wait the week, which nobody's device contests
    let waiting: Vec<Key> = w.ways(&account).pending.iter().map(|p| p.key).collect();
    assert!(waiting.contains(&first_key), "{waiting:?}");
    assert!(found.manage(&Manage::Revoke { key: hex::encode(first_key), pin: z(PIN) }).is_err(), "not before the week");
    w.later(WAIT + 1);
    for k in &waiting {
        found.manage(&Manage::Revoke { key: hex::encode(k), pin: z(PIN) }).unwrap();
    }
    let ways = w.ways(&account);
    assert_eq!(ways.ways.len(), 1, "only the found device is left: {:?}", ways.ways);
    // the key replaced, witnessed by the found device
    let shown = found.manage(&Manage::NewRecovery { key: Zeroizing::new(recovery.clone()), pin: z(PIN) }).unwrap();
    let next = shown.recovery.clone().unwrap();
    let groups: Vec<&str> = next.split('-').skip(1).collect();
    let typed = shown.check.clone().unwrap().iter().map(|g| groups[*g as usize - 1]).collect::<Vec<_>>().join(" ");
    let done = found.manage(&Manage::ReplaceRecovery { check: Zeroizing::new(typed) }).unwrap();
    assert!(done.done, "{done:?}");
    let new_root = Keys::from_recovery(&next).unwrap().owner();
    assert_eq!(w.ways(&account).root, new_root);
    assert_eq!(found.test_storage_root(), new_root);
    assert!(w.boxes_take(&storage, &new_root), "the boxes take the new key");
    assert!(!w.boxes_take(&storage, &storage), "and refuse the old one");
    // a device that starts from the new key alone reads every file
    let fresh = w.file_device("fresh");
    assert!(fresh
        .sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: z(PIN) })
        .is_err());
    fresh
        .sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(next), pin: z(PIN) })
        .unwrap();
    assert_eq!(fresh.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    assert_eq!(fresh.view("after-pin.txt").unwrap().text.as_deref(), Some("written after"));
    drop(kept);
}

// A lost recovery key replaced from a device: asked from the laptop (the new
// key typed back), shown on the phone, which could call it off; after the
// week the laptop finishes it with the new key typed once more, the users
// Worker and the boxes take it, the phone follows, and the new key alone
// opens everything on a new device while the old one opens nothing
#[test]
fn a_lost_recovery_key_is_replaced_from_a_device_after_the_week() {
    let w = World::new();
    let laptop = w.file_device("laptop");
    let invite = crate::testing::commonty(
        w.tmp.path(),
        &w.url,
        &w.tmp.path().join("admin"),
        &["account", "first-invite", "--owner", &hex::encode(w.owner)],
    );
    let invite = invite.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    laptop.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    let lost = laptop.test_sign_up(z(PIN)).unwrap().recovery.unwrap();
    let account = account_of(&laptop);
    let storage = Keys::from_recovery(&lost).unwrap().owner();
    laptop.save_locked("notes.txt", b"ann's notes").unwrap();
    laptop.lock(Why::Asked);
    laptop.unlock(Some(PIN)).unwrap();
    // a phone the laptop approves
    let phone = w.file_device("phone");
    let joining = phone.sign_in(&SignIn::Join { name: "ann".into(), pin: z(PIN) }).unwrap().joining.unwrap();
    laptop.manage(&Manage::Approve { code: joining.code }).unwrap();
    assert!(phone.sign_in(&SignIn::Poll { pin: z(PIN) }).unwrap().done);

    // asked from the laptop: a new key shown, two groups typed back
    let shown = laptop.manage(&Manage::AskRecovery { pin: z(PIN) }).unwrap();
    let next = shown.recovery.clone().unwrap();
    let groups: Vec<&str> = next.split('-').skip(1).collect();
    let typed = shown.check.clone().unwrap().iter().map(|g| groups[*g as usize - 1]).collect::<Vec<_>>().join(" ");
    assert!(laptop.manage(&Manage::ConfirmAskRecovery { check: Zeroizing::new("AAAAA BBBBB".into()) }).is_err());
    laptop.manage(&Manage::ConfirmAskRecovery { check: Zeroizing::new(typed) }).unwrap();
    // every device shows it; the outside address hears of it
    phone.fresh_state().unwrap();
    let ask = phone.status().account.unwrap().root_ask.expect("the phone shows the ask");
    assert!(!ask.by_me);
    // not before the week
    assert!(laptop.manage(&Manage::FinishAskRecovery { key: Zeroizing::new(next.clone()), pin: z(PIN) }).is_err());
    // called off from the phone, then asked again
    phone.manage(&Manage::CancelAskRecovery { pin: z(PIN) }).unwrap();
    assert!(w.ways(&account).root_ask.is_none());
    let shown = laptop.manage(&Manage::AskRecovery { pin: z(PIN) }).unwrap();
    let next = shown.recovery.clone().unwrap();
    let groups: Vec<&str> = next.split('-').skip(1).collect();
    let typed = shown.check.clone().unwrap().iter().map(|g| groups[*g as usize - 1]).collect::<Vec<_>>().join(" ");
    laptop.manage(&Manage::ConfirmAskRecovery { check: Zeroizing::new(typed) }).unwrap();
    w.later(WAIT + 1);
    let done = laptop.manage(&Manage::FinishAskRecovery { key: Zeroizing::new(next.clone()), pin: z(PIN) }).unwrap();
    assert!(done.done, "{done:?}");
    let new_root = Keys::from_recovery(&next).unwrap().owner();
    assert_eq!(w.ways(&account).root, new_root);
    assert_eq!(laptop.test_storage_root(), new_root);
    assert!(w.boxes_take(&storage, &new_root));
    assert!(!w.boxes_take(&storage, &storage), "the lost key signs nothing the boxes take");
    // the phone follows: its users log holds the new root
    phone.lock(Why::Asked);
    phone.unlock(Some(PIN)).unwrap();
    assert_eq!(phone.test_storage_root(), new_root);
    assert_eq!(phone.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    // the lost key opens nothing new; the new one opens everything
    let other = w.file_device("other");
    assert!(other.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(lost), pin: z(PIN) }).is_err());
    let fresh = w.file_device("fresh");
    fresh.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(next), pin: z(PIN) }).unwrap();
    assert_eq!(fresh.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
}

// The next start finds the saves made while locked still with the storage that
// was replaced (again.rs): they are there after the unlock, and after the
// device is set up once more
#[test]
fn saves_made_while_locked_outlive_a_stop_while_the_device_is_set_up_again() {
    let w = World::new();
    let d = w.file_device("laptop");
    let invite = crate::testing::commonty(
        w.tmp.path(),
        &w.url,
        &w.tmp.path().join("admin"),
        &["account", "first-invite", "--owner", &hex::encode(w.owner)],
    );
    let invite = invite.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    d.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    d.test_sign_up(z(PIN)).unwrap();
    d.manage(&Manage::SetPassword { password: Zeroizing::new(PASSWORD.into()), pin: z(PIN) }).unwrap();
    d.lock(Why::Asked);
    let again = |d: &Device| d.sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new(PASSWORD.into()), pin: z(NEW_PIN) }).unwrap();

    // the control: with no stop it comes along
    d.save_locked("first.txt", b"first").unwrap();
    assert!(again(&d).done);
    assert_eq!(d.view("first.txt").unwrap().text.as_deref(), Some("first"));
    d.lock(Why::Asked);

    d.save_locked("second.txt", b"second").unwrap();
    let (inbox, old) = (d.storage_dir().join("inbox"), d.dir.join(crate::device::AGAIN).join("old"));
    assert_eq!(std::fs::read_dir(&inbox).unwrap().count(), 1);
    drop(d);
    std::fs::create_dir_all(&old).unwrap();
    std::fs::rename(&inbox, old.join("inbox")).unwrap();

    let d = w.file_device("laptop");
    d.unlock(Some(NEW_PIN)).unwrap();
    let mut seen = vec![("after the next unlock", d.view("second.txt").is_ok(), old.exists())];
    d.lock(Why::Asked);
    assert!(again(&d).done);
    seen.push(("after signing in again", d.view("second.txt").is_ok(), old.exists()));
    d.lock(Why::Asked);
    assert!(seen.iter().all(|s| s.1), "(when, file there, old folder there): {seen:?}");
}

// Stopped after the sign-in, a new try with a wrong password under another PIN
// changes nothing: the PIN of the one that went through opens the device
#[test]
fn a_wrong_password_after_a_stop_leaves_the_pin_that_went_through() {
    for stop in [0, 1, 2, 4] {
        let w = World::new();
        let d = w.file_device("laptop");
        let invite = crate::testing::commonty(w.tmp.path(), &w.url, &w.tmp.path().join("admin"), &["account", "first-invite", "--owner", &hex::encode(w.owner)]);
        let invite = invite.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
        d.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
        d.test_sign_up(z(PIN)).unwrap();
        d.manage(&Manage::SetPassword { password: Zeroizing::new(PASSWORD.into()), pin: z(PIN) }).unwrap();
        d.lock(Why::Asked);
        d.save_locked("first.txt", b"first").unwrap();
        let way = |password: &str, pin| SignIn::Password { name: "ann".into(), password: Zeroizing::new(password.into()), pin: z(pin) };
        crate::again::STOP.set(Some(stop));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.sign_in(&way(PASSWORD, NEW_PIN)))).is_err(), "stopped");
        crate::again::STOP.set(None);
        drop(d);
        let d = w.file_device("laptop");
        assert!(d.sign_in(&way("another password altogether", "112358")).is_err());
        drop(d);
        let d = w.file_device("laptop");
        d.unlock(Some(NEW_PIN)).unwrap_or_else(|e| panic!("stopped at {stop}: {e}"));
        assert_eq!(d.view("first.txt").unwrap().text.as_deref(), Some("first"), "stopped at {stop}");
        d.lock(Why::Asked);
    }
}

// Stopped after the sign-in, the next unlock takes the key this device had out
// of the account; a second stop leaves two of them, and both go
#[test]
fn the_old_keys_leave_the_account_at_the_next_unlock_after_a_stop() {
    let w = World::new();
    let d = w.file_device("laptop");
    let invite = crate::testing::commonty(w.tmp.path(), &w.url, &w.tmp.path().join("admin"), &["account", "first-invite", "--owner", &hex::encode(w.owner)]);
    let invite = invite.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    d.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    d.test_sign_up(z(PIN)).unwrap();
    d.manage(&Manage::SetPassword { password: Zeroizing::new(PASSWORD.into()), pin: z(PIN) }).unwrap();
    d.lock(Why::Asked);
    let mut old = vec![key_of_locked(&d)];
    let mut d = d;
    for (pin, stop) in [("112358", 1), (NEW_PIN, 3)] {
        crate::again::STOP.set(Some(stop));
        let way = SignIn::Password { name: "ann".into(), password: Zeroizing::new(PASSWORD.into()), pin: z(pin) };
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.sign_in(&way))).is_err(), "stopped");
        crate::again::STOP.set(None);
        let taking = std::fs::read_to_string(d.dir.join(crate::device::AGAIN).join("taking")).unwrap();
        old.push(commonty_accounts::users::hex32(taking.lines().nth(1).unwrap()).unwrap());
        drop(d);
        d = w.file_device("laptop");
    }
    let me = old.pop().unwrap();
    d.unlock(Some(NEW_PIN)).unwrap();
    let left = || d.with_client(|c| Ok(c.account().devices().iter().map(|x| x.sign).collect::<Vec<_>>())).unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !crate::again::old_keys(&d.dir).unwrap().is_empty() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(crate::again::old_keys(&d.dir).unwrap().is_empty());
    let there = left();
    assert!(there.contains(&me) && old.iter().all(|k| !there.contains(k)), "{} devices", there.len());
    let st = d.users().unwrap().state().unwrap();
    let a = &st.signin.accounts[0];
    for k in &old {
        let listed = a.ways.iter().any(|x| x.key == *k);
        assert!(!listed || commonty_accounts_core::signin::pending_of(&a.pending, k).is_some(), "its removal is asked");
    }
}

// the key a locked device holds, from what it last opened
fn key_of_locked(d: &Device) -> Key {
    let h = std::fs::read_to_string(d.dir.join(crate::device::DEVICE_PUBLIC)).unwrap();
    commonty_accounts::users::hex32(h.trim()).unwrap()
}
