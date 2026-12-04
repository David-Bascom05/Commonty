//! Security keys and passkeys (docs/design/accounts.md, Signing in): each
//! unlocks the account's keys itself, with the WebAuthn PRF extension (CTAP2
//! hmac-secret underneath). Security keys everywhere, talked to directly:
//! CTAP2 over USB on Linux and Mac, webauthn.dll on Windows (USB to a key
//! needs admin there). Passkeys only where the app runs them itself: Windows
//! (webauthn.dll) and Android (Credential Manager). No step runs in a page.
//!
//! Every platform gives PRF's output: the key's hmac-secret over
//! SHA-256("WebAuthn PRF" 0x00 salt), so one key gives one secret whichever
//! system asks it.

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod hid;
#[cfg(windows)]
mod windows;

pub const RP_ID: &str = "commonty.org";
pub const RP_NAME: &str = "Commonty";

pub struct Unlocked {
    pub credential: Vec<u8>,
    pub secret: Zeroizing<[u8; 32]>,
}

pub trait Authenticator: Send + Sync {
    /// "securityKey" or "nativePasskey" (the window's names)
    fn way(&self) -> &'static str;
    /// a key is plugged in / the platform offers passkeys now
    fn available(&self) -> bool;
    /// make a discoverable credential for this account with PRF / hmac-secret,
    /// then evaluate it once with `salt`: the credential id and its output.
    /// `user` = account key bytes, `name` = username
    fn enroll(
        &self,
        user: &[u8],
        name: &str,
        salt: &[u8; 32],
        pin: Option<&str>,
    ) -> Result<Unlocked, String>;
    /// evaluate any discoverable credential for RP_ID with `salt`
    fn unlock(&self, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String>;
}

/// The salt a key's hmac-secret is given for the PRF input `salt` (WebAuthn
/// Level 3, prf extension); webauthn.dll and Android do this themselves
pub fn prf_salt(salt: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"WebAuthn PRF\0");
    h.update(salt);
    h.finalize().into()
}

pub(crate) fn challenge() -> Result<[u8; 32], String> {
    let mut c = [0u8; 32];
    getrandom::getrandom(&mut c).map_err(|e| format!("no randomness: {e}"))?;
    Ok(c)
}

/// A security key: any desktop system
pub fn security_key() -> Option<Box<dyn Authenticator>> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        Some(Box::new(hid::Hid))
    }
    #[cfg(windows)]
    {
        Some(Box::new(windows::WebAuthn::security_key()))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        None
    }
}

/// A passkey the system runs itself: Windows and Android only
pub fn native_passkey() -> Option<Box<dyn Authenticator>> {
    #[cfg(windows)]
    {
        Some(Box::new(windows::WebAuthn::passkey()))
    }
    #[cfg(target_os = "android")]
    {
        Some(Box::new(android::CredentialManager))
    }
    #[cfg(not(any(windows, target_os = "android")))]
    {
        None
    }
}

/// An authenticator in memory, for tests: its output is HMAC-SHA-256 of a
/// secret of its own over the PRF salt, as a key's hmac-secret is
pub struct Fake {
    way: &'static str,
    secret: [u8; 32],
    state: std::sync::Mutex<FakeState>,
}

#[derive(Default)]
struct FakeState {
    credentials: Vec<(Vec<u8>, Vec<u8>)>,
    plugged: bool,
    pin: Option<String>,
}

impl Fake {
    pub fn new(way: &'static str, secret: [u8; 32]) -> Fake {
        Fake {
            way,
            secret,
            state: std::sync::Mutex::new(FakeState {
                plugged: true,
                ..FakeState::default()
            }),
        }
    }

    pub fn with_pin(self, pin: &str) -> Fake {
        self.lock().pin = Some(pin.to_string());
        self
    }

    pub fn unplug(&self) {
        self.lock().plugged = false;
    }

    pub fn plug(&self) {
        self.lock().plugged = true;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn output(&self, credential: &[u8], salt: &[u8; 32]) -> Zeroizing<[u8; 32]> {
        use hmac::{Hmac, Mac};
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&self.secret).expect("any key length");
        m.update(credential);
        m.update(&prf_salt(salt));
        Zeroizing::new(m.finalize().into_bytes().into())
    }

