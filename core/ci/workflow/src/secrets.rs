// A repository's (or environment's, or the account's) secrets, and the
// owner's secret mode (docs/design/ci.md, Secrets). Each value is encrypted
// once with a key of its own, and that key is sealed to every one of the
// owner's devices and boxes that may open it, so it is readable only on the
// owner's hardware. A record is signed by the device that wrote it; the
// newest (by sequence) of a name counts, and a deleted one is a record too.

use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use commonty_ci_core::trigger::SecretMode;
use crypto_box::{PublicKey, SecretKey};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const SECRET_DOMAIN: &[u8] = b"commonty/ci/secret/v1\0";
const SETTINGS_DOMAIN: &[u8] = b"commonty/ci/settings/v1\0";
pub const LONGEST_VALUE: usize = 48 * 1024;
pub const MOST_RECIPIENTS: usize = 64;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Scope {
    Account,
    Repository(String),
    Environment(String, String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Recipient {
    /// X25519 public key of one of the owner's devices or boxes
    pub key: [u8; 32],
    pub sealed: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SecretRecord {
    pub account: [u8; 32],
    pub scope: Scope,
    pub name: String,
    pub seq: u64,
    pub deleted: bool,
    /// the branches (patterns, as `on:`'s) whose runs get it; empty, any
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<String>,
    /// the workflow files whose runs get it, by name; empty, any
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workflows: Vec<String>,
    pub recipients: Vec<Recipient>,
    pub nonce: [u8; 24],
    pub ciphertext: Vec<u8>,
    pub signer: [u8; 32],
    #[serde(with = "sig")]
    pub sig: [u8; 64],
}

mod sig {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &[u8; 64], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(v))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 64], D::Error> {
        let text = String::deserialize(d)?;
        hex::decode(text)
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| serde::de::Error::custom("signature"))
    }
}

/// The job's own token under the name the box knows it by: the engine would
/// send one named `GITHUB_TOKEN` on to GitHub
pub const JOB_TOKEN: &str = "COMMONTY_JOB_TOKEN";

/// What a job's `permissions:` ask of its repository
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    pub contents_read: bool,
    pub contents_write: bool,
    pub pull_requests: bool,
    pub issues: bool,
    pub checks: bool,
}

impl Permissions {
    pub const READ: Permissions = Permissions { contents_read: true, contents_write: false, pull_requests: false, issues: false, checks: false };
}

/// The job's `permissions:`, else the workflow's; with neither it reads. As on
/// GitHub, a list that is given grants what it names and nothing else
pub fn permissions(source: &[u8], job: &str) -> Result<Permissions, String> {
    let doc: yaml_serde::Value = yaml_serde::from_slice(source).map_err(|e| e.to_string())?;
    let job = doc.get("jobs").and_then(|j| j.get(job)).ok_or("no such job")?;
    let Some(given) = job.get("permissions").or_else(|| doc.get("permissions")) else { return Ok(Permissions::READ) };
    if let Some(word) = given.as_str() {
        return match word {
            "read-all" => Ok(Permissions::READ),
            "write-all" => Ok(Permissions { contents_read: true, contents_write: true, pull_requests: true, issues: true, checks: true }),
            _ => Err(format!("permissions: {word}")),
        };
    }
    let map = given.as_mapping().ok_or("permissions: a word or a list")?;
    let of = |name: &str| map.get(yaml_serde::Value::String(name.into())).and_then(yaml_serde::Value::as_str);
    let writes = |name: &str| of(name) == Some("write");
    Ok(Permissions {
        contents_read: matches!(of("contents"), Some("read" | "write")),
        contents_write: writes("contents"),
        pull_requests: writes("pull-requests"),
        issues: writes("issues"),
        checks: writes("checks"),
    })
}

/// How much of a job's token may never be shown together
pub const FRAGMENT: usize = 12;

