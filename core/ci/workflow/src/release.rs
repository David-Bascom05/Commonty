// Releases (docs/design/ci.md, Releases): a release on a tag, its notes and
// files, as a signed record beside the repository's records; its files kept
// as large files are, by SHA-256. A public release whose files were built
// on other people's boxes counts only when two or more unrelated boxes
// (different owners, different homes) built byte-identical files.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const RELEASE_DOMAIN: &[u8] = b"commonty/ci/release/v1\0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub repository: String,
    pub tag: String,
    /// the tag's commit
    pub commit: String,
    pub name: String,
    pub notes: String,
    pub draft: bool,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
    pub seq: u64,
    pub deleted: bool,
    pub created: u64,
    pub signer: [u8; 32],
    pub sig: String,
}

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn asset_name_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 255 && !n.contains(['/', '\\', '\0']) && n != "." && n != ".." && !n.chars().any(char::is_control)
}

impl Release {
    fn message(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.sig.clear();
        let mut m = RELEASE_DOMAIN.to_vec();
        m.extend_from_slice(&serde_json::to_vec(&unsigned).unwrap_or_default());
        m
    }

    pub fn check(&self) -> Result<(), String> {
        let mut names: Vec<&str> = self.assets.iter().map(|a| a.name.as_str()).collect();
        names.sort();
        names.dedup();
        if self.tag.is_empty()
            || self.tag.len() > 255
            || self.tag.contains([' ', '~', '^', ':', '\\', '\0'])
            || self.commit.len() != 40
            || !self.commit.bytes().all(|b| b.is_ascii_hexdigit())
            || self.name.len() > 1024
            || self.notes.len() > 125_000
            || self.assets.len() > 1000
            || names.len() != self.assets.len()
            || !self.assets.iter().all(|a| asset_name_ok(&a.name) && hex64(&a.sha256))
        {
            return Err("invalid release".into());
        }
        Ok(())
    }

    pub fn sign(mut self, device: &SigningKey) -> Result<Release, String> {
        self.check()?;
        self.signer = device.verifying_key().to_bytes();
        self.sig = hex::encode(device.sign(&self.message()).to_bytes());
        Ok(self)
    }

    /// Signed by `signer`; that the signer has Write is the caller's check.
    pub fn verify(&self) -> bool {
        let Ok(sig) = hex::decode(&self.sig) else { return false };
        let Ok(sig) = Signature::from_slice(&sig) else { return false };
        self.check().is_ok() && VerifyingKey::from_bytes(&self.signer).is_ok_and(|k| k.verify_strict(&self.message(), &sig).is_ok())
    }
}

/// The repository's releases: the newest record of each tag, deleted ones
/// gone, newest first by creation.
pub fn current(records: &[Release]) -> Vec<&Release> {
    let mut by_tag: BTreeMap<&str, &Release> = BTreeMap::new();
    for r in records.iter().filter(|r| r.verify()) {
        if by_tag.get(r.tag.as_str()).is_none_or(|have| (have.seq, &have.sig) < (r.seq, &r.sig)) {
            by_tag.insert(&r.tag, r);
        }
    }
    let mut out: Vec<&Release> = by_tag.into_values().filter(|r| !r.deleted).collect();
    out.sort_by(|a, b| b.created.cmp(&a.created).then(a.tag.cmp(&b.tag)));
    out
}

/// One box's build of a release's files: its owner and home (the coarse
/// network place the controller observed) and the files' hashes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub owner: String,
    pub home: String,
    pub files: BTreeMap<String, String>,
}

/// Whether files built on other people's boxes count (proof 8's rule): two
/// builds from different owners in different homes, byte for byte the same
/// as the release's files. The owner's own build counts by itself.
pub fn counts(release: &Release, builds: &[Build], repository_owner: &str) -> bool {
    let wanted: BTreeMap<String, String> = release.assets.iter().map(|a| (a.name.clone(), a.sha256.clone())).collect();
    let same: Vec<&Build> = builds.iter().filter(|b| b.files == wanted).collect();
    if same.iter().any(|b| b.owner == repository_owner) {
        return true;
    }
    same.iter().enumerate().any(|(i, a)| same[i + 1..].iter().any(|b| a.owner != b.owner && a.home != b.home))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> Release {
        Release {
            repository: "david/tool".into(),
            tag: "v1.0".into(),
            commit: "a".repeat(40),
            name: "One".into(),
            notes: "First".into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset { name: "tool.tar.gz".into(), sha256: "b".repeat(64), size: 10 }],
            seq: 1,
            deleted: false,
            created: 5,
            signer: [0; 32],
            sig: String::new(),
        }
    }

    #[test]
    fn records() {
        let d = SigningKey::from_bytes(&[4; 32]);
        let r = release().sign(&d).unwrap();
        assert!(r.verify());
        let mut tampered = r.clone();
        tampered.assets[0].sha256 = "c".repeat(64);
        assert!(!tampered.verify());
        let gone = Release { seq: 2, deleted: true, ..release() }.sign(&d).unwrap();
        assert_eq!(current(std::slice::from_ref(&r)).len(), 1);
        assert!(current(&[r, gone]).is_empty());
        let mut bad = release();
        bad.assets.push(Asset { name: "../x".into(), sha256: "b".repeat(64), size: 1 });
        assert!(bad.sign(&d).is_err());
    }

    #[test]
    fn two_unrelated_boxes_must_agree() {
        let r = release();
        let files = |h: &str| BTreeMap::from([("tool.tar.gz".to_string(), h.repeat(64))]);
        let b = |owner: &str, home: &str, h: &str| Build { owner: owner.into(), home: home.into(), files: files(h) };
        assert!(!counts(&r, &[b("x", "h1", "b")], "david"));
        assert!(!counts(&r, &[b("x", "h1", "b"), b("x", "h2", "b")], "david"));
        assert!(!counts(&r, &[b("x", "h1", "b"), b("y", "h1", "b")], "david"));
        assert!(!counts(&r, &[b("x", "h1", "b"), b("y", "h2", "c")], "david"));
        assert!(counts(&r, &[b("x", "h1", "b"), b("y", "h2", "b")], "david"));
        assert!(counts(&r, &[b("david", "h1", "b")], "david"));
    }
}
