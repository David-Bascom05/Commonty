use crate::keys::Key;
use crate::Error;
use chacha20poly1305::aead::AeadInPlace;
use chacha20poly1305::{KeyInit, Tag, XChaCha20Poly1305, XNonce};
use commonty_storage_core::order::Hash;

pub const NONCE: usize = 24;
pub const TAG: usize = 16;
pub const OVERHEAD: usize = NONCE + TAG;

// a chunk's name: BLAKE3 keyed to the owner, so equal chunks share a name and
// a box learns nothing from it
pub fn chunk_id(key: &Key, data: &[u8]) -> Hash {
    *blake3::keyed_hash(key, data).as_bytes()
}

pub fn random_bytes<const N: usize>() -> Result<[u8; N], Error> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
    Ok(b)
}

// XChaCha20-Poly1305 with a random nonce, bound to `aad`: nonce, ciphertext, tag
pub fn seal(key: &Key, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>, Error> {
    let nonce: [u8; NONCE] = random_bytes()?;
    let mut out = Vec::with_capacity(plain.len() + OVERHEAD);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(plain);
    let cipher = XChaCha20Poly1305::new(key.into());
    let tag = cipher
        .encrypt_in_place_detached(XNonce::from_slice(&nonce), aad, &mut out[NONCE..])
        .map_err(|_| Error::Crypto)?;
    out.extend_from_slice(&tag);
    Ok(out)
}

pub fn open(key: &Key, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, Error> {
    if sealed.len() < OVERHEAD {
        return Err(Error::Tampered("sealed data too short"));
    }
    let (nonce, rest) = sealed.split_at(NONCE);
    let (body, tag) = rest.split_at(rest.len() - TAG);
    let mut plain = body.to_vec();
    let cipher = XChaCha20Poly1305::new(key.into());
    cipher
        .decrypt_in_place_detached(
            XNonce::from_slice(nonce),
            aad,
            &mut plain,
            Tag::from_slice(tag),
        )
        .map_err(|_| Error::Tampered("chunk failed authentication"))?;
    Ok(plain)
}

// opens a sealed chunk whose ciphertext already sits in `body`, in place
pub fn open_in_place(
    key: &Key,
    aad: &[u8],
    nonce: &[u8; NONCE],
    body: &mut [u8],
    tag: &[u8; TAG],
) -> Result<(), Error> {
    let cipher = XChaCha20Poly1305::new(key.into());
    cipher
        .decrypt_in_place_detached(XNonce::from_slice(nonce), aad, body, Tag::from_slice(tag))
        .map_err(|_| Error::Tampered("chunk failed authentication"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_chunks_open_only_unchanged() {
        let key = [7u8; 32];
        let sealed = seal(&key, b"id", b"hello").unwrap();
        assert_eq!(open(&key, b"id", &sealed).unwrap(), b"hello");
        assert!(open(&key, b"other id", &sealed).is_err());
        assert!(open(&[8u8; 32], b"id", &sealed).is_err());
        for i in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert!(open(&key, b"id", &bad).is_err());
        }
    }
}
