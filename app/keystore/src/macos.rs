//! Mac: the login keychain, which the Mac login unlocks. Not the data
//! protection keychain or the Secure Enclave: both need an app signed with
//! a paid Apple account (docs/design/app.md). The person, before a
//! sensitive action, by LocalAuthentication: Touch ID or the Mac's own
//! password, every time
use crate::{check_name, Error, KeyStore, Result, Secret};
use security_framework::passwords::{get_generic_password, set_generic_password};
use zeroize::Zeroizing;

const SERVICE: &str = "org.commonty.app";
const NOT_FOUND: i32 = -25300;
const AUTH_FAILED: i32 = -25293;
const USER_CANCELED: i32 = -128;

pub struct KeychainStore;

impl KeyStore for KeychainStore {
    fn id(&self) -> &'static str {
        "keychain"
    }
    fn kind(&self) -> &'static str {
        "the login keychain"
    }
    fn needs_pin(&self) -> bool {
        false
    }
    fn put(&self, name: &str, secret: &[u8], _pin: Option<&str>) -> Result<()> {
        check_name(name)?;
        set_generic_password(SERVICE, name, secret).map_err(|e| match e.code() {
            AUTH_FAILED | USER_CANCELED => Error::Refused,
            _ => Error::Failed(format!("keychain: {e}")),
        })
    }
    fn presence(&self, reason: &str) -> Result<()> {
        presence_within(reason, std::time::Duration::from_secs(120))
    }
    fn get(&self, name: &str, _pin: Option<&str>) -> Result<Option<Secret>> {
        check_name(name)?;
        match get_generic_password(SERVICE, name) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) if matches!(e.code(), AUTH_FAILED | USER_CANCELED) => Err(Error::Refused),
            Err(e) => Err(Error::Failed(format!("keychain: {e}"))),
        }
    }
}

/// LocalAuthentication's owner check (Touch ID, a watch, or the Mac's
/// password), answered within `most` or refused; the question taken down
/// when it is not answered
pub(crate) fn presence_within(reason: &str, most: std::time::Duration) -> Result<()> {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};
    let ctx = unsafe { LAContext::new() };
    let policy = LAPolicy::DeviceOwnerAuthentication;
    if let Err(e) = unsafe { ctx.canEvaluatePolicy_error(policy) } {
        return Err(Error::Failed(format!("this Mac cannot ask who you are: {}", e.localizedDescription())));
    }
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let reply = RcBlock::new(move |ok: Bool, _err: *mut NSError| {
        let _ = tx.send(ok.as_bool());
    });
    unsafe { ctx.evaluatePolicy_localizedReason_reply(policy, &NSString::from_str(reason), &reply) };
    match rx.recv_timeout(most) {
        Ok(true) => Ok(()),
        Ok(false) => Err(Error::Refused),
        Err(_) => {
            unsafe { ctx.invalidate() };
            Err(Error::Refused)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // runs on GitHub's Mac runners, whose login keychain is unlocked
    #[test]
    fn kept_in_the_login_keychain() {
        let name = format!("test-{}", std::process::id());
        let s = KeychainStore;
        assert_eq!(s.get(&name, None).unwrap(), None);
        s.put(&name, b"one", None).unwrap();
        s.put(&name, b"two", None).unwrap();
        assert_eq!(s.get(&name, None).unwrap().unwrap().as_slice(), b"two");
        let _ = security_framework::passwords::delete_generic_password(SERVICE, &name);
    }

    /// No one at GitHub's Mac runners answers: the question is taken down
    /// and the action refused. A person's Touch ID or password cannot be
    /// given there
    #[test]
    fn unanswered_is_refused() {
        let started = std::time::Instant::now();
        let r = presence_within("Commonty test: nobody answers", std::time::Duration::from_secs(3));
        assert!(matches!(r, Err(Error::Refused) | Err(Error::Failed(_))), "{r:?}");
        assert!(started.elapsed() < std::time::Duration::from_secs(30));
    }
}
