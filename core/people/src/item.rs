//! What one person's device sends another person: an ask, a yes, a
//! withdrawal, an end, or, between friends, the game servers, the name and the
//! picture shown to them and a wish to join a server. Sealed to the other account's published mail key,
//! with the sender's name and signature inside, so what carries or keeps it
//! reads neither. Every item is `SEALED` bytes long, whatever it says.

use crate::{Facts, Id, Key};
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

/// The length of every sealed item
pub const SEALED: usize = 4096;
// what a sealed box adds: the one-time public key and the tag
const OVERHEAD: usize = 32 + 16;
const PLAIN: usize = SEALED - OVERHEAD;
const CONTEXT: &[u8] = b"commonty people item v1\0";
const VERSION: u8 = 1;
const HEAD: usize = 1 + 1 + 32 + 32 + 16 + 8 + 32;
const FULL: usize = HEAD + 32 + 64;
/// The longest text an item takes
pub const MOST_TEXT: usize = PLAIN - FULL - 2;

/// A key that may write to one inbox and do nothing else. Its public half is
/// what the box knows; who holds the seed may write
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pass(pub [u8; 32]);

impl Pass {
    pub fn new() -> Result<Pass, String> {
        crate::random().map(Pass)
    }
    pub fn key(&self) -> SigningKey {
        SigningKey::from_bytes(&self.0)
    }
    pub fn public(&self) -> Key {
        self.key().verifying_key().to_bytes()
    }
}

// never printed: it is a key
impl std::fmt::Debug for Pass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pass(..)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Say {
    /// may we be friends; the pass answers it
    Ask(Pass),
    /// yes, to an ask or a link; the pass is what the other writes with
    Yes(Pass),
    /// the ask is taken back
    Withdrawn,
    /// no longer friends
    Ended,
    /// to a friend: every game server shown to them, in the text beside it
    /// (servers.rs), whose hash this is
    Servers([u8; 32]),
    /// to a friend: let me join the server you showed me under this id
    Join([u8; 32]),
    /// to a friend: the name and picture shown to them, in the text beside it
    /// (face.rs), whose hash this is
    Face([u8; 32]),
    /// to a friend: you are my recovery contact (recovery-contacts.md); the text
    /// beside it, whose hash this is, holds the keys to answer with
    Contact([u8; 32]),
}

