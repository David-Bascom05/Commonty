//! Signing in from end to end, headless: the users service's logic on this
//! machine over HTTP, the `commonty` command making the owner's account and
//! an invite, and app devices (their key stores in files) signing up with a
//! held name, joining by code with the approval on a device already in,
//! signing in with a security key, a password and the recovery key, and a
//! revoke cutting a device off at the users service and at the boxes.
//!
//! The command is found at COMMONTY_CLI, else beside this test's binary
//! (`cargo build -p commonty` first).
use crate::device::Device;
use crate::signin::Config;
use commonty_accounts::transport::Http;
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::{Authenticator, Fake, Unlocked};
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_keystore::FileStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::Client;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use zeroize::Zeroizing;

const PIN: &str = "4321";

fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(PIN.into()))
}

// one key, plugged into one device after another
struct Plugged(Arc<Fake>);

impl Authenticator for Plugged {
    fn way(&self) -> &'static str {
        self.0.way()
    }
    fn available(&self) -> bool {
        self.0.available()
    }
    fn enroll(&self, user: &[u8], name: &str, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        self.0.enroll(user, name, salt, pin)
    }
    fn unlock(&self, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        self.0.unlock(salt, pin)
    }
}

struct World {
    tmp: tempfile::TempDir,
    url: String,
    owner: Key,
    admins: Vec<String>,
    boxes: Vec<BoxRec>,
    key: Arc<Fake>,
}

impl World {
    fn device(&self, name: &str) -> Device {
        let dir = self.tmp.path().join(name);
        Device::with_parts(
            &dir,
            Box::new(FileStore::new(dir.join("keys"))),
            Config {
                transport: Arc::new(Http::new(&self.url)),
                owner: Some(self.owner),
                admins: self.admins.clone(),
                boxes: self.boxes.clone(),
                mail_url: None,
                mail_keys: vec![],
                domain: "commonty.org".into(),
            },
            Some(Box::new(Plugged(self.key.clone()))),
            None,
        )
    }
}

fn cli() -> PathBuf {
    if let Some(p) = std::env::var_os("COMMONTY_CLI") {
        return PathBuf::from(p);
    }
    // target/debug/deps/<this test> -> target/debug/commonty
    let me = std::env::current_exe().unwrap();
    let p = me.parent().unwrap().parent().unwrap().join("commonty");
    assert!(p.exists(), "build the command first (cargo build -p commonty) or set COMMONTY_CLI");
    p
}

fn commonty(repo: &Path, url: &str, key: &Path, args: &[&str]) -> String {
    let out = Command::new(cli())
        .args(args)
        .args(["--repo", repo.to_str().unwrap(), "--url", url, "--key", key.to_str().unwrap()])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "commonty {args:?}: {text}");
    text
}

fn ssh_key(dir: &Path) -> (PathBuf, String) {
    let key = dir.join("admin");
    assert!(Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "admin", "-f"])
        .arg(&key)
        .status()
        .unwrap()
        .success());
    let public = std::fs::read_to_string(key.with_extension("pub")).unwrap();
    (key, public.trim().to_string())
}

fn recovery_groups(key: &str, asked: &[usize]) -> Vec<String> {
    let parts: Vec<&str> = key.split('-').collect();
    asked.iter().map(|i| parts[i - 1].to_string()).collect()
}

