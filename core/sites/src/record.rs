//! What a member's device signs. A [`Deployment`] is one build: every file by
//! its hash, never changed, named by the SHA-256 of its bytes. [`Live`] says
//! which one visitors get; it is all that changes at a deploy or a rollback, and is worked out
//! from the builds and what a person chose ([`Live::of`]).

use crate::rules::{name_ok, Rules};
use commonty_buckets::public::File;
use commonty_compute_core::sites;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const MOST_FILES: usize = 20_000;
/// No record names a larger file, whatever the way in carries (way.rs).
pub const MOST_FILE: u64 = 25 << 20;
/// A server's archive: with the packages it needs, never sent to a visitor.
pub const MOST_SERVER: u64 = 256 << 20;
/// Deployments kept to go back to, the live one among them.
pub const RECENT: usize = 10;
pub const MOST_PREVIEWS: usize = 200;
const MOST_RECORD: usize = 64 << 20;
/// Each chunk is a question to the box's store, so a file is not in more of
/// them than its size gives reason for (pack.rs cuts at 4 MiB).
const SMALL_CHUNK: u64 = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deployment {
    /// The site's label, `name--member`.
    pub site: String,
    pub commit: String,
    pub branch: String,
    /// The pull request it is a preview of.
    pub pull: Option<u32>,
    pub built: u64,
    pub rules: Rules,
    pub files: BTreeMap<String, File>,
    /// The same files compressed ahead, where that saves enough to matter.
    #[serde(default)]
    pub gzip: BTreeMap<String, File>,
    /// What answers the paths that are no file; None for files alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<Server>,
}

/// How a site's server is started: the member's word, never the build's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    /// The folder of the archive it is started in, "" for the top one.
    pub folder: String,
    /// A line for the shell of its own VM. It listens on `PORT`.
    pub command: String,
}

impl Start {
    pub fn ok(&self) -> bool {
        (self.folder.is_empty() || name_ok(&self.folder)) && !self.command.trim().is_empty() && self.command.len() <= 1_024 && !self.command.chars().any(char::is_control)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    /// A tar.gz of what it runs from. It is in no list a visitor's path is
    /// looked up in, and only the server's own VM opens it.
    pub archive: File,
    pub start: Start,
}

/// Every deployment named here can be fetched by anyone, so a preview only
/// for members is never in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Live {
    pub site: String,
    /// One higher at each change: a box never goes back to a lower one.
    pub number: u64,
    /// What the site's address serves.
    pub production: Option<String>,
    /// Newest first, `production` among them.
    pub recent: Vec<String>,
    pub previews: BTreeMap<u32, String>,
}

/// A record's bytes and the member's signature over them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    pub bytes: Vec<u8>,
    pub signature: [u8; 64],
}

pub trait Record: Serialize + DeserializeOwned {
    /// Keeps a signature on one kind of record from passing as another's.
    const KIND: &'static [u8];
    fn site(&self) -> &str;
    fn ok(&self) -> bool;

    fn sign(&self, key: &SigningKey) -> Signed {
        self.signed_by(|m| key.sign(m).to_bytes())
    }

    /// For a key only its holder can use (a device's).
    fn signed_by(&self, sign: impl FnOnce(&[u8]) -> [u8; 64]) -> Signed {
        // structs of strings, numbers and string maps always serialise
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        let signature = sign(&[Self::KIND, &bytes].concat());
        Signed { bytes, signature }
    }
}

impl Signed {
    /// The name other records know this one by.
    pub fn id(&self) -> String {
        hex::encode(Sha256::digest(&self.bytes))
    }

    /// As a file: the signature, then the bytes.
    pub fn to_file(&self) -> Vec<u8> {
        [&self.signature[..], &self.bytes].concat()
    }

    pub fn from_file(file: &[u8]) -> Option<Signed> {
        let (signature, bytes) = file.split_first_chunk::<64>()?;
        Some(Signed { bytes: bytes.to_vec(), signature: *signature })
    }

    /// The record, if `by` signed it for `site` and everything in it holds.
    pub fn open<R: Record>(&self, site: &str, by: &[u8; 32]) -> Option<R> {
        if self.bytes.len() > MOST_RECORD {
            return None;
        }
        let key = VerifyingKey::from_bytes(by).ok()?;
        key.verify_strict(&[R::KIND, &self.bytes].concat(), &Signature::from_bytes(&self.signature)).ok()?;
        serde_json::from_slice::<R>(&self.bytes).ok().filter(|r| r.site() == site && r.ok())
    }
}

