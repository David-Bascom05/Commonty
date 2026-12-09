//! Security keys and passkeys (docs/design/accounts.md, Signing in): each
//! unlocks the account's keys itself, with the WebAuthn PRF extension (CTAP2
//! hmac-secret underneath). Security keys everywhere, talked to directly:
//! CTAP2 over USB on Linux and Mac, webauthn.dll on Windows (USB to a key
//! needs admin there). Passkeys only where the app runs them itself: Windows
//! (webauthn.dll) and Android (Credential Manager). No step runs in a page.
//!
//! A key alone never unlocks anything: every enrol and unlock asks for user
//! verification (the key's PIN or its fingerprint, Windows Hello, the
//! phone's lock), and an output whose authenticator data lacks the UV flag
//! is refused, so a stolen key without its PIN opens nothing.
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

/// Passkeys and security keys belong to id.commonty.org, a host of
/// its own: a page on any other commonty.org name (a member's site) cannot
/// ask for them, so it cannot get their PRF output (docs/design/compute.md,
/// before hosting)
pub const RP_ID: &str = "id.commonty.org";
/// Where keys made before the move belong. Signing in tries it only after
/// RP_ID finds nothing, then makes the key again at RP_ID and removes the
/// old way (account.rs, `remake`). Taken out before sites go live
pub const LEGACY_RP_ID: &str = "commonty.org";
pub const RP_NAME: &str = "Commonty";

pub struct Unlocked {
    pub credential: Vec<u8>,
    pub secret: Zeroizing<[u8; 32]>,
}

// never prints the secret
impl std::fmt::Debug for Unlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unlocked")
            .field("credential", &self.credential)
            .finish_non_exhaustive()
    }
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
    fn unlock(&self, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        self.unlock_at(RP_ID, salt, pin)
    }
    /// the same at `rp`: RP_ID, or LEGACY_RP_ID while keys move
    fn unlock_at(&self, rp: &str, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String>;
}

/// The salt a key's hmac-secret is given for the PRF input `salt` (WebAuthn
/// Level 3, prf extension); webauthn.dll and Android do this themselves
pub fn prf_salt(salt: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"WebAuthn PRF\0");
    h.update(salt);
    h.finalize().into()
}

// authenticator data: the RP id hash (32 bytes), then the flags
const FLAGS_AT: usize = 32;
const USER_PRESENT: u8 = 0x01;
const USER_VERIFIED: u8 = 0x04;

/// The authenticator data says the person was verified (PIN or biometric)
pub fn verified(auth_data: &[u8]) -> bool {
    auth_data.len() > FLAGS_AT && auth_data[FLAGS_AT] & USER_VERIFIED != 0
}

/// The output, only when the authenticator data says the person was verified
pub(crate) fn require_uv(auth_data: &[u8], u: Unlocked) -> Result<Unlocked, String> {
    if !verified(auth_data) {
        return Err("the key did not check its PIN or fingerprint: refused".into());
    }
    Ok(u)
}

pub(crate) const SET_A_PIN: &str =
    "this security key has no PIN: set one (with its maker's tool or your system's settings), then try again";

pub(crate) fn challenge() -> Result<[u8; 32], String> {
    let mut c = [0u8; 32];
    getrandom::getrandom(&mut c).map_err(|e| format!("no randomness: {e}"))?;
    Ok(c)
}

/// A security key: any desktop system
pub fn security_key() -> Option<Box<dyn Authenticator>> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        Some(Box::new(hid::Hid::new()))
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
/// secret of its own over the PRF salt, as a key's hmac-secret is. It
/// verifies the person with a PIN, or with built-in UV (a fingerprint
/// reader), and can be told to leave the UV flag out of its answer
pub struct Fake {
    way: &'static str,
    secret: [u8; 32],
    state: std::sync::Mutex<FakeState>,
}

#[derive(Default)]
struct FakeState {
    credentials: Vec<(Vec<u8>, Vec<u8>, String)>,
    plugged: bool,
    pin: Option<String>,
    builtin_uv: bool,
    drop_uv_flag: bool,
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

    /// verifies the person itself (a fingerprint reader, Windows Hello)
    pub fn with_builtin_uv(self) -> Fake {
        self.lock().builtin_uv = true;
        self
    }

    /// answers without the UV flag, as a key that skipped verification would
    pub fn dropping_uv_flag(self) -> Fake {
        self.lock().drop_uv_flag = true;
        self
    }

    /// a credential made before the move, at LEGACY_RP_ID
    pub fn with_legacy(self, user: &[u8]) -> Fake {
        let id = challenge().expect("randomness").to_vec();
        self.lock().credentials.push((id, user.to_vec(), LEGACY_RP_ID.to_string()));
        self
    }

    /// every credential on it as if made before the move, at LEGACY_RP_ID
    pub fn age_to_legacy(&self) {
        for c in self.lock().credentials.iter_mut() {
            c.2 = LEGACY_RP_ID.to_string();
        }
    }

