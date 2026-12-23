//! Purging a public plaintext copy (git.md, Public and private). Public
//! plaintext is outside the 90-day keep: when a repository goes private and
//! its encrypted copy is on the boxes, the owner's device signs a purge of
//! `git/pub/<repo>/`, and the box removes the live files and every retained
//! version under it at once. Only that namespace can be purged; encrypted
//! data keeps its normal retention.
//!
//! A purge is written first (`.retained-v1/purging/`), then carried out, then
//! marked done with its sequence number (`.retained-v1/purged/`). Each step
//! can be repeated, so a crash leaves a purge that the next try or the next
//! lifecycle poll finishes.
use crate::retention::{self, checked};
use crate::boxes::atomic_write;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::Path;

/// Where a device puts a purge in its owner's space (`o/<owner>/`).
pub const NAME: &str = "retention/purge";
const DOMAIN: &[u8] = b"commonty public plaintext purge v1\0";
const HISTORY_DOMAIN: &[u8] = b"commonty public plaintext history purge v1\0";
const PURGING: &str = ".retained-v1/purging";
const PURGED: &str = ".retained-v1/purged";
// a repository's own record of being private stays: devices read it
const KEEP: &str = "meta/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Purge {
    pub owner: [u8; 32],
    // "git/pub/<repo key>/", in the owner's space
    pub prefix: String,
    // the repository record's sequence number that made it private: an
    // older purge, or the same one again, never runs after this one
    pub seq: u64,
    // a history purge: of a repository still public, only these retained
    // versions (name under the prefix, digest), each of a file no longer
    // live (a deleted public CI run's outputs, say); no number
    pub history: bool,
    pub drops: Vec<(String, String)>,
    pub signer: [u8; 32],
    pub sig: [u8; 64],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    owner: String,
    prefix: String,
    seq: u64,
    #[serde(default)]
    history: bool,
    #[serde(default)]
    drops: Vec<(String, String)>,
    signer: String,
    sig: String,
}

fn unhex<const N: usize>(s: &str) -> io::Result<[u8; N]> {
    hex::decode(s).ok().and_then(|b| b.try_into().ok()).ok_or_else(|| refused("not a purge: a key or signature is malformed"))
}

fn message(owner: &[u8; 32], prefix: &str, seq: u64, history: bool, drops: &[(String, String)]) -> Vec<u8> {
    let mut m = if history { HISTORY_DOMAIN.to_vec() } else { DOMAIN.to_vec() };
    m.extend_from_slice(owner);
    m.extend_from_slice(&(prefix.len() as u64).to_le_bytes());
    m.extend_from_slice(prefix.as_bytes());
    m.extend_from_slice(&seq.to_le_bytes());
    if history {
        m.extend_from_slice(&(drops.len() as u64).to_le_bytes());
        for (name, digest) in drops {
            m.extend_from_slice(&(name.len() as u64).to_le_bytes());
            m.extend_from_slice(name.as_bytes());
            m.extend_from_slice(&(digest.len() as u64).to_le_bytes());
            m.extend_from_slice(digest.as_bytes());
        }
    }
    m
}

// at most this many versions in one history purge: a device sends more as
// several
pub const MOST_DROPS: usize = 4096;

fn refused(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("purge refused: {why}"))
}

/// "git/pub/<one name>/" and nothing else
pub fn valid_prefix(prefix: &str) -> bool {
    let Some(repo) = prefix.strip_prefix("git/pub/").and_then(|r| r.strip_suffix('/')) else { return false };
    !repo.is_empty() && repo != "." && repo != ".." && !repo.contains(['/', '\\', '\0'])
}

impl Purge {
    pub fn sign(owner: [u8; 32], prefix: &str, seq: u64, signer: &dyn crate::keys::KeySigner) -> Purge {
        Purge { owner, prefix: prefix.to_string(), seq, history: false, drops: Vec::new(), signer: signer.public(), sig: signer.sign(&message(&owner, prefix, seq, false, &[])) }
    }

