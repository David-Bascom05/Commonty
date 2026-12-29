//! The standard security handler (7.6), with the empty password or one the person gave: RC4 with 40 to 128 bits,
//! AES with 128 bits (crypt filter `AESV2`) and with 256 (`AESV3`, revisions 5 and 6). MD5, RC4 and AES are
//! written here, short, and held to the published test vectors. Nothing is guessed, and no password is kept.
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::object::{Dict, Name, ObjId, Object, PdfString};

const PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C,
    0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// MD5 (RFC 1321)
pub fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 16] = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32).collect();
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_le_bytes());
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = chunk.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f2 = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f2.rotate_left(S[(i / 16) * 4 + i % 4]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, v) in [a0, b0, c0, d0].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// RC4: the same call encrypts and decrypts
pub fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    if key.is_empty() {
        return data.to_vec();
    }
    let mut s: Vec<u8> = (0..=255).collect();
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    data.iter()
        .map(|b| {
            i = i.wrapping_add(1);
            j = j.wrapping_add(s[i as usize]);
            s.swap(i as usize, j as usize);
            b ^ s[s[i as usize].wrapping_add(s[j as usize]) as usize]
        })
        .collect()
}

struct Aes {
    rk: Vec<[u8; 16]>,
    sbox: [u8; 256],
    inv: [u8; 256],
    // each byte times 9, 11, 13 and 14: a scan's megabytes go through these
    by: [[u8; 256]; 4],
}

fn xtime(x: u8) -> u8 {
    (x << 1) ^ if x & 0x80 != 0 { 0x1b } else { 0 }
}

fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0;
    while b != 0 {
        if b & 1 != 0 {
            p ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    p
}

impl Aes {
    fn new(key: &[u8]) -> Option<Aes> {
        let nk = match key.len() {
            16 => 4,
            32 => 8,
            _ => return None,
        };
        let mut sbox = [0u8; 256];
        let (mut p, mut q) = (1u8, 1u8);
        loop {
            p ^= p << 1 ^ if p & 0x80 != 0 { 0x1b } else { 0 };
            q ^= q << 1;
            q ^= q << 2;
            q ^= q << 4;
            if q & 0x80 != 0 {
                q ^= 0x09;
            }
            sbox[p as usize] = q ^ q.rotate_left(1) ^ q.rotate_left(2) ^ q.rotate_left(3) ^ q.rotate_left(4) ^ 0x63;
            if p == 1 {
                break;
            }
        }
        sbox[0] = 0x63;
        let mut inv = [0u8; 256];
        for (i, s) in sbox.iter().enumerate() {
            inv[*s as usize] = i as u8;
        }
        let nr = nk + 6;
        let mut w: Vec<[u8; 4]> = key.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
        let mut rcon = 1u8;
        for i in nk..4 * (nr + 1) {
            let mut t = w[i - 1];
            if i % nk == 0 {
                t = [sbox[t[1] as usize] ^ rcon, sbox[t[2] as usize], sbox[t[3] as usize], sbox[t[0] as usize]];
                rcon = xtime(rcon);
            } else if nk > 6 && i % nk == 4 {
                t = [sbox[t[0] as usize], sbox[t[1] as usize], sbox[t[2] as usize], sbox[t[3] as usize]];
            }
            let p = w[i - nk];
            w.push([p[0] ^ t[0], p[1] ^ t[1], p[2] ^ t[2], p[3] ^ t[3]]);
        }
        let rk = w.chunks(4).map(|c| { let mut r = [0u8; 16]; for (i, x) in c.iter().enumerate() { r[i * 4..i * 4 + 4].copy_from_slice(x) } r }).collect();
        let by = [9, 11, 13, 14].map(|m| std::array::from_fn(|x| gmul(x as u8, m)));
        Some(Aes { rk, sbox, inv, by })
    }

    fn add(s: &mut [u8; 16], k: &[u8; 16]) {
        for (a, b) in s.iter_mut().zip(k) {
            *a ^= b;
        }
    }

    fn encrypt_block(&self, b: &[u8; 16]) -> [u8; 16] {
        let mut s = *b;
        Self::add(&mut s, &self.rk[0]);
        let nr = self.rk.len() - 1;
        for r in 1..=nr {
            for x in s.iter_mut() { *x = self.sbox[*x as usize] }
            // shift rows (column-major state)
            let t = s;
            for c in 0..4 { for row in 0..4 { s[c * 4 + row] = t[((c + row) % 4) * 4 + row] } }
            if r != nr {
                for c in 0..4 {
                    let a = [s[c * 4], s[c * 4 + 1], s[c * 4 + 2], s[c * 4 + 3]];
                    s[c * 4] = gmul(a[0], 2) ^ gmul(a[1], 3) ^ a[2] ^ a[3];
                    s[c * 4 + 1] = a[0] ^ gmul(a[1], 2) ^ gmul(a[2], 3) ^ a[3];
                    s[c * 4 + 2] = a[0] ^ a[1] ^ gmul(a[2], 2) ^ gmul(a[3], 3);
                    s[c * 4 + 3] = gmul(a[0], 3) ^ a[1] ^ a[2] ^ gmul(a[3], 2);
                }
            }
            Self::add(&mut s, &self.rk[r]);
        }
        s
    }

    fn decrypt_block(&self, b: &[u8; 16]) -> [u8; 16] {
        let mut s = *b;
        let nr = self.rk.len() - 1;
        Self::add(&mut s, &self.rk[nr]);
        for r in (0..nr).rev() {
            let t = s;
            for c in 0..4 { for row in 0..4 { s[((c + row) % 4) * 4 + row] = t[c * 4 + row] } }
            for x in s.iter_mut() { *x = self.inv[*x as usize] }
            Self::add(&mut s, &self.rk[r]);
            if r != 0 {
                for c in 0..4 {
                    let a = [s[c * 4], s[c * 4 + 1], s[c * 4 + 2], s[c * 4 + 3]];
                    let [n, e, d, f] = &self.by;
                    let m = |t: &[u8; 256], i: usize| t[a[i] as usize];
                    s[c * 4] = m(f, 0) ^ m(e, 1) ^ m(d, 2) ^ m(n, 3);
                    s[c * 4 + 1] = m(n, 0) ^ m(f, 1) ^ m(e, 2) ^ m(d, 3);
                    s[c * 4 + 2] = m(d, 0) ^ m(n, 1) ^ m(f, 2) ^ m(e, 3);
                    s[c * 4 + 3] = m(e, 0) ^ m(d, 1) ^ m(n, 2) ^ m(f, 3);
                }
            }
        }
        s
    }
}

/// AES-CBC with the IV in the first 16 bytes and PKCS#5 padding, as a PDF stores a string or a stream
pub fn aes_cbc_decrypt(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let aes = Aes::new(key)?;
    if data.len() < 32 || data.len() % 16 != 0 {
        return None;
    }
    let mut prev = [0u8; 16];
    prev.copy_from_slice(&data[..16]);
    let mut out = Vec::with_capacity(data.len() - 16);
    for chunk in data[16..].chunks(16) {
        let mut c = [0u8; 16];
        c.copy_from_slice(chunk);
        let mut p = aes.decrypt_block(&c);
        for (a, b) in p.iter_mut().zip(prev) {
            *a ^= b;
        }
        out.extend_from_slice(&p);
        prev = c;
    }
    let pad = *out.last()? as usize;
    if pad == 0 || pad > 16 || pad > out.len() {
        return Some(out);
    }
    out.truncate(out.len() - pad);
    Some(out)
}

/// The same the other way
pub fn aes_cbc_encrypt(key: &[u8], iv: [u8; 16], data: &[u8]) -> Option<Vec<u8>> {
    let aes = Aes::new(key)?;
    let mut msg = data.to_vec();
    let pad = 16 - msg.len() % 16;
    msg.extend(std::iter::repeat_n(pad as u8, pad));
    let mut out = iv.to_vec();
    let mut prev = iv;
    for chunk in msg.chunks(16) {
        let mut b = [0u8; 16];
        for i in 0..16 {
            b[i] = chunk[i] ^ prev[i];
        }
        prev = aes.encrypt_block(&b);
        out.extend_from_slice(&prev);
    }
    Some(out)
}

#[doc(hidden)]
pub fn aes_block_for_tests(key: &[u8], block: &[u8; 16], decrypt: bool) -> Option<[u8; 16]> {
    let a = Aes::new(key)?;
    Some(if decrypt { a.decrypt_block(block) } else { a.encrypt_block(block) })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    None,
    Rc4,
    Aes,
    Aes256,
}

/// Why a file stays closed
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locked {
    /// it wants another password than the one given
    Password,
    /// a handler or a version this does not read
    Unknown,
}

// a password as programs wrote it into files up to revision 4: a byte a letter, or as UTF-8, 32 bytes of it filled up
fn spellings(password: &str) -> Vec<[u8; 32]> {
    let filled = |b: &[u8]| {
        let mut out = [0u8; 32];
        for (to, from) in out.iter_mut().zip(b.iter().chain(&PAD)) {
            *to = *from;
        }
        out
    };
    let mut all = vec![filled(password.as_bytes())];
    if !password.is_ascii() {
        all.extend(password.chars().map(|c| u8::try_from(c as u32).ok()).collect::<Option<Vec<u8>>>().map(|b| filled(&b)));
    }
    all
}

// what the key of revisions 2 to 4 is made from
struct Old<'a> {
    r: i64,
    n: usize,
    o: &'a [u8],
    u: &'a [u8],
    p: u32,
    id0: &'a [u8],
    encrypt_metadata: bool,
}

