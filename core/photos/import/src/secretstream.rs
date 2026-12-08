//! libsodium's crypto_secretstream_xchacha20poly1305, the pulling side:
//! Ente seals each file's details in it. Written from libsodium's
//! secretstream.c; checked against PyNaCl's output.
use chacha20::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
use chacha20::{hchacha, ChaCha20};
use poly1305::universal_hash::KeyInit;
use poly1305::Poly1305;
use zeroize::Zeroizing;

pub const HEADER: usize = 24;
pub const ABYTES: usize = 17;
pub const TAG_FINAL: u8 = 3;
const TAG_REKEY: u8 = 2;

pub struct Pull {
    k: Zeroizing<[u8; 32]>,
    // counter (4 bytes, little-endian) then the stream's 8-byte nonce
    nonce: [u8; 12],
}

impl Pull {
    pub fn new(key: &[u8; 32], header: &[u8]) -> Result<Pull, String> {
        let header: &[u8; HEADER] = header.try_into().map_err(|_| "a stream header is 24 bytes")?;
        let k = hchacha::<chacha20::cipher::consts::U10>(key.into(), header[..16].into());
        let mut nonce = [0u8; 12];
        nonce[0] = 1;
        nonce[4..].copy_from_slice(&header[16..]);
        Ok(Pull { k: Zeroizing::new(k.into()), nonce })
    }

    fn cipher(&self, block: u32) -> ChaCha20 {
        let mut c = ChaCha20::new((&*self.k).into(), (&self.nonce).into());
        c.seek(u64::from(block) * 64);
        c
    }

    /// One message and its tag, or an error for anything altered.
    pub fn pull(&mut self, sealed: &[u8], ad: &[u8]) -> Result<(Vec<u8>, u8), String> {
        if sealed.len() < ABYTES { return Err("a sealed message too short".into()); }
        let mlen = sealed.len() - ABYTES;
        let mut poly_key = [0u8; 64];
        self.cipher(0).apply_keystream(&mut poly_key);
        let mut block = [0u8; 64];
        block[0] = sealed[0];
        self.cipher(1).apply_keystream(&mut block);
        let tag = block[0];
        block[0] = sealed[0];
        let c = &sealed[1..1 + mlen];
        let pad = |n: usize| vec![0u8; (16 - n % 16) % 16];
        let mut mac_in = Vec::with_capacity(ad.len() + 64 + mlen + 48);
        mac_in.extend_from_slice(ad);
        mac_in.extend(pad(ad.len()));
        mac_in.extend_from_slice(&block);
        mac_in.extend_from_slice(c);
        // libsodium pads by (16 - 64 + mlen) & 15, which is mlen & 15
        mac_in.extend(vec![0u8; mlen & 15]);
        mac_in.extend_from_slice(&(ad.len() as u64).to_le_bytes());
        mac_in.extend_from_slice(&((64 + mlen) as u64).to_le_bytes());
        let mac = Poly1305::new(poly_key[..32].into()).compute_unpadded(&mac_in);
        let stored = &sealed[1 + mlen..];
        let mut diff = 0u8;
        for (a, b) in mac.iter().zip(stored) { diff |= a ^ b; }
        if diff != 0 { return Err("a sealed message was altered".into()); }
        let mut m = c.to_vec();
        self.cipher(2).apply_keystream(&mut m);
        for (n, x) in self.nonce[4..].iter_mut().zip(mac.iter()) { *n ^= x; }
        let counter = u32::from_le_bytes(self.nonce[..4].try_into().map_err(|_| "counter")?).wrapping_add(1);
        self.nonce[..4].copy_from_slice(&counter.to_le_bytes());
        if tag & TAG_REKEY != 0 || counter == 0 { self.rekey(); }
        Ok((m, tag))
    }

    fn rekey(&mut self) {
        let mut buf = [0u8; 40];
        buf[..32].copy_from_slice(&*self.k);
        buf[32..].copy_from_slice(&self.nonce[4..]);
        self.cipher(0).apply_keystream(&mut buf);
        self.k.copy_from_slice(&buf[..32]);
        self.nonce[4..].copy_from_slice(&buf[32..]);
        self.nonce[..4].copy_from_slice(&1u32.to_le_bytes());
    }
}

/// A whole message sealed in one piece, as Ente seals details.
pub fn open_one(key: &[u8; 32], header: &[u8], sealed: &[u8]) -> Result<Vec<u8>, String> {
    Pull::new(key, header)?.pull(sealed, &[]).map(|(m, _)| m)
}

#[cfg(test)]
mod tests {
    use super::*;

    // made with PyNaCl (libsodium): two messages, the second the final one
    const HEADER_HEX: &str = "baa4925b64e6f5d142f4ef7922a3e67c78e95d82883abc64";
    const C1: &str = "1af8ec37febbf734a0183ea0135385e50c04aa310cb72710d3d53d413c78245caeba014e09fc7d6eb562d8f459c9e5dd5d91774bee3c2dbabcf6ad83324357b2919bcb08a447";
    const C2: &str = "9222c7a10c521af769fb765810e0cf139fb3b34eb0db77f122d95a76309f7df7011ea93e729c17a7d7cf5a446c79a56c72eb9f0caadde9fac665923c68cef366652f1735828d521566cdded2cf2e82873f9ef743846666bacabbedd913d0f8dfd4844f0956bc99c3769b598ea593e83e8695ae0b5ed9277403231d675466e63e63b135711cb74302c2969991a3ae7032435192073383e62c78f02ac7e34683ee7e4454b7b4c44670dc5f2f5a3f41713c5bb3d27fce5ef32c024f84fe15658396dd045274ef342f0e6b1470d090f35d3e95f27cad96ca9ee604";

    fn key() -> [u8; 32] { std::array::from_fn(|i| i as u8) }

    #[test]
    fn opens_what_libsodium_sealed() {
        let mut p = Pull::new(&key(), &hex::decode(HEADER_HEX).unwrap()).unwrap();
        let (m, tag) = p.pull(&hex::decode(C1).unwrap(), &[]).unwrap();
        assert_eq!((m.as_slice(), tag), (&br#"{"title":"IMG_1.JPG","creationTime":1665117712000000}"#[..], 0));
        let (m, tag) = p.pull(&hex::decode(C2).unwrap(), &[]).unwrap();
        assert_eq!((m, tag), ((0..200u8).collect::<Vec<_>>(), TAG_FINAL));
    }

    #[test]
    fn anything_altered_or_out_of_order_is_refused() {
        let h = hex::decode(HEADER_HEX).unwrap();
        let mut bad = hex::decode(C1).unwrap();
        bad[10] ^= 1;
        assert!(Pull::new(&key(), &h).unwrap().pull(&bad, &[]).is_err());
        // the second message first: its counter does not match
        assert!(Pull::new(&key(), &h).unwrap().pull(&hex::decode(C2).unwrap(), &[]).is_err());
        let mut other = key();
        other[0] ^= 1;
        assert!(Pull::new(&other, &h).unwrap().pull(&hex::decode(C1).unwrap(), &[]).is_err());
        assert!(Pull::new(&key(), &h[..20]).is_err());
        assert!(Pull::new(&key(), &h).unwrap().pull(&[0; 10], &[]).is_err());
    }
}