    // these retained versions of a public repository's files, no longer live
    pub fn sign_history(owner: [u8; 32], prefix: &str, drops: Vec<(String, String)>, signer: &dyn crate::keys::KeySigner) -> Purge {
        let sig = signer.sign(&message(&owner, prefix, 0, true, &drops));
        Purge { owner, prefix: prefix.to_string(), seq: 0, history: true, drops, signer: signer.public(), sig }
    }

    pub fn encode(&self) -> Vec<u8> {
        let w = Wire { owner: hex::encode(self.owner), prefix: self.prefix.clone(), seq: self.seq, history: self.history, drops: self.drops.clone(), signer: hex::encode(self.signer), sig: hex::encode(self.sig) };
        serde_json::to_vec(&w).expect("a purge encodes")
    }

    pub fn parse(bytes: &[u8]) -> io::Result<Purge> {
        let w: Wire = serde_json::from_slice(bytes).map_err(|e| refused(&format!("not a purge: {e}")))?;
        Ok(Purge { owner: unhex(&w.owner)?, prefix: w.prefix, seq: w.seq, history: w.history, drops: w.drops, signer: unhex(&w.signer)?, sig: unhex(&w.sig)? })
    }

    // signed by a device of the owner's account as this box holds it; a box
    // that holds no account for the owner purges nothing
    fn check(&self, root: &Path, space: Option<&str>) -> io::Result<crate::account::Account> {
        if space.is_some_and(|s| s != hex::encode(self.owner)) {
            return Err(refused("it names another owner"));
        }
        if !valid_prefix(&self.prefix) {
            return Err(refused("only a public Git copy can be purged"));
        }
        if !self.history && !self.drops.is_empty() {
            return Err(refused("not a purge: versions named in a whole purge"));
        }
        if self.history {
            if self.drops.is_empty() || self.drops.len() > MOST_DROPS {
                return Err(refused("a history purge names 1 to 4096 versions"));
            }
            let named_ok = |n: &str| {
                !n.is_empty() && !n.starts_with(KEEP) && !n.starts_with('/') && n.split('/').all(|c| !c.is_empty() && c != "." && c != ".." && !c.contains(['\\', '\0']))
            };
            let digest_ok = |d: &str| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
            if !self.drops.iter().all(|(n, d)| named_ok(n) && digest_ok(d)) {
                return Err(refused("a history purge names a version outside the repository's files"));
            }
        }
        let held = match crate::boxes::read_blob(&checked(root, &format!(".retained-v1/accounts/{}", hex::encode(self.owner)))?, 1 << 24) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(refused("this box holds no account for the owner")),
            Err(e) => return Err(e),
        };
        let account = crate::account::Account::decode(&held).map_err(io::Error::other)?;
        if account.owner != self.owner || account.member(&self.signer).is_none() {
            return Err(refused("not signed by a device of the account"));
        }
        if !crate::keys::verify(&self.signer, &message(&self.owner, &self.prefix, self.seq, self.history, &self.drops), &self.sig) {
            return Err(refused("the signature does not check out"));
        }
        Ok(account)
    }

    // where its files are: the owner's space, or the whole store of a box
    // that keeps one owner's names bare
    fn base(&self, scoped: bool) -> String {
        if scoped { format!("o/{}/{}", hex::encode(self.owner), self.prefix) } else { self.prefix.clone() }
    }

    fn slot(&self, scoped: bool) -> String {
        let at = if self.history { format!("{}#history#{}", self.base(scoped), hex::encode(self.sig)) } else { self.base(scoped) };
        blake3::hash(at.as_bytes()).to_hex().to_string()
    }
}

// A Git repository record, read with the codec Git writes it with
// (core/git/remote/src/record.rs, `Meta`): its owner, name, whether public,
// its number, and who signed it, once the signature over its body checks
// out; None for anything else.
struct Record {
    owner: [u8; 32],
    repo: String,
    public: bool,
    seq: u64,
    signer: [u8; 32],
}

// what Git signs a repository record under (record.rs, META_CONTEXT)
const META_CONTEXT: &[u8] = b"commonty git repository v1\0";
// no record of a repository counts past this number: Git numbers them one
// at a time
const MOST_SEQ: u64 = 1 << 40;

