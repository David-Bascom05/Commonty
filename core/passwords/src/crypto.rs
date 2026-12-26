//! Bitwarden's formats (passwords.md, Keys and unlock): what the Bitwarden
//! apps on this device expect, made and opened here with the device's own
//! keys. EncString type 2 (AES-256-CBC with HMAC-SHA256) for everything
//! symmetric, type 4 (RSA-2048 OAEP with SHA-1) for organisation keys, the
//! binary form for attachments, key stretching, the KDFs of password
//! exports, and Send keys. Only what V1 accounts use: no COSE, no type 0

use aes::cipher::{block_padding::Pkcs7, Block, BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use std::io::Read;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use zeroize::{Zeroize, Zeroizing};

type Enc = cbc::Encryptor<aes::Aes256>;
type Dec = cbc::Decryptor<aes::Aes256>;
type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// not an EncString of a kind we take
    Format(&'static str),
    /// the MAC did not match: altered, or another key
    Mac,
    /// padding or length wrong after a good MAC
    Decrypt,
    Key(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Format(w) => write!(f, "not a Bitwarden encrypted value: {w}"),
            Error::Mac => f.write_str("the value was altered or is under another key"),
            Error::Decrypt => f.write_str("the value does not decrypt"),
            Error::Key(w) => write!(f, "a bad key: {w}"),
        }
    }
}

/// Equal, in time that does not depend on where they differ
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("system randomness");
    b
}

/// An AES-256-CBC-HMAC-SHA256 key: 32 bytes to encrypt, 32 to MAC. Bitwarden
/// writes it as the 64 bytes `enc || mac`
#[derive(Clone, PartialEq, Eq)]
pub struct SymKey {
    pub enc: [u8; 32],
    pub mac: [u8; 32],
}

impl Drop for SymKey {
    fn drop(&mut self) {
        self.enc.zeroize();
        self.mac.zeroize();
    }
}

impl std::fmt::Debug for SymKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SymKey(..)")
    }
}

impl SymKey {
    pub fn new() -> SymKey {
        SymKey { enc: random(), mac: random() }
    }

