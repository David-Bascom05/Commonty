//! KeePass `.kdbx` files, KDBX 3.1 and 4 (passwords.md, Import): AES-KDF and
//! Argon2d/id, AES-256 and ChaCha20, the gzip and the block streams, the
//! inner stream that hides passwords in the XML (Salsa20 and ChaCha20),
//! attachments, and KeePassXC's passkey fields. Written from the format's
//! specification and checked against files KeePassXC and pykeepass wrote.
//! Twofish and the old ARC4 stream are not read (said, not guessed)

use super::{login, note, Entry, Parsed};
use aes::cipher::{BlockCipherEncrypt, BlockModeDecrypt, KeyInit, KeyIvInit};
use base64::{engine::general_purpose::STANDARD as B64, engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::{Digest, Sha256, Sha512};
use std::collections::HashMap;
use std::io::Read;

type HmacSha256 = Hmac<Sha256>;

const SIG1: u32 = 0x9AA2_D903;
const SIG2: u32 = 0xB54B_FB67;
const AES_CIPHER: [u8; 16] = [0x31, 0xc1, 0xf2, 0xe6, 0xbf, 0x71, 0x43, 0x50, 0xbe, 0x58, 0x05, 0x21, 0x6a, 0xfc, 0x5a, 0xff];
const CHACHA_CIPHER: [u8; 16] = [0xd6, 0x03, 0x8a, 0x2b, 0x8b, 0x6f, 0x4c, 0xb5, 0xa5, 0x24, 0x33, 0x9a, 0x31, 0xdb, 0xb5, 0x9a];
const KDF_AES: [u8; 16] = [0xc9, 0xd9, 0xf3, 0x9a, 0x62, 0x8a, 0x44, 0x60, 0xbf, 0x74, 0x0d, 0x08, 0xc1, 0x8a, 0x4f, 0xea];
const KDF_ARGON2D: [u8; 16] = [0xef, 0x63, 0x6d, 0xdf, 0x8c, 0x29, 0x44, 0x4b, 0x91, 0xf7, 0xa9, 0xa4, 0x03, 0xe3, 0x0a, 0x0c];
const KDF_ARGON2ID: [u8; 16] = [0x9e, 0x29, 0x8b, 0x19, 0x56, 0xdb, 0x47, 0x73, 0xb2, 0x3d, 0xfc, 0x3e, 0xc6, 0xf0, 0xa1, 0xe6];
const SALSA_IV: [u8; 8] = [0xE8, 0x30, 0x09, 0x4B, 0x97, 0x20, 0x5D, 0x2A];

/// Work a file may ask of the device
const MOST_AES_ROUNDS: u64 = 30_000_000;
const MOST_ARGON_MIB: u64 = 1024;
const MOST_INFLATED: u64 = 150 * 1024 * 1024;

fn wrong() -> String {
    "the password (or the key file) is wrong, or the file is damaged".to_string()
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes(b.try_into().unwrap_or([0; 4]))
}

fn le64(b: &[u8]) -> u64 {
    u64::from_le_bytes(b.try_into().unwrap_or([0; 8]))
}

/// Salsa20/20, the inner stream of KDBX 3.1: its keystream, 64 bytes a block
pub struct Salsa20 {
    state: [u32; 16],
    block: [u8; 64],
    used: usize,
}

impl Salsa20 {
    pub fn new(key: &[u8; 32], iv: &[u8; 8]) -> Salsa20 {
        let w = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let mut s = [0u32; 16];
        s[0] = 0x6170_7865;
        s[5] = 0x3320_646e;
        s[10] = 0x7962_2d32;
        s[15] = 0x6b20_6574;
        for i in 0..4 {
            s[1 + i] = w(&key[i * 4..]);
            s[11 + i] = w(&key[16 + i * 4..]);
        }
        s[6] = w(&iv[0..4]);
        s[7] = w(&iv[4..8]);
        Salsa20 { state: s, block: [0; 64], used: 64 }
    }

    fn refill(&mut self) {
        let mut x = self.state;
        let qr = |x: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize| {
            x[b] ^= x[a].wrapping_add(x[d]).rotate_left(7);
            x[c] ^= x[b].wrapping_add(x[a]).rotate_left(9);
            x[d] ^= x[c].wrapping_add(x[b]).rotate_left(13);
            x[a] ^= x[d].wrapping_add(x[c]).rotate_left(18);
        };
        for _ in 0..10 {
            qr(&mut x, 0, 4, 8, 12);
            qr(&mut x, 5, 9, 13, 1);
            qr(&mut x, 10, 14, 2, 6);
            qr(&mut x, 15, 3, 7, 11);
            qr(&mut x, 0, 1, 2, 3);
            qr(&mut x, 5, 6, 7, 4);
            qr(&mut x, 10, 11, 8, 9);
            qr(&mut x, 15, 12, 13, 14);
        }
        for i in 0..16 {
            self.block[i * 4..i * 4 + 4].copy_from_slice(&x[i].wrapping_add(self.state[i]).to_le_bytes());
        }
        self.state[8] = self.state[8].wrapping_add(1);
        if self.state[8] == 0 {
            self.state[9] = self.state[9].wrapping_add(1);
        }
        self.used = 0;
    }

    pub fn apply(&mut self, data: &mut [u8]) {
        for b in data {
            if self.used == 64 {
                self.refill();
            }
            *b ^= self.block[self.used];
            self.used += 1;
        }
    }
}

/// The inner stream that hides the XML's protected values
enum Inner {
    Salsa(Salsa20),
    ChaCha(Box<chacha20::ChaCha20>),
}

impl Inner {
    fn new(id: u32, key: &[u8]) -> Result<Inner, String> {
        match id {
            2 => {
                let k: [u8; 32] = Sha256::digest(key).into();
                Ok(Inner::Salsa(Salsa20::new(&k, &SALSA_IV)))
            }
            3 => {
                let h = Sha512::digest(key);
                let c = chacha20::ChaCha20::new_from_slices(&h[..32], &h[32..44]).map_err(|_| "the inner stream's key".to_string())?;
                Ok(Inner::ChaCha(Box::new(c)))
            }
            _ => Err("the file hides its passwords with a stream (ARC4 or none) that is not read".into()),
        }
    }

    fn apply(&mut self, data: &mut [u8]) {
        use chacha20::cipher::StreamCipher;
        match self {
            Inner::Salsa(s) => s.apply(data),
            Inner::ChaCha(c) => c.apply_keystream(data),
        }
    }
}

/// The composite key: the password's hash, with a key file's, hashed again
fn composite(password: &str, keyfile: Option<&[u8]>) -> Result<[u8; 32], String> {
    let mut h = Sha256::new();
    if !password.is_empty() || keyfile.is_none() {
        h.update(Sha256::digest(password.as_bytes()));
    }
    if let Some(k) = keyfile {
        h.update(keyfile_hash(k)?);
    }
    Ok(h.finalize().into())
}

fn keyfile_hash(k: &[u8]) -> Result<[u8; 32], String> {
    if k.len() == 32 {
        return Ok(k.try_into().unwrap_or([0; 32]));
    }
    let text = String::from_utf8_lossy(k);
    if text.trim().len() == 64 && text.trim().bytes().all(|c| c.is_ascii_hexdigit()) {
        let t = text.trim();
        let mut out = [0u8; 32];
        for i in 0..32 {
            out[i] = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16).map_err(|_| "a key file".to_string())?;
        }
        return Ok(out);
    }
    if text.contains("<KeyFile>") {
        // XML key files: version 1 holds base64 in <Data>, version 2 the hex of the key
        let version2 = text.contains("<Version>2");
        if let Some(d) = text.split("<Data").nth(1).and_then(|r| r.split_once('>')).and_then(|(_, r)| r.split("</Data>").next()) {
            let d: String = d.split_whitespace().collect();
            if version2 && d.len() == 64 {
                let mut out = [0u8; 32];
                for i in 0..32 {
                    out[i] = u8::from_str_radix(&d[i * 2..i * 2 + 2], 16).map_err(|_| "a key file".to_string())?;
                }
                return Ok(out);
            }
            if let Ok(raw) = B64.decode(d.as_bytes()) {
                if raw.len() == 32 {
                    return Ok(raw.try_into().unwrap_or([0; 32]));
                }
            }
        }
    }
    Ok(Sha256::digest(k).into())
}

