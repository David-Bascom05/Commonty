use crate::wire::{hex, Key};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey;

// A box's network key is its own only when its TPM key says so: the box
// signs this with the P-256 key it uses with the unlock and alerts services
// (nix/disks/unlock/lib.sh, sign: SHA-256, r and s as they are), and whoever
// knows the TPM key from boxes/<name>.key checks it.
pub fn message(name: &str, key: &Key) -> Vec<u8> {
    format!("commonty storage key v1\0{name}\0{}", hex(key)).into_bytes()
}

// `tpm`: the SPKI, base64 as in boxes/<name>.key (either alphabet);
// `sig`: base64url, as the box writes it
pub fn verify(tpm: &str, name: &str, key: &Key, sig: &str) -> bool {
    let tpm = tpm.trim().replace('-', "+").replace('_', "/");
    let padded = format!("{tpm}{}", "=".repeat((4 - tpm.len() % 4) % 4));
    let Ok(der) = STANDARD.decode(padded) else {
        return false;
    };
    let Ok(public) = VerifyingKey::from_public_key_der(&der) else {
        return false;
    };
    let Ok(raw) = URL_SAFE_NO_PAD.decode(sig.trim().trim_end_matches('=')) else {
        return false;
    };
    let Ok(sig) = Signature::from_slice(&raw) else {
        return false;
    };
    public.verify(&message(name, key), &sig).is_ok()
}

// the TPM key as base64url, for a box's spec
pub fn spki_url(tpm: &str) -> String {
    tpm.trim()
        .replace('+', "-")
        .replace('/', "_")
        .trim_end_matches('=')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::SigningKey;
    use p256::pkcs8::EncodePublicKey;

    #[test]
    fn a_tpm_signature_binds_one_key_to_one_name() {
        let tpm = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let spki = STANDARD.encode(tpm.verifying_key().to_public_key_der().unwrap().as_bytes());
        let key = [3u8; 32];
        let sig: Signature = tpm.sign(&message("a1", &key));
        let sig = URL_SAFE_NO_PAD.encode(sig.to_bytes());
        assert!(verify(&spki, "a1", &key, &sig));
        assert!(verify(&spki_url(&spki), "a1", &key, &sig));
        assert!(!verify(&spki, "a2", &key, &sig));
        assert!(!verify(&spki, "a1", &[4u8; 32], &sig));
        let other = SigningKey::from_slice(&[8u8; 32]).unwrap();
        let other = STANDARD.encode(
            other
                .verifying_key()
                .to_public_key_der()
                .unwrap()
                .as_bytes(),
        );
        assert!(!verify(&other, "a1", &key, &sig));
        assert!(!verify(&spki, "a1", &key, "not base64!"));
    }
}
