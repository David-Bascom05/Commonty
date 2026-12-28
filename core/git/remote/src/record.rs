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
use std::collections::{BTreeMap, BTreeSet};

pub type Key = [u8; 32];

const TIP_MAGIC: &[u8; 4] = b"CGT1";
// with what branch protection needs (Protection), after the time
const TIP_MAGIC_PROTECTED: &[u8; 4] = b"CGT2";
pub const MOST_RULES: usize = 100;
const TIP_CONTEXT: &[u8] = b"commonty git tip v1\0";
const META_MAGIC: &[u8; 4] = b"CGM1";
// the same with the repository's opaque id (git.md, Numbers) after the default branch
const META_MAGIC_RID: &[u8; 4] = b"CGM2";
// a fork's record: whether it has an id, then where it was forked from
const META_MAGIC_FORK: &[u8; 4] = b"CGM3";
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
    pub protection: Protection,
    pub signer: Key,
    pub sig: [u8; 64],
}

// What a push says for branch protection (git.md, Branch protection), signed
// with it: the pull request it merges, the ruleset writes it was judged by
// (every one the pushing device held), and the rules it passed over by
// bypass, so everyone sees who bypassed what.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Protection {
    pub pull: u64,
    pub rules: Vec<commonty_git_core::collab::Ref>,
    pub bypassed: Vec<(String, u8)>,
}

impl Protection {
    pub fn is_empty(&self) -> bool {
        *self == Protection::default()
    }
}

impl TipRecord {
    fn body(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(if self.protection.is_empty() { TIP_MAGIC } else { TIP_MAGIC_PROTECTED });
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
        if !self.protection.is_empty() {
            let p = &self.protection;
            w.u64(p.pull);
            w.u64(p.rules.len() as u64);
            for r in &p.rules {
                w.raw(&r.batch);
                w.u64(r.index as u64);
            }
            w.u64(p.bypassed.len() as u64);
            for (name, rule) in &p.bypassed {
                w.str(name);
                w.u8(*rule);
            }
        }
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
        let magic = r.raw(4).ok()?;
        let protected = magic == TIP_MAGIC_PROTECTED;
        if magic != TIP_MAGIC && !protected {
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
        let mut protection = Protection::default();
        if protected {
            protection.pull = r.u64().ok()?;
            let n = r.count(17).ok()?;
            if n > MOST_RULES {
                return None;
            }
            for _ in 0..n {
                let batch: [u8; 16] = r.raw(16).ok()?.try_into().ok()?;
                let index = r.u64().ok()?;
                if index > u16::MAX as u64 {
                    return None;
                }
                protection.rules.push(commonty_git_core::collab::Ref { batch, index: index as u16 });
            }
            let n = r.count(2).ok()?;
            if n > MOST_RULES {
                return None;
            }
            for _ in 0..n {
                let name = r.string().ok()?;
                let rule = r.u8().ok()?;
                protection.bypassed.push((name, rule));
            }
        }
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
            protection,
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
            && commonty_git_core::name::same_repo(&self.repo, repo)
            && repo_ok(repo.as_bytes())
            && ref_ok(self.refname.as_bytes())
            && self.seq > 0
            && self.target.as_deref().is_none_or(oid_ok)
            && signers.counts(&self.signer, || id_of(&self.encode()))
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
    // the repository's opaque id: random, made with its first issue or pull
    // request and kept through renames; the counter knows it by this alone
    pub rid: Option<[u8; 16]>,
    // the repository this one is a fork of (git.md, Forks)
    pub fork_of: Option<ForkOf>,
    pub seq: u64,
    pub time: u64,
    pub signer: Key,
    pub sig: [u8; 64],
}

// Where a fork came from: the original's owner (their storage key), their
// username and the repository, as the fork's owner signed it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkOf {
    pub owner: Key,
    pub username: String,
    pub repo: String,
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
            rid: None,
            fork_of: None,
            seq: 0,
            time: 0,
            signer: [0; 32],
            sig: [0; 64],
        }
    }

    fn body(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(match (&self.fork_of, &self.rid) {
            (Some(_), _) => META_MAGIC_FORK,
            (None, Some(_)) => META_MAGIC_RID,
            (None, None) => META_MAGIC,
        });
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
        if let Some(f) = &self.fork_of {
            w.bool(self.rid.is_some());
            if let Some(r) = &self.rid {
                w.raw(r);
            }
            w.raw(&f.owner);
            w.str(&f.username);
            w.str(&f.repo);
        } else if let Some(r) = &self.rid {
            w.raw(r);
        }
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
        let magic = r.raw(4).ok()?;
        let fork = magic == META_MAGIC_FORK;
        let with_rid = magic == META_MAGIC_RID;
        if magic != META_MAGIC && !with_rid && !fork {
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
        let (rid, fork_of) = if fork {
            let rid = if r.bool().ok()? { Some(r.raw(16).ok()?.try_into().ok()?) } else { None };
            let owner = r.hash().ok()?;
            let username = r.string().ok()?;
            let repo = r.string().ok()?;
            (rid, Some(ForkOf { owner, username, repo }))
        } else {
            (if with_rid { Some(r.raw(16).ok()?.try_into().ok()?) } else { None }, None)
        };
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
            rid,
            fork_of,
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
            && commonty_git_core::name::same_repo(&self.repo, repo)
            && repo_ok(repo.as_bytes())
            && username_shape(&self.username)
            && self.description.chars().count() <= MOST_DESCRIPTION
            && !self.description.chars().any(|c| c.is_control())
            && self.topics.iter().all(|t| topic_ok(t.as_bytes()))
            && ref_ok(format!("refs/heads/{}", self.default_branch).as_bytes())
            // a fork names another owner's repository, by a name it can have
            && self.fork_of.as_ref().is_none_or(|f| f.owner != self.owner && repo_ok(f.repo.as_bytes()) && username_shape(&f.username))
            && self.seq > 0
            && signers.counts(&self.signer, || id_of(&self.encode()))
            && verify(&self.signer, &m, &self.sig)
    }
}