/// `bytes` with every run of `FRAGMENT` or more of a token's own characters
/// replaced by `***`: a token split over lines, or around anything, is not
/// left to be put together again
pub fn mask_parts(bytes: &[u8], token: &str) -> Vec<u8> {
    let parts: std::collections::HashSet<&[u8]> = token.as_bytes().windows(FRAGMENT).collect();
    let mut hidden = vec![false; bytes.len()];
    for (i, w) in bytes.windows(FRAGMENT).enumerate() {
        if parts.contains(w) {
            hidden[i..i + FRAGMENT].fill(true);
        }
    }
    let mut out = Vec::with_capacity(bytes.len());
    for (i, b) in bytes.iter().enumerate() {
        if !hidden[i] {
            out.push(*b);
        } else if i == 0 || !hidden[i - 1] {
            out.extend_from_slice(b"***");
        }
    }
    out
}

/// Whether any such part of the token is in `bytes`
pub fn holds_part(bytes: &[u8], token: &str) -> bool {
    mask_parts(bytes, token) != bytes
}

/// GitHub's rules: letters, digits and `_`, not starting with a digit or
/// `GITHUB_`; kept upper case, as names do not differ by case.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.starts_with("GITHUB_")
        && !name.starts_with("ACTIONS_")
        && name != JOB_TOKEN
}

fn aad(r: &SecretRecord) -> Vec<u8> {
    let mut a = SECRET_DOMAIN.to_vec();
    a.extend_from_slice(&r.account);
    a.extend_from_slice(&serde_json::to_vec(&r.scope).unwrap_or_default());
    a.extend_from_slice(r.name.as_bytes());
    a.extend_from_slice(&r.seq.to_le_bytes());
    a
}

fn message(r: &SecretRecord) -> Vec<u8> {
    let mut unsigned = r.clone();
    unsigned.sig = [0; 64];
    let mut m = SECRET_DOMAIN.to_vec();
    m.extend_from_slice(&serde_json::to_vec(&unsigned).unwrap_or_default());
    m
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
    Ok(b)
}

impl SecretRecord {
    /// A value for `name`, readable by `recipients` only.
    pub fn seal(account: [u8; 32], scope: Scope, name: &str, seq: u64, value: &str, recipients: &[[u8; 32]], device: &SigningKey) -> Result<SecretRecord, String> {
        if !name_ok(name) {
            return Err(format!("secret names are A-Z, 0-9 and _, not starting with a digit or GITHUB_: {name}"));
        }
        if value.is_empty() || value.len() > LONGEST_VALUE {
            return Err("a secret is 1 byte to 48 KB".into());
        }
        if recipients.is_empty() || recipients.len() > MOST_RECIPIENTS {
            return Err("a secret is sealed to 1 to 64 of the owner's devices and boxes".into());
        }
        let data_key = Zeroizing::new(random::<32>()?);
        let mut r = SecretRecord {
            account,
            scope,
            name: name.into(),
            seq,
            deleted: false,
            branches: Vec::new(),
            workflows: Vec::new(),
            recipients: Vec::new(),
            nonce: random::<24>()?,
            ciphertext: Vec::new(),
            signer: [0; 32],
            sig: [0; 64],
        };
        let mut rng = crypto_box::aead::OsRng;
        for key in recipients {
            r.recipients.push(Recipient {
                key: *key,
                sealed: PublicKey::from(*key).seal(&mut rng, &data_key[..]).map_err(|_| "sealing")?,
            });
        }
        let cipher = XChaCha20Poly1305::new((&*data_key).into());
        r.ciphertext = cipher
            .encrypt(XNonce::from_slice(&r.nonce), Payload { msg: value.as_bytes(), aad: &aad(&r) })
            .map_err(|_| "encrypting")?;
        Ok(r.sign(device))
    }