fn id_ok(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `name--member`, never a preview's, and no name a page of Commonty's own or
/// a sign-in page would have.
pub fn site_ok(label: &str) -> bool {
    sites::parse(label).is_some_and(|a| a.preview.is_none() && sites::name_ok(a.name.as_bytes(), a.member.as_bytes()).is_ok())
}

fn file_ok(f: &File) -> bool {
    up_to(f, MOST_FILE)
}

fn up_to(f: &File, most: u64) -> bool {
    let whole = f.chunks.iter().try_fold(0u64, |n, c| n.checked_add(c.len));
    f.size <= most && f.chunks.len() as u64 <= f.size / SMALL_CHUNK + 1 && whole == Some(f.size) && id_ok(&f.etag) && f.chunks.iter().all(|c| id_ok(&c.hash) && c.len > 0)
}

impl Record for Deployment {
    const KIND: &'static [u8] = b"commonty-site-deployment-v1\0";

    fn site(&self) -> &str {
        &self.site
    }

    fn ok(&self) -> bool {
        site_ok(&self.site)
            && self.rules.ok()
            && self.files.len() <= MOST_FILES
            && self.files.iter().all(|(n, f)| name_ok(n) && file_ok(f))
            && self.gzip.iter().all(|(n, f)| self.files.contains_key(n) && file_ok(f))
            && self.server.as_ref().is_none_or(|s| s.start.ok() && s.archive.size > 0 && up_to(&s.archive, MOST_SERVER))
    }
}

impl Record for Live {
    const KIND: &'static [u8] = b"commonty-site-live-v1\0";

    fn site(&self) -> &str {
        &self.site
    }

    fn ok(&self) -> bool {
        site_ok(&self.site)
            && self.number > 0
            && self.recent.len() <= RECENT
            && self.previews.len() <= MOST_PREVIEWS
            && self.recent.iter().chain(self.previews.values()).all(|d| id_ok(d))
            && self.production.as_ref().is_none_or(|p| self.recent.contains(p))
    }
}

/// What a member keeps of a build, enough to work out what is live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    /// Its deployment's id.
    pub id: String,
    /// Its push's place among the site's pushes: builds end in any order.
    pub turn: u64,
    pub pull: Option<u32>,
}

/// What a person chose, which a build never changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// The deployment put live by hand.
    pub production: Option<String>,
    /// Pushes up to this one stay behind `production`.
    pub turn: u64,
    /// Rolled back: pushes are built and wait until someone puts one live.
    pub held: bool,
}

impl Live {
    /// Worked out from the builds there are, never changed step by step: two
    /// devices that each kept a build agree as soon as both see both.
    pub fn of(site: &str, number: u64, choice: &Choice, builds: &[Build]) -> Live {
        let mut pushes: Vec<&Build> = builds.iter().filter(|b| b.pull.is_none()).collect();
        pushes.sort_by(|a, b| (b.turn, &b.id).cmp(&(a.turn, &a.id)));
        let chosen = pushes.iter().find(|b| Some(&b.id) == choice.production.as_ref());
        let newest = pushes.first().filter(|b| chosen.is_none() || (!choice.held && b.turn > choice.turn));
        let production = newest.or(chosen).map(|b| b.id.clone());
        let mut recent: Vec<String> = pushes.iter().map(|b| b.id.clone()).collect();
        if let Some(i) = recent.iter().position(|d| Some(d) == production.as_ref()).filter(|i| *i >= RECENT) {
            recent.swap(i, RECENT - 1);
        }
        recent.truncate(RECENT);
        let mut open: Vec<(u32, &Build)> = builds.iter().filter_map(|b| Some((b.pull?, b))).collect();
        // the newest of each pull request is put in last, the oldest pull
        // requests go first when there are too many
        open.sort_by_key(|(n, b)| (*n, b.turn, &b.id));
        let mut previews: BTreeMap<u32, String> = open.into_iter().map(|(n, b)| (n, b.id.clone())).collect();
        while previews.len() > MOST_PREVIEWS {
            previews.pop_first();
        }
        Live { site: site.into(), number, production, recent, previews }
    }

    /// Whether a box still needs this deployment.
    pub fn names(&self, id: &str) -> bool {
        self.recent.iter().chain(self.previews.values()).any(|d| d == id)
    }
}
