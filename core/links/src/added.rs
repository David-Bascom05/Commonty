//! What someone adds through a link, sealed in their browser so that only the
//! link's owner opens it. The sealed list has a public key made for this one
//! link; the private half never leaves the owner's account. So a box cannot
//! read what was added, and neither can another visitor who has the link.
//!
//! Sealed it is a head of [`HEAD`] bytes, the sender's own public key and the
//! sealed name, and then the bytes as a part (seal.rs).

use crate::link::Key;
use crate::seal::{self, sealed_len, Sealed, SEGMENT, TAG};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use p256::ecdh::diffie_hellman;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::io::{self, Read};
use zeroize::Zeroizing;

/// The sender's public key as SEC1 has it, uncompressed.
const POINT: usize = 65;
/// Every name is sealed as long as this, so its length says nothing.
const NAME: usize = 1024;
pub const HEAD: usize = POINT + NAME + TAG;
/// The largest file one may add.
pub const MOST_FILE: u64 = 4 << 30;
/// The longest a name is once it is made safe, in bytes.
const LONGEST: usize = 180;

const NAMED: &[u8] = b"commonty link added name v1";

/// What the sealed list tells the page of adding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adds {
    /// The public key what is added is sealed to, hex.
    pub to: String,
    /// The largest file.
    pub most: u64,
}

/// The owner's key for what is added through one link.
pub struct Owner(SecretKey);

#[derive(Serialize, Deserialize)]
struct Named {
    name: String,
}

fn derived(shared: &[u8], what: &str, id: &Key, from: &[u8], to: &[u8]) -> Zeroizing<Key> {
    let mut out = Zeroizing::new([0; 32]);
    let info = [b"commonty link added v1 ".as_slice(), what.as_bytes(), b"\0", id, from, to].concat();
    // 32 bytes are never too many for HKDF
    let _ = Hkdf::<Sha256>::new(None, shared).expand(&info, out.as_mut_slice());
    out
}

fn point(of: &PublicKey) -> Vec<u8> {
    of.to_encoded_point(false).as_bytes().to_vec()
}

impl Owner {
    pub fn new() -> io::Result<Owner> {
        loop {
            // all but a few of 2^256 numbers are keys
            if let Some(o) = Owner::from_bytes(&*seal::random::<32>()?) {
                return Ok(o);
            }
        }
    }

    pub fn from_bytes(secret: &Key) -> Option<Owner> {
        SecretKey::from_slice(secret).ok().map(Owner)
    }

    pub fn secret(&self) -> Zeroizing<Key> {
        Zeroizing::new(self.0.to_bytes().into())
    }

    pub fn adds(&self) -> Adds {
        Adds { to: hex::encode(point(&self.0.public_key())), most: MOST_FILE }
    }

    /// The name of what was added through the link `id`, as it was given, and
    /// the key of its bytes. None: not sealed to this key and link.
    pub fn open(&self, id: &Key, head: &[u8]) -> Option<(String, Zeroizing<Key>)> {
        let (from, sealed) = head.split_at_checked(POINT)?;
        // a point that is not on the curve is no key
        let sender = PublicKey::from_sec1_bytes(from).ok()?;
        let shared = diffie_hellman(self.0.to_nonzero_scalar(), sender.as_affine());
        let to = point(&self.0.public_key());
        let key = |what| derived(shared.raw_secret_bytes(), what, id, from, &to);
        let name = Aes256Gcm::new(key("name").as_slice().into())
            .decrypt(Nonce::from_slice(&[0; 12]), Payload { msg: sealed, aad: NAMED })
            .ok()?;
        let named: Named = serde_json::from_slice(&name).ok()?;
        Some((named.name, key("file")))
    }
}