const RUN_MAGIC: &[u8; 4] = b"CGR1";
const RUN_CONTEXT: &[u8] = b"commonty git ci run v1\0";
pub const MOST_OUTPUTS: usize = 256;
const MOST_RUN_TEXT: usize = 256;

// What one output of a CI run is (docs/design/ci.md, Logs; Artifacts)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    Log,
    Artifact,
}

// One output of a run: stored beside the repository's Git LFS objects,
// named by the SHA-256 of its bytes, checked on the way in and out
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub name: String,
    pub kind: OutputKind,
    pub oid: String,
    pub size: u64,
}

// A CI run of a repository, signed by a device of the owner's account and
// named by the hash of its bytes like every record. A later record of the
// same run (a higher seq) replaces it; one with `deleted` takes its outputs
// away. Kept in the repository's own place: in the clear on every box for a
// public repository, encrypted in storage for a private one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRecord {
    pub owner: Key,
    pub repo: String,
    // the run's own id, chosen where it was started: [a-z0-9-], 1 to 64
    pub run: String,
    pub seq: u64,
    pub commit: String,
    pub workflow: String,
    pub job: String,
    // "success", "failure", "cancelled" or "unknown"
    pub conclusion: String,
    pub started: u64,
    pub finished: u64,
    pub deleted: bool,
    pub outputs: Vec<Output>,
    pub signer: Key,
    pub sig: [u8; 64],
}