    pub fn from_bytes(b: &[u8]) -> Result<SymKey, Error> {
        if b.len() != 64 {
            return Err(Error::Key("not 64 bytes"));
        }
        let mut k = SymKey { enc: [0; 32], mac: [0; 32] };
        k.enc.copy_from_slice(&b[..32]);
        k.mac.copy_from_slice(&b[32..]);
        Ok(k)
    }

    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        let mut v = Zeroizing::new(Vec::with_capacity(64));
        v.extend_from_slice(&self.enc);
        v.extend_from_slice(&self.mac);
        v
    }

    /// A 32-byte key (a master key, a KDF's output) stretched as Bitwarden
    /// does: HKDF-Expand with SHA-256, the key as the PRK, "enc" and "mac"
    pub fn stretch(key: &[u8; 32]) -> SymKey {
        let hk = hkdf::Hkdf::<Sha256>::from_prk(key).expect("a 32-byte PRK");
        let mut k = SymKey { enc: [0; 32], mac: [0; 32] };
        hk.expand(b"enc", &mut k.enc).expect("32 bytes");
        hk.expand(b"mac", &mut k.mac).expect("32 bytes");
        k
    }

    /// A key of its own for `what`, derived from this one: HKDF-SHA256 over
    /// the key's 64 bytes, `what` as the info. The same key and `what` give
    /// the same key, so a Bitwarden app and this server agree on it without
    /// either keeping it
    pub fn derive(&self, what: &[u8]) -> SymKey {
        let ikm = self.to_bytes();
        let hk = hkdf::Hkdf::<Sha256>::new(Some(b"commonty-passwords"), &ikm);
        let mut out = Zeroizing::new([0u8; 64]);
        hk.expand(what, out.as_mut()).expect("64 bytes");
        SymKey::from_bytes(out.as_ref()).expect("64 bytes")
    }

    /// A Send's key from the 16-byte secret in its link: HMAC-SHA256 keyed
    /// "bitwarden-send" over the secret, then HKDF-Expand "send" to 64 bytes
    pub fn send(secret: &[u8; 16]) -> SymKey {
        SymKey::shareable(secret, "send", Some("send"))
    }

    /// Bitwarden's shareable key: HMAC-SHA256("bitwarden-" + name, secret)
    /// as the PRK, then HKDF-Expand to 64 bytes
    pub fn shareable(secret: &[u8; 16], name: &str, info: Option<&str>) -> SymKey {
        let mut m = <HmacSha256 as KeyInit>::new_from_slice(format!("bitwarden-{name}").as_bytes()).expect("any key length");
        m.update(secret);
        let prk = Zeroizing::new(m.finalize().into_bytes().to_vec());
        let hk = hkdf::Hkdf::<Sha256>::from_prk(&prk).expect("a 32-byte PRK");
        let mut out = Zeroizing::new([0u8; 64]);
        hk.expand(info.unwrap_or("").as_bytes(), out.as_mut()).expect("64 bytes");
        SymKey::from_bytes(out.as_ref()).expect("64 bytes")
    }

    fn mac_of(&self, iv: &[u8], ct: &[u8]) -> [u8; 32] {
        let mut m = <HmacSha256 as KeyInit>::new_from_slice(&self.mac).expect("any key length");
        m.update(iv);
        m.update(ct);
        m.finalize().into_bytes().into()
    }

    pub fn encrypt(&self, plain: &[u8]) -> EncString {
        self.encrypt_with_iv(plain, random())
    }

    fn encrypt_with_iv(&self, plain: &[u8], iv: [u8; 16]) -> EncString {
        let ct = Enc::new(&self.enc.into(), &iv.into()).encrypt_padded_vec::<Pkcs7>(plain);
        let mac = self.mac_of(&iv, &ct);
        EncString::AesCbcHmac { iv, ct, mac }
    }

    /// Opens a type 2 value: the MAC first, in constant time
    pub fn decrypt(&self, e: &EncString) -> Result<Zeroizing<Vec<u8>>, Error> {
        let EncString::AesCbcHmac { iv, ct, mac } = e else {
            return Err(Error::Format("not a symmetric value"));
        };
        let mut m = <HmacSha256 as KeyInit>::new_from_slice(&self.mac).expect("any key length");
        m.update(iv);
        m.update(ct);
        m.verify_slice(mac).map_err(|_| Error::Mac)?;
        Dec::new(&self.enc.into(), &(*iv).into()).decrypt_padded_vec::<Pkcs7>(ct).map(Zeroizing::new).map_err(|_| Error::Decrypt)
    }

    /// The MAC a sealed file's binary form carries, over its IV and `ct`, read a piece at a time
    fn mac_over(&self, iv: &[u8; 16], mut ct: impl Read) -> std::io::Result<[u8; 32]> {
        let mut m = <HmacSha256 as KeyInit>::new_from_slice(&self.mac).expect("any key length");
        m.update(iv);
        let mut buf = vec![0u8; PIECE];
        loop {
            let n = ct.read(&mut buf)?;
            if n == 0 {
                return Ok(m.finalize().into_bytes().into());
            }
            m.update(&buf[..n]);
        }
    }

    /// A sealed file (the binary form: 2, IV, MAC, ciphertext, `len` bytes in `file`) checked, never
    /// held: its MAC first, over all of it, in constant time. Then `open_stream` reads its plain bytes
    pub fn verify_sealed(&self, mut file: impl Read, len: u64) -> Result<[u8; 16], Error> {
        if len < 49 + 16 || (len - 49) % 16 != 0 {
            return Err(Error::Format("too short"));
        }
        let mut head = [0u8; 49];
        file.read_exact(&mut head).map_err(|_| Error::Format("too short"))?;
        if head[0] != 2 {
            return Err(Error::Format("a type this server does not take"));
        }
        let iv: [u8; 16] = head[1..17].try_into().expect("16");
        let mac = self.mac_over(&iv, file.take(len - 49)).map_err(|_| Error::Format("unreadable"))?;
        if !same(&mac, &head[17..49]) {
            return Err(Error::Mac);
        }
        Ok(iv)
    }

    /// The plain bytes of the ciphertext in `ct` (`ct_len` bytes, after the 49 of the head), a piece at a
    /// time. Only for a file `verify_sealed` passed: a padding that is wrong ends the reading with an error
    pub fn open_stream<R: Read>(&self, iv: [u8; 16], ct: R, ct_len: u64) -> Opening<R> {
        Opening { dec: Dec::new(&self.enc.into(), &iv.into()), from: ct, left: ct_len, ready: Vec::new(), at: 0, done: false }
    }

    /// A plain file of `plain_len` bytes, sealed as the binary form, read a piece at a time: the head
    /// (with the MAC, which comes first) from one pass over `plain` made by `again`, the ciphertext
    /// from a second. What `plain` yields must be the same both times
    pub fn seal_stream<R: Read>(&self, iv: [u8; 16], plain_len: u64, mut again: impl FnMut() -> std::io::Result<R>) -> std::io::Result<Sealing<R>> {
        let mac = self.mac_over(&iv, Sealing::body(self, iv, again()?, plain_len))?;
        let mut head = Vec::with_capacity(49);
        head.push(2);
        head.extend_from_slice(&iv);
        head.extend_from_slice(&mac);
        Ok(Sealing { head, at: 0, body: Sealing::body(self, iv, again()?, plain_len) })
    }

    pub fn decrypt_str(&self, s: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
        self.decrypt(&s.parse()?)
    }

    /// A text value, as the apps send names and notes
    pub fn decrypt_text(&self, s: &str) -> Result<Zeroizing<String>, Error> {
        let b = self.decrypt_str(s)?;
        String::from_utf8(b.to_vec()).map(Zeroizing::new).map_err(|_| Error::Decrypt)
    }

    pub fn encrypt_text(&self, s: &str) -> String {
        self.encrypt(s.as_bytes()).to_string()
    }

    pub fn encrypt_key(&self, k: &SymKey) -> String {
        self.encrypt(&k.to_bytes()).to_string()
    }

    pub fn decrypt_key(&self, s: &str) -> Result<SymKey, Error> {
        SymKey::from_bytes(&self.decrypt_str(s)?)
    }
}

