// The signed records a repository is made of, beside its packs: a tip record
// per push to a branch or tag, and the repository's own record (who owns it,
// its name, whether it is public, its description). Each is signed by a
// device of the owner's account and named by the hash of its bytes, so it is
// written once and never changed; readers fold all they hold
// (commonty_git_core::tips).

use commonty_git_core::name::{ref_ok, repo_ok, topic_ok};
use commonty_git_core::tips::{Id, Tip};
use commonty_storage::codec::{Reader, Writer};
use commonty_storage::keys::{KeySigner, Signers};
use ed25519_dalek::{Signature, VerifyingKey};

pub type Key = [u8; 32];

const TIP_MAGIC: &[u8; 4] = b"CGT1";
const TIP_CONTEXT: &[u8] = b"commonty git tip v1\0";
const META_MAGIC: &[u8; 4] = b"CGM1";
const META_CONTEXT: &[u8] = b"commonty git repository v1\0";
pub const MOST_DESCRIPTION: usize = 350;
pub const MOST_TOPICS: usize = 20;
pub const MOST_SETTLES: usize = 64;
const MOST_USERNAME: usize = 39;

pub fn hex(b: &[u8]) -> String {
    commonty_storage::stripe::hex(b)
}

pub fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    commonty_storage::stripe::unhex(s)
}