    fn ready(&self, pin: Option<&str>) -> Result<(), String> {
        let s = self.lock();
        if !s.plugged {
            return Err("no security key: plug one in".into());
        }
        if s.pin.is_some() && s.pin.as_deref() != pin {
            return Err("the key's PIN is wrong".into());
        }
        Ok(())
    }
}

impl Authenticator for Fake {
    fn way(&self) -> &'static str {
        self.way
    }

    fn available(&self) -> bool {
        self.lock().plugged
    }

    fn enroll(
        &self,
        user: &[u8],
        _name: &str,
        salt: &[u8; 32],
        pin: Option<&str>,
    ) -> Result<Unlocked, String> {
        self.ready(pin)?;
        let credential = challenge()?.to_vec();
        let mut s = self.lock();
        // one discoverable credential per account on a key, as a real key keeps it
        s.credentials.retain(|(_, u)| u != user);
        s.credentials.push((credential.clone(), user.to_vec()));
        drop(s);
        let secret = self.output(&credential, salt);
        Ok(Unlocked { credential, secret })
    }

    fn unlock(&self, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        self.ready(pin)?;
        let credential = match self.lock().credentials.last() {
            Some((c, _)) => c.clone(),
            None => return Err("this key holds no Commonty sign-in".into()),
        };
        let secret = self.output(&credential, salt);
        Ok(Unlocked { credential, secret })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fake_key_gives_the_same_secret_for_the_same_salt_only() {
        let k = Fake::new("securityKey", [7; 32]);
        assert!(k.unlock(&[1; 32], None).is_err(), "nothing enrolled");
        let e = k.enroll(b"account", "ann", &[1; 32], None).unwrap();
        let u = k.unlock(&[1; 32], None).unwrap();
        assert_eq!(e.credential, u.credential);
        assert_eq!(*e.secret, *u.secret);
        assert_ne!(*k.unlock(&[2; 32], None).unwrap().secret, *e.secret);
        // another key, the same salt: another secret
        let other = Fake::new("securityKey", [8; 32]);
        other.enroll(b"account", "ann", &[1; 32], None).unwrap();
        assert_ne!(*other.unlock(&[1; 32], None).unwrap().secret, *e.secret);
        k.unplug();
        assert!(!k.available());
        assert!(k.unlock(&[1; 32], None).is_err());
    }

    #[test]
    fn a_fake_key_wants_its_pin() {
        let k = Fake::new("securityKey", [7; 32]).with_pin("1234");
        assert!(k.enroll(b"a", "ann", &[1; 32], None).is_err());
        assert!(k.enroll(b"a", "ann", &[1; 32], Some("0000")).is_err());
        k.enroll(b"a", "ann", &[1; 32], Some("1234")).unwrap();
    }

    #[test]
    fn the_prf_salt_is_webauthns() {
        // SHA-256("WebAuthn PRF" || 0x00 || salt), so every platform agrees
        let mut h = Sha256::new();
        h.update(b"WebAuthn PRF");
        h.update([0u8]);
        h.update([9u8; 32]);
        let want: [u8; 32] = h.finalize().into();
        assert_eq!(prf_salt(&[9; 32]), want);
    }

    #[test]
    fn the_platform_offers_what_the_design_says() {
        let sk = security_key();
        let pk = native_passkey();
        if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
            assert_eq!(sk.map(|a| a.way()), Some("securityKey"));
        }
        if cfg!(any(windows, target_os = "android")) {
            assert_eq!(pk.map(|a| a.way()), Some("nativePasskey"));
        } else {
            assert!(pk.is_none());
        }
    }

    // a real key, plugged in: `cargo test -p commonty-app-authn -- --ignored`
    // (COMMONTY_KEY_PIN for a key with a PIN); touch it when it blinks
    #[test]
    #[ignore]
    fn a_real_security_key_enrolls_and_unlocks() {
        let k = security_key().expect("a desktop system");
        assert!(k.available(), "plug a key in");
        let pin = std::env::var("COMMONTY_KEY_PIN").ok();
        let salt = [5u8; 32];
        let e = k.enroll(b"commonty-test-account", "test", &salt, pin.as_deref()).unwrap();
        let u = k.unlock(&salt, pin.as_deref()).unwrap();
        assert_eq!(*e.secret, *u.secret);
    }
}