fn aes_kdf(key: &[u8; 32], seed: &[u8], rounds: u64) -> Result<[u8; 32], String> {
    if rounds == 0 || rounds > MOST_AES_ROUNDS {
        return Err("the file asks for more key transformation than this device will do".into());
    }
    let c = aes::Aes256::new_from_slice(seed).map_err(|_| "a damaged key seed".to_string())?;
    let mut k = *key;
    for _ in 0..rounds {
        for half in k.chunks_mut(16) {
            let mut b = aes::Block::try_from(&*half).map_err(|_| "block".to_string())?;
            c.encrypt_block(&mut b);
            half.copy_from_slice(&b);
        }
    }
    Ok(Sha256::digest(k).into())
}

/// A KDBX 4 variant dictionary
fn variants(b: &[u8]) -> Result<HashMap<String, (u8, Vec<u8>)>, String> {
    let mut m = HashMap::new();
    if b.len() < 3 || b[1] > 1 {
        return Err("the key derivation settings are damaged".into());
    }
    let mut p = 2;
    loop {
        let t = *b.get(p).ok_or("the key derivation settings are cut short")?;
        if t == 0 {
            break;
        }
        let nl = le32(b.get(p + 1..p + 5).ok_or("cut short")?) as usize;
        let name = String::from_utf8_lossy(b.get(p + 5..p + 5 + nl).ok_or("cut short")?).to_string();
        let vl = le32(b.get(p + 5 + nl..p + 9 + nl).ok_or("cut short")?) as usize;
        let v = b.get(p + 9 + nl..p + 9 + nl + vl).ok_or("cut short")?.to_vec();
        p += 9 + nl + vl;
        m.insert(name, (t, v));
    }
    Ok(m)
}

