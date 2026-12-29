//! The account's mail key after a device is removed: members write to it, so
//! it is published whatever the boxes say, and tried again until it is.
use crate::testing::*;
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts_core::signin::WAIT;
use commonty_accounts_worker::local::serve_ahead;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::{Manage, SignIn};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use zeroize::Zeroizing;

// the users service, which takes no mail key while `cut`
struct Line {
    real: Http,
    cut: AtomicBool,
}

impl Transport for Line {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if self.cut.load(Ordering::SeqCst) && path.starts_with("/v1/mail-key") {
            return Err("connection reset".into());
        }
        self.real.call(method, path, body)
    }
}

#[test]
fn a_member_has_a_mail_key_after_a_removal_the_boxes_did_not_take() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service, ahead) = serve_ahead(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32])), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let line = Arc::new(Line { real: Http::new(&url), cut: AtomicBool::new(false) });
    let phone = w.device_over("phone", line.clone());
    phone.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    let recovery = phone.test_sign_up(pin()).unwrap().recovery.unwrap();
    let dir = w.tmp.path().join("box");
    phone.test_add_box(&dir).unwrap();
    let account = phone.account_key().unwrap();
    let join = |name: &str| {
        let d = w.device(name);
        let code = d.sign_in(&SignIn::Join { name: "david".into(), pin: pin() }).unwrap().joining.unwrap().code;
        phone.manage(&Manage::Approve { code }).unwrap();
        assert!(d.sign_in(&SignIn::Poll { pin: pin() }).unwrap().done);
        d
    };
    let users = || phone.users().unwrap();
    let is = || users().mail_key(&account).unwrap().map(|(gen, key, _)| (key, gen));
    let mine = || { let (key, gen, _) = phone.test_mail_key(); Some((key, gen)) };
    // the newest key was published by the other device
    let publishes = |d: &crate::device::Device| {
        let (key, gen, _) = phone.test_mail_key();
        d.test_publish_mail_key(gen, [7; 32]);
        d.test_publish_mail_key(gen, key);
    };
    let away = dir.with_extension("away");
    let revoke = |d: &crate::device::Device| phone.manage(&Manage::Revoke { key: d.test_device_key(), pin: pin() });

    // removed after its wait, with the boxes out of reach
    let laptop = join("laptop");
    publishes(&laptop);
    std::fs::rename(&dir, &away).unwrap();
    let _ = revoke(&laptop);
    assert_eq!(is(), mine(), "it is only asked");
    ahead.fetch_add(WAIT + 1, Ordering::SeqCst);
    assert!(revoke(&laptop).is_err(), "the boxes did not take it, which is said");
    assert_eq!(is(), mine());

    // the users service takes none just then: after the next sync that ends
    std::fs::rename(&away, &dir).unwrap();
    let tablet = join("tablet");
    publishes(&tablet);
    line.cut.store(true, Ordering::SeqCst);
    let _ = revoke(&tablet).unwrap();
    line.cut.store(false, Ordering::SeqCst);
    assert_ne!(is(), mine(), "the boxes took it, and the key moved");
    phone.sync_whole().unwrap();
    assert_eq!(is(), mine());

    // the recovery key decides a removal at once
    let watch = join("watch");
    publishes(&watch);
    std::fs::rename(&dir, &away).unwrap();
    let _ = revoke(&watch);
    phone.manage(&Manage::DecideRemoval { key: watch.test_device_key(), recovery: Zeroizing::new(recovery.clone()), remove: true, pin: pin() }).unwrap();
    assert_eq!(is(), mine());
}