impl Old<'_> {
    // algorithm 2, and by algorithms 4 and 5 whether that key opens this file's /U
    fn key(&self, password: &[u8; 32]) -> Option<Vec<u8>> {
        let mut input = password.to_vec();
        input.extend_from_slice(&self.o[..self.o.len().min(32)]);
        input.extend_from_slice(&self.p.to_le_bytes());
        input.extend_from_slice(self.id0);
        if self.r >= 4 && !self.encrypt_metadata {
            input.extend_from_slice(&[0xff; 4]);
        }
        let mut h = md5(&input);
        if self.r >= 3 {
            for _ in 0..50 {
                h = md5(&h[..self.n]);
            }
        }
        let key = h[..self.n].to_vec();
        let ok = if self.r == 2 {
            rc4(&key, &PAD) == self.u
        } else {
            let mut seed = PAD.to_vec();
            seed.extend_from_slice(self.id0);
            let mut x = rc4(&key, &md5(&seed));
            for i in 1..=19u8 {
                x = rc4(&key.iter().map(|b| b ^ i).collect::<Vec<u8>>(), &x);
            }
            self.u.len() >= 16 && x[..16] == self.u[..16]
        };
        ok.then_some(key)
    }

    // algorithm 7: the user's password, which the owner's opens
    fn user_from_owner(&self, owner: &[u8; 32]) -> [u8; 32] {
        let mut h = md5(owner);
        if self.r >= 3 {
            for _ in 0..50 {
                h = md5(&h);
            }
        }
        let mut x = self.o[..self.o.len().min(32)].to_vec();
        for i in (0..if self.r == 2 { 1 } else { 20u8 }).rev() {
            x = rc4(&h[..self.n].iter().map(|b| b ^ i).collect::<Vec<u8>>(), &x);
        }
        let mut user = PAD;
        user[..x.len()].copy_from_slice(&x);
        user
    }
}