fn kdf4(params: &HashMap<String, (u8, Vec<u8>)>, key: &[u8; 32]) -> Result<[u8; 32], String> {
    let get = |k: &str| params.get(k).map(|(_, v)| v.as_slice());
    let uuid = get("$UUID").ok_or("no key derivation named")?;
    if uuid == KDF_AES {
        let seed = get("S").ok_or("no seed")?;
        return aes_kdf(key, seed, le64(get("R").ok_or("no rounds")?));
    }
    let alg = if uuid == KDF_ARGON2D {
        argon2::Algorithm::Argon2d
    } else if uuid == KDF_ARGON2ID {
        argon2::Algorithm::Argon2id
    } else {
        return Err("a key derivation that is not read".into());
    };
    let salt = get("S").ok_or("no salt")?;
    let (par, mem, iter) = (le32(get("P").ok_or("no parallelism")?) as u64, le64(get("M").ok_or("no memory")?), le64(get("I").ok_or("no iterations")?));
    let version = match get("V").map(le32) {
        Some(0x10) => argon2::Version::V0x10,
        _ => argon2::Version::V0x13,
    };
    if !(1..=64).contains(&par) || !(1..=64).contains(&iter) || mem < 8 * 1024 || mem > MOST_ARGON_MIB * 1024 * 1024 {
        return Err("the file asks for more key derivation than this device will do (or less than is safe to open)".into());
    }
    if get("A").is_some_and(|a| !a.is_empty()) {
        return Err("a key derivation with associated data is not read".into());
    }
    let params = argon2::Params::new((mem / 1024) as u32, iter as u32, par as u32, Some(32)).map_err(|_| "Argon2 settings".to_string())?;
    let secret = get("K").unwrap_or(&[]);
    let a = argon2::Argon2::new_with_secret(secret, alg, version, params).map_err(|_| "Argon2 settings".to_string())?;
    let mut out = [0u8; 32];
    a.hash_password_into(key, salt, &mut out).map_err(|_| "Argon2".to_string())?;
    Ok(out)
}