    pub fn deletion(account: [u8; 32], scope: Scope, name: &str, seq: u64, device: &SigningKey) -> SecretRecord {
        SecretRecord {
            account,
            scope,
            name: name.into(),
            seq,
            deleted: true,
            branches: Vec::new(),
            workflows: Vec::new(),
            recipients: Vec::new(),
            nonce: [0; 24],
            ciphertext: Vec::new(),
            signer: [0; 32],
            sig: [0; 64],
        }
        .sign(device)
    }

    fn sign(self, device: &SigningKey) -> SecretRecord {
        self.signed_by(device.verifying_key().to_bytes(), &|m| device.sign(m).to_bytes())
    }

    /// Signed (again) by a device whose key is not held here (a TPM's)
    pub fn signed_by(mut self, signer: [u8; 32], sign: &dyn Fn(&[u8]) -> [u8; 64]) -> SecretRecord {
        self.signer = signer;
        self.sig = sign(&message(&self));
        self
    }

    /// Whether a run of `workflow` (its file) on `branch` may have it
    pub fn allows(&self, branch: &str, workflow: &str) -> bool {
        let file = workflow.rsplit('/').next().unwrap_or(workflow);
        let mut budget = crate::glob::Budget::new(1 << 20);
        (self.branches.is_empty() || crate::glob::included(&self.branches, branch, &mut budget) == Ok(true))
            && (self.workflows.is_empty() || self.workflows.iter().any(|w| w == workflow || w == file))
    }

    /// Signed by `signer`; whether the signer speaks for the account is the
    /// caller's check (the account chain).
    pub fn verify(&self) -> bool {
        name_ok(&self.name)
            && self.recipients.len() <= MOST_RECIPIENTS
            && self.ciphertext.len() <= LONGEST_VALUE + 16
            && VerifyingKey::from_bytes(&self.signer)
                .ok()
                .is_some_and(|k| k.verify_strict(&message(self), &Signature::from_bytes(&self.sig)).is_ok())
    }

    /// Opened with one recipient's secret key, on that device or box.
    pub fn open(&self, mine: &SecretKey) -> Result<Zeroizing<String>, String> {
        if self.deleted || !self.verify() {
            return Err("no such secret".into());
        }
        let public = mine.public_key().to_bytes();
        let entry = self.recipients.iter().find(|r| r.key == public).ok_or("not sealed to this machine")?;
        let data_key = Zeroizing::new(mine.unseal(&entry.sealed).map_err(|_| "unsealing")?);
        if data_key.len() != 32 {
            return Err("unsealing".into());
        }
        let cipher = XChaCha20Poly1305::new(data_key.as_slice().into());
        let plain = Zeroizing::new(
            cipher
                .decrypt(XNonce::from_slice(&self.nonce), Payload { msg: &self.ciphertext, aad: &aad(self) })
                .map_err(|_| "decrypting")?,
        );
        Ok(Zeroizing::new(String::from_utf8(plain.to_vec()).map_err(|_| "not text")?))
    }
}

/// The secret names a job's text reads (`secrets.NAME`, `secrets['NAME']`):
/// the job itself and the workflow's `env`. A job is given only these; one
/// that reads all of them at once (`toJSON(secrets)`) is given none by that.
pub fn referenced(source: &[u8], job: &str) -> Result<std::collections::BTreeSet<String>, String> {
    let document: yaml_serde::Value = yaml_serde::from_slice(source).map_err(|e| e.to_string())?;
    let body = document.get("jobs").and_then(|j| j.get(job)).ok_or("no such job in the workflow")?;
    let mut text = yaml_serde::to_string(body).map_err(|e| e.to_string())?;
    if let Some(env) = document.get("env") {
        text.push_str(&yaml_serde::to_string(env).map_err(|e| e.to_string())?);
    }
    let mut names = std::collections::BTreeSet::new();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for (at, _) in text.match_indices("secrets") {
        if text[..at].chars().next_back().is_some_and(word) {
            continue;
        }
        let rest = &text[at + "secrets".len()..];
        let name = rest.strip_prefix('.').or_else(|| {
            // quotes as written, or doubled by the YAML writer
            rest.strip_prefix('[').map(|r| r.trim_start_matches([' ', '\'', '"']))
        });
        let Some(name) = name else { continue };
        let name: String = name.chars().take_while(|c| word(*c)).collect::<String>().to_ascii_uppercase();
        if name_ok(&name) {
            names.insert(name);
        }
    }
    Ok(names)
}