// revisions 5 and 6 (AES with 256 bits): the file's key, which each password has a copy of. A password is its
// UTF-8, 127 bytes of it at most
fn key_256(enc: &Dict, r: i64, o: &[u8], u: &[u8], password: &str) -> Result<Vec<u8>, Locked> {
    let (Some(oe), Some(ue)) = (string_of(enc, "OE"), string_of(enc, "UE")) else { return Err(Locked::Unknown) };
    if o.len() < 48 || u.len() < 48 || oe.len() < 32 || ue.len() < 32 {
        return Err(Locked::Unknown);
    }
    let password = &password.as_bytes()[..password.len().min(127)];
    // the 48 bytes are the password's hash, a salt for that and a salt for the key
    for (held, copy, with) in [(u, &ue, &[][..]), (o, &oe, &u[..48])] {
        if hash_256(r, password, &held[32..40], with) == held[..32] {
            let key = hash_256(r, password, &held[40..48], with);
            return cbc(&key, [0; 16], &copy[..32], true).ok_or(Locked::Unknown);
        }
    }
    Err(Locked::Password)
}

// SHA-256 in revision 5, algorithm 2.B in revision 6
fn hash_256(r: i64, password: &[u8], salt: &[u8], with: &[u8]) -> Vec<u8> {
    let mut k = Sha256::digest([password, salt, with].concat()).to_vec();
    if r == 5 {
        return k;
    }
    let (mut i, mut last) = (0usize, 0u8);
    while i < 64 || usize::from(last) + 32 > i {
        let e = cbc(&k[..16], k[16..32].try_into().unwrap_or_default(), &[password, &k[..], with].concat().repeat(64), false).unwrap_or_default();
        k = match e.iter().take(16).map(|b| u32::from(*b)).sum::<u32>() % 3 {
            0 => Sha256::digest(&e).to_vec(),
            1 => Sha384::digest(&e).to_vec(),
            _ => Sha512::digest(&e).to_vec(),
        };
        last = e.last().copied().unwrap_or(0);
        i += 1;
    }
    k.truncate(32);
    k
}

// AES-CBC of whole blocks, nothing filled up
fn cbc(key: &[u8], iv: [u8; 16], data: &[u8], decrypt: bool) -> Option<Vec<u8>> {
    let aes = Aes::new(key)?;
    let mut prev = iv;
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(16) {
        let mut b: [u8; 16] = chunk.try_into().ok()?;
        if decrypt {
            let mut p = aes.decrypt_block(&b);
            Aes::add(&mut p, &prev);
            out.extend_from_slice(&p);
            prev = b;
        } else {
            Aes::add(&mut b, &prev);
            prev = aes.encrypt_block(&b);
            out.extend_from_slice(&prev);
        }
    }
    Some(out)
}

/// What opens a file's strings and streams
#[derive(Clone)]
pub struct Crypt {
    key: Vec<u8>,
    streams: Method,
    strings: Method,
    pub encrypt_metadata: bool,
    /// the encryption dictionary's own object, which is not encrypted
    pub dict: Option<ObjId>,
    // whether something is locked in a way of its own, which is read but could not be written so
    apart: bool,
}

// the key is said nowhere
impl std::fmt::Debug for Crypt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crypt").field("streams", &self.streams).field("strings", &self.strings).finish_non_exhaustive()
    }
}

/// How many random bytes a `Sealer` is made of
pub const SEAL_RANDOM: usize = 100;

/// What locks a new file's strings and streams: AES with 256 bits, revision 6
pub struct Sealer {
    key: [u8; 32],
    // every string and stream starts from bytes no one else can tell: the next of a row only this has the start of
    seed: [u8; 32],
    next: std::cell::Cell<u64>,
    dict: Dict,
}

// neither the key nor what it is made from is said anywhere
impl std::fmt::Debug for Sealer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sealer").finish_non_exhaustive()
    }
}