impl Default for SymKey {
    fn default() -> Self {
        SymKey::new()
    }
}

/// Bitwarden's encrypted values, of the kinds a V1 account uses
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncString {
    /// type 2: `2.<iv>|<ct>|<mac>`
    AesCbcHmac { iv: [u8; 16], ct: Vec<u8>, mac: [u8; 32] },
    /// type 4: `4.<ct>`, RSA-2048 OAEP with SHA-1
    Rsa { ct: Vec<u8> },
}

fn b64(s: &str) -> Result<Vec<u8>, Error> {
    B64.decode(s).map_err(|_| Error::Format("bad base64"))
}

impl std::str::FromStr for EncString {
    type Err = Error;
    fn from_str(s: &str) -> Result<EncString, Error> {
        let (kind, rest) = s.split_once('.').ok_or(Error::Format("no type"))?;
        match kind {
            "2" => {
                let mut p = rest.split('|');
                let (iv, ct, mac) = match (p.next(), p.next(), p.next(), p.next()) {
                    (Some(a), Some(b), Some(c), None) => (b64(a)?, b64(b)?, b64(c)?),
                    _ => return Err(Error::Format("type 2 has three parts")),
                };
                let iv: [u8; 16] = iv.try_into().map_err(|_| Error::Format("an IV is 16 bytes"))?;
                let mac: [u8; 32] = mac.try_into().map_err(|_| Error::Format("a MAC is 32 bytes"))?;
                if ct.is_empty() || ct.len() % 16 != 0 {
                    return Err(Error::Format("ciphertext is whole blocks"));
                }
                Ok(EncString::AesCbcHmac { iv, ct, mac })
            }
            "4" => {
                if rest.contains('|') {
                    return Err(Error::Format("type 4 has one part"));
                }
                Ok(EncString::Rsa { ct: b64(rest)? })
            }
            // type 0 (no MAC) and the others are never taken: a value made
            // without its MAC could be altered unseen
            _ => Err(Error::Format("a type this server does not take")),
        }
    }
}

impl std::fmt::Display for EncString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EncString::AesCbcHmac { iv, ct, mac } => write!(f, "2.{}|{}|{}", B64.encode(iv), B64.encode(ct), B64.encode(mac)),
            EncString::Rsa { ct } => write!(f, "4.{}", B64.encode(ct)),
        }
    }
}

impl EncString {
    /// The binary form attachments and Send files use: type, IV, MAC, ciphertext
    pub fn to_buffer(&self) -> Result<Vec<u8>, Error> {
        match self {
            EncString::AesCbcHmac { iv, ct, mac } => {
                let mut v = Vec::with_capacity(49 + ct.len());
                v.push(2);
                v.extend_from_slice(iv);
                v.extend_from_slice(mac);
                v.extend_from_slice(ct);
                Ok(v)
            }
            EncString::Rsa { .. } => Err(Error::Format("only symmetric values have a binary form")),
        }
    }

    pub fn from_buffer(b: &[u8]) -> Result<EncString, Error> {
        if b.first() != Some(&2) {
            return Err(Error::Format("a type this server does not take"));
        }
        if b.len() < 49 + 16 || (b.len() - 49) % 16 != 0 {
            return Err(Error::Format("too short"));
        }
        Ok(EncString::AesCbcHmac {
            iv: b[1..17].try_into().expect("16"),
            mac: b[17..49].try_into().expect("32"),
            ct: b[49..].to_vec(),
        })
    }
}

/// The device's RSA-2048 pair for a Bitwarden account (organisation keys
/// are sealed to it)
pub struct RsaKey(rsa::PrivateKey);

impl RsaKey {
    pub fn new() -> Result<RsaKey, Error> {
        let mut rng = getrandom_sys::SysRng;
        rsa::PrivateKey::new(&mut rng, 2048).map(RsaKey).map_err(|_| Error::Key("RSA key generation"))
    }

    /// PKCS#8 DER, as Bitwarden seals it under the user key
    pub fn to_pkcs8(&self) -> Zeroizing<Vec<u8>> {
        use rsa::pkcs8::EncodePrivateKey;
        Zeroizing::new(self.0.to_pkcs8_der().expect("encodes").as_bytes().to_vec())
    }