/// The newest record of each name (higher sequence, then signature on a
/// tie, so every reader agrees); deleted names drop out.
pub fn current(records: &[SecretRecord]) -> Vec<&SecretRecord> {
    let mut best: std::collections::BTreeMap<(String, String), &SecretRecord> = Default::default();
    for r in records.iter().filter(|r| r.verify()) {
        let k = (serde_json::to_string(&r.scope).unwrap_or_default(), r.name.clone());
        match best.get(&k) {
            Some(b) if (b.seq, b.sig) >= (r.seq, r.sig) => {}
            _ => {
                best.insert(k, r);
            }
        }
    }
    best.into_values().filter(|r| !r.deleted).collect()
}

/// The secrets a job sees: the account's, then the repository's, then its
/// environment's, each narrower one replacing a wider one of the same name
/// (GitHub's order).
pub fn for_job<'a>(records: &'a [SecretRecord], repo: &str, environment: Option<&str>) -> Vec<&'a SecretRecord> {
    let mut out: std::collections::BTreeMap<String, (u8, &SecretRecord)> = Default::default();
    for r in current(records) {
        let rank = match &r.scope {
            Scope::Account => 0,
            // a repository is one whatever case its name is given in (git.md, Names)
            Scope::Repository(n) if n.eq_ignore_ascii_case(repo) => 1,
            Scope::Environment(n, e) if n.eq_ignore_ascii_case(repo) && Some(e.as_str()) == environment => 2,
            _ => continue,
        };
        if out.get(&r.name).is_none_or(|(have, _)| *have < rank) {
            out.insert(r.name.clone(), (rank, r));
        }
    }
    out.into_values().map(|(_, r)| r).collect()
}

/// The owner's Git settings (the app's Settings, Git) and a repository's
/// CI settings (its Settings tab), as signed records.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SettingsRecord {
    pub account: [u8; 32],
    /// None: the account's Git settings; Some: one repository's
    pub repository: Option<String>,
    pub seq: u64,
    /// workflows' folder (repositories only)
    pub folder: Option<String>,
    /// "broker", "owner-hardware" or "unrestricted"; None takes the account's
    pub mode: Option<String>,
    /// no restrictions needs the warning seen at the time it was turned on
    pub warned_at: Option<u64>,
    pub own_devices_only: bool,
    /// optional expiry for artifacts and caches, in days (no default)
    pub artifact_days: Option<u32>,
    pub cache_days: Option<u32>,
    pub signer: [u8; 32],
    #[serde(with = "sig")]
    pub sig: [u8; 64],
}

pub fn mode_from(text: &str) -> Option<SecretMode> {
    match text {
        "broker" => Some(SecretMode::Broker),
        "owner-hardware" => Some(SecretMode::OwnerHardware),
        "unrestricted" => Some(SecretMode::Unrestricted),
        _ => None,
    }
}

impl SettingsRecord {
    fn message(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.sig = [0; 64];
        let mut m = SETTINGS_DOMAIN.to_vec();
        m.extend_from_slice(&serde_json::to_vec(&unsigned).unwrap_or_default());
        m
    }

    pub fn sign(mut self, device: &SigningKey) -> Result<SettingsRecord, String> {
        self.check()?;
        self.signer = device.verifying_key().to_bytes();
        self.sig = device.sign(&self.message()).to_bytes();
        Ok(self)
    }

