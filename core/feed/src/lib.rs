//! The live change feed (docs/design/feed.md). A box that stores a change in
//! a space sends a tiny signal, the space and a sequence number, to the
//! devices that follow that space on it and may read it; the devices fetch
//! only what changed. Boxes tell each other of changes for the spaces their
//! followers want. A device that is away is woken through the storage
//! Worker, with an empty push or a signal sealed to it.
//!
//! A signal grants nothing and says nothing a reader could not see: it only
//! makes a device look, and the device reads from storage as always.

pub mod follow;
pub mod hub;
pub mod local;
pub mod notify;
pub mod wake;
pub mod wire;

pub use follow::{Event, Follower, FollowerConfig};
pub use hub::{Gate, Hub};
pub use wake::{Wake, WakeItem};

/// The protocol on the transport, for devices and boxes alike
pub const ALPN: &[u8] = b"commonty/feed/1";

/// A space's feed id: a hash of its storage prefix
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SpaceId(pub [u8; 32]);

impl SpaceId {
    pub fn of(prefix: &str) -> SpaceId {
        SpaceId(blake3::derive_key("commonty feed space v1", prefix.as_bytes()))
    }
}

impl std::fmt::Debug for SpaceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SpaceId({})", hex::encode(&self.0[..6]))
    }
}

/// Which service should look
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Topic {
    /// the catalog marks: files, photos, settings
    Files = 1,
    Mail = 2,
    Git = 3,
    Ci = 4,
    /// a shared namespace's heads and manifests
    Shared = 5,
    /// the account chain
    Account = 6,
    /// a controller event for the owner
    Notice = 7,
}

impl Topic {
    pub fn from(v: u8) -> Option<Topic> {
        Some(match v {
            1 => Topic::Files,
            2 => Topic::Mail,
            3 => Topic::Git,
            4 => Topic::Ci,
            5 => Topic::Shared,
            6 => Topic::Account,
            7 => Topic::Notice,
            _ => return None,
        })
    }

    /// what a phone may say while locked: the topic alone
    pub fn words(self) -> &'static str {
        match self {
            Topic::Files => "Files changed",
            Topic::Mail => "New mail",
            Topic::Git => "A repository changed",
            Topic::Ci => "A CI job changed",
            Topic::Shared => "Something shared changed",
            Topic::Account => "Your account changed",
            Topic::Notice => "Something needs a look",
        }
    }
}

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn segment_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s != "." && s != ".." && s.bytes().all(|b| b.is_ascii_graphic() && b != b'/')
}

/// A stored name's space prefix and the rest: "o/<owner>/" for an account's
/// own storage, "s/<record>/<service>/<thing>/" for a shared namespace
pub fn split(name: &str) -> Option<(&str, &str)> {
    if let Some(rest) = name.strip_prefix("o/") {
        let (owner, _) = rest.split_once('/')?;
        return hex64(owner).then(|| name.split_at(2 + owner.len() + 1));
    }
    if name.starts_with("s/") {
        let mut at = 2;
        for _ in 0..3 {
            let seg = name[at..].split('/').next()?;
            if !segment_ok(seg) || name.len() <= at + seg.len() {
                return None;
            }
            at += seg.len() + 1;
        }
        return Some(name.split_at(at));
    }
    None
}

/// A prefix as `split` gives it, and nothing else
pub fn prefix_ok(prefix: &str) -> bool {
    prefix.len() <= 512 && split(prefix).is_some_and(|(p, rest)| p == prefix && rest.is_empty())
}

/// The signal a stored name makes, if any. Pieces and stripe records make
/// none: an index entry or a head that names them always comes after.
pub fn topic_of(name: &str) -> Option<(&str, Topic)> {
    let (prefix, inner) = split(name)?;
    let top = inner.split('/').next().unwrap_or("");
    let topic = if prefix.starts_with("s/") {
        match top {
            "pieces" | "stripes" | "chunks" | "incoming" => return None,
            _ => Topic::Shared,
        }
    } else {
        match top {
            "index" => Topic::Files,
            // what a device wrote, not who may write or what was folded
            // (docs/design/records.md, Boxes)
            "records" if inner.split('/').nth(2) == Some("l") => Topic::Files,
            "mail" | "mailbox" => Topic::Mail,
            "git" | "repos" => Topic::Git,
            "ci" => Topic::Ci,
            "account" | "account-head" => Topic::Account,
            "notice" => Topic::Notice,
            // something another person left (docs/design/people.md); the
            // owner's own lists beside it are no news
            "people" if inner.starts_with("people/in/") => Topic::Notice,
            _ => return None,
        }
    };
    Some((prefix, topic))
}

