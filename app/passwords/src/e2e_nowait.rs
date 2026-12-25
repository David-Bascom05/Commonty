//! Each Passwords action while a sync is held (app/actions.tsv). What changes
//! the system's trusted certificates, or wants a fingerprint reader or a
//! Bitwarden app's sign-in, is not run here
use crate::passwords::{PasswordsExt, Shell};
use commonty_app_device::device::Device;
use commonty_app_device::testing::*;
use serde_json::{json, Value};

// the server reaches the member's storage through its window's device
struct NoWindow(Device);
impl Shell for NoWindow {
    fn device(&self, f: &mut dyn FnMut(&Device)) {
        f(&self.0)
    }
    fn tell(&self, _: &str) {}
    fn show(&self) {}
}

#[test]
fn what_each_passwords_action_does_while_a_sync_is_held() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let laptop = alone(tmp.path());
    laptop.unlock(Some(PIN)).unwrap();
    crate::passwords::start(&laptop, std::sync::Arc::new(NoWindow(laptop.clone())));
    let laptop = &laptop;
    during_a_held_sync(laptop, &["passwords"], |does| {
        for a in [
            json!({ "do": "status" }),
            json!({ "do": "turn", "on": true }),
            json!({ "do": "start", "pin": PIN }),
            json!({ "do": "unlock", "pin": PIN }),
            json!({ "do": "refuse", "id": "no-such-sign-in" }),
            json!({ "do": "signOut", "session": "no-such-app" }),
            json!({ "do": "close" }),
        ] {
            let name = a["do"].as_str().unwrap().to_string();
            let a: Value = a;
            does.act("passwords", &name, move || laptop.passwords(&a).map(drop));
        }
    });
}