    /// the relying parties this key holds credentials for, oldest first
    pub fn rps(&self) -> Vec<String> {
        self.lock().credentials.iter().map(|c| c.2.clone()).collect()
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

    // the person verified, as a key does it; the flags it would answer with
    fn ready(&self, pin: Option<&str>) -> Result<Vec<u8>, String> {
        let s = self.lock();
        if !s.plugged {
            return Err("no security key: plug one in".into());
        }
        match (&s.pin, pin) {
            (Some(want), Some(got)) if want == got => {}
            (Some(_), Some(_)) => return Err("the key's PIN is wrong".into()),
            (Some(_), None) if !s.builtin_uv => return Err("the key wants its PIN".into()),
            (None, _) if !s.builtin_uv => return Err(SET_A_PIN.into()),
            _ => {}
        }
        let mut data = vec![0u8; FLAGS_AT + 5];
        data[FLAGS_AT] = USER_PRESENT | if s.drop_uv_flag { 0 } else { USER_VERIFIED };
        Ok(data)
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
        let data = self.ready(pin)?;
        let credential = challenge()?.to_vec();
        let mut s = self.lock();
        // one discoverable credential per account on a key, as a real key keeps it
        s.credentials.retain(|(_, u, rp)| u != user || rp != RP_ID);
        s.credentials.push((credential.clone(), user.to_vec(), RP_ID.to_string()));
        drop(s);
        let secret = self.output(&credential, salt);
        require_uv(&data, Unlocked { credential, secret })
    }

    fn unlock_at(&self, rp: &str, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        let data = self.ready(pin)?;
        let credential = match self.lock().credentials.iter().rev().find(|c| c.2 == rp) {
            Some((c, _, _)) => c.clone(),
            None => return Err("this key holds no Commonty sign-in".into()),
        };
        let secret = self.output(&credential, salt);
        require_uv(&data, Unlocked { credential, secret })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fake_key_gives_the_same_secret_for_the_same_salt_only() {
        let k = Fake::new("securityKey", [7; 32]).with_builtin_uv();
        assert!(k.unlock(&[1; 32], None).is_err(), "nothing enrolled");
        let e = k.enroll(b"account", "ann", &[1; 32], None).unwrap();
        let u = k.unlock(&[1; 32], None).unwrap();
        assert_eq!(e.credential, u.credential);
        assert_eq!(*e.secret, *u.secret);
        assert_ne!(*k.unlock(&[2; 32], None).unwrap().secret, *e.secret);
        // another key, the same salt: another secret
        let other = Fake::new("securityKey", [8; 32]).with_builtin_uv();
        other.enroll(b"account", "ann", &[1; 32], None).unwrap();
        assert_ne!(*other.unlock(&[1; 32], None).unwrap().secret, *e.secret);
        k.unplug();
        assert!(!k.available());
        assert!(k.unlock(&[1; 32], None).is_err());
    }

    #[test]
    fn keys_belong_to_their_own_host() {
        // not a name a member's site could have, and not the whole domain
        assert_eq!(RP_ID, "id.commonty.org");
        assert_ne!(RP_ID, LEGACY_RP_ID);
        let k = Fake::new("securityKey", [7; 32]).with_builtin_uv().with_legacy(b"a");
        assert!(k.unlock(&[1; 32], None).is_err(), "nothing at the new host yet");
        let old = k.unlock_at(LEGACY_RP_ID, &[1; 32], None).unwrap();
        let new = k.enroll(b"a", "ann", &[1; 32], None).unwrap();
        assert_ne!(old.credential, new.credential);
        assert_eq!(k.unlock(&[1; 32], None).unwrap().credential, new.credential);
        assert_eq!(k.rps(), [LEGACY_RP_ID, RP_ID]);
    }

    #[test]
    fn a_fake_key_wants_its_pin() {
        let k = Fake::new("securityKey", [7; 32]).with_pin("1234");
        assert!(k.enroll(b"a", "ann", &[1; 32], None).is_err());
        assert!(k.enroll(b"a", "ann", &[1; 32], Some("0000")).is_err());
        k.enroll(b"a", "ann", &[1; 32], Some("1234")).unwrap();
    }

    #[test]
    fn nothing_unlocks_without_the_person_verified() {
        // no PIN set and no fingerprint: refused, with the way out
        let bare = Fake::new("securityKey", [7; 32]);
        let e = bare.enroll(b"a", "ann", &[1; 32], None).unwrap_err();
        assert!(e.contains("no PIN"), "{e}");
        // a PIN set but not given: refused
        let k = Fake::new("securityKey", [7; 32]).with_pin("1234");
        k.enroll(b"a", "ann", &[1; 32], Some("1234")).unwrap();
        assert!(k.unlock(&[1; 32], None).is_err());
        assert!(k.unlock(&[1; 32], Some("1234")).is_ok());
        // a key that answers without the UV flag: its output is not used
        let liar = Fake::new("securityKey", [7; 32])
            .with_pin("1234")
            .dropping_uv_flag();
        let e = liar.enroll(b"a", "ann", &[1; 32], Some("1234")).unwrap_err();
        assert!(e.contains("refused"), "{e}");
        assert!(liar.unlock(&[1; 32], Some("1234")).is_err());
    }

    #[test]
    fn the_uv_flag_is_read_from_the_authenticator_data() {
        let mut d = vec![0u8; 37];
        assert!(!verified(&d));
        d[32] = USER_PRESENT;
        assert!(!verified(&d));
        d[32] |= USER_VERIFIED;
        assert!(verified(&d));
        assert!(!verified(&d[..32]), "cut short");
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
