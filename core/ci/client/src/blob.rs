//! Bounded-memory encrypted transport for Git bundles, logs and artifacts.
//! Fixed-size authenticated chunks plus an authenticated end record prevent
//! reordering, splicing and silent truncation. There is no total artifact cap.
//! Consumers publish the temporary output only after `open` returns success.
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use std::io::{Read, Write};
use zeroize::Zeroizing;

const CHUNK: usize = 1024 * 1024;
const MAGIC: &[u8; 8] = b"CMTYCI01";

fn crypt_context(
    job: &[u8; 32],
    prefix: &[u8; 16],
    counter: u64,
    length: u32,
) -> ([u8; 24], Vec<u8>) {
    let mut nonce = [0; 24];
    nonce[..16].copy_from_slice(prefix);
    nonce[16..].copy_from_slice(&counter.to_le_bytes());
    let mut aad = b"commonty/ci/blob/v1\0".to_vec();
    aad.extend_from_slice(job);
    aad.extend_from_slice(&counter.to_le_bytes());
    aad.extend_from_slice(&length.to_le_bytes());
    (nonce, aad)
}

pub fn seal(
    mut input: impl Read,
    mut output: impl Write,
    key: &[u8; 32],
    job: &[u8; 32],
) -> Result<(), String> {
    let mut prefix = [0; 16];
    getrandom::getrandom(&mut prefix).map_err(|e| e.to_string())?;
    output
        .write_all(MAGIC)
        .and_then(|_| output.write_all(&prefix))
        .map_err(|e| e.to_string())?;
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut buffer = Zeroizing::new(vec![0; CHUNK]);
    let mut counter = 0u64;
    loop {
        let mut length = 0;
        while length < CHUNK {
            match input.read(&mut buffer[length..]) {
                Ok(0) => break,
                Ok(n) => length += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
        let (nonce, aad) = crypt_context(job, &prefix, counter, length as u32);
        let sealed = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &buffer[..length],
                    aad: &aad,
                },
            )
            .map_err(|_| "blob encryption failed".to_string())?;
        output
            .write_all(&(length as u32).to_le_bytes())
            .and_then(|_| output.write_all(&sealed))
            .map_err(|e| e.to_string())?;
        if length == 0 {
            return Ok(());
        }
        counter = counter.checked_add(1).ok_or("blob nonce space exhausted")?;
    }
}

pub fn open(
    mut input: impl Read,
    mut output: impl Write,
    key: &[u8; 32],
    job: &[u8; 32],
) -> Result<(), String> {
    let mut header = [0; 24];
    input.read_exact(&mut header).map_err(|e| e.to_string())?;
    if &header[..8] != MAGIC {
        return Err("invalid encrypted CI blob".into());
    }
    let mut prefix = [0; 16];
    prefix.copy_from_slice(&header[8..]);
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut counter = 0u64;
    loop {
        let mut bytes = [0; 4];
        input
            .read_exact(&mut bytes)
            .map_err(|_| "truncated CI blob".to_string())?;
        let length = u32::from_le_bytes(bytes);
        if length as usize > CHUNK {
            return Err("oversized CI blob chunk".into());
        }
        let mut sealed = vec![0; length as usize + 16];
        input
            .read_exact(&mut sealed)
            .map_err(|_| "truncated CI blob".to_string())?;
        let (nonce, aad) = crypt_context(job, &prefix, counter, length);
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    XNonce::from_slice(&nonce),
                    Payload {
                        msg: &sealed,
                        aad: &aad,
                    },
                )
                .map_err(|_| "CI blob authentication failed".to_string())?,
        );
        if length == 0 {
            let mut trailing = [0];
            if input.read(&mut trailing).map_err(|e| e.to_string())? != 0 {
                return Err("trailing CI blob data".into());
            }
            return Ok(());
        }
        output.write_all(&plaintext).map_err(|e| e.to_string())?;
        counter = counter.checked_add(1).ok_or("blob nonce space exhausted")?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiple_chunks_empty_and_full_chunks_round_trip() {
        for size in [0, 1, CHUNK, CHUNK + 17] {
            let plain = vec![19; size];
            let mut encrypted = Vec::new();
            let mut opened = Vec::new();
            seal(&plain[..], &mut encrypted, &[8; 32], &[9; 32]).unwrap();
            open(&encrypted[..], &mut opened, &[8; 32], &[9; 32]).unwrap();
            assert_eq!(plain, opened);
        }
    }
    #[test]
    fn truncated_reordered_and_cross_job_blobs_are_not_accepted() {
        let plain = vec![3; CHUNK + 1];
        let mut encrypted = Vec::new();
        seal(&plain[..], &mut encrypted, &[8; 32], &[9; 32]).unwrap();
        assert!(open(
            &encrypted[..encrypted.len() - 20],
            std::io::sink(),
            &[8; 32],
            &[9; 32]
        )
        .is_err());
        assert!(open(&encrypted[..], std::io::sink(), &[8; 32], &[10; 32]).is_err());
        let mut tampered = encrypted.clone();
        tampered[30] ^= 1;
        assert!(open(&tampered[..], std::io::sink(), &[8; 32], &[9; 32]).is_err());
        let first_end = 24 + 4 + CHUNK + 16;
        let second_end = first_end + 4 + 1 + 16;
        let mut reordered = encrypted[..24].to_vec();
        reordered.extend_from_slice(&encrypted[first_end..second_end]);
        reordered.extend_from_slice(&encrypted[24..first_end]);
        reordered.extend_from_slice(&encrypted[second_end..]);
        assert!(open(&reordered[..], std::io::sink(), &[8; 32], &[9; 32]).is_err());
    }
}
