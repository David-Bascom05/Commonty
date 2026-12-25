//! Secrets longer than the secure hardware takes (a TPM seals 128 bytes): a
//! key of their own is what the hardware seals, the secret is sealed under
//! that key in the same file, so both are written whole or not at all
use crate::{random, Error, Result, Secret};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

const MAGIC: &[u8; 4] = b"CKL1";
const NONCE: usize = 24;
/// What every hardware store seals by itself
pub const MOST: usize = 128;

fn aad(name: &str) -> Vec<u8> {
    format!("org.commonty.app\0long\0{name}").into_bytes()
}

/// The file's bytes for `secret`; `hardware` seals at most MOST bytes
pub fn seal(name: &str, secret: &[u8], hardware: impl FnOnce(&[u8]) -> Result<Vec<u8>>) -> Result<Vec<u8>> {
    if secret.len() <= MOST {
        return hardware(secret);
    }
    let key = Zeroizing::new(random::<32>()?);
    let nonce: [u8; NONCE] = random()?;
    let sealed = XChaCha20Poly1305::new(key.as_slice().into())
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: secret, aad: &aad(name) })
        .map_err(|_| Error::Failed("sealing failed".into()))?;
    let small = hardware(key.as_slice())?;
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&(small.len() as u32).to_le_bytes());
    out.extend_from_slice(&small);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

fn parts(bytes: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let rest = bytes.strip_prefix(MAGIC)?;
    let n = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
    let small = rest.get(4..4usize.checked_add(n)?)?;
    let sealed = rest.get(4 + n + NONCE..)?;
    (sealed.len() > MOST).then_some((small, &rest[4 + n..4 + n + NONCE], sealed))
}

/// The secret in a file `seal` made, of either kind
pub fn open(name: &str, bytes: &[u8], hardware: impl FnOnce(&[u8]) -> Result<Secret>) -> Result<Secret> {
    let Some((small, nonce, sealed)) = parts(bytes) else {
        return hardware(bytes);
    };
    let key = hardware(small)?;
    let damaged = || Error::Failed(format!("{name}: the kept key file is damaged"));
    let key: &[u8; 32] = key.as_slice().try_into().map_err(|_| damaged())?;
    XChaCha20Poly1305::new(key.into())
        .decrypt(XNonce::from_slice(nonce), Payload { msg: sealed, aad: &aad(name) })
        .map(Zeroizing::new)
        .map_err(|_| damaged())
}

#[cfg(test)]
mod tests {
    use super::*;

    // hardware that takes no more than a TPM does
    fn hw(b: &[u8]) -> Result<Vec<u8>> {
        if b.len() > MOST { return Err(Error::Failed("wrong size".into())); }
        Ok(b.iter().map(|x| x ^ 0x5a).collect())
    }
    fn unhw(b: &[u8]) -> Result<Secret> {
        hw(b).map(Zeroizing::new)
    }

    #[test]
    fn every_length_comes_back() {
        for n in [0, 1, 32, 127, 128, 129, 1500, 100_000] {
            let secret: Vec<u8> = (0..n).map(|i| (i * 7) as u8).collect();
            let file = seal("passwords", &secret, hw).unwrap();
            assert_eq!(open("passwords", &file, unhw).unwrap().as_slice(), secret, "{n} bytes");
        }
    }

    #[test]
    fn a_damaged_or_renamed_file_never_opens() {
        let secret = [7u8; 1500];
        let file = seal("passwords", &secret, hw).unwrap();
        assert!(!file.windows(32).any(|w| w == [7u8; 32]));
        assert!(open("other", &file, unhw).is_err());
        for i in 0..file.len() {
            let mut f = file.clone();
            f[i] ^= 1;
            assert!(open("passwords", &f, unhw).map_or(true, |s| s.as_slice() != secret), "byte {i}");
            assert!(open("passwords", &file[..i], unhw).map_or(true, |s| s.as_slice() != secret), "cut at {i}");
        }
    }

    #[test]
    fn what_the_hardware_refuses_is_said_as_it_is() {
        let file = seal("passwords", &[1u8; 500], hw).unwrap();
        assert_eq!(open("passwords", &file, |_| Err(Error::Refused)).unwrap_err(), Error::Refused);
    }
}
