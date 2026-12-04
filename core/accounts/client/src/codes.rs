// Codes people type or scan: an invite's code (in the invite email), from
// which the invite's key comes. 128 random bits and a check byte, in
// Crockford base32 groups of five, as storage's join codes.

use ed25519_dalek::SigningKey;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

// Crockford's base32: no I, L, O or U to misread
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const INVITE_KEY: &[u8] = b"commonty-invite-key/v1\0";

fn check(secret: &[u8; 16]) -> u8 {
    Sha256::digest(secret)[0]
}

pub fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &b in bytes {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn unbase32(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in s.chars() {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        let v = ALPHABET.iter().position(|&a| a as char == c)? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

pub fn grouped(s: &str) -> String {
    s.as_bytes()
        .chunks(5)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

pub fn new_secret() -> Result<Zeroizing<[u8; 16]>, String> {
    let mut s = Zeroizing::new([0u8; 16]);
    getrandom::getrandom(s.as_mut()).map_err(|e| format!("no randomness: {e}"))?;
    Ok(s)
}

pub fn invite_code(secret: &[u8; 16]) -> String {
    let mut b = secret.to_vec();
    b.push(check(secret));
    grouped(&base32(&b))
}

pub fn parse_invite_code(code: &str) -> Result<Zeroizing<[u8; 16]>, String> {
    let clean: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let bytes = Zeroizing::new(unbase32(&clean).ok_or("that code has a letter it cannot have")?);
    if bytes.len() != 17 {
        return Err("that code is the wrong length: type all of it".into());
    }
    let mut secret = Zeroizing::new([0u8; 16]);
    secret.copy_from_slice(&bytes[..16]);
    if check(&secret) != bytes[16] {
        return Err("that code has a typo".into());
    }
    Ok(secret)
}

// the invite's key: the names log invites its public half, and whoever has
// the code signs the hold and the claim with it
pub fn invite_key(secret: &[u8; 16]) -> SigningKey {
    let mut h = Sha256::new();
    h.update(INVITE_KEY);
    h.update(secret);
    let seed = Zeroizing::new(<[u8; 32]>::from(h.finalize()));
    SigningKey::from_bytes(&seed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        // the users Worker reads a code the same way (it checks an invite
        // email's code is that invite's)
        #[test]
        fn the_worker_derives_the_same_invite_key(secret in any::<[u8; 16]>()) {
            use ed25519_dalek::SigningKey;
            let code = invite_code(&secret);
            let k: SigningKey = invite_key(&secret);
            prop_assert_eq!(
                commonty_accounts_worker::wire::invite_code_key(&code),
                Some(k.verifying_key().to_bytes())
            );
        }

        #[test]
        fn codes_round_trip_and_catch_typos(secret in any::<[u8; 16]>(), at in 0usize..27, to in 0usize..32) {
            let code = invite_code(&secret);
            prop_assert_eq!(code.chars().filter(|c| *c != '-').count(), 28);
            prop_assert_eq!(*parse_invite_code(&code).unwrap(), secret);
            prop_assert_eq!(*parse_invite_code(&code.to_lowercase()).unwrap(), secret);
            let mut chars: Vec<char> = code.chars().filter(|c| *c != '-').collect();
            let new = ALPHABET[to] as char;
            if chars[at] != new {
                chars[at] = new;
                let typo: String = chars.into_iter().collect();
                // a single changed letter is caught nearly always (one check byte)
                if let Ok(s) = parse_invite_code(&typo) {
                    prop_assert!(*s != secret);
                }
            }
        }
    }
}
