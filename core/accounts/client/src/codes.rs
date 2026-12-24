// Codes people type or scan: an invite's code (in the invite email), from
// which the invite's key comes. 128 random bits and a check byte, in
// Crockford base32 groups of five, as storage's join codes. A guest's link
// (docs/design/games.md, Guests) carries a code of the same shape after the
// `#`, which no browser sends anywhere, under a check of its own so a
// member's code is never taken for one.

use ed25519_dalek::SigningKey;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

// Crockford's base32: no I, L, O or U to misread
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const INVITE_KEY: &[u8] = b"commonty-invite-key/v1\0";
const GUEST_KEY: &[u8] = b"commonty-guest-link/v1\0";
const GUEST_CHECK: &[u8] = b"commonty-guest-check/v1\0";
/// where a guest's link points: `https://<domain>/guest#<code>`
pub const GUEST_PATH: &str = "/guest#";

fn check(secret: &[u8; 16]) -> u8 {
    Sha256::digest(secret)[0]
}

fn guest_check(secret: &[u8; 16]) -> u8 {
    let mut h = Sha256::new();
    h.update(GUEST_CHECK);
    h.update(secret);
    h.finalize()[0]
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
    parse_checked(code, check)
}

fn parse_checked(code: &str, check: fn(&[u8; 16]) -> u8) -> Result<Zeroizing<[u8; 16]>, String> {
    let clean = Zeroizing::new(code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>());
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

/// A guest's invite link: the fleet's domain, then the code
pub fn guest_link(domain: &str, secret: &[u8; 16]) -> String {
    let mut b = Zeroizing::new(secret.to_vec());
    b.push(guest_check(secret));
    format!("https://{domain}{GUEST_PATH}{}", grouped(&base32(&b)))
}

/// Whether what was pasted is a guest's link rather than a member's code
pub fn is_guest_link(text: &str) -> bool {
    text.contains(GUEST_PATH)
}

/// The secret of a guest's link, pasted whole or only its code
pub fn parse_guest_link(text: &str) -> Result<Zeroizing<[u8; 16]>, String> {
    let t = text.trim();
    let code = match t.find(GUEST_PATH) {
        Some(i) => &t[i + GUEST_PATH.len()..],
        None => t,
    };
    parse_checked(code, guest_check).map_err(|_| "that is not a whole invite link: copy all of it again".to_string())
}

/// The seed of a guest link's key (commonty_accounts_guests::link_key and
/// prove take it): the names log's guest invite and the guestbook's invite
/// both name its public half, which is also the guest account's key
pub fn guest_seed(secret: &[u8; 16]) -> Zeroizing<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(GUEST_KEY);
    h.update(secret);
    Zeroizing::new(<[u8; 32]>::from(h.finalize()))
}

pub fn guest_key(secret: &[u8; 16]) -> SigningKey {
    SigningKey::from_bytes(&guest_seed(secret))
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

    // links and codes already handed out must go on reading as they did
    #[test]
    fn a_guests_link_and_a_members_code_are_spelled_as_before() {
        let secret = [7u8; 16];
        let link = guest_link("commonty.org", &secret);
        let code = invite_code(&secret);
        assert_eq!(link, "https://commonty.org/guest#0W3GE-1R70W-3GE1R-70W3G-E1R70-WV0");
        assert_eq!(code, "0W3GE-1R70W-3GE1R-70W3G-E1R70-ZBG");
        assert!(!is_guest_link(&code));
        assert!(!is_guest_link("https://commonty.org/join#anything"));
        // five bytes are eight letters, with nothing over
        assert_eq!(base32(&[0xff; 5]), "ZZZZZZZZ");
    }

    #[test]
    fn a_new_secret_is_random_and_a_guests_key_comes_from_it() {
        let (a, b) = (new_secret().unwrap(), new_secret().unwrap());
        assert_ne!(*a, *b);
        assert!(*a != [0; 16] && *a != [1; 16]);
        assert_ne!(*guest_seed(&a), *guest_seed(&b));
    }

    proptest! {
        // whatever is pasted: an answer, never a panic; and only a code's
        // own letters make one
        #[test]
        fn whatever_is_pasted_is_answered(text in ".{0,200}", code in "[0-9a-zA-Z \\-#/:.]{0,60}") {
            for t in [text.clone(), code.clone(), format!("https://commonty.org{GUEST_PATH}{code}"), format!("{text}{GUEST_PATH}{text}")] {
                if let Ok(s) = parse_invite_code(&t) {
                    let plain = |c: &str| unbase32(&c.chars().filter(char::is_ascii_alphanumeric).collect::<String>());
                    prop_assert_eq!(plain(&t), plain(&invite_code(&s)));
                }
                let _ = (parse_guest_link(&t), is_guest_link(&t), unbase32(&t));
            }
        }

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
        fn guest_links_round_trip_and_are_never_a_members_code(secret in any::<[u8; 16]>()) {
            let link = guest_link("commonty.org", &secret);
            prop_assert!(link.starts_with("https://commonty.org/guest#"));
            prop_assert!(is_guest_link(&link));
            prop_assert_eq!(*parse_guest_link(&link).unwrap(), secret);
            let code = &link[link.find('#').unwrap() + 1..];
            prop_assert_eq!(*parse_guest_link(code).unwrap(), secret);
            prop_assert_eq!(*parse_guest_link(&format!("  {}\n", link.to_lowercase())).unwrap(), secret);
            // a member's code and a guest's are told apart by their checks
            let member = invite_code(&secret);
            prop_assert!(parse_guest_link(&member).is_err() || guest_check(&secret) == check(&secret));
            prop_assert!(parse_invite_code(code).is_err() || guest_check(&secret) == check(&secret));
            prop_assert_ne!(guest_key(&secret).verifying_key().to_bytes(), invite_key(&secret).verifying_key().to_bytes());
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