fn record_of(bytes: &[u8]) -> Option<Record> {
    let mut r = crate::codec::Reader::new(bytes);
    let magic = r.raw(4).ok()?;
    let (fork, rid) = match magic {
        b"CGM1" => (false, false),
        b"CGM2" => (false, true),
        b"CGM3" => (true, false),
        _ => return None,
    };
    let owner = r.hash().ok()?;
    let repo = r.string().ok()?;
    r.string().ok()?;
    let public = r.bool().ok()?;
    r.string().ok()?;
    for _ in 0..r.count(8).ok()? {
        r.string().ok()?;
    }
    r.string().ok()?;
    if fork {
        if r.bool().ok()? {
            r.raw(16).ok()?;
        }
        r.hash().ok()?;
        r.string().ok()?;
        r.string().ok()?;
    } else if rid {
        r.raw(16).ok()?;
    }
    let seq = r.u64().ok()?;
    r.u64().ok()?;
    let signer = r.hash().ok()?;
    let sig: [u8; 64] = r.raw(64).ok()?.try_into().ok()?;
    if !r.done() || bytes.len() < 64 {
        return None;
    }
    let mut m = META_CONTEXT.to_vec();
    m.extend_from_slice(&bytes[..bytes.len() - 64]);
    crate::keys::verify(&signer, &m, &sig).then_some(Record { owner, repo, public, seq, signer })
}

// The newest public record of the repository this box holds, by its
// number. Only a record that is the owner's, of this repository, signed by
// a device of the account the box holds and numbered sanely counts: a
// record anyone else made up never holds a purge back.
fn newest_public(root: &Path, p: &Purge, base: &str, account: &crate::account::Account) -> io::Result<Option<u64>> {
    let Some(key) = p.prefix.strip_prefix("git/pub/").and_then(|r| r.strip_suffix('/')) else { return Ok(None) };
    let mut names = Vec::new();
    walk(root, &format!("{base}{KEEP}"), &mut names)?;
    let mut newest = None;
    for n in names {
        let bytes = match crate::boxes::read_blob(&checked(root, &n)?, 1 << 20) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let Some(r) = record_of(&bytes) else { continue };
        if r.public
            && r.owner == p.owner
            && r.repo.to_ascii_lowercase() == key
            && account.member(&r.signer).is_some()
            && r.seq <= MOST_SEQ
        {
            newest = newest.max(Some(r.seq));
        }
    }
    Ok(newest)
}

fn done_seq(root: &Path, slot: &str) -> io::Result<Option<u64>> {
    match crate::boxes::read_blob(&checked(root, &format!("{PURGED}/{slot}"))?, 64) {
        Ok(b) => Ok(Some(u64::from_le_bytes(b.try_into().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "purge record is corrupt"))?))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// A purge a device put in `o/<space>/retention/purge` (or bare, on a box of
/// one owner), under the store's mutation lock. Nothing of it is kept as a
/// live file.
pub(crate) fn apply(root: &Path, space: Option<&str>, bytes: &[u8]) -> io::Result<()> {
    let p = Purge::parse(bytes)?;
    let account = p.check(root, space)?;
    let scoped = space.is_some();
    let slot = p.slot(scoped);
    if p.history {
        return journal_and_finish(root, &p, scoped, &slot, bytes);
    }
    // the box is the last check: a repository made public again after the
    // record this purge is for keeps its public copy
    if newest_public(root, &p, &p.base(scoped), &account)?.is_some_and(|public| public > p.seq) {
        return Err(refused("the repository was made public again after it went private"));
    }
    match done_seq(root, &slot)? {
        Some(done) if p.seq < done => return Err(refused("a later purge of it already ran")),
        // done already: a crash may have left its journal
        Some(done) if p.seq == done => return clear(root, &slot),
        _ => {},
    }
    journal_and_finish(root, &p, scoped, &slot, bytes)
}

fn journal_and_finish(root: &Path, p: &Purge, scoped: bool, slot: &str, bytes: &[u8]) -> io::Result<()> {
    let mut journal = vec![u8::from(scoped)];
    journal.extend_from_slice(bytes);
    atomic_write(root, &format!("{PURGING}/{slot}"), &journal, None)?;
    retention::sync_parents(root, &root.join(PURGING))?;
    finish(root, p, scoped, slot)
}

/// Purges a crash left part way, checked again first.
pub(crate) fn resume(root: &Path) -> io::Result<usize> {
    let dir = checked(root, PURGING)?;
    let entries = match crate::nofollow::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut n = 0;
    for entry in entries {
        let entry = entry?;
        let slot = entry.file_name().to_string_lossy().into_owned();
        let journal = crate::boxes::read_blob(&entry.path(), 1 << 16)?;
        let (scoped, bytes) = match journal.split_first() {
            Some((0, b)) => (false, b),
            Some((1, b)) => (true, b),
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "purge journal entry is corrupt")),
        };
        let p = Purge::parse(bytes)?;
        let account = p.check(root, None)?;
        if p.slot(scoped) != slot {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "purge journal entry is misplaced"));
        }
        if p.history {
            finish(root, &p, scoped, &slot)?;
        } else if done_seq(root, &slot)?.is_some_and(|done| done >= p.seq) || newest_public(root, &p, &p.base(scoped), &account)?.is_some_and(|public| public > p.seq) {
            clear(root, &slot)?;
        } else {
            finish(root, &p, scoped, &slot)?;
        }
        n += 1;
    }
    Ok(n)
}