impl Say {
    fn parts(&self) -> (u8, [u8; 32]) {
        match self {
            Say::Ask(p) => (1, p.0),
            Say::Yes(p) => (2, p.0),
            Say::Withdrawn => (3, [0; 32]),
            Say::Ended => (4, [0; 32]),
            Say::Servers(h) => (5, *h),
            Say::Join(id) => (6, *id),
            Say::Face(h) => (7, *h),
            Say::Contact(h) => (8, *h),
        }
    }
    fn of(kind: u8, pass: [u8; 32]) -> Option<Say> {
        Some(match kind {
            1 => Say::Ask(Pass(pass)),
            2 => Say::Yes(Pass(pass)),
            3 if pass == [0; 32] => Say::Withdrawn,
            4 if pass == [0; 32] => Say::Ended,
            5 => Say::Servers(pass),
            6 => Say::Join(pass),
            7 => Say::Face(pass),
            8 => Say::Contact(pass),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub from: Key,
    pub to: Key,
    /// the ask, or the link, it belongs to
    pub id: Id,
    /// the sender's time, in seconds
    pub at: u64,
    pub say: Say,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// no key of this account opens it
    NotOurs,
    Malformed,
    /// sealed to this account but written for another
    ToAnother,
    /// from this account itself
    FromSelf,
    /// not signed by a device of the account it names
    BadSignature,
    /// the sender is no member
    NotPerson,
    /// dated ahead of the clock
    Ahead,
}

impl Item {
    // whether `text` is what this item says goes beside it
    fn fits(&self, text: &[u8]) -> bool {
        match self.say {
            Say::Servers(h) | Say::Face(h) | Say::Contact(h) => !text.is_empty() && blake3::hash(text) == h,
            _ => text.is_empty(),
        }
    }

    fn head(&self) -> Vec<u8> {
        let (kind, pass) = self.say.parts();
        let mut w = Vec::with_capacity(PLAIN);
        w.push(VERSION);
        w.push(kind);
        w.extend_from_slice(&self.from);
        w.extend_from_slice(&self.to);
        w.extend_from_slice(&self.id);
        w.extend_from_slice(&self.at.to_be_bytes());
        w.extend_from_slice(&pass);
        w
    }

    /// Signed by a device of the sender (`device`, and how it signs) and
    /// sealed to `mail_key`, the other account's published mail key
    pub fn seal(&self, mail_key: &Key, device: &Key, sign: &dyn Fn(&[u8]) -> [u8; 64]) -> Result<Vec<u8>, String> {
        self.seal_with(b"", mail_key, device, sign)
    }

    /// The same with the text of `Say::Servers`, `Say::Face` or `Say::Contact`. The signature covers its hash
    pub fn seal_with(&self, text: &[u8], mail_key: &Key, device: &Key, sign: &dyn Fn(&[u8]) -> [u8; 64]) -> Result<Vec<u8>, String> {
        if text.len() > MOST_TEXT || !self.fits(text) {
            return Err("that text is not this item's".into());
        }
        let mut plain = self.head();
        let sig = sign(&[CONTEXT, &plain].concat());
        plain.extend_from_slice(device);
        plain.extend_from_slice(&sig);
        if !text.is_empty() {
            plain.extend_from_slice(&(text.len() as u16).to_be_bytes());
            plain.extend_from_slice(text);
        }
        plain.resize(PLAIN, 0);
        crypto_box::PublicKey::from_bytes(*mail_key)
            .seal(&mut crypto_box::aead::OsRng, &plain)
            .map_err(|_| "it could not be sealed".to_string())
    }

    /// Opened with whichever of the account's mail secrets fits (newest
    /// first), and only when it is what it says
    pub fn open(sealed: &[u8], secrets: &[[u8; 32]], me: &Key, facts: &dyn Facts, now: u64) -> Result<Item, Refused> {
        Item::open_with(sealed, secrets, me, facts, now).map(|(item, _)| item)
    }

    /// The same, and the text beside it
    pub fn open_with(sealed: &[u8], secrets: &[[u8; 32]], me: &Key, facts: &dyn Facts, now: u64) -> Result<(Item, Vec<u8>), Refused> {
        if sealed.len() != SEALED {
            return Err(Refused::Malformed);
        }
        let plain = secrets
            .iter()
            .find_map(|s| crypto_box::SecretKey::from_bytes(*s).unseal(sealed).ok())
            .ok_or(Refused::NotOurs)?;
        let (item, text) = Item::read(&plain).ok_or(Refused::Malformed)?;
        if item.to != *me {
            return Err(Refused::ToAnother);
        }
        if item.from == *me {
            return Err(Refused::FromSelf);
        }
        let device = arr::<32>(&plain, HEAD);
        let sig = Signature::from_bytes(&arr::<64>(&plain, HEAD + 32));
        VerifyingKey::from_bytes(&device)
            .and_then(|k| k.verify_strict(&[CONTEXT, &plain[..HEAD]].concat(), &sig))
            .map_err(|_| Refused::BadSignature)?;
        if !facts.is_person(&item.from) {
            return Err(Refused::NotPerson);
        }
        if !facts.has_device(&item.from, &device) {
            return Err(Refused::BadSignature);
        }
        if item.at > now + crate::SKEW {
            return Err(Refused::Ahead);
        }
        Ok((item, text))
    }

    fn read(p: &[u8]) -> Option<(Item, Vec<u8>)> {
        if p.len() != PLAIN || p[0] != VERSION {
            return None;
        }
        let item = Item {
            from: arr(p, 2),
            to: arr(p, 34),
            id: arr(p, 66),
            at: u64::from_be_bytes(arr(p, 82)),
            say: Say::of(p[1], arr(p, 90))?,
        };
        let len = usize::from(u16::from_be_bytes(arr(p, FULL)));
        let text = p.get(FULL + 2..FULL + 2 + len)?;
        let rest = &p[FULL + 2 + len..];
        (item.fits(text) && rest.iter().all(|b| *b == 0)).then(|| (item, text.to_vec()))
    }
}

// only called on a plaintext of PLAIN bytes, with places inside FULL
fn arr<const N: usize>(p: &[u8], at: usize) -> [u8; N] {
    let mut out = [0u8; N];
    out.copy_from_slice(&p[at..at + N]);
    out
}