// a git object id as git prints it: 40 (SHA-1) or 64 (SHA-256) lowercase hex digits
pub fn oid_ok(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn id_of(bytes: &[u8]) -> Id {
    *blake3::hash(bytes).as_bytes()
}

fn verify(signer: &Key, message: &[u8], sig: &[u8; 64]) -> bool {
    VerifyingKey::from_bytes(signer)
        .and_then(|k| k.verify_strict(message, &Signature::from_bytes(sig)))
        .is_ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TipRecord {
    // the owner's root key and the repository: a record counts nowhere else
    pub owner: Key,
    pub repo: String,
    pub refname: String,
    pub seq: u64,
    pub prev: Option<Id>,
    pub settles: Vec<Id>,
    // the commit (or tag object) it points at; none for a deleted ref
    pub target: Option<String>,
    // the push overwrote what was there, on purpose
    pub force: bool,
    // the device's clock, for people to read only
    pub time: u64,
    pub signer: Key,
    pub sig: [u8; 64],
}

impl TipRecord {
    fn body(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(TIP_MAGIC);
        w.raw(&self.owner);
        w.str(&self.repo);
        w.str(&self.refname);
        w.u64(self.seq);
        match &self.prev {
            Some(p) => {
                w.u8(1);
                w.raw(p);
            }
            None => w.u8(0),
        }
        w.u64(self.settles.len() as u64);
        for s in &self.settles {
            w.raw(s);
        }
        w.str(self.target.as_deref().unwrap_or(""));
        w.bool(self.force);
        w.u64(self.time);
        w.raw(&self.signer);
        w.buf
    }

    pub fn sign(mut self, key: &dyn KeySigner) -> TipRecord {
        self.signer = key.public();
        let mut m = TIP_CONTEXT.to_vec();
        m.extend_from_slice(&self.body());
        self.sig = key.sign(&m);
        self
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.body();
        b.extend_from_slice(&self.sig);
        b
    }

    pub fn decode(bytes: &[u8]) -> Option<TipRecord> {
        let mut r = Reader::new(bytes);
        if r.raw(4).ok()? != TIP_MAGIC {
            return None;
        }
        let owner = r.hash().ok()?;
        let repo = r.string().ok()?;
        let refname = r.string().ok()?;
        let seq = r.u64().ok()?;
        let prev = match r.u8().ok()? {
            0 => None,
            1 => Some(r.hash().ok()?),
            _ => return None,
        };
        let n = r.count(32).ok()?;
        if n > MOST_SETTLES {
            return None;
        }
        let mut settles = Vec::with_capacity(n);
        for _ in 0..n {
            settles.push(r.hash().ok()?);
        }
        let target = r.string().ok()?;
        let force = r.bool().ok()?;
        let time = r.u64().ok()?;
        let signer = r.hash().ok()?;
        let sig: [u8; 64] = r.raw(64).ok()?.try_into().ok()?;
        if !r.done() {
            return None;
        }
        let rec = TipRecord {
            owner,
            repo,
            refname,
            seq,
            prev,
            settles,
            target: (!target.is_empty()).then_some(target),
            force,
            time,
            signer,
            sig,
        };
        // only what encodes back to the very bytes: one record, one id
        (rec.encode() == bytes).then_some(rec)
    }

    // Whether this record counts for `owner`'s repository `repo`: well
    // formed, and signed by its root or a device its account lists now.
    pub fn valid(&self, owner: &Key, repo: &str, signers: &Signers) -> bool {
        let mut m = TIP_CONTEXT.to_vec();
        m.extend_from_slice(&self.body());
        self.owner == *owner
            && self.repo == repo
            && repo_ok(repo.as_bytes())
            && ref_ok(self.refname.as_bytes())
            && self.seq > 0
            && self.target.as_deref().is_none_or(oid_ok)
            && signers.accepts(&self.signer)
            && verify(&self.signer, &m, &self.sig)
    }

    pub fn tip(&self, id: Id) -> Tip {
        Tip {
            id,
            seq: self.seq,
            prev: self.prev,
            settles: self.settles.clone(),
            live: self.target.is_some(),
        }
    }
}

// The repository's own record. The newest (by sequence, then id) counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub owner: Key,
    pub repo: String,
    // the owner's username, as the names log has it
    pub username: String,
    pub public: bool,
    pub description: String,
    pub topics: Vec<String>,
    pub default_branch: String,
    pub seq: u64,
    pub time: u64,
    pub signer: Key,
    pub sig: [u8; 64],
}

impl Meta {
    pub fn new(owner: Key, repo: &str, username: &str) -> Meta {
        Meta {
            owner,
            repo: repo.to_string(),
            username: username.to_string(),
            public: false,
            description: String::new(),
            topics: vec![],
            default_branch: "main".into(),
            seq: 0,
            time: 0,
            signer: [0; 32],
            sig: [0; 64],
        }
    }

    fn body(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(META_MAGIC);
        w.raw(&self.owner);
        w.str(&self.repo);
        w.str(&self.username);
        w.bool(self.public);
        w.str(&self.description);
        w.u64(self.topics.len() as u64);
        for t in &self.topics {
            w.str(t);
        }
        w.str(&self.default_branch);
        w.u64(self.seq);
        w.u64(self.time);
        w.raw(&self.signer);
        w.buf
    }

    pub fn sign(mut self, key: &dyn KeySigner) -> Meta {
        self.signer = key.public();
        let mut m = META_CONTEXT.to_vec();
        m.extend_from_slice(&self.body());
        self.sig = key.sign(&m);
        self
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.body();
        b.extend_from_slice(&self.sig);
        b
    }

    pub fn decode(bytes: &[u8]) -> Option<Meta> {
        let mut r = Reader::new(bytes);
        if r.raw(4).ok()? != META_MAGIC {
            return None;
        }
        let owner = r.hash().ok()?;
        let repo = r.string().ok()?;
        let username = r.string().ok()?;
        let public = r.bool().ok()?;
        let description = r.string().ok()?;
        let n = r.count(8).ok()?;
        if n > MOST_TOPICS {
            return None;
        }
        let mut topics = Vec::with_capacity(n);
        for _ in 0..n {
            topics.push(r.string().ok()?);
        }
        let default_branch = r.string().ok()?;
        let seq = r.u64().ok()?;
        let time = r.u64().ok()?;
        let signer = r.hash().ok()?;
        let sig: [u8; 64] = r.raw(64).ok()?.try_into().ok()?;
        if !r.done() {
            return None;
        }
        let m = Meta {
            owner,
            repo,
            username,
            public,
            description,
            topics,
            default_branch,
            seq,
            time,
            signer,
            sig,
        };
        (m.encode() == bytes).then_some(m)
    }

    pub fn valid(&self, owner: &Key, repo: &str, signers: &Signers) -> bool {
        let mut m = META_CONTEXT.to_vec();
        m.extend_from_slice(&self.body());
        self.owner == *owner
            && self.repo == repo
            && repo_ok(repo.as_bytes())
            && username_shape(&self.username)
            && self.description.chars().count() <= MOST_DESCRIPTION
            && !self.description.chars().any(|c| c.is_control())
            && self.topics.iter().all(|t| topic_ok(t.as_bytes()))
            && ref_ok(format!("refs/heads/{}", self.default_branch).as_bytes())
            && self.seq > 0
            && signers.accepts(&self.signer)
            && verify(&self.signer, &m, &self.sig)
    }
}

// the shape of a username (accounts.md): 2 to 39 of a-z, 0-9 and '-'. Who
// holds it is the names log's to say, checked where it matters (the box).
pub fn username_shape(s: &str) -> bool {
    (2..=MOST_USERNAME).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
}

// the newest of several records of one repository
pub fn newest_meta(all: Vec<(Id, Meta)>) -> Option<(Id, Meta)> {
    all.into_iter()
        .max_by(|(ia, a), (ib, b)| (a.seq, ia).cmp(&(b.seq, ib)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    fn key(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }

    fn signers(owner: &SigningKey, devices: &[&SigningKey]) -> Signers {
        Signers {
            owner: owner.verifying_key().to_bytes(),
            root: Some(owner.verifying_key().to_bytes()),
            devices: devices.iter().map(|d| d.verifying_key().to_bytes()).collect(),
        }
    }

    fn rec(owner: &Key) -> TipRecord {
        TipRecord {
            owner: *owner,
            repo: "demo".into(),
            refname: "refs/heads/main".into(),
            seq: 3,
            prev: Some([7; 32]),
            settles: vec![[8; 32]],
            target: Some("a".repeat(40)),
            force: true,
            time: 99,
            signer: [0; 32],
            sig: [0; 64],
        }
    }

    #[test]
    fn a_tip_record_checks_out_only_as_signed() {
        let (root, dev, other) = (key(1), key(2), key(3));
        let owner = root.verifying_key().to_bytes();
        let s = signers(&root, &[&dev]);
        let r = rec(&owner).sign(&dev);
        let bytes = r.encode();
        let back = TipRecord::decode(&bytes).unwrap();
        assert_eq!(back, r);
        assert!(back.valid(&owner, "demo", &s));
        // another repository, another owner, a device the account does not list
        assert!(!back.valid(&owner, "other", &s));
        assert!(!back.valid(&[9; 32], "demo", &s));
        assert!(!rec(&owner).sign(&other).valid(&owner, "demo", &s));
        // any changed byte
        for at in [5, 40, bytes.len() - 70, bytes.len() - 1] {
            let mut bad = bytes.clone();
            bad[at] ^= 1;
            assert!(TipRecord::decode(&bad).is_none_or(|b| !b.valid(&owner, "demo", &s)));
        }
        // a record moved to another seq is not signed
        let mut moved = r.clone();
        moved.seq = 4;
        assert!(!moved.valid(&owner, "demo", &s));
        let mut bad_target = rec(&owner);
        bad_target.target = Some("../../etc".into());
        assert!(!bad_target.sign(&dev).valid(&owner, "demo", &s));
    }

    #[test]
    fn the_repository_record_checks_out_only_as_signed() {
        let (root, dev) = (key(1), key(2));
        let owner = root.verifying_key().to_bytes();
        let s = signers(&root, &[&dev]);
        let mut m = Meta::new(owner, "demo", "ann");
        m.public = true;
        m.description = "A demo".into();
        m.topics = vec!["rust".into(), "git".into()];
        m.seq = 1;
        let m = m.sign(&dev);
        let back = Meta::decode(&m.encode()).unwrap();
        assert!(back.valid(&owner, "demo", &s));
        let mut changed = back.clone();
        changed.public = false;
        assert!(!changed.valid(&owner, "demo", &s));
        let mut bad = Meta::new(owner, "demo", "Ann");
        bad.seq = 1;
        assert!(!bad.sign(&dev).valid(&owner, "demo", &s));
        assert!(username_shape("ann") && !username_shape("a") && !username_shape("a--b"));
    }
}
