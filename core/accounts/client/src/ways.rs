// Ways in that are not devices: what a security key (CTAP2 hmac-secret), a
// passkey (WebAuthn PRF) or a password (OPAQUE's export key) gives back is
// stretched into a 32-byte way secret. The app turns that into a key pair
// (storage's device keys: Ed25519 to sign, X25519 to open the generation
// sealed to it), so each way speaks for the account and opens its files
// alone, as a device does. Nothing of it is ever stored.

use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use commonty_accounts_core::signin::{PASSKEY, PASSWORD, SECURITY_KEY};

// the salt a security key or passkey is asked to mix with its own secret:
// fixed per fleet and kind, so the same key gives the same secret every time
pub fn salt(fleet_owner: &[u8; 32], kind: u8) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(Some(b"commonty-way-salt/v1"), fleet_owner);
    let mut out = [0u8; 32];
    let _ = hk.expand(&[kind], &mut out);
    out
}

fn info(kind: u8) -> &'static [u8] {
    match kind {
        SECURITY_KEY => b"commonty-way/security-key/v1",
        PASSKEY => b"commonty-way/passkey/v1",
        PASSWORD => b"commonty-way/password/v1",
        _ => b"commonty-way/device/v1",
    }
}

pub fn way_secret(kind: u8, unlocked: &[u8]) -> Zeroizing<[u8; 32]> {
    let hk = Hkdf::<Sha256>::new(None, unlocked);
    let mut out = Zeroizing::new([0u8; 32]);
    let _ = hk.expand(info(kind), out.as_mut());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_its_own_secret() {
        let a = way_secret(SECURITY_KEY, &[1; 32]);
        let b = way_secret(PASSKEY, &[1; 32]);
        let c = way_secret(SECURITY_KEY, &[1; 32]);
        assert_ne!(*a, *b);
        assert_eq!(*a, *c);
        assert_ne!(salt(&[0; 32], SECURITY_KEY), salt(&[1; 32], SECURITY_KEY));
    }
}