#[test]
fn owner_invite_sign_up_join_approve_ways_in_and_revoke() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(
        tmp.path().join("fleet/fleet.json"),
        serde_json::json!({ "adminKeys": [admin_public] }).to_string(),
    )
    .unwrap();

    // the owner's laptop, set up before accounts by the storage command: its
    // storage key becomes the owner's account
    let laptop_dir = tmp.path().join("laptop");
    let owner_box = tmp.path().join("owner-box");
    let owner = {
        let store = FileStore::new(laptop_dir.join("keys"));
        let key = crate::devkey::HeldKey::load(&store, Some(PIN)).unwrap();
        let root = commonty_storage::keys::Keys::generate().unwrap();
        let mut c = Client::init_keys_with(&laptop_dir.join(crate::device::STORAGE), "laptop", &root, Arc::new(key)).unwrap();
        c.add_box(&owner_box, "r", "h", "box").unwrap();
        c.put("plans.txt", b"the owner's").unwrap();
        c.save().unwrap();
        c.sync().unwrap();
        c.owner()
    };
    let (addr, service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let ann_box = tmp.path().join("ann-box");
    let mut w = World {
        url: url.clone(),
        owner,
        admins: vec![admin_public],
        // what a new device signing in with a way learns from the storage service
        boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")),
        tmp,
    };
    let repo = w.tmp.path();

    let laptop = w.device("laptop");
    laptop.unlock(Some(PIN)).unwrap();
    let code = laptop.manage(&Manage::OwnerCode).unwrap().owner_code.unwrap();
    let out = commonty(repo, &url, &admin, &[
        "account", "create-owner", "--name", "david", "--storage-key", &hex::encode(owner),
        "--device", &code, "--email", "david@example.org",
    ]);
    assert!(out.contains("david is the fleet owner's account"), "{out}");
    laptop.lock(Why::Asked);
    laptop.unlock(Some(PIN)).unwrap();
    let a = laptop.status().account.expect("the laptop found its account");
    assert_eq!(a.username, "david");
    assert!(a.reminder);
    assert_eq!(laptop.view("plans.txt").unwrap().text.as_deref(), Some("the owner's"));

    // an invite, by email
    let out = commonty(repo, &url, &admin, &["account", "invite", "--email", "ann@example.org"]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let out = commonty(repo, &url, &admin, &["account", "invite"]);
    let other_invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();

    // sign-up: the name first, held; nobody else gets it meanwhile
    let phone = w.device("phone");
    let s = phone.sign_in(&SignIn::Hold { invite: invite.clone(), name: "ann".into() }).unwrap();
    assert!(s.holding.is_some());
    let stranger = w.device("stranger");
    let err = stranger
        .sign_in(&SignIn::Hold { invite: other_invite, name: "ann".into() })
        .unwrap_err();
    assert!(err.contains("HeldByOther"), "{err}");
    let s = phone.sign_in(&SignIn::Create { pin: pin() }).unwrap();
    let recovery = s.recovery.clone().unwrap();
    assert!(phone.sign_in(&SignIn::ConfirmRecovery { groups: vec!["WRONG".into(); s.confirm.len()] }).is_err());
    phone
        .sign_in(&SignIn::ConfirmRecovery { groups: recovery_groups(&recovery, &s.confirm) })
        .unwrap();
    let a = phone.status().account.unwrap();
    assert_eq!(a.username, "ann");
    assert!(a.reminder, "one device and the recovery key: reminded");
    // the invite is spent
    assert!(stranger.sign_in(&SignIn::Hold { invite, name: "ann2".into() }).is_err());
    // ann's storage on a box of her own
    phone.test_add_box(&ann_box).unwrap();
    w.boxes = phone.test_boxes();
    phone.save_locked("notes.txt", b"ann's notes").unwrap();
    phone.lock(Why::Asked);
    phone.unlock(Some(PIN)).unwrap();

    // a second device: it shows a code, the phone approves it
    let tablet = w.device("tablet");
    let s = tablet.sign_in(&SignIn::Join { name: "ann".into(), pin: pin() }).unwrap();
    let joining = s.joining.unwrap();
    assert!(!joining.qr.is_empty());
    let waiting = tablet.sign_in(&SignIn::Poll { pin: pin() }).unwrap();
    assert!(!waiting.done, "not approved yet");
    let approved = phone.manage(&Manage::Approve { code: joining.code.clone() }).unwrap();
    let done = tablet.sign_in(&SignIn::Poll { pin: pin() }).unwrap();
    assert!(done.done);
    assert_eq!(done.fingerprint, approved.fingerprint, "both screens show the same");
    assert_eq!(tablet.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    let a = phone.status().account.unwrap();
    assert!(!a.reminder, "two devices");
    // the mail side hears of the new device, at ann's address from the invite
    {
        let s = service.lock().unwrap();
        let ev: Vec<_> = s.outbox().into_iter().filter(|e| e.event == "device-added").collect();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].to, "ann@example.org");
    }

    // a security key, added from the phone (asked again), then signing in a new device with it
    assert!(phone.manage(&Manage::AddSecurityKey { pin: Some(Zeroizing::new("0000".into())), key_pin: Some(Zeroizing::new("2468".into())) }).is_err(), "a wrong device PIN when asked again");
    phone
        .manage(&Manage::AddSecurityKey { pin: pin(), key_pin: Some(Zeroizing::new("2468".into())) })
        .unwrap();
    let desk = w.device("desk");
    desk.sign_in(&SignIn::SecurityKey { name: "ann".into(), pin: pin(), key_pin: Some(Zeroizing::new("2468".into())) })
        .unwrap();
    assert_eq!(desk.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));

    // a password: weak ones refused; then a new device signs in with it
    let weak = phone.manage(&Manage::SetPassword { password: Zeroizing::new("password1234".into()), pin: pin() });
    assert!(weak.is_err());
    phone
        .manage(&Manage::SetPassword { password: Zeroizing::new("violet-tractor-unwinds-slowly-42".into()), pin: pin() })
        .unwrap();
    let library = w.device("library");
    assert!(library
        .sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new("violet-tractor-unwinds-slowly-41".into()), pin: pin() })
        .is_err());
    library
        .sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new("violet-tractor-unwinds-slowly-42".into()), pin: pin() })
        .unwrap();
    assert_eq!(library.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));

    // everything lost but the recovery key
    let new_phone = w.device("new-phone");
    new_phone
        .sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery.clone()), pin: pin() })
        .unwrap();
    assert_eq!(new_phone.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));

    // the tablet is stolen: the phone revokes it (asked again)
    let tablet_key = tablet.test_device_key();
    assert!(phone.status().account.unwrap().ways.iter().any(|w| w.key == tablet_key));
    phone.manage(&Manage::Revoke { key: tablet_key.clone(), pin: pin() }).unwrap();
    // refused at the users service and at the boxes
    let st = service.lock().unwrap().state().clone();
    let k = commonty_accounts::users::hex32(&tablet_key).unwrap();
    assert!(!commonty_accounts_core::signin::speaker_ok(&st.signin, &st.account_named("ann").unwrap(), &k));
    tablet.lock(Why::Asked);
    let err = tablet.unlock(Some(PIN)).unwrap_err();
    assert!(err.contains("removed"), "{err}");
    assert!(phone.status().account.unwrap().ways.iter().all(|w| w.key != tablet_key));
    // what the phone writes next, the tablet's old keys do not open
    phone.save_locked("after.txt", b"new").unwrap();
    assert_eq!(phone.view("after.txt").unwrap().text.as_deref(), Some("new"));
}