fn finish(root: &Path, p: &Purge, scoped: bool, slot: &str) -> io::Result<()> {
    if p.history {
        return finish_history(root, p, scoped, slot);
    }
    let base = p.base(scoped);
    let mut live = Vec::new();
    walk(root, &base, &mut live)?;
    // a history purge leaves every live file; a whole one all but the records
    live.retain(|name| !name[base.len()..].starts_with(KEEP));
    // every retained version under it, but those of a record still live
    let names = checked(root, ".retained-v1/names")?;
    let mut drop: Vec<(String, String, Vec<String>, bool)> = Vec::new();
    if let Some(dirs) = dir_entries(&names)? {
        for dir in dirs {
            let dir = dir?;
            if !dir.file_type()?.is_dir() {
                continue;
            }
            let name = match crate::boxes::read_blob(&dir.path().join("name"), 4096) {
                Ok(b) => String::from_utf8(b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            if !name.starts_with(&base) {
                continue;
            }
            if !retention::pins_for_name(root, &name)?.is_empty() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a recovery commitment pins {name}: not purged")));
            }
            let kept = if name[base.len()..].starts_with(KEEP) { retention::digest_file(&root.join(&name)).ok() } else { None };
            let digests = crate::nofollow::read_dir(dir.path())?
                .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
                .collect::<io::Result<Vec<_>>>()?
                .into_iter()
                .filter(|d| d != "name" && kept.as_deref() != Some(d.as_str()))
                .collect();
            drop.push((dir.file_name().to_string_lossy().into_owned(), name, digests, kept.is_none()));
        }
    }
    // the content to collect is written down before any name of it goes, so
    // a purge cut short still knows it on the next try
    let list = format!("{PURGING}-objects/{slot}");
    let mut objects: BTreeSet<String> = match crate::boxes::read_blob(&checked(root, &list)?, 1 << 26) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeSet::new(),
        Err(e) => return Err(e),
    };
    let before = objects.len();
    for name in &live {
        if let Ok(d) = retention::digest_file(&root.join(name)) {
            objects.insert(d);
        }
    }
    objects.extend(drop.iter().flat_map(|(_, _, d, _)| d.iter().cloned()));
    objects.retain(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()));
    if objects.len() != before || !crate::nofollow::exists(checked(root, &list)?)? {
        atomic_write(root, &list, &serde_json::to_vec(&objects).map_err(io::Error::other)?, None)?;
        retention::sync_parents(root, &root.join(format!("{PURGING}-objects")))?;
    }
    for name in &live {
        remove(root, name)?;
    }
    for (h, name, digests, whole) in &drop {
        for d in digests {
            crate::retention_lifecycle::forget_version(root, name, d)?;
            remove(root, &format!(".retained-v1/names/{h}/{d}"))?;
        }
        if *whole {
            remove(root, &format!(".retained-v1/names/{h}/name"))?;
            match crate::nofollow::remove_dir(names.join(h)) {
                Ok(()) => {},
                Err(e) if e.kind() == io::ErrorKind::NotFound => {},
                Err(e) => return Err(e),
            }
        }
    }
    collect(root, &names, &objects)?;
    atomic_write(root, &format!("{PURGED}/{slot}"), &p.seq.to_le_bytes(), None)?;
    retention::sync_parents(root, &root.join(PURGED))?;
    clear(root, slot)
}