fn aes_cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    let d = cbc::Decryptor::<aes::Aes256>::new_from_slices(key, iv).map_err(|_| "a damaged key or IV".to_string())?;
    let mut buf = data.to_vec();
    let n = d.decrypt_padded::<aes::cipher::block_padding::Pkcs7>(&mut buf).map_err(|_| wrong())?.len();
    buf.truncate(n);
    Ok(buf)
}

fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(data).take(MOST_INFLATED + 1).read_to_end(&mut out).map_err(|_| "the content does not decompress".to_string())?;
    if out.len() as u64 > MOST_INFLATED {
        return Err("the content is over 150 MB once decompressed".into());
    }
    Ok(out)
}

/// One entry as the XML gave it
#[derive(Default, Debug)]
struct Raw {
    strings: Vec<(String, String, bool)>,
    binaries: Vec<(String, String)>,
    group: Vec<String>,
}

/// What a database holds
struct Db {
    entries: Vec<Raw>,
    /// v3 binaries by ID
    pool3: HashMap<String, Vec<u8>>,
}

fn xml(text: &[u8], mut stream: Inner) -> Result<Db, String> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_reader(text);
    r.config_mut().trim_text_start = false;
    r.config_mut().trim_text_end = false;
    r.config_mut().check_end_names = true;
    let mut stack: Vec<String> = Vec::new();
    let mut groups: Vec<(String, String)> = Vec::new();
    let mut recycle = String::new();
    let mut db = Db { entries: Vec::new(), pool3: HashMap::new() };
    let mut cur = String::new();
    let mut attrs: HashMap<String, String> = HashMap::new();
    let mut entry: Option<Raw> = None;
    let mut history = 0usize;
    let (mut key, mut value, mut bin_ref) = (String::new(), String::new(), String::new());
    let mut protected = false;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match r.read_event_into(&mut buf).map_err(|e| format!("the file's XML: {e}"))? {
            Event::Start(e) => {
                let name = e.name().as_ref().to_string();
                attrs.clear();
                for a in e.attributes().flatten() {
                    attrs.insert(a.key.as_ref().to_string(), a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.to_string()).unwrap_or_default());
                }
                if stack.len() > 64 {
                    return Err("the XML nests too deeply".into());
                }
                match name.as_str() {
                    "Group" => groups.push((String::new(), String::new())),
                    "History" => history += 1,
                    "Entry" if history == 0 => entry = Some(Raw { group: groups.iter().map(|g| g.0.clone()).collect(), ..Default::default() }),
                    "Value" => protected = attrs.get("Protected").is_some_and(|p| p.eq_ignore_ascii_case("true")),
                    _ => {}
                }
                if name == "Value" && stack.last().is_some_and(|p| p == "Binary") {
                    bin_ref = attrs.get("Ref").cloned().unwrap_or_default();
                }
                stack.push(name);
                cur.clear();
            }
            Event::Empty(e) => {
                let name = e.name().as_ref().to_string();
                if name == "Value" && stack.last().is_some_and(|p| p == "Binary") {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == "Ref" {
                            bin_ref = a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.to_string()).unwrap_or_default();
                        }
                    }
                }
            }
            Event::Text(t) => cur.push_str(&t.xml10_content()),
            Event::GeneralRef(g) => {
                if let Ok(Some(c)) = g.resolve_char_ref() {
                    cur.push(c);
                } else {
                    match &*g {
                        "lt" => cur.push('<'),
                        "gt" => cur.push('>'),
                        "amp" => cur.push('&'),
                        "quot" => cur.push('"'),
                        "apos" => cur.push('\''),
                        // no other entity is defined, and none is looked up
                        _ => return Err("the XML names an entity that is not defined".into()),
                    }
                }
            }
            Event::CData(c) => cur.push_str(&c),
            Event::End(_) => {
                let name = stack.pop().unwrap_or_default();
                let parent = stack.last().cloned().unwrap_or_default();
                match name.as_str() {
                    "Name" if parent == "Group" => {
                        if let Some(g) = groups.last_mut() {
                            g.0 = cur.clone();
                        }
                    }
                    "UUID" if parent == "Group" => {
                        if let Some(g) = groups.last_mut() {
                            g.1 = cur.trim().to_string();
                        }
                    }
                    "Group" => {
                        groups.pop();
                    }
                    "RecycleBinUUID" if parent == "Meta" => recycle = cur.trim().to_string(),
                    "History" => history = history.saturating_sub(1),
                    "Key" => key = cur.clone(),
                    "Value" => {
                        let mut text = cur.clone();
                        if protected {
                            // every protected value takes the next bytes of the stream,
                            // in document order, history included
                            let mut raw = B64.decode(text.trim().as_bytes()).map_err(|_| "a protected value is not base64".to_string())?;
                            stream.apply(&mut raw);
                            text = String::from_utf8_lossy(&raw).to_string();
                        }
                        value = text;
                        protected = protected && parent == "String";
                        if parent == "String" {
                            // kept for the String's end, with its protection
                        }
                    }
                    "String" => {
                        if let (Some(e), 0) = (entry.as_mut(), history) {
                            e.strings.push((std::mem::take(&mut key), std::mem::take(&mut value), protected));
                        }
                        protected = false;
                    }
                    "Binary" if parent == "Entry" => {
                        if let (Some(e), 0) = (entry.as_mut(), history) {
                            e.binaries.push((std::mem::take(&mut key), std::mem::take(&mut bin_ref)));
                        }
                    }
                    "Binary" if parent == "Binaries" => {
                        let raw = B64.decode(cur.split_whitespace().collect::<String>().as_bytes()).map_err(|_| "a binary is not base64".to_string())?;
                        let raw = if attrs.get("Compressed").is_some_and(|c| c.eq_ignore_ascii_case("true")) { inflate(&raw)? } else { raw };
                        db.pool3.insert(attrs.get("ID").cloned().unwrap_or_default(), raw);
                    }
                    "Entry" if history == 0 => {
                        if let Some(e) = entry.take() {
                            // entries in the recycle bin are not imported
                            let in_bin = !recycle.is_empty() && groups.iter().any(|g| g.1 == recycle);
                            if !in_bin {
                                if db.entries.len() >= super::MOST_ITEMS {
                                    return Err(format!("more than {} entries", super::MOST_ITEMS));
                                }
                                db.entries.push(e);
                            }
                        }
                    }
                    _ => {}
                }
                cur.clear();
            }
            Event::Eof => break,
            // a document type could name entities: none is taken
            Event::DocType(_) => return Err("the XML has a document type, which KeePass files do not".into()),
            _ => {}
        }
    }
    Ok(db)
}