impl Sealer {
    /// `random`: from the system, and for this one file. The password is the user's and the owner's, and is not kept
    pub fn new(password: &str, random: &[u8; SEAL_RANDOM]) -> Option<Sealer> {
        let password = password.as_bytes().get(..password.len().min(127))?;
        let part = |from: usize| random.get(from..from + 32).and_then(|b| <[u8; 32]>::try_from(b).ok());
        let (key, seed, salts) = (part(0)?, part(32)?, part(64)?);
        // algorithms 8 and 9: the password's hash with its two salts, and the key as that password opens it
        let copy = |salt: &[u8], with: &[u8]| -> Option<(Vec<u8>, Vec<u8>)> {
            let held = [&hash_256(6, password, &salt[..8], with)[..], salt].concat();
            Some((held, cbc(&hash_256(6, password, &salt[8..], with), [0; 16], &key, false)?))
        };
        let (u, ue) = copy(&salts[..16], &[])?;
        let (o, oe) = copy(&salts[16..], &u)?;
        // algorithm 10: what may be done with it (all), once more where it cannot be changed unseen
        let all: i32 = -4;
        let mut perms = all.to_le_bytes().to_vec();
        perms.extend_from_slice(b"\xff\xff\xff\xffTadb");
        perms.extend_from_slice(&random[96..]);
        let perms = cbc(&key, [0; 16], &perms, false)?;
        let name = |s: &str| Object::Name(Name::new(s));
        let hex = |bytes: Vec<u8>| Object::String(PdfString { bytes, hex: true });
        let filter = Dict::from([(Name::new("CFM"), name("AESV3")), (Name::new("AuthEvent"), name("DocOpen")), (Name::new("Length"), Object::Int(32))]);
        let dict = Dict::from([
            ("Filter", name("Standard")), ("V", Object::Int(5)), ("R", Object::Int(6)), ("Length", Object::Int(256)), ("P", Object::Int(all.into())),
            ("CF", Object::Dict(Dict::from([(Name::new("StdCF"), Object::Dict(filter))]))), ("StmF", name("StdCF")), ("StrF", name("StdCF")),
            ("U", hex(u)), ("UE", hex(ue)), ("O", hex(o)), ("OE", hex(oe)), ("Perms", hex(perms)),
        ].map(|(k, v)| (Name::new(k), v)));
        Some(Sealer { key, seed, next: std::cell::Cell::new(0), dict })
    }

    /// The encryption dictionary, the one object of the file that stays readable
    pub fn dict(&self) -> &Dict {
        &self.dict
    }

    pub fn data(&self, b: &[u8]) -> Option<Vec<u8>> {
        let n = self.next.get();
        self.next.set(n + 1);
        let start = Sha256::digest([&self.seed[..], &n.to_be_bytes()].concat());
        aes_cbc_encrypt(&self.key, start[..16].try_into().ok()?, b)
    }

    /// The object with every string in it locked
    pub fn strings(&self, o: &Object) -> Option<Object> {
        let dict = |d: &Dict| d.iter().map(|(k, v)| Some((k.clone(), self.strings(v)?))).collect::<Option<Dict>>();
        Some(match o {
            Object::String(s) => Object::String(PdfString { bytes: self.data(&s.bytes)?, hex: s.hex }),
            Object::Array(a) => Object::Array(a.iter().map(|x| self.strings(x)).collect::<Option<_>>()?),
            Object::Dict(d) => Object::Dict(dict(d)?),
            Object::Stream(s) => Object::Stream(crate::object::Stream { dict: dict(&s.dict)?, data: s.data.clone() }),
            other => other.clone(),
        })
    }
}

fn string_of(d: &Dict, k: &str) -> Option<Vec<u8>> {
    match d.get(&Name::new(k))? {
        Object::String(s) => Some(s.bytes.clone()),
        _ => None,
    }
}

