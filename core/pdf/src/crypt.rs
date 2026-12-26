//! The standard security handler with the empty user password (7.6): RC4 with 40 or 128 bits, and AES with 128
//! bits (crypt filter `AESV2`). The primitives are written here, short, and held to the published test vectors;
//! nothing is asked of anyone and nothing is guessed: a file that wants a password stays "locked".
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
        Some(Aes { rk, sbox, inv })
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
                    s[c * 4] = gmul(a[0], 14) ^ gmul(a[1], 11) ^ gmul(a[2], 13) ^ gmul(a[3], 9);
                    s[c * 4 + 1] = gmul(a[0], 9) ^ gmul(a[1], 14) ^ gmul(a[2], 11) ^ gmul(a[3], 13);
                    s[c * 4 + 2] = gmul(a[0], 13) ^ gmul(a[1], 9) ^ gmul(a[2], 14) ^ gmul(a[3], 11);
                    s[c * 4 + 3] = gmul(a[0], 11) ^ gmul(a[1], 13) ^ gmul(a[2], 9) ^ gmul(a[3], 14);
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

/// The same the other way, for making a file in a test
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
}

/// What opens a file's strings and streams
#[derive(Clone, Debug)]
pub struct Crypt {
    key: Vec<u8>,
    streams: Method,
    strings: Method,
    pub encrypt_metadata: bool,
    /// the encryption dictionary's own object, which is not encrypted
    pub dict: Option<ObjId>,
}

fn string_of(d: &Dict, k: &str) -> Option<Vec<u8>> {
    match d.get(&Name::new(k))? {
        Object::String(s) => Some(s.bytes.clone()),
        _ => None,
    }
}

impl Crypt {
    /// From the encryption dictionary and the first element of the file's `/ID`: none when the handler is not
    /// the standard one, or is one this does not read, or wants a password
    pub fn open(enc: &Dict, id0: &[u8], dict: Option<ObjId>) -> Option<Crypt> {
        let int = |k: &str| enc.get(&Name::new(k)).and_then(Object::as_i64);
        if enc.get(&Name::new("Filter")).and_then(Object::as_name).and_then(Name::as_str) != Some("Standard") {
            return None;
        }
        let (v, r) = (int("V").unwrap_or(0), int("R")?);
        if !(1..=4).contains(&v) || !(2..=4).contains(&r) {
            return None;
        }
        let o = string_of(enc, "O")?;
        let u = string_of(enc, "U")?;
        let p = int("P")? as i32;
        let encrypt_metadata = !matches!(enc.get(&Name::new("EncryptMetadata")), Some(Object::Bool(false)));
        let (mut streams, mut strings) = (Method::Rc4, Method::Rc4);
        let mut bits = if v == 1 { 40 } else { int("Length").unwrap_or(40) as usize };
        if v == 4 {
            bits = 128;
            let cf = enc.get(&Name::new("CF")).and_then(Object::as_dict);
            let method = |key: &str| -> Method {
                let name = enc.get(&Name::new(key)).and_then(Object::as_name).and_then(Name::as_str).unwrap_or("Identity");
                if name == "Identity" {
                    return Method::None;
                }
                let f = cf.and_then(|c| c.get(&Name::new(name))).and_then(Object::as_dict);
                match f.and_then(|f| f.get(&Name::new("CFM"))).and_then(Object::as_name).and_then(Name::as_str) {
                    Some("V2") => Method::Rc4,
                    Some("AESV2") => Method::Aes,
                    _ => Method::None,
                }
            };
            streams = method("StmF");
            strings = method("StrF");
        }
        if !(40..=128).contains(&bits) || bits % 8 != 0 {
            return None;
        }
        let n = if r == 2 { 5 } else { bits / 8 };
        // algorithm 2: the key from the empty password
        let mut input = PAD.to_vec();
        input.extend_from_slice(&o[..o.len().min(32)]);
        input.extend_from_slice(&(p as u32).to_le_bytes());
        input.extend_from_slice(id0);
        if r >= 4 && !encrypt_metadata {
            input.extend_from_slice(&[0xff; 4]);
        }
        let mut h = md5(&input);
        if r >= 3 {
            for _ in 0..50 {
                h = md5(&h[..n]);
            }
        }
        let key = h[..n].to_vec();
        // algorithms 4 and 5: does that key open this file's /U
        let ok = if r == 2 {
            rc4(&key, &PAD) == u
        } else {
            let mut seed = PAD.to_vec();
            seed.extend_from_slice(id0);
            let mut x = rc4(&key, &md5(&seed));
            for i in 1..=19u8 {
                let k: Vec<u8> = key.iter().map(|b| b ^ i).collect();
                x = rc4(&k, &x);
            }
            u.len() >= 16 && x[..16] == u[..16]
        };
        ok.then_some(Crypt { key, streams, strings, encrypt_metadata, dict })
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
            Object::Dict(d) => Object::Dict(d.iter().map(|(k, v)| (k.clone(), self.strings(id, v))).collect()),
            Object::Stream(s) => {
                let mut s = s.clone();
                s.dict = s.dict.iter().map(|(k, v)| (k.clone(), self.strings(id, v))).collect();
                Object::Stream(s)
            }
            other => other.clone(),
        }
    }
}