/// The XML's protected `Value` inside a binary pool is not a thing; the pool is plain

pub fn parse(b: &[u8], password: &str, keyfile: Option<&[u8]>) -> Result<Parsed, String> {
    if b.len() < 12 || le32(&b[0..4]) != SIG1 || le32(&b[4..8]) != SIG2 {
        return Err("not a KeePass file".into());
    }
    let major = u16::from_le_bytes([b[10], b[11]]);
    if !(3..=4).contains(&major) {
        return Err(format!("KeePass file version {major} is not read (3.1 and 4 are)"));
    }
    // the header's fields
    let mut f: HashMap<u8, Vec<u8>> = HashMap::new();
    let mut p = 12;
    loop {
        let id = *b.get(p).ok_or("the header is cut short")?;
        let (len, at) = if major == 3 { (u16::from_le_bytes([*b.get(p + 1).ok_or("cut short")?, *b.get(p + 2).ok_or("cut short")?]) as usize, p + 3) } else { (le32(b.get(p + 1..p + 5).ok_or("cut short")?) as usize, p + 5) };
        let data = b.get(at..at.checked_add(len).ok_or("cut short")?).ok_or("the header is cut short")?;
        p = at + len;
        if id == 0 {
            break;
        }
        f.insert(id, data.to_vec());
    }
    let header = &b[..p];
    let cipher = f.get(&2).ok_or("no cipher named")?.clone();
    let compressed = le32(f.get(&3).ok_or("no compression named")?) == 1;
    let seed = f.get(&4).ok_or("no master seed")?.clone();
    let iv = f.get(&7).ok_or("no IV")?.clone();
    let ck = composite(password, keyfile)?;
    let (plain, inner_id, inner_key, pool4): (Vec<u8>, u32, Vec<u8>, Vec<Vec<u8>>) = if major == 3 {
        let transformed = aes_kdf(&ck, f.get(&5).ok_or("no transform seed")?, le64(f.get(&6).ok_or("no rounds")?))?;
        let mut m = Sha256::new();
        m.update(&seed);
        m.update(transformed);
        let master: [u8; 32] = m.finalize().into();
        if cipher != AES_CIPHER {
            return Err("a cipher other than AES-256 is not read".into());
        }
        let dec = aes_cbc_decrypt(&master, &iv, &b[p..])?;
        let start = f.get(&9).ok_or("no stream start bytes")?;
        if dec.len() < 32 || !crate::crypto::same(&dec[..32], start) {
            return Err(wrong());
        }
        // hashed blocks
        let (mut out, mut q) = (Vec::new(), 32usize);
        loop {
            let head = dec.get(q..q + 40).ok_or("the content is cut short")?;
            let size = le32(&head[36..40]) as usize;
            let hash = &head[4..36];
            q += 40;
            if size == 0 {
                break;
            }
            let data = dec.get(q..q + size).ok_or("a block is cut short")?;
            if !crate::crypto::same(&Sha256::digest(data), hash) {
                return Err("a block of the content is damaged".into());
            }
            out.extend_from_slice(data);
            q += size;
            if out.len() as u64 > MOST_INFLATED {
                return Err("the content is over 150 MB".into());
            }
        }
        let out = if compressed { inflate(&out)? } else { out };
        (out, le32(f.get(&10).ok_or("no inner stream named")?), f.get(&8).ok_or("no inner stream key")?.clone(), Vec::new())
    } else {
        let kdfp = variants(f.get(&11).ok_or("no key derivation settings")?)?;
        let transformed = kdf4(&kdfp, &ck)?;
        let mut m = Sha256::new();
        m.update(&seed);
        m.update(transformed);
        let master: [u8; 32] = m.finalize().into();
        let mut hm = Sha512::new();
        hm.update(&seed);
        hm.update(transformed);
        hm.update([1u8]);
        let base: [u8; 64] = hm.finalize().into();
        let block_key = |i: u64| -> [u8; 64] {
            let mut h = Sha512::new();
            h.update(i.to_le_bytes());
            h.update(base);
            h.finalize().into()
        };
        // the header's own hash and MAC come right after it
        let tail = b.get(p..p + 64).ok_or("the file is cut short")?;
        if !crate::crypto::same(&Sha256::digest(header), &tail[..32]) {
            return Err("the header is damaged".into());
        }
        let mut mac = <HmacSha256 as KeyInit>::new_from_slice(&block_key(u64::MAX)).map_err(|_| "key".to_string())?;
        mac.update(header);
        if mac.verify_slice(&tail[32..]).is_err() {
            return Err(wrong());
        }
        // HMAC blocks
        let (mut data, mut q, mut i) = (Vec::new(), p + 64, 0u64);
        loop {
            let head = b.get(q..q + 36).ok_or("the content is cut short")?;
            let size = le32(&head[32..36]) as usize;
            let body = b.get(q + 36..q + 36 + size).ok_or("a block is cut short")?;
            let mut mac = <HmacSha256 as KeyInit>::new_from_slice(&block_key(i)).map_err(|_| "key".to_string())?;
            mac.update(&i.to_le_bytes());
            mac.update(&(size as u32).to_le_bytes());
            mac.update(body);
            if mac.verify_slice(&head[..32]).is_err() {
                return Err("a block of the content is damaged".into());
            }
            q += 36 + size;
            i += 1;
            if size == 0 {
                break;
            }
            data.extend_from_slice(body);
            if data.len() as u64 > MOST_INFLATED {
                return Err("the content is over 150 MB".into());
            }
        }
        let dec = if cipher == AES_CIPHER {
            aes_cbc_decrypt(&master, &iv, &data)?
        } else if cipher == CHACHA_CIPHER {
            use chacha20::cipher::StreamCipher;
            let mut c = chacha20::ChaCha20::new_from_slices(&master, &iv).map_err(|_| "a damaged IV".to_string())?;
            let mut v = data;
            c.apply_keystream(&mut v);
            v
        } else {
            return Err("a cipher other than AES-256 and ChaCha20 is not read".into());
        };
        let dec = if compressed { inflate(&dec)? } else { dec };
        // the inner header
        let (mut id, mut key, mut pool, mut q) = (0u32, Vec::new(), Vec::new(), 0usize);
        loop {
            let t = *dec.get(q).ok_or("the inner header is cut short")?;
            let len = le32(dec.get(q + 1..q + 5).ok_or("cut short")?) as usize;
            let d = dec.get(q + 5..q + 5 + len).ok_or("the inner header is cut short")?;
            q += 5 + len;
            match t {
                0 => break,
                1 => id = le32(d),
                2 => key = d.to_vec(),
                3 if !d.is_empty() => pool.push(d[1..].to_vec()),
                _ => {}
            }
        }
        (dec[q..].to_vec(), id, key, pool)
    };
    let db = xml(&plain, Inner::new(inner_id, &inner_key)?)?;
    let mut out = Parsed { format: if major == 3 { "KeePass KDBX 3.1" } else { "KeePass KDBX 4" }, ..Default::default() };
    for raw in db.entries {
        let entry = to_item(raw, &db.pool3, &pool4, &mut out.skipped);
        out.push(entry)?;
    }
    Ok(out)
}