    pub fn from_pkcs8(der: &[u8]) -> Result<RsaKey, Error> {
        use rsa::pkcs8::DecodePrivateKey;
        let k = rsa::PrivateKey::from_pkcs8_der(der).map_err(|_| Error::Key("not a PKCS#8 RSA key"))?;
        Ok(RsaKey(k))
    }

    /// The public key, SubjectPublicKeyInfo DER, as the apps take it
    pub fn public_spki(&self) -> Vec<u8> {
        use rsa::pkcs8::EncodePublicKey;
        self.0.to_public_key().to_public_key_der().expect("encodes").as_bytes().to_vec()
    }

    pub fn decrypt(&self, e: &EncString) -> Result<Zeroizing<Vec<u8>>, Error> {
        let EncString::Rsa { ct } = e else { return Err(Error::Format("not an RSA value")) };
        self.0.decrypt(rsa::Oaep::<sha1::Sha1>::new(), ct).map(Zeroizing::new).map_err(|_| Error::Decrypt)
    }
}

/// Seals bytes to a public key (SubjectPublicKeyInfo DER), type 4
pub fn rsa_encrypt(spki: &[u8], plain: &[u8]) -> Result<EncString, Error> {
    use rsa::pkcs8::DecodePublicKey;
    let k = rsa::PublicKey::from_public_key_der(spki).map_err(|_| Error::Key("not an RSA public key"))?;
    let mut rng = getrandom_sys::SysRng;
    let ct = k.encrypt(&mut rng, rsa::Oaep::<sha1::Sha1>::new(), plain).map_err(|_| Error::Key("too long for the key"))?;
    Ok(EncString::Rsa { ct })
}

/// The KDFs a password-protected export names
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kdf {
    Pbkdf2 { iterations: u32 },
    Argon2id { iterations: u32, memory_mib: u32, parallelism: u32 },
}

/// Least work a file may ask of us before we open it, and most: a hostile
/// file must neither weaken nor stall the device
const PBKDF2_MOST: u32 = 2_000_000;
const ARGON2_MOST_MIB: u32 = 1024;

impl Kdf {
    pub fn check(&self) -> Result<(), Error> {
        match *self {
            Kdf::Pbkdf2 { iterations } if (5_000..=PBKDF2_MOST).contains(&iterations) => Ok(()),
            Kdf::Argon2id { iterations, memory_mib, parallelism }
                if (2..=10).contains(&iterations) && (15..=ARGON2_MOST_MIB).contains(&memory_mib) && (1..=16).contains(&parallelism) =>
            {
                Ok(())
            }
            _ => Err(Error::Key("KDF settings out of range")),
        }
    }

    /// The 32-byte key, as Bitwarden derives it: PBKDF2-HMAC-SHA256, or
    /// Argon2id with the SHA-256 of the salt as its salt
    pub fn derive(&self, secret: &[u8], salt: &[u8]) -> Result<Zeroizing<[u8; 32]>, Error> {
        self.check()?;
        let mut out = Zeroizing::new([0u8; 32]);
        match *self {
            Kdf::Pbkdf2 { iterations } => pbkdf2_sha256(secret, salt, iterations, &mut out),
            Kdf::Argon2id { iterations, memory_mib, parallelism } => {
                use sha2::Digest;
                let salt = Sha256::digest(salt);
                let params = argon2::Params::new(memory_mib * 1024, iterations, parallelism, Some(32)).map_err(|_| Error::Key("Argon2 settings"))?;
                argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
                    .hash_password_into(secret, &salt, out.as_mut())
                    .map_err(|_| Error::Key("Argon2"))?;
            }
        }
        Ok(out)
    }
}

/// PBKDF2 with HMAC-SHA256, one 32-byte block (RFC 8018)
pub fn pbkdf2_sha256(secret: &[u8], salt: &[u8], iterations: u32, out: &mut [u8; 32]) {
    let base = <HmacSha256 as KeyInit>::new_from_slice(secret).expect("any key length");
    let mut m = base.clone();
    m.update(salt);
    m.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = m.finalize().into_bytes().into();
    *out = u;
    for _ in 1..iterations {
        let mut m = base.clone();
        m.update(&u);
        u = m.finalize().into_bytes().into();
        for (o, x) in out.iter_mut().zip(u.iter()) {
            *o ^= x;
        }
    }
    u.zeroize();
}

const PIECE: usize = 64 * 1024;

/// What a sealed file of `plain` bytes comes to: type, IV, MAC and whole blocks, one of them padding
pub fn sealed_len(plain: u64) -> u64 {
    49 + (plain / 16 + 1) * 16
}

/// A sealed file's plain bytes (`SymKey::open_stream`)
pub struct Opening<R> {
    dec: Dec,
    from: R,
    left: u64,
    ready: Vec<u8>,
    at: usize,
    done: bool,
}