    pub fn check(&self) -> Result<(), String> {
        if let Some(m) = &self.mode {
            let mode = mode_from(m).ok_or("unknown secret mode")?;
            if mode == SecretMode::Unrestricted && self.warned_at.is_none() {
                return Err("no restrictions needs its warning confirmed".into());
            }
        }
        if self.repository.is_none() && (self.folder.is_some() || self.own_devices_only) {
            return Err("folder and own devices are a repository's settings".into());
        }
        if self.folder.as_deref().is_some_and(|f| !crate::folder_ok(f)) {
            return Err("a folder is one to three plain path parts".into());
        }
        if self.artifact_days == Some(0) || self.cache_days == Some(0) {
            return Err("an expiry is at least a day".into());
        }
        Ok(())
    }

    pub fn verify(&self) -> bool {
        self.check().is_ok()
            && VerifyingKey::from_bytes(&self.signer)
                .ok()
                .is_some_and(|k| k.verify_strict(&self.message(), &Signature::from_bytes(&self.sig)).is_ok())
    }
}

/// A repository's settings from the newest account and repository records.
pub fn settings(account: Option<&SettingsRecord>, repo: Option<&SettingsRecord>) -> (crate::Settings, SecretMode) {
    let account_mode = account.and_then(|a| a.mode.as_deref()).and_then(mode_from).unwrap_or(SecretMode::Broker);
    let s = crate::Settings {
        folder: repo.and_then(|r| r.folder.clone()).unwrap_or_else(|| crate::DEFAULT_FOLDER.into()),
        secret_mode: repo.and_then(|r| r.mode.as_deref()).and_then(mode_from),
        own_devices_only: repo.is_some_and(|r| r.own_devices_only),
        on_failure: None,
    };
    (s, account_mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_split_over_two_lines_shows_no_part() {
        let token = "a-made-up-token-for-this-test-only-aaaa";
        let (a, b) = token.split_at(19);
        for log in [format!("t={a}\n{b}\n"), format!("{a}\\n{b}"), format!("one {a}\nbetween\ntwo {b} end")] {
            let out = String::from_utf8(mask_parts(log.as_bytes(), token)).unwrap();
            assert!(!out.contains(a) && !out.contains(b) && out.contains("***"), "{out}");
            assert!(holds_part(log.as_bytes(), token));
        }
        assert_eq!(mask_parts(token.as_bytes(), token), b"***");
        assert!(!holds_part(b"nothing of it, not even a-made-up", token));
    }


    fn device() -> SigningKey {
        SigningKey::from_bytes(&[3; 32])
    }

    #[test]
    fn sealed_to_the_owners_machines_only() {
        let laptop = SecretKey::from([1; 32]);
        let home1 = SecretKey::from([2; 32]);
        let stranger = SecretKey::from([9; 32]);
        let r = SecretRecord::seal(
            [7; 32],
            Scope::Repository("tool".into()),
            "DEPLOY_KEY",
            1,
            "hunter2-long-value",
            &[laptop.public_key().to_bytes(), home1.public_key().to_bytes()],
            &device(),
        )
        .unwrap();
        assert_eq!(&*r.open(&laptop).unwrap(), "hunter2-long-value");
        assert_eq!(&*r.open(&home1).unwrap(), "hunter2-long-value");
        assert!(r.open(&stranger).is_err());
        assert!(!String::from_utf8_lossy(&serde_json::to_vec(&r).unwrap()).contains("hunter2"));
        // a record moved to another name does not open
        let mut moved = r.clone();
        moved.name = "OTHER".into();
        assert!(moved.open(&laptop).is_err());
        let back: SecretRecord = serde_json::from_slice(&serde_json::to_vec(&r).unwrap()).unwrap();
        assert!(back.verify());
    }

    #[test]
    fn names_and_precedence() {
        for bad in ["", "lower", "1ABC", "GITHUB_TOKEN", "A-B", "ACTIONS_ID_TOKEN_REQUEST_TOKEN"] {
            assert!(!name_ok(bad), "{bad}");
        }
        let k = SecretKey::from([1; 32]).public_key().to_bytes();
        let d = device();
        let rec = |scope, seq, v: &str| SecretRecord::seal([7; 32], scope, "TOKEN", seq, v, &[k], &d).unwrap();
        let all = vec![
            rec(Scope::Account, 1, "account"),
            rec(Scope::Repository("tool".into()), 1, "repo"),
            rec(Scope::Environment("tool".into(), "prod".into()), 1, "env"),
            rec(Scope::Repository("tool".into()), 2, "repo2"),
        ];
        let mine = SecretKey::from([1; 32]);
        let open = |v: Vec<&SecretRecord>| v.iter().map(|r| r.open(&mine).unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(open(for_job(&all, "tool", Some("prod"))), vec!["env"]);
        assert_eq!(open(for_job(&all, "tool", None)), vec!["repo2"]);
        assert_eq!(open(for_job(&all, "other", None)), vec!["account"]);
        // the repository in any case is the one repository
        assert_eq!(open(for_job(&all, "TOOL", Some("prod"))), vec!["env"]);
        assert_eq!(open(for_job(&all, "Tool", None)), vec!["repo2"]);
        let mut gone = all.clone();
        gone.push(SecretRecord::deletion([7; 32], Scope::Repository("tool".into()), "TOKEN", 3, &d));
        assert_eq!(open(for_job(&gone, "tool", None)), vec!["account"]);
    }

    #[test]
    fn a_job_reads_only_the_secrets_it_names() {
        let yaml = br#"
env: {A: "${{ secrets.shared }}"}
jobs:
  one:
    steps: [{run: 'x ${{ secrets.QUEUE_TOKEN }} ${{ secrets["OTHER_ONE"] }} ${{ mysecrets.NO }} ${{ secrets.GITHUB_TOKEN }}'}]
  two:
    steps: [{run: 'y ${{ secrets.THEIRS }}'}]
"#;
        let names: Vec<_> = referenced(yaml, "one").unwrap().into_iter().collect();
        assert_eq!(names, ["OTHER_ONE", "QUEUE_TOKEN", "SHARED"]);
    }

    #[test]
    fn a_secret_is_held_to_its_branches_and_workflows() {
        let mut r = SecretRecord::deletion([7; 32], Scope::Account, "A", 1, &device());
        assert!(r.allows("anything", ".github/workflows/x.yml"));
        r.branches = vec!["main".into(), "release/**".into()];
        r.workflows = vec!["queue.yml".into()];
        assert!(r.allows("main", ".github/workflows/queue.yml"));
        assert!(r.allows("release/1/2", ".github/workflows/queue.yml"));
        assert!(!r.allows("feature", ".github/workflows/queue.yml"));
        assert!(!r.allows("main", ".github/workflows/other.yml"));
        assert!(!r.allows("12/merge", ".github/workflows/queue.yml"));
    }

    #[test]
    fn settings_records() {
        let base = SettingsRecord {
            account: [7; 32],
            repository: Some("tool".into()),
            seq: 1,
            folder: Some(".github".into()),
            mode: Some("unrestricted".into()),
            warned_at: None,
            own_devices_only: false,
            artifact_days: None,
            cache_days: None,
            signer: [0; 32],
            sig: [0; 64],
        };
        assert!(base.clone().sign(&device()).is_err());
        let ok = SettingsRecord { warned_at: Some(5), ..base.clone() }.sign(&device()).unwrap();
        assert!(ok.verify());
        let (s, mode) = settings(None, Some(&ok));
        assert_eq!(s.folder, ".github");
        assert!(s.secret_mode == Some(SecretMode::Unrestricted));
        assert!(mode == SecretMode::Broker);
        let mut tampered = ok.clone();
        tampered.own_devices_only = true;
        assert!(!tampered.verify());
        assert!(SettingsRecord { repository: None, ..base }.sign(&device()).is_err());
    }
}