// the content itself, unless another name still holds the same bytes
fn collect(root: &Path, names: &Path, objects: &BTreeSet<String>) -> io::Result<()> {
    let mut gone = objects.clone();
    if let Some(dirs) = dir_entries(names)? {
        for dir in dirs {
            let dir = dir?;
            if dir.file_type()?.is_dir() {
                for e in crate::nofollow::read_dir(dir.path())? {
                    gone.remove(e?.file_name().to_string_lossy().as_ref());
                }
            }
        }
    }
    for d in &gone {
        let object = checked(root, &format!(".retained-v1/objects/{d}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            match std::fs::metadata(&object) {
                Ok(m) if m.nlink() > 1 => continue,
                Ok(_) => {},
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            }
        }
        #[cfg(not(unix))]
        let _ = object;
        remove(root, &format!(".retained-v1/objects/{d}"))?;
    }
    Ok(())
}

// A history purge: exactly the versions it names, each only while its file
// is not live with those bytes. Every step can be repeated: a purge cut
// short, or the same purge again, drops nothing it did not name.
fn finish_history(root: &Path, p: &Purge, scoped: bool, slot: &str) -> io::Result<()> {
    let base = p.base(scoped);
    let names = checked(root, ".retained-v1/names")?;
    let mut objects = BTreeSet::new();
    for (rel, d) in &p.drops {
        let name = format!("{base}{rel}");
        if retention::digest_file(&checked(root, &name)?).ok().as_deref() == Some(d.as_str()) {
            continue;
        }
        if !retention::pins_for_name(root, &name)?.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a recovery commitment pins {name}: not purged")));
        }
        let h = blake3::hash(name.as_bytes()).to_hex().to_string();
        crate::retention_lifecycle::forget_version(root, &name, d)?;
        remove(root, &format!(".retained-v1/names/{h}/{d}"))?;
        objects.insert(d.clone());
    }
    collect(root, &names, &objects)?;
    clear(root, slot)
}

fn clear(root: &Path, slot: &str) -> io::Result<()> {
    remove(root, &format!("{PURGING}-objects/{slot}"))?;
    remove(root, &format!("{PURGING}/{slot}"))
}