/// Seals a file as the page does, for tests and for whatever else adds.
pub fn seal_added(adds: &Adds, id: &Key, name: &str, from: &mut dyn Read) -> io::Result<Vec<u8>> {
    let bad = |what: &str| io::Error::other(what.to_string());
    let to = hex::decode(&adds.to).map_err(|_| bad("not a key"))?;
    let owner = PublicKey::from_sec1_bytes(&to).map_err(|_| bad("not a key"))?;
    let own = Owner::new()?;
    let mine = point(&own.0.public_key());
    let shared = diffie_hellman(own.0.to_nonzero_scalar(), owner.as_affine());
    let key = |what| derived(shared.raw_secret_bytes(), what, id, &mine, &to);
    let mut plain = serde_json::to_vec(&Named { name: name.into() })?;
    if plain.len() > NAME {
        return Err(bad("this name is too long"));
    }
    plain.resize(NAME, b' ');
    let sealed = Aes256Gcm::new(key("name").as_slice().into())
        .encrypt(Nonce::from_slice(&[0; 12]), Payload { msg: &plain, aad: NAMED })
        .map_err(|_| bad("the name could not be sealed"))?;
    let mut out = [mine.as_slice(), &sealed].concat();
    seal::seal_part_with(key("file"), 0, 0, from, &mut out)?;
    Ok(out)
}

/// How long the file in `sealed` sealed bytes is, head and all. None: no file
/// is sealed so long.
pub fn size_of(sealed: u64) -> Option<u64> {
    let body = sealed.checked_sub(HEAD as u64)?;
    let size = body.checked_sub(body.div_ceil((SEGMENT + TAG) as u64) * TAG as u64)?;
    (sealed_len(size) == body).then_some(size)
}

/// A file's bytes, opened as they are read: an altered, moved or cut one is an
/// error before its end, of the kind [`io::ErrorKind::InvalidData`].
pub struct Opening<R> {
    from: R,
    part: Sealed,
    next: u32,
    plain: Zeroizing<Vec<u8>>,
    at: usize,
    left: u64,
}

impl<R: Read> Opening<R> {
    /// `from` gives the sealed bytes after the head.
    pub fn new(key: Zeroizing<Key>, size: u64, from: R) -> Opening<R> {
        let part = Sealed { pack: 0, at: 0, size, key };
        Opening { from, left: sealed_len(size), part, next: 0, plain: Zeroizing::default(), at: 0 }
    }
}

impl<R: Read> Read for Opening<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // an empty file too has a segment, which is checked
        while self.at == self.plain.len() && self.left > 0 {
            let mut sealed = vec![0; self.left.min((SEGMENT + TAG) as u64) as usize];
            self.from.read_exact(&mut sealed)?;
            let opened = self.part.open(self.next, &sealed);
            self.plain = Zeroizing::new(opened.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not what was sealed"))?);
            (self.at, self.next, self.left) = (0, self.next + 1, self.left - sealed.len() as u64);
        }
        let n = buf.len().min(self.plain.len() - self.at);
        buf[..n].copy_from_slice(&self.plain[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// A stranger's name for a file, as one that is safe on every system: no
/// folder, nothing hidden, nothing that shows it as another kind of file.
pub fn safe_name(given: &str) -> String {
    let last = given.rsplit(['/', '\\']).next().unwrap_or_default();
    // marks that turn the direction of writing make "gpj.exe" read "exe.jpg"
    let unseen = |c: char| c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}');
    let clean: String = last.chars().filter(|c| !unseen(*c)).map(|c| if "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let edges = |c: char| c == '.' || c.is_whitespace();
    let name = clean.trim_start_matches(edges).trim_end_matches(edges);
    let (stem, end) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() <= 20 => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let mut most = stem.len().min(LONGEST - end.len());
    while !stem.is_char_boundary(most) {
        most -= 1;
    }
    let stem = stem[..most].trim_end_matches(edges);
    // Windows takes these for devices, whatever comes after the first dot
    let first = stem.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let device = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (first.strip_prefix("COM").or(first.strip_prefix("LPT"))).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)));
    match stem {
        "" => format!("file{end}"),
        _ if device => format!("_{stem}{end}"),
        _ => format!("{stem}{end}"),
    }
}
