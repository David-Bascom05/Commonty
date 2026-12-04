use crate::wire::{hex, Key};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey;

// A box's network key is its own only when its TPM key says so: the box
// signs this with the P-256 key it uses with the unlock and alerts services
// (os/base/disks/unlock/lib.sh, sign: SHA-256, r and s as they are), and whoever
// knows the TPM key from fleet/boxes/<name>.key checks it.
// `at`: when the TPM vouched; a newer binding replaces an older one, never
// the other way round (Bindings)
pub fn message(name: &str, key: &Key, at: u64) -> Vec<u8> {
    format!("commonty storage key v2\0{name}\0{}\0{at}", hex(key)).into_bytes()
}

// `tpm`: the SPKI, base64 as in fleet/boxes/<name>.key (either alphabet);
// `sig`: base64url, as the box writes it
pub fn verify(tpm: &str, name: &str, key: &Key, at: u64, sig: &str) -> bool {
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
    // tpm2_sign gives r and s as they are, or in DER (as the unlock service allows)
    let Ok(sig) = Signature::from_slice(&raw).or_else(|_| Signature::from_der(&raw)) else {
        return false;
    };
    // a TPM's s may be the high one of the two equivalent values
    let sig = sig.normalize_s().unwrap_or(sig);
    public.verify(&message(name, key, at), &sig).is_ok()
}

// What an owner's device has taken for each box name: the newest binding's
// time and key, and the keys it replaced. A binding older than the one kept,
// or naming a replaced key, is refused: a copied old binding cannot bring
// back a key that leaked.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Taken {
    pub at: u64,
    pub key: String,
    pub retired: Vec<String>,
}

pub type Bindings = std::collections::BTreeMap<String, Taken>;

pub fn take(kept: &mut Bindings, name: &str, key: &Key, at: u64) -> Result<(), String> {
    let key = hex(key);
    let t = kept.entry(name.to_string()).or_default();
    if t.retired.contains(&key) {
        return Err(format!("{name}: that key was replaced"));
    }
    if t.key == key {
        if at < t.at {
            return Err(format!("{name}: an older binding than the one taken"));
        }
    } else if at <= t.at {
        return Err(format!("{name}: an older binding than the one taken"));
    } else if !t.key.is_empty() {
        let old = std::mem::take(&mut t.key);
        t.retired.push(old);
    }
    t.key = key;
    t.at = at;
    Ok(())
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
        let sig: Signature = tpm.sign(&message("a1", &key, 100));
        let sig = URL_SAFE_NO_PAD.encode(sig.to_bytes());
        assert!(verify(&spki, "a1", &key, 100, &sig));
        assert!(verify(&spki_url(&spki), "a1", &key, 100, &sig));
        assert!(!verify(&spki, "a2", &key, 100, &sig));
        assert!(!verify(&spki, "a1", &[4u8; 32], 100, &sig));
        assert!(!verify(&spki, "a1", &key, 101, &sig));
        // the other s of the same signature, as a TPM may give it
        let low: Signature = tpm.sign(&message("a1", &key, 100));
        let (r, s) = low.split_scalars();
        let high = Signature::from_scalars(r, -*s).unwrap();
        assert!(verify(
            &spki,
            "a1",
            &key,
            100,
            &URL_SAFE_NO_PAD.encode(high.to_bytes())
        ));
        let der = URL_SAFE_NO_PAD.encode(low.to_der().as_bytes());
        assert!(verify(&spki, "a1", &key, 100, &der));
        let other = SigningKey::from_slice(&[8u8; 32]).unwrap();
        let other = STANDARD.encode(
            other
                .verifying_key()
                .to_public_key_der()
                .unwrap()
                .as_bytes(),
        );
        assert!(!verify(&other, "a1", &key, 100, &sig));
        assert!(!verify(&spki, "a1", &key, 100, "not base64!"));
    }

    // made with node's crypto, as the Worker's tests make TPM signatures
    #[test]
    fn a_signature_made_elsewhere_checks() {
        let spki = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2s+pgEI0fOgr8kN6zzyTomKHTVxF36Smx0rhC/VFHsFgHCFPwxjfB9+hqauznRy7RE7o8wB0chtCgYKEQ7gQxQ==";
        let sig = "ydjcshbpXBEYAKfIALQPJiyfoCKcWkLqqj2yhP4CDQtVjY_ws4l3GI1iiH6IYchHf5W6vTb3_pP2h7iC44ELvw";
        let key = crate::wire::unhex32(
            "66cd608b928b88e50e0efeaa33faf1c43cefe07294b0b87e9fe0aba6a3cf7633",
        )
        .unwrap();
        assert!(verify(spki, "b1", &key, 1_796_290_000, sig));
        assert!(verify(&spki_url(spki), "b1", &key, 1_796_290_000, sig));
    }

    #[test]
    fn bindings_only_move_forward() {
        let mut kept = Bindings::new();
        let (k1, k2) = ([1u8; 32], [2u8; 32]);
        take(&mut kept, "a1", &k1, 100).unwrap();
        take(&mut kept, "a1", &k1, 100).unwrap();
        take(&mut kept, "a1", &k1, 150).unwrap();
        assert!(take(&mut kept, "a1", &k1, 120).is_err(), "older, same key");
        assert!(
            take(&mut kept, "a1", &k2, 150).is_err(),
            "a new key must be newer"
        );
        take(&mut kept, "a1", &k2, 200).unwrap();
        // the old binding replayed, and even a newer one for the replaced key
        assert!(take(&mut kept, "a1", &k1, 150).is_err());
        assert!(take(&mut kept, "a1", &k1, 300).is_err());
        assert_eq!(kept["a1"].key, hex(&k2));
    }
}
