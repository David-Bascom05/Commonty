//! A key's two strings. The id is public (it names the key in requests and in
//! the list); the secret is shown once, when the key is made. Both start with
//! a fixed prefix and end in a checksum-bearing form, so a scanner finds a
//! leaked secret (.gitleaks.toml, commonty-limited-key) and tells it from
//! noise without asking anyone.

use sha2::{Digest, Sha256};

pub const ID_PREFIX: &str = "CMTY";
pub const SECRET_PREFIX: &str = "cmty_sk_";
const ID_BODY: usize = 16;
const SECRET_BODY: usize = 40;
const CHECK: usize = 6;

const UPPER: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const MIXED: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

fn random(alphabet: &[u8], n: usize) -> Result<String, getrandom::Error> {
    let mut out = String::with_capacity(n);
    // only bytes below the largest whole multiple of the alphabet: no bias
    let limit = 256 - 256 % alphabet.len();
    let mut bytes = [0u8; 64];
    while out.len() < n {
        getrandom::getrandom(&mut bytes)?;
        for b in bytes {
            if (b as usize) < limit && out.len() < n {
                out.push(alphabet[b as usize % alphabet.len()] as char);
            }
        }
    }
    Ok(out)
}

fn checksum(body: &str) -> String {
    let h = Sha256::digest(body.as_bytes());
    h.iter().take(CHECK).map(|b| MIXED[*b as usize % MIXED.len()] as char).collect()
}

pub fn new_id() -> Result<String, getrandom::Error> {
    Ok(format!("{ID_PREFIX}{}", random(UPPER, ID_BODY)?))
}

pub fn new_secret() -> Result<String, getrandom::Error> {
    let body = random(MIXED, SECRET_BODY)?;
    let check = checksum(&body);
    Ok(format!("{SECRET_PREFIX}{body}{check}"))
}

pub fn id_ok(s: &str) -> bool {
    s.strip_prefix(ID_PREFIX)
        .is_some_and(|b| b.len() == ID_BODY && b.bytes().all(|c| UPPER.contains(&c)))
}

/// Whether `s` is a secret as they are made (a mistyped or cut one is not).
pub fn secret_ok(s: &str) -> bool {
    s.strip_prefix(SECRET_PREFIX).is_some_and(|rest| {
        rest.len() == SECRET_BODY + CHECK
            && rest.bytes().all(|c| c.is_ascii_alphanumeric())
            && checksum(&rest[..SECRET_BODY]) == rest[SECRET_BODY..]
    })
}