impl Crypt {
    /// From the encryption dictionary, the first element of the file's `/ID` and a password, the user's or the
    /// owner's; one that opens without being asked for has the empty one. The password is not kept
    pub fn open(enc: &Dict, id0: &[u8], dict: Option<ObjId>, password: &str) -> Result<Crypt, Locked> {
        let int = |k: &str| enc.get(&Name::new(k)).and_then(Object::as_i64);
        if enc.get(&Name::new("Filter")).and_then(Object::as_name).and_then(Name::as_str) != Some("Standard") {
            return Err(Locked::Unknown);
        }
        let (v, r) = (int("V").unwrap_or(0), int("R").ok_or(Locked::Unknown)?);
        if !matches!((v, r), (1..=4, 2..=4) | (5, 5 | 6)) {
            return Err(Locked::Unknown);
        }
        let o = string_of(enc, "O").ok_or(Locked::Unknown)?;
        let u = string_of(enc, "U").ok_or(Locked::Unknown)?;
        let encrypt_metadata = !matches!(enc.get(&Name::new("EncryptMetadata")), Some(Object::Bool(false)));
        let (mut streams, mut strings) = (Method::Rc4, Method::Rc4);
        let mut apart = false;
        let mut bits = if v == 1 { 40 } else { int("Length").unwrap_or(40) as usize };
        if v >= 4 {
            bits = 128;
            let cf = enc.get(&Name::new("CF")).and_then(Object::as_dict);
            let method = |key: &str| -> Method {
                let name = enc.get(&Name::new(key)).and_then(Object::as_name).and_then(Name::as_str).unwrap_or("Identity");
                if name == "Identity" {
                    return Method::None;
                }
                let f = cf.and_then(|c| c.get(&Name::new(name))).and_then(Object::as_dict);
                match f.and_then(|f| f.get(&Name::new("CFM"))).and_then(Object::as_name).and_then(Name::as_str) {
                    Some("V2") if v == 4 => Method::Rc4,
                    Some("AESV2") if v == 4 => Method::Aes,
                    Some("AESV3") if v == 5 => Method::Aes256,
                    _ => Method::None,
                }
            };
            streams = method("StmF");
            strings = method("StrF");
            // attached files under another filter, or a filter not known here
            let named = |key: &str| enc.get(&Name::new(key)).and_then(Object::as_name).and_then(Name::as_str).unwrap_or("Identity");
            apart = (enc.contains_key(&Name::new("EFF")) && named("EFF") != named("StmF"))
                || [("StmF", &streams), ("StrF", &strings)].iter().any(|(k, m)| matches!(m, Method::None) && named(k) != "Identity");
        }
        if v == 5 {
            let key = key_256(enc, r, &o, &u, password)?;
            return Ok(Crypt { key, streams, strings, encrypt_metadata, dict, apart });
        }
        if !(40..=128).contains(&bits) || bits % 8 != 0 {
            return Err(Locked::Unknown);
        }
        let old = Old { r, n: if r == 2 { 5 } else { bits / 8 }, o: &o, u: &u, p: int("P").ok_or(Locked::Unknown)? as u32, id0, encrypt_metadata };
        let key = spellings(password).iter().find_map(|p| old.key(p).or_else(|| old.key(&old.user_from_owner(p))));
        Ok(Crypt { key: key.ok_or(Locked::Password)?, streams, strings, encrypt_metadata, dict, apart })
    }

    fn object_key(&self, id: ObjId, aes: bool) -> Vec<u8> {
        let mut k = self.key.clone();
        k.extend_from_slice(&id.num.to_le_bytes()[..3]);
        k.extend_from_slice(&(id.gen as u32).to_le_bytes()[..2]);
        if aes {
            k.extend_from_slice(b"sAlT");
        }
        let h = md5(&k);
        h[..(self.key.len() + 5).min(16)].to_vec()
    }