fn dir_entries(dir: &Path) -> io::Result<Option<crate::nofollow::ReadDir>> {
    match crate::nofollow::read_dir(dir) {
        Ok(d) => Ok(Some(d)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn remove(root: &Path, relative: &str) -> io::Result<()> {
    #[cfg(test)]
    tests::step()?;
    let path = checked(root, relative)?;
    match crate::nofollow::remove_file(&path) {
        Ok(()) => retention::sync_parents(root, path.parent().unwrap()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn walk(root: &Path, relative: &str, out: &mut Vec<String>) -> io::Result<()> {
    let entries = match crate::nofollow::read_dir(checked(root, relative.trim_end_matches('/'))?) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let name = format!("{}/{}", relative.trim_end_matches('/'), entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            walk(root, &name, out)?;
        } else {
            out.push(name);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::{DirStore, PieceStore};
    use crate::client::Client;
    use std::cell::Cell;

    thread_local! { static CRASH: Cell<Option<u64>> = const { Cell::new(None) }; }
    // a crash after this many removals: the process stops writing there
    pub(super) fn step() -> io::Result<()> {
        CRASH.with(|c| match c.get() {
            Some(0) => Err(io::Error::other("crashed")),
            Some(n) => {
                c.set(Some(n - 1));
                Ok(())
            },
            None => Ok(()),
        })
    }

    const SECRET: &[u8] = b"PUBLIC-PLAINTEXT-7731";
    const OLDER: &[u8] = b"OLDER-PUBLIC-PLAINTEXT-5519";

    // files under `dir` holding `needle`, anywhere, retained versions included
    fn holds(dir: &Path, needle: &[u8]) -> bool {
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if std::fs::read(&p).unwrap_or_default().windows(needle.len()).any(|w| w == needle) {
                    return true;
                }
            }
        }
        false
    }

    struct World {
        _t: tempfile::TempDir,
        root: std::path::PathBuf,
        store: DirStore,
        c: Client,
        ns: String,
    }

    // a box whose account is the device's, holding a public repository
    // written, rewritten and partly deleted (so retained versions too), the
    // repository's record, and another repository with the same bytes
    fn world() -> World {
        let t = tempfile::TempDir::new().unwrap();
        let root = t.path().join("box");
        let (mut c, _) = Client::init(&t.path().join("dev"), "dev").unwrap();
        c.add_box(&root, "r", "h", "box").unwrap();
        c.sync().unwrap();
        let ns = format!("o/{}/", hex::encode(c.owner()));
        assert!(root.join(format!(".retained-v1/accounts/{}", hex::encode(c.owner()))).exists(), "the box anchors the account");
        let store = DirStore::open(&root).unwrap();
        let put = |n: &str, b: &[u8]| store.put(&format!("{ns}{n}"), b).unwrap();
        put("git/pub/demo/packs/a", OLDER);
        put("git/pub/demo/packs/a", SECRET);
        put("git/pub/demo/tips/t", OLDER);
        store.delete(&format!("{ns}git/pub/demo/tips/t")).unwrap();
        put("git/pub/demo/talk/x", SECRET);
        put("git/pub/demo/meta/m", b"record: private");
        put("git/pub/other/packs/b", b"another repository");
        World { _t: t, root, store, c, ns }
    }

    // replaced and deleted versions are there with home-loss protection, and
    // gone at once without it
    fn older_as_kept(w: &World) -> bool {
        holds(&w.root, OLDER) == crate::protection::ON
    }

    fn purge(w: &World, prefix: &str, seq: u64) -> Vec<u8> {
        Purge::sign(w.c.owner(), prefix, seq, w.c.device_key().as_ref()).encode()
    }

    fn put(w: &World, bytes: &[u8]) -> io::Result<()> {
        w.store.put(&format!("{}{NAME}", w.ns), bytes)
    }

    fn purged(w: &World) {
        assert!(!holds(&w.root, SECRET), "the public copy is gone");
        assert!(!holds(&w.root, OLDER), "its older versions are gone");
        assert_eq!(w.store.get(&format!("{}git/pub/demo/meta/m", w.ns)).unwrap(), b"record: private");
        assert_eq!(w.store.get(&format!("{}git/pub/other/packs/b", w.ns)).unwrap(), b"another repository");
        assert!(!w.root.join(PURGING).read_dir().is_ok_and(|mut d| d.next().is_some()));
    }

    #[test]
    fn a_signed_purge_removes_the_public_copy_and_its_retained_versions() {
        let w = world();
        assert!(older_as_kept(&w));
        put(&w, &purge(&w, "git/pub/demo/", 3)).unwrap();
        purged(&w);
        // the same purge again is done already; an older one never runs
        put(&w, &purge(&w, "git/pub/demo/", 3)).unwrap();
        assert!(put(&w, &purge(&w, "git/pub/demo/", 2)).unwrap_err().to_string().contains("later purge"));
        // public again, then private again: a newer purge runs
        w.store.put(&format!("{}git/pub/demo/packs/c", w.ns), SECRET).unwrap();
        put(&w, &purge(&w, "git/pub/demo/", 5)).unwrap();
        purged(&w);
    }

    #[test]
    fn a_forged_or_unsigned_purge_is_refused_and_removes_nothing() {
        let w = world();
        let stranger = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        let owner = w.c.owner();
        let good = Purge::parse(&purge(&w, "git/pub/demo/", 3)).unwrap();
        let mut other_seq = good.clone();
        other_seq.seq = 4;
        let mut unsigned = good.clone();
        unsigned.sig = [0; 64];
        let tries: Vec<(&str, Vec<u8>)> = vec![
            ("not a purge", b"{}".to_vec()),
            ("not signed by a device", Purge::sign(owner, "git/pub/demo/", 3, &stranger).encode()),
            ("signature", other_seq.encode()),
            ("signature", unsigned.encode()),
            ("only a public Git copy", purge(&w, "b/", 3)),
            ("only a public Git copy", purge(&w, "git/pub/", 3)),
            ("only a public Git copy", purge(&w, "git/pub/../", 3)),
        ];
        for (why, bytes) in tries {
            let e = put(&w, &bytes).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{why}: {e}");
            assert!(e.to_string().contains(why), "{why}: {e}");
        }
        // signed for one owner, sent into another's space
        let elsewhere = format!("o/{}/{NAME}", hex::encode([7u8; 32]));
        assert!(w.store.put(&elsewhere, &good.encode()).unwrap_err().to_string().contains("another owner"));
        // a box that holds no account for the owner purges nothing
        std::fs::remove_file(w.root.join(format!(".retained-v1/accounts/{}", hex::encode(owner)))).unwrap();
        assert!(put(&w, &good.encode()).unwrap_err().to_string().contains("no account"));
        assert!(holds(&w.root, SECRET) && older_as_kept(&w));
    }

    // a Git repository record as core/git/remote/src/record.rs writes one,
    // signed by `by`
    fn record(w: &World, public: bool, seq: u64, by: &dyn crate::keys::KeySigner) -> Vec<u8> {
        let mut x = crate::codec::Writer::default();
        x.raw(b"CGM1");
        x.raw(&w.c.owner());
        x.str("Demo");
        x.str("ann");
        x.bool(public);
        x.str("");
        x.u64(0);
        x.str("main");
        x.u64(seq);
        x.u64(1);
        x.raw(&by.public());
        let mut body = x.buf;
        let mut m = META_CONTEXT.to_vec();
        m.extend_from_slice(&body);
        let sig = by.sign(&m);
        body.extend_from_slice(&sig);
        body
    }

    fn put_record(w: &World, name: &str, bytes: &[u8]) {
        w.store.put(&format!("{}git/pub/demo/meta/{name}", w.ns), bytes).unwrap();
    }

    #[test]
    fn a_purge_older_than_the_repository_going_public_again_is_refused() {
        let w = world();
        let device = w.c.device_key();
        assert!(record_of(&record(&w, true, 4, device.as_ref())).is_some_and(|r| r.public && r.seq == 4));
        // private at 3, public again at 4 from another device: the stale
        // purge for 3 leaves the public copy
        put_record(&w, "private3", &record(&w, false, 3, device.as_ref()));
        put_record(&w, "public4", &record(&w, true, 4, device.as_ref()));
        let e = put(&w, &purge(&w, "git/pub/demo/", 3)).unwrap_err();
        assert!(e.to_string().contains("made public again"), "{e}");
        assert!(holds(&w.root, SECRET) && older_as_kept(&w));
        // private again at 5: that purge runs
        put(&w, &purge(&w, "git/pub/demo/", 5)).unwrap();
        assert!(!holds(&w.root, SECRET) && !holds(&w.root, OLDER));
    }

    #[test]
    fn a_made_up_public_record_does_not_hold_a_purge_back() {
        let w = world();
        let device = w.c.device_key();
        let stranger = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        // signed by no device of the account
        put_record(&w, "stranger", &record(&w, true, 99, &stranger));
        // a device's signature, but numbered past any real record
        put_record(&w, "huge", &record(&w, true, u64::MAX, device.as_ref()));
        // the signature broken
        let mut broken = record(&w, true, 98, device.as_ref());
        let last = broken.len() - 1;
        broken[last] ^= 1;
        put_record(&w, "broken", &broken);
        // not a record at all
        put_record(&w, "junk", b"CGM1 not a record");
        put(&w, &purge(&w, "git/pub/demo/", 3)).unwrap();
        assert!(!holds(&w.root, SECRET) && !holds(&w.root, OLDER));
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn a_history_purge_drops_exactly_the_versions_it_names_and_never_more() {
        let w = world();
        let older = blake3::hash(OLDER).to_hex().to_string();
        let secret = blake3::hash(SECRET).to_hex().to_string();
        let device = w.c.device_key();
        let history = |drops: Vec<(String, String)>, by: &dyn crate::keys::KeySigner| Purge::sign_history(w.c.owner(), "git/pub/demo/", drops, by).encode();
        let tips = vec![("tips/t".to_string(), older.clone())];
        // signed by no device, or a whole purge's signature passed off: refused
        let stranger = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        assert!(put(&w, &history(tips.clone(), &stranger)).is_err());
        let mut forged = Purge::parse(&history(tips.clone(), device.as_ref())).unwrap();
        forged.drops.push(("packs/a".into(), older.clone()));
        assert!(put(&w, &forged.encode()).unwrap_err().to_string().contains("signature"));
        // nothing outside the repository's files, nor its records
        for bad in ["../x", "meta/m", "/abs", "a//b"] {
            assert!(put(&w, &history(vec![(bad.into(), older.clone())], device.as_ref())).is_err(), "{bad}");
        }
        // the deleted tips/t's older version goes; packs/a's older version,
        // not named, stays; live files stay
        put(&w, &history(tips.clone(), device.as_ref())).unwrap();
        assert!(w.store.read_retained(&format!("{}git/pub/demo/tips/t", w.ns), &older).is_err());
        assert_eq!(w.store.read_retained(&format!("{}git/pub/demo/packs/a", w.ns), &older).unwrap(), OLDER);
        assert_eq!(w.store.get(&format!("{}git/pub/demo/packs/a", w.ns)).unwrap(), SECRET);
        // a live file with the named bytes keeps them
        put(&w, &history(vec![("talk/x".into(), secret.clone())], device.as_ref())).unwrap();
        assert_eq!(w.store.get(&format!("{}git/pub/demo/talk/x", w.ns)).unwrap(), SECRET);
        // replayed after new versions are written: nothing new goes
        w.store.put(&format!("{}git/pub/demo/tips/u", w.ns), b"NEW-1").unwrap();
        w.store.put(&format!("{}git/pub/demo/tips/u", w.ns), b"NEW-2").unwrap();
        w.store.delete(&format!("{}git/pub/demo/tips/u", w.ns)).unwrap();
        put(&w, &history(tips, device.as_ref())).unwrap();
        for v in [&b"NEW-1"[..], b"NEW-2"] {
            let d = blake3::hash(v).to_hex().to_string();
            assert_eq!(w.store.read_retained(&format!("{}git/pub/demo/tips/u", w.ns), &d).unwrap(), v);
        }
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn a_purge_cut_short_at_any_step_finishes_on_the_next_try_or_poll() {
        let mut steps = 0;
        loop {
            let w = world();
            CRASH.with(|c| c.set(Some(steps)));
            let r = put(&w, &purge(&w, "git/pub/demo/", 3));
            CRASH.with(|c| c.set(None));
            if r.is_ok() {
                purged(&w);
                assert!(steps > 5, "the purge has steps to cut");
                break;
            }
            // the box still answers for what it keeps
            assert_eq!(w.store.get(&format!("{}git/pub/demo/meta/m", w.ns)).unwrap(), b"record: private");
            if steps % 2 == 0 {
                put(&w, &purge(&w, "git/pub/demo/", 3)).unwrap();
            } else {
                assert!(w.store.with_authority_lock(|s| resume(s.root())).unwrap() <= 1);
            }
            purged(&w);
            steps += 1;
        }
    }
}