impl<R: Read> Read for Opening<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let bad = |m: &'static str| std::io::Error::new(std::io::ErrorKind::InvalidData, m);
        while self.at == self.ready.len() {
            if self.done {
                return Ok(0);
            }
            if self.left == 0 {
                return Err(bad("a sealed file with nothing in it"));
            }
            let n = (self.left as usize).min(PIECE);
            let mut buf = vec![0u8; n];
            self.from.read_exact(&mut buf)?;
            self.left -= n as u64;
            for block in buf.chunks_exact_mut(16) {
                let mut b: Block<Dec> = <[u8; 16]>::try_from(&*block).expect("16").into();
                self.dec.decrypt_block(&mut b);
                block.copy_from_slice(&b);
            }
            if self.left == 0 {
                // the last block carries the padding: PKCS7, n bytes of n
                let pad = *buf.last().expect("a block") as usize;
                if pad == 0 || pad > 16 || buf[buf.len() - pad..].iter().any(|&c| c as usize != pad) {
                    return Err(bad("a padding that is wrong"));
                }
                buf.truncate(buf.len() - pad);
                self.done = true;
            }
            self.ready = buf;
            self.at = 0;
        }
        let n = out.len().min(self.ready.len() - self.at);
        out[..n].copy_from_slice(&self.ready[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// The ciphertext of a plain stream, a piece at a time
pub struct Encrypting<R> {
    enc: Enc,
    from: R,
    plain_left: u64,
    ready: Vec<u8>,
    at: usize,
    done: bool,
}

impl<R: Read> Read for Encrypting<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.at == self.ready.len() {
            if self.done {
                return Ok(0);
            }
            // whole blocks, and at the end the last (maybe empty) one with its padding
            let n = (self.plain_left as usize).min(PIECE);
            let mut buf = vec![0u8; n];
            self.from.read_exact(&mut buf)?;
            self.plain_left -= n as u64;
            if self.plain_left == 0 {
                let pad = 16 - n % 16;
                buf.extend(std::iter::repeat_n(pad as u8, pad));
                self.done = true;
            } else if n % 16 != 0 {
                return Err(std::io::Error::other("a piece that is not whole blocks"));
            }
            for block in buf.chunks_exact_mut(16) {
                let mut b: Block<Enc> = <[u8; 16]>::try_from(&*block).expect("16").into();
                self.enc.encrypt_block(&mut b);
                block.copy_from_slice(&b);
            }
            self.ready = buf;
            self.at = 0;
        }
        let n = out.len().min(self.ready.len() - self.at);
        out[..n].copy_from_slice(&self.ready[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// A plain file sealed (`SymKey::seal_stream`): head, then ciphertext
pub struct Sealing<R> {
    head: Vec<u8>,
    at: usize,
    body: Encrypting<R>,
}

impl<R: Read> Sealing<R> {
    fn body(key: &SymKey, iv: [u8; 16], from: R, plain_len: u64) -> Encrypting<R> {
        Encrypting { enc: Enc::new(&key.enc.into(), &iv.into()), from, plain_left: plain_len, ready: Vec::new(), at: 0, done: false }
    }
}

impl<R: Read> Read for Sealing<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.at < self.head.len() {
            let n = out.len().min(self.head.len() - self.at);
            out[..n].copy_from_slice(&self.head[self.at..self.at + n]);
            self.at += n;
            return Ok(n);
        }
        self.body.read(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Bitwarden's SDK, keys/device_key.rs test_decrypt_user_key: keys from
    // the desktop app. A 64-byte key opens a type 2 RSA private key, which
    // opens a type 4 user key
    const DEVICE_KEY: [u8; 64] = [114,235,60,115,172,156,203,145,195,130,215,250,88,146,215,230,12,109,245,222,54,217,255,211,221,105,230,236,65,52,209,133,76,208,113,254,194,216,156,19,230,62,32,93,87,7,144,156,117,142,250,32,182,118,187,8,247,7,203,201,65,147,206,247];
    const USER_KEY: [u8; 64] = [109,128,172,147,206,123,134,95,16,36,155,113,201,18,186,230,216,212,173,188,74,11,134,131,137,242,105,178,105,126,52,139,248,91,215,21,128,91,226,222,165,67,251,34,83,81,77,147,225,76,13,41,102,45,183,218,106,89,254,208,251,101,130,10];
    const PROTECTED_USER_KEY: &str = "4.f+VbbacRhO2q4MOUSdt1AIjQ2FuLAvg4aDxJMXAh3VxvbmUADj8Ct/R7XEpPUqApmbRS566jS0eRVy8Sk08ogoCdj1IFN9VsIky2i2X1WHK1fUnr3UBmXE3tl2NPBbx56U+h73S2jNTSyet2W18Jg2q7/w8KIhR3J41QrG9aGoOTN93to3hb5W4z6rdrSI0e7GkizbwcIA0NH7Z1JyAhrjPm9+tjRjg060YbEbGaWTAOkZWfgbLjr8bY455DteO2xxG139cOx7EBo66N+YhjsLi0ozkeUyPQkoWBdKMcQllS7jCfB4fDyJA05ALTbk74syKkvqFxqwmQbg+aVn+dcw==";
    const PROTECTED_PRIVATE_KEY: &str = "2.GyQfUYWW6Byy4UV5icFLxg==|EMiU7OTF79N6tfv3+YUs5zJhBAgqv6sa5YCoPl6yAETh7Tfk+JmbeizxXFPj5Q1X/tcVpDZl/3fGcxtnIxg1YtvDFn7j8uPnoApOWhCKmwcvJSIkt+qvX3lELNBwZXozSiy7PbQ0JbCMe2d4MkimR5k8+lE9FB3208yYK7nOJhlrsUCnOekCYEU9/4NCMA8tz8SpITx/MN4JJ1TQ/KjPJYLt+3JNUxK47QlgREWQvyVzCRt7ZGtcgIJ/U1qycAWMpEg9NkuV8j5QRA1S7VBsA6qliJwys5+dmTuIOmOMwdKFZDc4ZvWoRkPp2TSJBu7L8sSAgU6mmDWac8iQ+9Ka/drdfwYLrH8GAZvURk79tSpRrT7+PAFe2QdUtliUIyiqkh8iJVjZube4hRnEsRuX9V9b+UdtAr6zAj7mugO/VAu5T9J38V79V2ohG3NtXysDeKLXpAlkhjllWXeq/wret2fD4WiwqEDj0G2A/PY3F3OziIgp0UKc00AfqrPq8OVK3A+aowwVqdYadgxyoVCKWJ8unJeAXG7MrMQ9tHpzF6COoaEy7Wwoc17qko33zazwLZbfAjB4oc8Ea26jRKnJZP56sVZAjOSQQMziAsA08MRaa/DQhgRea1+Ygba0gMft8Dww8anN2gQBveTZRBWyqXYgN3U0Ity5gNauT8RnFk9faqVFt2Qxnp0JgJ+PsqEt5Hn4avBRZQQ7o8VvPnxYLDKFe3I2m6HFYFWRhOGeDYxexIuaiF2iIAYFVUmnDuWpgnUiL4XJ3KHDsjkPzcV3z4D2Knr/El2VVXve8jhDjETfovmmN28+i2e29PXvKIymTskMFpFCQPc7wBY/Id7pmgb3SujKYNpkAS2sByDoRir0my49DDGfta0dENssJhFd3x+87fZbEj3cMiikg2pBwpTLgmfIUa5cVZU2s8JZ9wu7gaioYzvX+elHa3EHLcnEUoJTtSf9kjb+Nbq4ktMgYAO2wIC96t1LvmqK4Qn2cOdw5QNlRqALhqe5V31kyIcwRMK0AyIoOPhnSqtpYdFiR3LDTvZA8dU0vSsuchCwHNMeRUtKvdzN/tk+oeznyY/mpakUESN501lEKd/QFLtJZsDZTtNlcA8fU3kDtws4ZIMR0O5+PFmgQFSU8OMobf9ClUzy/wHTvYGyDuSwbOoPeS955QKkUKXCNMj33yrPr+ioHQ1BNwLX3VmMF4bNRBY/vr+CG0/EZi0Gwl0kyHGl0yWEtpQuu+/PaROJeOraWy5D1UoZZhY4n0zJZBt1eg3FZ2rhKv4gdUc50nZpeNWE8pIqZ6RQ7qPJuqfF1Z+G73iOSnLYCHDiiFmhD5ivf9IGkTAcWcBsQ/2wcSj9bFJr4DrKfsbQ4CkSWICWVn/W+InKkO6BTsBbYmvte5SvbaN+UOtiUSkHLBCCr8273VNgcB/hgtbUires3noxYZJxoczr+i7vdlEgQnWEKrpo0CifsFxGwYS3Yy2K79iwvDMaLPDf73zLSbuoUl6602F2Mzcjnals67f+gSpaDvWt7Kg9c/ZfGjq8oNxVaXJnX3gSDsO+fhwVAtnDApL+tL8cFfxGerW4KGi9/74woH+C3MMIViBtNnrpEuvxUW97Dg5nd40oGDeyi/q+8HdcxkneyFY=|JYdol19Yi+n1r7M+06EwK5JCi2s/CWqKui2Cy6hEb3k=";

    fn plain_of(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 % 251) as u8).collect()
    }

    // what a file sealed a piece at a time is, byte for byte, what `encrypt` makes of it whole, and
    // opens by pieces to what it was: at every length near a block and a piece
    #[test]
    fn a_file_sealed_and_opened_by_pieces_is_the_file_sealed_whole() {
        let key = SymKey::new();
        for n in [0usize, 1, 15, 16, 17, 31, 32, 1000, PIECE - 1, PIECE, PIECE + 1, 2 * PIECE, 2 * PIECE + 5, 300_007] {
            let plain = plain_of(n);
            let iv = random::<16>();
            let whole = key.encrypt_with_iv(&plain, iv).to_buffer().unwrap();
            assert_eq!(whole.len() as u64, sealed_len(n as u64), "{n}");
            let mut sealing = key.seal_stream(iv, n as u64, || Ok(std::io::Cursor::new(plain.clone()))).unwrap();
            let mut sealed = Vec::new();
            sealing.read_to_end(&mut sealed).unwrap();
            assert_eq!(sealed, whole, "sealed by pieces, {n}");
            // and back, and the checks
            let got_iv = key.verify_sealed(std::io::Cursor::new(&whole), whole.len() as u64).unwrap();
            assert_eq!(got_iv, iv);
            let mut open = key.open_stream(iv, std::io::Cursor::new(&whole[49..]), whole.len() as u64 - 49);
            let mut back = Vec::new();
            open.read_to_end(&mut back).unwrap();
            assert_eq!(back, plain, "opened by pieces, {n}");
        }
    }

    #[test]
    fn a_sealed_file_altered_or_cut_is_refused_before_a_byte_is_used() {
        let key = SymKey::new();
        let sealed = key.encrypt(&plain_of(5000)).to_buffer().unwrap();
        let check = |b: &[u8], k: &SymKey| k.verify_sealed(std::io::Cursor::new(b), b.len() as u64);
        assert!(check(&sealed, &key).is_ok());
        for at in [0usize, 1, 17, 49, 100, sealed.len() - 1] {
            let mut b = sealed.clone();
            b[at] ^= 1;
            assert!(check(&b, &key).is_err(), "a byte changed at {at}");
        }
        assert!(check(&sealed[..sealed.len() - 16], &key).is_err(), "a block cut");
        assert!(check(&sealed[..sealed.len() - 1], &key).is_err(), "a byte cut");
        assert_eq!(check(&sealed, &SymKey::new()), Err(Error::Mac), "another key");
        // a good MAC over a padding that is wrong still ends the reading with an error:
        // the last block opens to sixteen zero bytes, never a padding (a zeroed last
        // block of ciphertext opened to a valid one about once in 256 runs)
        let iv = random::<16>();
        let mut plain = plain_of(32);
        plain.extend([0u8; 16]);
        let ct = Enc::new(&key.enc.into(), &iv.into()).encrypt_padded_vec::<aes::cipher::block_padding::NoPadding>(&plain);
        let mut open = key.open_stream(iv, std::io::Cursor::new(&ct), ct.len() as u64);
        assert!(open.read_to_end(&mut Vec::new()).is_err());
    }

    #[test]
    fn bitwarden_vectors_open() {
        let device = SymKey::from_bytes(&DEVICE_KEY).unwrap();
        let private = RsaKey::from_pkcs8(&device.decrypt_str(PROTECTED_PRIVATE_KEY).unwrap()).unwrap();
        let user = private.decrypt(&PROTECTED_USER_KEY.parse().unwrap()).unwrap();
        assert_eq!(user.as_slice(), &USER_KEY[..]);
        // and back: what we write, they read
        let again: EncString = PROTECTED_PRIVATE_KEY.parse().unwrap();
        assert_eq!(again.to_string(), PROTECTED_PRIVATE_KEY);
        let sealed = rsa_encrypt(&private.public_spki(), &USER_KEY).unwrap();
        assert_eq!(private.decrypt(&sealed).unwrap().as_slice(), &USER_KEY[..]);
    }

    // SDK keys/utils.rs test_stretch_kdf_key
    #[test]
    fn stretch_vector() {
        let key = [31, 79, 104, 226, 150, 71, 177, 90, 194, 80, 172, 209, 17, 129, 132, 81, 138, 167, 69, 167, 254, 149, 2, 27, 39, 197, 64, 42, 22, 195, 86, 75];
        let k = SymKey::stretch(&key);
        assert_eq!(k.enc, [111, 31, 178, 45, 238, 152, 37, 114, 143, 215, 124, 83, 135, 173, 195, 23, 142, 134, 120, 249, 61, 132, 163, 182, 113, 197, 189, 204, 188, 21, 237, 96]);
        assert_eq!(k.mac, [221, 127, 206, 234, 101, 27, 202, 38, 86, 52, 34, 28, 78, 28, 185, 16, 48, 61, 127, 166, 209, 247, 194, 87, 232, 26, 48, 85, 193, 249, 179, 155]);
    }

    // SDK keys/shareable_key.rs test_derive_shareable_key
    #[test]
    fn shareable_vectors() {
        let k = SymKey::shareable(b"&/$%F1a895g67HlX", "test_key", None);
        assert_eq!(B64.encode(k.to_bytes().as_slice()), "4PV6+PcmF2w7YHRatvyMcVQtI7zvCyssv/wFWmzjiH6Iv9altjmDkuBD1aagLVaLezbthbSe+ktR+U6qswxNnQ==");
        let k = SymKey::shareable(b"67t9b5g67$%Dh89n", "test_key", Some("test"));
        assert_eq!(B64.encode(k.to_bytes().as_slice()), "F9jVQmrACGx9VUPjuzfMYDjr726JtL300Y3Yg+VYUnVQtQ1s8oImJ5xtp1KALC9h2nav04++1LDW4iFD+infng==");
    }

    // SDK keys/master_key.rs test_password_hash_*: the master key from the
    // KDF, then its server hash (PBKDF2 of the key over the password, once)
    #[test]
    fn kdf_vectors() {
        let hash = |k: &[u8; 32]| {
            let mut h = [0u8; 32];
            pbkdf2_sha256(k, b"asdfasdf", 1, &mut h);
            B64.encode(h)
        };
        let k = Kdf::Pbkdf2 { iterations: 100_000 }.derive(b"asdfasdf", b"test@bitwarden.com").unwrap();
        assert_eq!(hash(&k), "wmyadRMyBZOH7P/a/ucTCbSghKgdzDpPqUnu/DAVtSw=");
        let k = Kdf::Argon2id { iterations: 4, memory_mib: 32, parallelism: 2 }.derive(b"asdfasdf", b"test_salt").unwrap();
        assert_eq!(hash(&k), "PR6UjYmjmppTYcdyTiNbAhPJuQQOmynKbdEl1oyi/iQ=");
    }

    // a hostile file must neither weaken the key nor stall the device
    #[test]
    fn kdf_limits() {
        for bad in [
            Kdf::Pbkdf2 { iterations: 1 },
            Kdf::Pbkdf2 { iterations: u32::MAX },
            Kdf::Argon2id { iterations: 1, memory_mib: 64, parallelism: 4 },
            Kdf::Argon2id { iterations: 3, memory_mib: 1 << 20, parallelism: 4 },
            Kdf::Argon2id { iterations: 3, memory_mib: 64, parallelism: 255 },
        ] {
            assert!(bad.derive(b"p", b"s").is_err(), "{bad:?}");
        }
    }

    #[test]
    fn round_trips_and_refusals() {
        let k = SymKey::new();
        for plain in [&b""[..], b"a", &[7u8; 16], &[9u8; 1000]] {
            let e = k.encrypt(plain);
            let s = e.to_string();
            assert_eq!(k.decrypt_str(&s).unwrap().as_slice(), plain);
            assert_eq!(EncString::from_buffer(&e.to_buffer().unwrap()).unwrap(), e);
        }
        let e = k.encrypt(b"secret");
        // another key, an altered byte anywhere: refused by the MAC
        assert_eq!(SymKey::new().decrypt(&e), Err(Error::Mac));
        let EncString::AesCbcHmac { iv, ct, mac } = e.clone() else { unreachable!() };
        for i in 0..ct.len() {
            let mut c = ct.clone();
            c[i] ^= 1;
            assert_eq!(k.decrypt(&EncString::AesCbcHmac { iv, ct: c, mac }), Err(Error::Mac));
        }
        let mut iv2 = iv;
        iv2[0] ^= 1;
        assert_eq!(k.decrypt(&EncString::AesCbcHmac { iv: iv2, ct: ct.clone(), mac }), Err(Error::Mac));
        // type 0 (no MAC) and malformed strings are never taken
        for bad in [
            "0.AAAAAAAAAAAAAAAAAAAAAA==|AAAAAAAAAAAAAAAAAAAAAA==",
            "2.AAECAw==|Y3Q=|AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
            "2.AAECAwQFBgcICQoLDA0ODw==|Y3Q=|AAECAw==",
            "2.!!!!|Y3Q=|AA==",
            "7.abc",
            "2",
            "",
            "4.a|b",
        ] {
            assert!(bad.parse::<EncString>().is_err(), "{bad}");
        }
        assert!(EncString::from_buffer(&[]).is_err());
        assert!(EncString::from_buffer(&[0; 80]).is_err());
        assert!(EncString::from_buffer(&[2; 50]).is_err());
    }

    #[test]
    fn rsa_pair() {
        let k = RsaKey::new().unwrap();
        let again = RsaKey::from_pkcs8(&k.to_pkcs8()).unwrap();
        assert_eq!(again.public_spki(), k.public_spki());
        let org = SymKey::new();
        let sealed = rsa_encrypt(&k.public_spki(), &org.to_bytes()).unwrap();
        assert!(sealed.to_string().starts_with("4."));
        assert_eq!(SymKey::from_bytes(&again.decrypt(&sealed).unwrap()).unwrap(), org);
        assert!(RsaKey::new().unwrap().decrypt(&sealed).is_err());
    }
}
