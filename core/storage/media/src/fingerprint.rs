//! A photo's fingerprint: a hash of its original bytes keyed with the
//! account's own photos key, so the same photo from two devices or an import
//! is kept once in an account, and a box, or another account, learns nothing
//! from it (photos.md, What is kept).

pub type Fingerprint = [u8; 32];

const CONTEXT: &str = "commonty photos fingerprint v1";

/// The account's fingerprint key, from a secret only its devices hold and
/// that never changes for the account (its first storage generation).
pub fn key(account_secret: &[u8; 32]) -> [u8; 32] {
    blake3::derive_key(CONTEXT, account_secret)
}

pub fn of(key: &[u8; 32], original: &[u8]) -> Fingerprint {
    *blake3::keyed_hash(key, original).as_bytes()
}

/// The same, read in parts: a video need not be held whole.
pub struct Hasher(blake3::Hasher);
impl Hasher {
    pub fn new(key: &[u8; 32]) -> Self { Self(blake3::Hasher::new_keyed(key)) }
    pub fn update(&mut self, bytes: &[u8]) { self.0.update(bytes); }
    pub fn finish(&self) -> Fingerprint { *self.0.finalize().as_bytes() }
}

pub fn text(fp: &Fingerprint) -> String { hex::encode(fp) }

pub fn parse(text: &str) -> Option<Fingerprint> {
    let mut fp = [0; 32];
    (text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .then(|| hex::decode_to_slice(text, &mut fp).ok()).flatten()?;
    Some(fp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_never_share_a_fingerprint_and_parts_match_the_whole() {
        let (a, b) = (key(&[1; 32]), key(&[2; 32]));
        let photo = b"the same photo, in two accounts";
        assert_ne!(of(&a, photo), of(&b, photo));
        assert_eq!(of(&a, photo), of(&a, photo));
        let mut h = Hasher::new(&a);
        h.update(&photo[..7]);
        h.update(&photo[7..]);
        assert_eq!(h.finish(), of(&a, photo));
        assert_eq!(parse(&text(&of(&a, photo))), Some(of(&a, photo)));
        assert_eq!(parse("AB"), None);
        assert_eq!(parse(&"G".repeat(64)), None);
    }
}