/// A change's id, the same on every box that stores it: boxes that are told
/// of one change twice make one signal of it
pub fn change_id(name: &str, body: &[u8]) -> [u8; 16] {
    let mut h = blake3::Hasher::new_derive_key("commonty feed change v1");
    h.update(&(name.len() as u64).to_le_bytes());
    h.update(name.as_bytes());
    h.update(body);
    let mut out = [0u8; 16];
    out.copy_from_slice(&h.finalize().as_bytes()[..16]);
    out
}

/// A signal as it goes through Cloudflare: sealed to one device's X25519
/// key, so only that device reads which space changed
pub fn seal_signal(to: &[u8; 32], space: &SpaceId, seq: u64, topic: Topic) -> Option<Vec<u8>> {
    let mut plain = Vec::with_capacity(41);
    plain.extend_from_slice(&space.0);
    plain.extend_from_slice(&seq.to_le_bytes());
    plain.push(topic as u8);
    crypto_box::PublicKey::from_bytes(*to).seal(&mut crypto_box::aead::OsRng, &plain).ok()
}

/// The other way, with the device's X25519 secret
pub fn open_signal(secret: &[u8; 32], sealed: &[u8]) -> Option<(SpaceId, u64, Topic)> {
    parse_signal(&crypto_box::SecretKey::from_bytes(*secret).unseal(sealed).ok()?)
}

/// A signal opened elsewhere (a device key that unseals for itself)
pub fn parse_signal(plain: &[u8]) -> Option<(SpaceId, u64, Topic)> {
    if plain.len() != 41 {
        return None;
    }
    let mut space = [0u8; 32];
    space.copy_from_slice(&plain[..32]);
    let seq = u64::from_le_bytes(plain[32..40].try_into().ok()?);
    Some((SpaceId(space), seq, Topic::from(plain[40])?))
}

/// What a device signs to open its fallback socket at the storage Worker
/// (`/feed/socket`), when it reaches no box: bound to that Worker's origin
/// and to a challenge it issued (`/feed/challenge`, good for a minute)
pub fn socket_message(origin: &str, device: &[u8; 32], challenge: &str) -> Vec<u8> {
    format!("commonty feed socket v1\n{origin}\n{}\n{challenge}", hex::encode(device)).into_bytes()
}

pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("the system's random numbers");
    b
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_give_their_space_and_topic() {
        let o = "o/".to_string() + &"ab".repeat(32) + "/";
        assert_eq!(topic_of(&format!("{o}index/dev.1")), Some((o.as_str(), Topic::Files)));
        assert_eq!(topic_of(&format!("{o}records/ab/l/cd/00-ef")), Some((o.as_str(), Topic::Files)));
        for quiet in ["records/ab/p/cd", "records/ab/access/00", "records/ab/settled/00-ef", "records/ab/cp/0-none"] {
            assert_eq!(topic_of(&format!("{o}{quiet}")), None);
        }
        assert_eq!(topic_of(&format!("{o}mail/x")), Some((o.as_str(), Topic::Mail)));
        assert_eq!(topic_of(&format!("{o}repos/r/tip")), Some((o.as_str(), Topic::Git)));
        assert_eq!(topic_of(&format!("{o}people/in/a.x")), Some((o.as_str(), Topic::Notice)));
        assert_eq!(topic_of(&format!("{o}people/passes")), None);
        assert_eq!(topic_of(&format!("{o}pieces/ab/x.2-1.0")), None);
        assert_eq!(topic_of(&format!("{o}stripes/x")), None);
        assert_eq!(topic_of("o/AB/index/x"), None);
        assert_eq!(topic_of("x/index"), None);
        let s = "s/rec/photos/album1/";
        assert_eq!(topic_of("s/rec/photos/album1/head"), Some((s, Topic::Shared)));
        assert_eq!(topic_of("s/rec/photos/album1/pieces/x"), None);
        assert_eq!(topic_of("s/rec/photos/"), None);
        assert_eq!(topic_of("s/rec/../album/head"), None);
        assert!(prefix_ok(&o));
        assert!(prefix_ok(s));
        assert!(!prefix_ok("s/rec/photos/album1/head"));
        assert!(!prefix_ok("o/zz/"));
    }

    #[test]
    fn a_sealed_signal_opens_only_for_its_device() {
        let secret = [7u8; 32];
        let public = crypto_box::SecretKey::from_bytes(secret).public_key().to_bytes();
        let space = SpaceId::of("s/a/b/c/");
        let sealed = seal_signal(&public, &space, 9, Topic::Mail).unwrap();
        assert_eq!(open_signal(&secret, &sealed), Some((space, 9, Topic::Mail)));
        assert_eq!(open_signal(&[8u8; 32], &sealed), None);
        // nothing of the space shows
        assert!(!sealed.windows(32).any(|w| w == space.0));
    }
}
