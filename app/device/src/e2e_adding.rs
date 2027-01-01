//! Adding a device from end to end (docs/design/accounts.md, Adding a
//! device), headless, against the users Worker's code and a real box: both
//! directions, wrong, used and expired codes, two phones with one code, no
//! network halfway, and an older app on the other side
use crate::device::Device;
use crate::signin::Config;
use crate::testing::*;
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::{Adding, Manage, SignIn, Step};
use commonty_app_keystore::FileStore;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The users service, with the network able to drop
struct Cut {
    http: Http,
    down: Arc<AtomicBool>,
}

impl Transport for Cut {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if self.down.load(Ordering::SeqCst) {
            return Err("the users service did not answer: no network".into());
        }
        self.http.call(method, path, body)
    }
}

fn cuttable(w: &World, name: &str) -> (Device, Arc<AtomicBool>) {
    let dir = w.tmp.path().join(name);
    let down = Arc::new(AtomicBool::new(false));
    let device = Device::with_parts(
        &dir,
        Box::new(FileStore::new(dir.join("keys"))),
        Config {
            transport: Arc::new(Cut { http: Http::new(&w.url), down: down.clone() }),
            owner: Some(w.owner),
            admins: w.admins.clone(),
            boxes: w.boxes.clone(),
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
    );
    (device, down)
}

fn adding(s: Step) -> Adding {
    s.adding.expect("the approving side says what it shows")
}

#[test]
fn a_device_is_added_both_ways_and_a_bad_code_says_what_to_do() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let box_dir = tmp.path().join("box");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32])), tmp };

    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    laptop.test_add_box(&box_dir).unwrap();
    laptop.save_locked("notes.txt", b"david's notes").unwrap();
    laptop.lock(commonty_app_core::lock::Why::Asked);
    laptop.unlock(Some(PIN)).unwrap();

    let offer = |d: &Device| adding(d.manage(&Manage::Offer).unwrap());
    let watch = |d: &Device| adding(d.manage(&Manage::Watch).unwrap());
    let add = |d: &Device, code: &str| d.sign_in(&SignIn::Add { code: Some(code.into()), pin: pin() });
    let poll = |d: &Device| d.sign_in(&SignIn::Poll { pin: None });

    // a code at once, short, its QR a link with the code after the #
    let shown = offer(&laptop);
    assert_eq!((shown.state.as_str(), shown.code.len()), ("waiting", 19));
    assert!(!shown.qr.is_empty());
    assert_eq!(watch(&laptop).state, "waiting");

    // a mistyped code, a code nobody shows, and a new device's long one
    let (phone, down) = cuttable(&w, "phone");
    // (the check is one byte: of any 256 mistypes one passes it, and reads as a
    // code nobody shows; so take one it catches)
    let typo = ('2'..='9')
        .map(|c| format!("{c}{}", &shown.code[1..]))
        .find(|t| *t != shown.code && commonty_storage::client::parse_join_code(t).is_err())
        .expect("a mistype the check catches");
    let err = add(&phone, &typo).unwrap_err();
    assert!(err.contains("typo"), "{err}");
    let err = add(&phone, &commonty_storage::adding::new_short_code().unwrap()).unwrap_err();
    assert!(err.contains("No device is showing that code"), "{err}");
    let err = add(&phone, &shown.code[..10]).unwrap_err();
    assert!(err.contains("not complete"), "{err}");

    // no network: it says so, and works once it is back, at each step
    down.store(true, Ordering::SeqCst);
    assert!(add(&phone, &shown.code).is_err());
    down.store(false, Ordering::SeqCst);
    let joining = add(&phone, &shown.code).unwrap().joining.unwrap();
    assert_eq!((joining.name.as_str(), joining.code.as_str(), joining.check), ("david", "", None), "no username typed");

    // a second phone with the same code is told it was used
    let other = w.device("other-phone");
    let err = add(&other, &shown.code).unwrap_err();
    assert!(err.contains("already used"), "{err}");
    // not approvable before the phone has shown its number
    assert_eq!(watch(&laptop).state, "asking");
    assert!(laptop.manage(&Manage::Allow).is_err());
    down.store(true, Ordering::SeqCst);
    assert!(poll(&phone).is_err());
    down.store(false, Ordering::SeqCst);
    let check = poll(&phone).unwrap().joining.unwrap().check.expect("the number");
    let asking = watch(&laptop);
    assert_eq!((asking.state.as_str(), asking.check.as_deref()), ("ready", Some(check.as_str())), "the same on both screens");
    let this = if cfg!(target_os = "macos") { "Mac" } else if cfg!(windows) { "Windows computer" } else { "Linux computer" };
    assert!(!asking.name.is_empty() && asking.kind == this && !asking.older, "{asking:?}");
    assert!(!poll(&phone).unwrap().done, "nothing without the press");
    let allowed = laptop.manage(&Manage::Allow).unwrap();
    assert_eq!(adding(allowed).state, "added");
    assert!(poll(&phone).unwrap().done);
    phone.sync_now().unwrap().unwrap();
    assert_eq!(phone.view("notes.txt").unwrap().text.as_deref(), Some("david's notes"));
    assert_eq!(phone.status().account.unwrap().username, "david");

    // No: the new device is told, and nothing is added
    let shown = offer(&laptop);
    let refused = w.device("refused");
    add(&refused, &shown.code).unwrap();
    watch(&laptop);
    poll(&refused).unwrap();
    laptop.manage(&Manage::Deny).unwrap();
    let err = poll(&refused).unwrap_err();
    assert!(err.contains("not let in"), "{err}");
    assert!(refused.status().joining.is_none() && refused.bound().is_none());

    // a code run out: the approver refuses it and takes it away
    let shown = offer(&laptop);
    let late = w.device("late");
    add(&late, &shown.code).unwrap();
    watch(&laptop);
    poll(&late).unwrap();
    laptop.test_expire_codes();
    let err = laptop.manage(&Manage::Allow).unwrap_err();
    assert!(err.contains("ran out"), "{err}");
    assert!(poll(&late).is_err());
    let err = add(&w.device("later"), &shown.code).unwrap_err();
    assert!(err.contains("No device is showing"), "{err}");
    // and a new device that waited too long stops waiting
    let waiting = w.device("waiting");
    waiting.sign_in(&SignIn::Add { code: None, pin: pin() }).unwrap();
    waiting.test_expire_codes();
    let err = poll(&waiting).unwrap_err();
    assert!(err.contains("ran out"), "{err}");

    // the other way: a new computer shows its code, no username; the phone
    // reads it and brings the name
    let computer = w.device("computer");
    let code = computer.sign_in(&SignIn::Add { code: None, pin: pin() }).unwrap().joining.unwrap();
    assert!(code.name.is_empty() && !code.qr.is_empty());
    let err = phone.manage(&Manage::Read { code: offer(&laptop).code }).unwrap_err();
    assert!(err.contains("signed-in device's code"), "{err}");
    assert_eq!(adding(phone.manage(&Manage::Read { code: code.code.clone() }).unwrap()).state, "asking");
    let j = poll(&computer).unwrap().joining.unwrap();
    assert_eq!(j.name, "david");
    let asking = watch(&phone);
    assert_eq!((asking.state.as_str(), asking.check), ("ready", j.check));
    phone.manage(&Manage::Allow).unwrap();
    assert!(poll(&computer).unwrap().done);
    computer.sync_now().unwrap().unwrap();
    assert_eq!(computer.view("notes.txt").unwrap().text.as_deref(), Some("david's notes"));

    // an older app on the new device types the username and shows a code:
    // there is no number to compare, and it says so
    let old = w.device("old");
    old.sign_in(&SignIn::Join { name: "david".into(), pin: pin() }).unwrap();
    let code = old.status().joining.unwrap().code;
    laptop.manage(&Manage::Approve { code }).unwrap();
    assert!(poll(&old).unwrap().done);

    // four ways in: the laptop, the phone, the computer and the older one
    let st = service.lock().unwrap().state().clone();
    let david = st.account_named("david").unwrap();
    let i = commonty_accounts_core::signin::find(&st.signin, &david).unwrap();
    assert_eq!(st.signin.accounts[i].ways.len(), 4);

    // the app closed between an approval's storage and keeping whose device
    // it is: the next unlock finishes that, or a later answer of the log does
    let dir = w.tmp.path().join("computer");
    let whole = computer.bound().unwrap();
    drop(computer);
    let cut_off = |account: &str| {
        let b = crate::signin::Bound { joining: true, account: account.into(), ..whole.clone() };
        crate::signin::write_bound(&dir, &b).unwrap();
    };
    // another account's, by what was kept: never taken
    cut_off(&"5a".repeat(32));
    let d = w.device("computer");
    assert!(d.unlock(Some(PIN)).unwrap_err().contains("sign in again"));
    assert!(d.bound().unwrap().joining);
    drop(d);
    // the log out of reach at the unlock
    cut_off(&whole.account);
    let (d, down) = cuttable(&w, "computer");
    down.store(true, Ordering::SeqCst);
    d.unlock(Some(PIN)).unwrap();
    assert!(d.status().account.is_none() && d.bound().unwrap().joining);
    assert!(d.confirm_standing(d.users_answered(), &|_| down.store(false, Ordering::SeqCst), &|_| {}));
    assert_eq!(d.status().account.unwrap().username, "david");
    drop(d);
    assert!(!crate::signin::read_bound(&dir).unwrap().joining, "kept for the next start");
}