    fn run(&self, m: Method, id: ObjId, data: &[u8]) -> Vec<u8> {
        match m {
            Method::None => data.to_vec(),
            Method::Rc4 => rc4(&self.object_key(id, false), data),
            // a stream that is not a whole number of blocks is left as it is
            Method::Aes256 => aes_cbc_decrypt(&self.key, data).unwrap_or_else(|| data.to_vec()),
            Method::Aes => aes_cbc_decrypt(&self.object_key(id, true), data).unwrap_or_else(|| data.to_vec()),
        }
    }

    /// A stream's bytes of object `id`
    pub fn stream(&self, id: ObjId, data: &[u8]) -> Vec<u8> {
        self.run(self.streams, id, data)
    }

    /// The object with every string in it opened (the keys are of the object holding them)
    pub fn strings(&self, id: ObjId, o: &Object) -> Object {
        match o {
            Object::String(s) => Object::String(PdfString { bytes: self.run(self.strings, id, &s.bytes), hex: s.hex }),
            Object::Array(a) => Object::Array(a.iter().map(|x| self.strings(id, x)).collect()),
            Object::Dict(d) => Object::Dict(d.iter().map(|(k, v)| (k.clone(), if signature(d, k) { v.clone() } else { self.strings(id, v) })).collect()),
            Object::Stream(s) => {
                let mut s = s.clone();
                s.dict = s.dict.iter().map(|(k, v)| (k.clone(), self.strings(id, v))).collect();
                Object::Stream(s)
            }
            other => other.clone(),
        }
    }

    /// The same key, for a file that says how it is locked in object `dict`
    pub fn of(self, dict: Option<ObjId>) -> Crypt {
        Crypt { dict, ..self }
    }

    /// Whether what is written can be locked as the rest of the file is
    pub fn may_seal(&self) -> bool {
        !self.apart
    }

    // CBC tells whether two texts begin alike where they start from the same bytes, so these come of the key, the
    // place and all of the text: no one else can tell them, and only the same text in the same place has the same
    fn lock(&self, m: Method, id: ObjId, data: &[u8]) -> Option<Vec<u8>> {
        let start = || -> Option<[u8; 16]> {
            let mut h = Sha256::new();
            h.update(b"commonty pdf iv");
            h.update((self.key.len() as u64).to_be_bytes());
            h.update(&self.key);
            h.update(id.num.to_be_bytes());
            h.update(id.gen.to_be_bytes());
            h.update(data);
            h.finalize()[..16].try_into().ok()
        };
        match m {
            Method::None => Some(data.to_vec()),
            Method::Rc4 => Some(rc4(&self.object_key(id, false), data)),
            Method::Aes => aes_cbc_encrypt(&self.object_key(id, true), start()?, data),
            Method::Aes256 => aes_cbc_encrypt(&self.key, start()?, data),
        }
    }

    /// `stream` the other way
    pub fn seal_stream(&self, id: ObjId, data: &[u8]) -> Option<Vec<u8>> {
        self.lock(self.streams, id, data)
    }

    /// `strings` the other way
    pub fn seal_strings(&self, id: ObjId, o: &Object) -> Option<Object> {
        let dict = |d: &Dict| d.iter().map(|(k, v)| Some((k.clone(), if signature(d, k) { v.clone() } else { self.seal_strings(id, v)? }))).collect::<Option<Dict>>();
        Some(match o {
            Object::String(s) => Object::String(PdfString { bytes: self.lock(self.strings, id, &s.bytes)?, hex: s.hex }),
            Object::Array(a) => Object::Array(a.iter().map(|x| self.seal_strings(id, x)).collect::<Option<_>>()?),
            Object::Dict(d) => Object::Dict(dict(d)?),
            Object::Stream(s) => Object::Stream(crate::object::Stream { dict: dict(&s.dict)?, data: s.data.clone() }),
            other => other.clone(),
        })
    }
}

// a signature's own bytes are never locked (7.6.2)
fn signature(d: &Dict, k: &Name) -> bool {
    *k == *"Contents" && d.contains_key(&Name::new("ByteRange"))
}