fn to_item(raw: Raw, pool3: &HashMap<String, Vec<u8>>, pool4: &[Vec<u8>], skipped: &mut Vec<String>) -> Entry {
    let get = |k: &str| raw.strings.iter().find(|(n, _, _)| n == k).map(|(_, v, _)| v.clone()).unwrap_or_default();
    let title = get("Title");
    let (user, pass, url, notes) = (get("UserName"), get("Password"), get("URL"), get("Notes"));
    let totp = if get("otp").is_empty() { get("TimeOtp-Secret-Base32") } else { get("otp") };
    let mut record = if user.is_empty() && pass.is_empty() && url.is_empty() && totp.is_empty() && !notes.is_empty() { note(&title, &notes) } else { login(&title, &url, &user, &pass, &notes, &totp) };
    const OWN: &[&str] = &["Title", "UserName", "Password", "URL", "Notes", "otp", "TimeOtp-Secret-Base32"];
    let fields: Vec<Value> = raw
        .strings
        .iter()
        .filter(|(k, v, _)| !OWN.contains(&k.as_str()) && !k.starts_with("KPEX_PASSKEY_") && !k.starts_with("TimeOtp-") && !v.is_empty() && !k.is_empty())
        .map(|(k, v, p)| json!({ "name": k, "value": v, "type": if *p { 1 } else { 0 }, "linkedId": null }))
        .collect();
    if !fields.is_empty() {
        record["fields"] = Value::Array(fields);
    }
    // a passkey KeePassXC keeps (KPEX_PASSKEY_*), as the apps list it
    let (cid, pem, rp) = (get("KPEX_PASSKEY_CREDENTIAL_ID"), get("KPEX_PASSKEY_PRIVATE_KEY_PEM"), get("KPEX_PASSKEY_RELYING_PARTY"));
    if !cid.is_empty() && !pem.is_empty() && !rp.is_empty() && record["type"] == 1 {
        let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
        match B64.decode(body.trim().as_bytes()) {
            Ok(der) => {
                record["login"]["fido2Credentials"] = json!([{
                    "credentialId": cid, "keyType": "public-key", "keyAlgorithm": "ECDSA", "keyCurve": "P-256", "keyValue": B64URL.encode(der),
                    "rpId": rp, "rpName": rp, "userHandle": get("KPEX_PASSKEY_USER_HANDLE"), "userName": get("KPEX_PASSKEY_USERNAME"), "userDisplayName": get("KPEX_PASSKEY_USERNAME"),
                    "counter": "0", "discoverable": "true", "creationDate": super::super::vault::iso(super::super::vault::now_ms()),
                }]);
            }
            Err(_) => skipped.push(format!("{}: a passkey whose key is not readable", if title.is_empty() { "--" } else { &title })),
        }
    }
    let mut files = Vec::new();
    for (name, r) in &raw.binaries {
        let bytes = r.parse::<usize>().ok().and_then(|i| pool4.get(i)).or_else(|| pool3.get(r));
        match bytes {
            Some(b) if (b.len() as u64) <= crate::vault::MOST_ATTACHMENT => files.push((name.clone(), b.clone())),
            Some(_) => skipped.push(format!("{}: the attachment {name:?} is over {} MB", if title.is_empty() { "--" } else { &title }, crate::vault::MOST_ATTACHMENT / 1_048_576)),
            None => skipped.push(format!("{}: the attachment {name:?} is not in the file", if title.is_empty() { "--" } else { &title })),
        }
    }
    let folder = (!raw.group.is_empty()).then(|| raw.group.iter().skip(1).cloned().collect::<Vec<_>>().join("/")).filter(|f| !f.is_empty());
    let mut e = Entry::new(record, folder);
    e.files = files;
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    // ECRYPT's Salsa20/20 test vector, set 1 vector 0: the key is 0x80 then zeros
    #[test]
    fn salsa20_vector() {
        let mut key = [0u8; 32];
        key[0] = 0x80;
        let mut s = Salsa20::new(&key, &[0; 8]);
        let mut out = [0u8; 64];
        s.apply(&mut out);
        let hex: String = out.iter().map(|b| format!("{b:02X}")).collect();
        assert_eq!(&hex[..64], "E3BE8FDD8BECA2E3EA8EF9475B29A6E7003951E1097A5C38D23B7A5FAD9F6844");
    }

    #[test]
    fn key_files() {
        let hex = "aa".repeat(32);
        assert_eq!(keyfile_hash(hex.as_bytes()).unwrap(), [0xaa; 32]);
        assert_eq!(keyfile_hash(&[7u8; 32]).unwrap(), [7u8; 32]);
        let v1 = format!("<?xml version=\"1.0\"?><KeyFile><Meta><Version>1.00</Version></Meta><Key><Data>{}</Data></Key></KeyFile>", B64.encode([9u8; 32]));
        assert_eq!(keyfile_hash(v1.as_bytes()).unwrap(), [9u8; 32]);
        let v2 = format!("<KeyFile><Meta><Version>2.0</Version></Meta><Key><Data Hash=\"x\">{}</Data></Key></KeyFile>", "0a".repeat(32));
        assert_eq!(keyfile_hash(v2.as_bytes()).unwrap(), [0x0a; 32]);
        assert_eq!(keyfile_hash(b"anything else").unwrap().to_vec(), Sha256::digest(b"anything else").to_vec());
    }

    #[test]
    fn refusals() {
        assert!(parse(b"nope", "x", None).unwrap_err().contains("not a KeePass file"));
        let mut hdr = Vec::new();
        hdr.extend_from_slice(&SIG1.to_le_bytes());
        hdr.extend_from_slice(&SIG2.to_le_bytes());
        hdr.extend_from_slice(&[0, 0, 2, 0]);
        assert!(parse(&hdr, "x", None).unwrap_err().contains("version 2"));
        // cut anywhere, never a panic
        let f = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/kdbx/py4.kdbx")).unwrap();
        for n in [12, 13, 40, 100, 200, 300, f.len() - 1] {
            assert!(parse(&f[..n], "test-pass", None).is_err(), "{n}");
        }
    }
}
