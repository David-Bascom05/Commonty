// A phone without a screen lock: its secure hardware makes no key that needs
// the person, so no way in is taken, nothing is asked of any service, and the
// device says to set one. Never a weaker key instead

use crate::device::Device;
use commonty_accounts::transport::{Answer, Transport};
use commonty_app_core::commands::SignIn;
use commonty_app_keystore::{Error, KeyStore, Result, Secret};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use zeroize::Zeroizing;

struct Phone {
    locked: Arc<AtomicBool>,
}

impl KeyStore for Phone {
    fn id(&self) -> &'static str {
        "android"
    }
    fn kind(&self) -> &'static str {
        "a phone's store"
    }
    fn needs_pin(&self) -> bool {
        false
    }
    fn ready(&self) -> Result<()> {
        if self.locked.load(Ordering::SeqCst) { Ok(()) } else { Err(Error::NoLock) }
    }
    fn put(&self, _: &str, _: &[u8], _: Option<&str>) -> Result<()> {
        panic!("a key was made or kept")
    }
    fn get(&self, _: &str, _: Option<&str>) -> Result<Option<Secret>> {
        panic!("a key was opened")
    }
}

#[derive(Default)]
struct Asked(AtomicUsize);

impl Transport for Asked {
    fn call(&self, _: &str, _: &str, _: &[u8]) -> std::result::Result<Answer, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err("away".into())
    }
}

#[test]
fn without_a_screen_lock_every_way_in_says_to_set_one_first() {
    let tmp = tempfile::tempdir().unwrap();
    let locked = Arc::new(AtomicBool::new(false));
    let asked = Arc::new(Asked::default());
    let config = crate::signin::Config {
        transport: asked.clone(),
        owner: Some([3; 32]),
        admins: vec![],
        boxes: vec![],
        mail_url: None,
        mail_keys: vec![],
        names_key: None,
        users_url: None,
        storage_url: None,
        storage_key: None,
        control: None,
        transport_relays: Vec::new(),
        domain: "commonty.org".into(),
    };
    let device = Device::with_parts(tmp.path(), Box::new(Phone { locked: locked.clone() }), config, None, None);
    assert!(device.status().needs_lock);
    let word = || Zeroizing::new("something typed".to_string());
    for way in [
        SignIn::Hold { invite: "K7D2P-4X9M2-C8QRT".into(), name: "nobody".into() },
        SignIn::Join { name: "nobody".into(), pin: None },
        SignIn::Add { code: None, pin: None },
        SignIn::Add { code: Some("K7D2".into()), pin: None },
        SignIn::Recovery { name: "nobody".into(), key: word(), pin: None },
        SignIn::SecurityKey { name: "nobody".into(), pin: None, key_pin: None },
        SignIn::NativePasskey { name: "nobody".into(), pin: None },
        SignIn::Password { name: "nobody".into(), password: word(), pin: None },
    ] {
        assert_eq!(device.sign_in(&way).err().as_deref(), Some("Set a screen lock on this phone first"), "{way:?}");
    }
    assert_eq!(asked.0.load(Ordering::SeqCst), 0);
    // the button, and stopping, work without one
    device.sign_in(&SignIn::ScreenLock).unwrap();
    device.sign_in(&SignIn::Stop).unwrap();
    // once there is one, the device goes on
    locked.store(true, Ordering::SeqCst);
    assert!(!device.status().needs_lock);
}