pub fn run_id_ok(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

// an output's name: a relative path of plain parts, as an artifact is named
pub fn output_name_ok(s: &str) -> bool {
    (1..=MOST_RUN_TEXT).contains(&s.len())
        && !s.starts_with('/')
        && s.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
        && !s.chars().any(|c| c.is_control() || c == '\\')
}

impl RunRecord {
    fn body(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(RUN_MAGIC);
        w.raw(&self.owner);
        w.str(&self.repo);
        w.str(&self.run);
        w.u64(self.seq);
        w.str(&self.commit);
        w.str(&self.workflow);
        w.str(&self.job);
        w.str(&self.conclusion);
        w.u64(self.started);
        w.u64(self.finished);
        w.bool(self.deleted);
        w.u64(self.outputs.len() as u64);
        for o in &self.outputs {
            w.str(&o.name);
            w.u8(match o.kind {
                OutputKind::Log => 0,
                OutputKind::Artifact => 1,
            });
            w.str(&o.oid);
            w.u64(o.size);
        }
        w.raw(&self.signer);
        w.buf
    }

    pub fn sign(mut self, key: &dyn KeySigner) -> RunRecord {
        self.signer = key.public();
        let mut m = RUN_CONTEXT.to_vec();
        m.extend_from_slice(&self.body());
        self.sig = key.sign(&m);
        self
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.body();
        b.extend_from_slice(&self.sig);
        b
    }

    pub fn decode(bytes: &[u8]) -> Option<RunRecord> {
        let mut r = Reader::new(bytes);
        if r.raw(4).ok()? != RUN_MAGIC {
            return None;
        }
        let owner = r.hash().ok()?;
        let repo = r.string().ok()?;
        let run = r.string().ok()?;
        let seq = r.u64().ok()?;
        let commit = r.string().ok()?;
        let workflow = r.string().ok()?;
        let job = r.string().ok()?;
        let conclusion = r.string().ok()?;
        let started = r.u64().ok()?;
        let finished = r.u64().ok()?;
        let deleted = r.bool().ok()?;
        let n = r.count(16).ok()?;
        if n > MOST_OUTPUTS {
            return None;
        }
        let mut outputs = Vec::with_capacity(n);
        for _ in 0..n {
            let name = r.string().ok()?;
            let kind = match r.u8().ok()? {
                0 => OutputKind::Log,
                1 => OutputKind::Artifact,
                _ => return None,
            };
            let oid = r.string().ok()?;
            let size = r.u64().ok()?;
            outputs.push(Output { name, kind, oid, size });
        }
        let signer = r.hash().ok()?;
        let sig: [u8; 64] = r.raw(64).ok()?.try_into().ok()?;
        if !r.done() {
            return None;
        }
        let rec = RunRecord {
            owner,
            repo,
            run,
            seq,
            commit,
            workflow,
            job,
            conclusion,
            started,
            finished,
            deleted,
            outputs,
            signer,
            sig,
        };
        (rec.encode() == bytes).then_some(rec)
    }

    pub fn valid(&self, owner: &Key, repo: &str, signers: &Signers) -> bool {
        let mut m = RUN_CONTEXT.to_vec();
        m.extend_from_slice(&self.body());
        let text = |s: &str| s.len() <= MOST_RUN_TEXT && !s.chars().any(|c| c.is_control());
        let mut names = BTreeSet::new();
        self.owner == *owner
            && commonty_git_core::name::same_repo(&self.repo, repo)
            && repo_ok(repo.as_bytes())
            && run_id_ok(&self.run)
            && self.seq > 0
            && (self.commit.is_empty() || oid_ok(&self.commit))
            && text(&self.workflow)
            && text(&self.job)
            && matches!(self.conclusion.as_str(), "success" | "failure" | "cancelled" | "stopped" | "unknown")
            && (!self.deleted || self.outputs.is_empty())
            && self.outputs.iter().all(|o| {
                output_name_ok(&o.name)
                    && names.insert(o.name.as_str())
                    && commonty_git_core::lfs::oid_ok(o.oid.as_bytes())
            })
            && signers.counts(&self.signer, || id_of(&self.encode()))
            && verify(&self.signer, &m, &self.sig)
    }
}

// The runs a set of records says, by run id: for each, the record with the
// highest seq (then id) that is valid
pub fn newest_runs(all: Vec<(Id, RunRecord)>) -> BTreeMap<String, (Id, RunRecord)> {
    let mut out: BTreeMap<String, (Id, RunRecord)> = BTreeMap::new();
    for (id, r) in all {
        let newer = out.get(&r.run).is_none_or(|(oid, o)| (r.seq, id) > (o.seq, *oid));
        if newer {
            out.insert(r.run.clone(), (id, r));
        }
    }
    out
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
            left: Default::default(),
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
            protection: Protection::default(),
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

    // a fork's record names its original, signed with the rest; records
    // without one keep their bytes (CGM1, CGM2)
    #[test]
    fn a_forks_record_names_its_original() {
        let (root, dev) = (key(1), key(2));
        let owner = root.verifying_key().to_bytes();
        let s = signers(&root, &[&dev]);
        let mut plain = Meta::new(owner, "demo", "ann");
        plain.seq = 1;
        assert_eq!(&plain.clone().sign(&dev).encode()[..4], b"CGM1");
        plain.rid = Some([3; 16]);
        assert_eq!(&plain.clone().sign(&dev).encode()[..4], b"CGM2");
        for rid in [None, Some([4u8; 16])] {
            let mut m = Meta::new(owner, "garden", "ann");
            m.public = true;
            m.seq = 1;
            m.rid = rid;
            m.fork_of = Some(ForkOf { owner: [9; 32], username: "bob".into(), repo: "Garden".into() });
            let m = m.sign(&dev);
            assert_eq!(&m.encode()[..4], b"CGM3");
            let back = Meta::decode(&m.encode()).unwrap();
            assert_eq!(back, m);
            assert!(back.valid(&owner, "garden", &s));
            // where it came from cannot be changed after signing
            let mut moved = back.clone();
            moved.fork_of.as_mut().unwrap().repo = "other".into();
            assert!(!moved.valid(&owner, "garden", &s));
        }
        // not a fork of one's own, nor of a name a repository cannot have
        let mut own = Meta::new(owner, "garden", "ann");
        own.seq = 1;
        own.fork_of = Some(ForkOf { owner, username: "ann".into(), repo: "garden".into() });
        assert!(!own.sign(&dev).valid(&owner, "garden", &s));
        let mut odd = Meta::new(owner, "garden", "ann");
        odd.seq = 1;
        odd.fork_of = Some(ForkOf { owner: [9; 32], username: "bob".into(), repo: "../x".into() });
        assert!(!odd.sign(&dev).valid(&owner, "garden", &s));
    }
}
