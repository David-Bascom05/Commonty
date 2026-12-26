//! A link: `https://<site>/#<version><secret>`. A browser sends nothing after
//! the `#` to anyone. The version says how everything else is done, the rounds
//! a password goes through too: it comes with the link, never from a box. The
//! link names no member, so two of them do not show that they are one person's. All keys are made from the secret where the link is
//! opened, with what every browser has built in.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub type Key = [u8; 32];

/// The first byte after the `#`: this module and `seal` as they are. Another
/// way of sealing, or other rounds, is another version.
pub const VERSION: u8 = 1;

/// Rounds of PBKDF2-HMAC-SHA256 a password goes through.
pub const ROUNDS: u32 = 600_000;

#[derive(Clone, PartialEq, Eq)]
pub struct Link {
    secret: Zeroizing<Key>,
}

/// What a link opens. A box is told `id`, and `proof` where there is a
/// password; `list` never leaves the browser or the member's device.
pub struct Keys {
    pub id: Key,
    pub list: Zeroizing<Key>,
    /// Only with a password: shows the box that it is known.
    pub proof: Option<Key>,
}

fn derived(from: &[u8], what: &str) -> Key {
    let mut out = [0; 32];
    // 32 bytes is far within what HKDF gives
    let _ = Hkdf::<Sha256>::new(None, from).expand(format!("commonty link v1 {what}").as_bytes(), &mut out);
    out
}

// PBKDF2's first block, which is all 32 bytes need
fn stretched(password: &str, salt: &Key) -> Zeroizing<Key> {
    // HMAC takes a key of any length
    let Ok(keyed) = Hmac::<Sha256>::new_from_slice(password.as_bytes()) else { return Zeroizing::default() };
    let once = |bytes: &[u8]| -> Key {
        let mut mac = keyed.clone();
        mac.update(bytes);
        mac.finalize().into_bytes().into()
    };
    let mut last = Zeroizing::new(once(&[salt.as_slice(), &1u32.to_be_bytes()].concat()));
    let mut out = last.clone();
    for _ in 1..ROUNDS {
        *last = once(last.as_slice());
        out.iter_mut().zip(last.iter()).for_each(|(o, l)| *o ^= l);
    }
    out
}

impl Link {
    pub fn new() -> Result<Link, String> {
        let mut secret = Zeroizing::new([0; 32]);
        getrandom::getrandom(secret.as_mut_slice()).map_err(|e| e.to_string())?;
        Ok(Link { secret })
    }

    /// `site` is the links site's name, such as `links.example.org`.
    pub fn address(&self, site: &str) -> Zeroizing<String> {
        let mut all = Zeroizing::new([VERSION; 33]);
        all[1..].copy_from_slice(self.secret.as_slice());
        Zeroizing::new(format!("https://{site}/#{}", URL_SAFE_NO_PAD.encode(all.as_slice())))
    }

    /// The link in an address, whatever site it names. None for a version made
    /// after this.
    pub fn read(address: &str) -> Option<Link> {
        let (_, after) = address.split_once('#')?;
        let all = Zeroizing::new(URL_SAFE_NO_PAD.decode(after).ok()?);
        let (version, secret) = all.split_first()?;
        (*version == VERSION).then(|| secret.try_into().ok().map(|s| Link { secret: Zeroizing::new(s) }))?
    }

    /// The box's name for it: says nothing of the secret.
    pub fn id(&self) -> Key {
        derived(self.secret.as_slice(), "id")
    }

    /// With a password this takes most of a second, on purpose. The password
    /// is taken as Unicode's NFC form, which the caller sees to.
    pub fn keys(&self, password: Option<&str>) -> Keys {
        let id = self.id();
        let Some(password) = password else {
            return Keys { id, list: Zeroizing::new(derived(self.secret.as_slice(), "list")), proof: None };
        };
        let salt = derived(self.secret.as_slice(), "password salt");
        let mut both = Zeroizing::new([0; 64]);
        both[..32].copy_from_slice(self.secret.as_slice());
        both[32..].copy_from_slice(stretched(password, &salt).as_slice());
        Keys {
            id,
            list: Zeroizing::new(derived(both.as_slice(), "list with password")),
            proof: Some(derived(both.as_slice(), "proof")),
        }
    }
}

impl Keys {
    /// What a box checks a proof against.
    pub fn lock(&self) -> Option<Key> {
        self.proof.as_ref().map(locks)
    }
}

pub fn locks(proof: &Key) -> Key {
    Sha256::digest(proof).into()
}
