// The image library on the device (docs/design/images.md): a repository's
// own images read from its copy at a commit, and the member's library
// entries, signed records in their own storage (`images/entries/<name>/`,
// encrypted like any of their files), each version's definition and files
// kept beside them as one bundle (`images/defs/<sha256>`).

use crate::gitcli::Git;
use crate::record::{hex, id_of, Key};
use crate::storage::Storage;
use base64::Engine;
use commonty_ci_workflow::library::{self, Author, Definition, Entry, Source, Version, Visibility};
use commonty_storage::keys::{KeySigner, Signers};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) const ENTRIES: &str = "images/entries";
const DEFS: &str = "images/defs";
// a definition and its files together
const MOST_BUNDLE: usize = 16 << 20;

/// A definition with the files it names, as kept and as a box is given it
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    /// the YAML as written
    pub definition: String,
    /// path inside the definition's folder -> base64 bytes
    pub files: BTreeMap<String, String>,
    /// `<name>.lock.json`, when there is one
    pub lock: Option<String>,
}

impl Bundle {
    pub fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a bundle is JSON")
    }

    pub fn sha256(&self) -> String {
        hex(&Sha256::digest(self.bytes()))
    }

    /// library::version_id over what it holds; the base's version is the
    /// base as named until the fleet versions its bases
    pub fn version_id(&self, d: &Definition) -> String {
        let files: Vec<(String, [u8; 32])> = self
            .files
            .iter()
            .map(|(p, b)| {
                let raw = base64::engine::general_purpose::STANDARD
                    .decode(b)
                    .unwrap_or_default();
                (p.clone(), Sha256::digest(&raw).into())
            })
            .collect();
        let lock: Option<[u8; 32]> = self
            .lock
            .as_ref()
            .map(|l| Sha256::digest(l.as_bytes()).into());
        library::version_id(
            self.definition.as_bytes(),
            &files,
            &base_word(d),
            lock.as_ref(),
        )
    }
}

fn base_word(d: &Definition) -> String {
    match &d.base {
        library::Base::Fleet(b) | library::Base::Image(b) => b.clone(),
    }
}

fn ls(git: &Git, commit: &str, under: &str) -> Result<Vec<String>, String> {
    let out = git
        .cmd()
        .args(["ls-tree", "-r", "-z", "--name-only", commit, "--", under])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "git ls-tree: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out
        .stdout
        .split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .filter_map(|n| String::from_utf8(n.to_vec()).ok())
        .collect())
}

fn blob(git: &Git, commit: &str, path: &str, most: usize) -> Result<Vec<u8>, String> {
    let out = git
        .cmd()
        .args(["cat-file", "blob", &format!("{commit}:{path}")])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "{path}: not in {}",
            &commit[..12.min(commit.len())]
        ));
    }
    if out.stdout.len() > most {
        return Err(format!("{path}: over {} KiB", most >> 10));
    }
    Ok(out.stdout)
}

fn commit_ok(c: &str) -> bool {
    c.len() == 40 && c.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A branch, tag or commit of the copy, as a commit id
pub fn commit_of(bare: &Path, reference: &str) -> Result<String, String> {
    if reference.is_empty() || reference.starts_with('-') || reference.len() > 255 {
        return Err("not a branch, tag or commit".into());
    }
    let git = Git::at(bare);
    for r in [
        format!("refs/heads/{reference}"),
        format!("refs/tags/{reference}"),
        reference.to_string(),
    ] {
        let out = git
            .cmd()
            .args(["rev-parse", "--verify", "-q", &format!("{r}^{{commit}}")])
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            let c = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if commit_ok(&c) {
                return Ok(c);
            }
        }
    }
    Err(format!("{reference}: no such branch, tag or commit"))
}

/// One definition at `path` in the copy, read with the files it names
/// (each relative to its own folder) and the lock beside it
pub fn bundle_at(bare: &Path, commit: &str, path: &str) -> Result<(Definition, Bundle), String> {
    if !commit_ok(commit) {
        return Err("not a commit id".into());
    }
    let git = Git::at(bare);
    let bytes = blob(&git, commit, path, library::MOST_FILE)?;
    let d = library::parse(&bytes, Author::Member)?;
    let folder = path
        .rsplit_once('/')
        .map(|(f, _)| format!("{f}/"))
        .unwrap_or_default();
    let mut wanted: Vec<String> = d.files.clone();
    wanted.extend(d.nixos.clone());
    let mut files = BTreeMap::new();
    let mut total = bytes.len();
    for w in wanted {
        let full = format!("{folder}{w}");
        let names = if w.ends_with('/') {
            ls(&git, commit, &full)?
        } else {
            vec![full.clone()]
        };
        if names.is_empty() {
            return Err(format!("files: {w} is not in the repository"));
        }
        for n in names {
            let b = blob(&git, commit, &n, MOST_BUNDLE)?;
            total += b.len();
            if total > MOST_BUNDLE {
                return Err(format!(
                    "the definition and its files are over {} MiB",
                    MOST_BUNDLE >> 20
                ));
            }
            files.insert(
                n[folder.len()..].to_string(),
                base64::engine::general_purpose::STANDARD.encode(&b),
            );
        }
    }
    let lock_path = format!("{folder}{}.lock.json", d.name);
    let lock = blob(&git, commit, &lock_path, MOST_BUNDLE)
        .ok()
        .and_then(|b| String::from_utf8(b).ok());
    let text = String::from_utf8(bytes).map_err(|_| "the definition is not UTF-8")?;
    Ok((
        d,
        Bundle {
            definition: text,
            files,
            lock,
        },
    ))
}

/// A repository's own images at `commit` (images.md, A repository's own
/// images): each file found, with its definition and version or why not
pub fn repo_images(bare: &Path, commit: &str, folder: &str) -> Result<Value, String> {
    if !commit_ok(commit) {
        return Err("not a commit id".into());
    }
    let git = Git::at(bare);
    let names = ls(&git, commit, &format!("{folder}/images/"))?;
    let mut seen = BTreeMap::new();
    let mut out = Vec::new();
    for path in library::image_paths(folder, &names) {
        let item = match bundle_at(bare, commit, &path) {
            Ok((d, _)) if seen.contains_key(&d.name) => {
                json!({ "path": path, "error": format!("{} also defines \"{}\"", seen[&d.name], d.name) })
            }
            Ok((d, b)) => {
                seen.insert(d.name.clone(), path.clone());
                json!({
                    "path": path,
                    "name": d.name,
                    "description": d.description,
                    "base": base_word(&d),
                    "os": d.os(),
                    "uses": d.uses,
                    "labels": d.labels,
                    "locked": b.lock.is_some(),
                    "version": b.version_id(&d),
                })
            }
            Err(e) => json!({ "path": path, "error": e }),
        };
        out.push(item);
    }
    Ok(json!({ "commit": commit, "images": out }))
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    body: String,
    signer: String,
    sig: String,
}

fn message(body: &[u8]) -> Vec<u8> {
    let mut m = b"commonty image entry v1\0".to_vec();
    m.extend_from_slice(body);
    m
}

fn encode(e: &Entry, key: &dyn KeySigner) -> Result<Vec<u8>, String> {
    let body = serde_json::to_string(e).map_err(|e| e.to_string())?;
    let sig = key.sign(&message(body.as_bytes()));
    serde_json::to_vec(&Envelope {
        body,
        signer: hex(&key.public()),
        sig: hex(&sig),
    })
    .map_err(|e| e.to_string())
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// The key that says it signed this entry
pub(crate) fn signer_named(bytes: &[u8]) -> Option<Key> {
    let e: Envelope = serde_json::from_slice(bytes).ok()?;
    unhex(&e.signer)?.try_into().ok()
}

/// An entry record, kept only when a device of the account signed it and it
/// is well formed and of the account's own name
pub fn decode(bytes: &[u8], owner: &str, signers: &Signers) -> Option<Entry> {
    if bytes.len() > 1 << 20 {
        return None;
    }
    let env: Envelope = serde_json::from_slice(bytes).ok()?;
    let e: Entry = serde_json::from_str(&env.body).ok()?;
    let signer: Key = unhex(&env.signer)?.try_into().ok()?;
    let sig: [u8; 64] = unhex(&env.sig)?.try_into().ok()?;
    let ok = e.owner == owner
        && e.shape_ok()
        && signers.counts(&signer, || id_of(bytes))
        && VerifyingKey::from_bytes(&signer)
            .and_then(|k| {
                k.verify_strict(&message(env.body.as_bytes()), &Signature::from_bytes(&sig))
            })
            .is_ok();
    ok.then_some(e)
}

/// The member's library: the newest valid record of each name, each newer
/// record checked against the one before (library::step), deleted ones too
pub fn entries(c: &dyn Storage, owner: &str) -> Vec<Entry> {
    let signers = c.signers();
    let mut by_name: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for l in c.list() {
        let Some(rest) = l.path.strip_prefix(&format!("{ENTRIES}/")) else {
            continue;
        };
        let Some((name, id)) = rest.split_once('/') else {
            continue;
        };
        let Ok(b) = c.get(&l.name) else { continue };
        if hex(&id_of(&b)) != id {
            continue;
        }
        if let Some(e) = decode(&b, owner, &signers).filter(|e| e.name == name) {
            by_name.entry(name.to_string()).or_default().push(e);
        }
    }
    let mut out = Vec::new();
    for (_, mut all) in by_name {
        all.sort_by_key(|e| e.seq);
        let mut held: Option<Entry> = None;
        for e in all {
            // only a record that keeps the rule replaces the one held; a
            // public flag is checked when written, where the source is known
            // a name deleted may begin again as a new entry
            let after_delete = held.as_ref().is_some_and(|h| h.deleted && e.seq > h.seq)
                && library::step(None, &e, true).is_ok();
            if after_delete || library::step(held.as_ref(), &e, true).is_ok() {
                held = Some(e);
            }
        }
        out.extend(held);
    }
    out
}

fn put_entry(c: &mut dyn Storage, e: &Entry) -> Result<(), String> {
    let key = c.device_key();
    let b = encode(e, key.as_ref())?;
    c.put(&format!("{ENTRIES}/{}/{}", e.name, hex(&id_of(&b))), &b)?;
    c.sync()
}

fn put_bundle(c: &mut dyn Storage, b: &Bundle) -> Result<String, String> {
    let sha = b.sha256();
    let name = format!("{DEFS}/{sha}");
    if c.get(&name).is_err() {
        c.put(&name, &b.bytes())?;
    }
    Ok(sha)
}

/// A version's bundle, checked against its name
pub fn bundle(c: &dyn Storage, sha: &str) -> Result<Bundle, String> {
    let b = c.get(&format!("{DEFS}/{sha}"))?;
    if hex(&Sha256::digest(&b)) != sha {
        return Err(format!(
            "{sha}: the kept definition does not match its name"
        ));
    }
    serde_json::from_slice(&b).map_err(|e| e.to_string())
}

fn write(
    c: &mut dyn Storage,
    old: Option<&Entry>,
    new: &Entry,
    source_public: bool,
) -> Result<Entry, String> {
    library::step(old, new, source_public)?;
    put_entry(c, new)?;
    Ok(new.clone())
}

fn next_version(
    e: &Entry,
    id: String,
    definition: String,
    commit: Option<String>,
    os: library::Os,
    now: u64,
    note: String,
) -> Option<Version> {
    if e.newest().is_some_and(|v| v.id == id) {
        return None;
    }
    Some(Version {
        n: e.versions.len() as u64 + 1,
        id,
        commit,
        definition,
        os,
        made: now,
        note,
    })
}

fn os_of(d: &Definition, known: &[Entry]) -> Result<library::Os, String> {
    match &d.base {
        library::Base::Fleet(_) => d.os().ok_or_else(|| "an unknown base".into()),
        library::Base::Image(id) => known
            .iter()
            .find(|e| &e.id() == id)
            .and_then(|e| e.newest())
            .map(|v| v.os)
            .ok_or_else(|| format!("base: {id} is not an image you may use")),
    }
}

/// Everything a member may pick from: the fleet's and their own
pub fn usable(c: &dyn Storage, owner: &str) -> Vec<Entry> {
    let mut all = library::fleet_entries();
    all.extend(entries(c, owner).into_iter().filter(|e| !e.deleted));
    all
}

/// A new entry from a file in one of the member's repositories, pinned to
/// `commit`; following `follow` or not
#[allow(clippy::too_many_arguments)]
pub fn add_git(
    c: &mut dyn Storage,
    owner: &str,
    bare: &Path,
    repo: &str,
    public_repo: bool,
    path: &str,
    commit: &str,
    follow: Option<String>,
    visibility: Visibility,
    now: u64,
) -> Result<Entry, String> {
    if visibility != Visibility::Me {
        return Err("only images of your own for now".into());
    }
    let (d, b) = bundle_at(bare, commit, path)?;
    let have = entries(c, owner);
    if have.iter().any(|e| e.name == d.name && !e.deleted) {
        return Err(format!("your library already has \"{}\"", d.name));
    }
    let os = os_of(&d, &usable(c, owner))?;
    let id = b.version_id(&d);
    let sha = put_bundle(c, &b)?;
    let old = have.iter().find(|e| e.name == d.name);
    let e = Entry {
        owner: owner.into(),
        name: d.name.clone(),
        description: d.description.clone(),
        visibility,
        source: Source::Git {
            repo: format!("{owner}/{repo}"),
            path: path.into(),
            follow,
        },
        uses: d.uses.clone(),
        labels: d.labels.clone(),
        follow_base: true,
        versions: vec![Version {
            n: 1,
            id,
            commit: Some(commit.into()),
            definition: sha,
            os,
            made: now,
            note: String::new(),
        }],
        deleted: false,
        seq: old.map_or(1, |o| o.seq + 1),
    };
    // a name used before and deleted is a new entry under it
    write(c, None, &e, public_repo)
}

/// A Git entry moved to `commit`: a new version when what it is made from
/// changed, else the entry as it is
pub fn update_git(
    c: &mut dyn Storage,
    owner: &str,
    name: &str,
    bare: &Path,
    public_repo: bool,
    commit: &str,
    now: u64,
) -> Result<Entry, String> {
    let have = entries(c, owner);
    let old = have
        .iter()
        .find(|e| e.name == name && !e.deleted)
        .ok_or("no such image")?;
    let Source::Git { path, .. } = &old.source else {
        return Err("only an image from Git is updated from a commit".into());
    };
    let (d, b) = bundle_at(bare, commit, path)?;
    if d.name != old.name {
        return Err(format!(
            "{path} now defines \"{}\"; add it as its own image",
            d.name
        ));
    }
    let os = os_of(&d, &usable(c, owner))?;
    let Some(v) = next_version(
        old,
        b.version_id(&d),
        b.sha256(),
        Some(commit.into()),
        os,
        now,
        String::new(),
    ) else {
        return Ok(old.clone());
    };
    put_bundle(c, &b)?;
    let mut e = old.clone();
    e.description = d.description.clone();
    e.uses = d.uses.clone();
    e.labels = d.labels.clone();
    e.versions.push(v);
    e.seq += 1;
    write(c, Some(old), &e, public_repo)
}

/// A saved image: a new one, or the next version of the one of its name
pub fn save(
    c: &mut dyn Storage,
    owner: &str,
    yaml: &str,
    visibility: Option<Visibility>,
    note: &str,
    now: u64,
) -> Result<Entry, String> {
    let d = library::parse(yaml.as_bytes(), Author::Member)?;
    if visibility.is_some_and(|v| v != Visibility::Me) {
        return Err("only images of your own for now".into());
    }
    if note.len() > 500 {
        return Err("the note is at most 500 characters".into());
    }
    if !d.files.is_empty() || d.nixos.is_some() {
        return Err("a saved image keeps no other files: put the NixOS module's text in a Git image, or list packages".into());
    }
    let b = Bundle {
        definition: yaml.into(),
        files: BTreeMap::new(),
        lock: None,
    };
    let os = os_of(&d, &usable(c, owner))?;
    let have = entries(c, owner);
    let live = have.iter().find(|e| e.name == d.name && !e.deleted);
    let sha = b.sha256();
    let id = b.version_id(&d);
    let (old, e) = match live {
        Some(o) => {
            if o.source != Source::Saved {
                return Err(format!("\"{}\" comes from Git; change it there", d.name));
            }
            let Some(v) = next_version(o, id, sha.clone(), None, os, now, note.into()) else {
                return Ok(o.clone());
            };
            let mut e = o.clone();
            e.description = d.description.clone();
            e.uses = d.uses.clone();
            e.labels = d.labels.clone();
            e.visibility = visibility.unwrap_or(o.visibility);
            e.versions.push(v);
            e.seq += 1;
            (Some(o), e)
        }
        None => (
            None,
            Entry {
                owner: owner.into(),
                name: d.name.clone(),
                description: d.description.clone(),
                visibility: visibility.unwrap_or(Visibility::Me),
                source: Source::Saved,
                uses: d.uses.clone(),
                labels: d.labels.clone(),
                follow_base: true,
                versions: vec![Version {
                    n: 1,
                    id,
                    commit: None,
                    definition: sha.clone(),
                    os,
                    made: now,
                    note: note.into(),
                }],
                deleted: false,
                seq: have
                    .iter()
                    .find(|e| e.name == d.name)
                    .map_or(1, |o| o.seq + 1),
            },
        ),
    };
    put_bundle(c, &b)?;
    write(c, old, &e, true)
}

/// Who may use it, or following a branch, or deleted: a newer record
pub fn change(
    c: &mut dyn Storage,
    owner: &str,
    name: &str,
    what: &Value,
    public_source: bool,
) -> Result<Entry, String> {
    let have = entries(c, owner);
    let old = have
        .iter()
        .find(|e| e.name == name && !e.deleted)
        .ok_or("no such image")?;
    let mut e = old.clone();
    if let Some(v) = what.get("visibility") {
        e.visibility = serde_json::from_value(v.clone())
            .map_err(|_| "visibility: me, organisation or public")?;
        if e.visibility != Visibility::Me {
            // images.md, Where entries live: public ones are written in the
            // clear by Git's ordered rule, an organisation's in its space;
            // neither is built here yet
            return Err("only images of your own for now".into());
        }
    }
    if let Some(f) = what.get("follow") {
        let Source::Git { follow, .. } = &mut e.source else {
            return Err("only an image from Git follows a branch".into());
        };
        *follow = f.as_str().map(String::from);
    }
    if what.get("deleted") == Some(&Value::Bool(true)) {
        e.deleted = true;
    }
    e.seq += 1;
    write(c, Some(old), &e, public_source)
}

/// An entry as the pages show it
pub fn shown(e: &Entry) -> Value {
    let (kind, repo, path, follow) = match &e.source {
        Source::Git { repo, path, follow } => (
            "git",
            Some(repo.clone()),
            Some(path.clone()),
            follow.clone(),
        ),
        Source::Saved => ("saved", None, None, None),
        Source::Fleet => (
            "fleet",
            None,
            Some(format!("{}/{}.yml", library::FLEET_DIR, e.name)),
            None,
        ),
    };
    json!({
        "id": e.id(),
        "owner": e.owner,
        "name": e.name,
        "description": e.description,
        "visibility": e.visibility,
        "source": { "kind": kind, "repo": repo, "path": path, "follow": follow },
        "uses": e.uses,
        "labels": e.labels,
        "base": e.newest().map(|v| v.os),
        "versions": e.versions.iter().rev().map(|v| json!({ "n": v.n, "id": v.id, "commit": v.commit, "made": v.made, "note": v.note })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_with(files: &[(&str, &str)]) -> (tempfile::TempDir, String) {
        let t = tempfile::tempdir().unwrap();
        let work = t.path().join("w");
        std::fs::create_dir_all(&work).unwrap();
        let git = |args: &[&str]| {
            let o = std::process::Command::new("git")
                .current_dir(&work)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            String::from_utf8(o.stdout).unwrap()
        };
        git(&["init", "-q", "-b", "main"]);
        for (p, body) in files {
            let f = work.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, body).unwrap();
        }
        git(&["add", "-A"]);
        git(&["commit", "-qm", "x"]);
        let commit = git(&["rev-parse", "HEAD"]).trim().to_string();
        (t, commit)
    }

    #[test]
    fn a_repositorys_images_with_their_files() {
        let (t, commit) = repo_with(&[
            (
                ".commonty/images/dev.yml",
                "name: dev\nbase: nixos-25.11\nnixos: dev.nix\nfiles: [dev/]\nlabels: [dev]\n",
            ),
            (".commonty/images/dev.nix", "{ ... }: { }\n"),
            (".commonty/images/dev/a.sh", "echo a\n"),
            (".commonty/images/dev.lock.json", "{}\n"),
            (".commonty/images/bad.yml", "name: bad\nbase: debian-13\n"),
            (
                ".commonty/images/twice.yml",
                "name: dev\nbase: ubuntu-24.04\n",
            ),
        ]);
        let w = t.path().join("w/.git");
        let found = repo_images(&w, &commit, ".commonty").unwrap();
        let images = found["images"].as_array().unwrap();
        assert_eq!(images.len(), 3);
        assert!(images[0]["error"].as_str().unwrap().contains("base"));
        assert_eq!(images[1]["name"], "dev");
        assert_eq!(images[1]["locked"], true);
        assert!(images[2]["error"]
            .as_str()
            .unwrap()
            .contains("also defines"));
        let (_, b) = bundle_at(&w, &commit, ".commonty/images/dev.yml").unwrap();
        assert_eq!(
            b.files.keys().collect::<Vec<_>>(),
            vec!["dev.nix", "dev/a.sh"]
        );
        assert!(bundle_at(&w, &commit, ".commonty/images/../x.yml").is_err());
    }

    #[test]
    fn a_record_counts_only_from_a_device_of_the_account() {
        let device = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let e = Entry {
            owner: "alice".into(),
            name: "dev".into(),
            description: String::new(),
            visibility: Visibility::Me,
            source: Source::Saved,
            uses: vec![library::Use::Computers],
            labels: vec![],
            follow_base: true,
            versions: vec![Version {
                n: 1,
                id: "a".repeat(64),
                commit: None,
                definition: "b".repeat(64),
                os: library::Os::Ubuntu,
                made: 1,
                note: String::new(),
            }],
            deleted: false,
            seq: 1,
        };
        let b = encode(&e, &device).unwrap();
        let ok = Signers {
            owner: [1; 32],
            root: None,
            devices: vec![device.verifying_key().to_bytes()],
            left: Default::default(),
        };
        let other = Signers {
            owner: [1; 32],
            root: None,
            devices: vec![[9; 32]],
            left: Default::default(),
        };
        assert_eq!(decode(&b, "alice", &ok), Some(e.clone()));
        assert_eq!(decode(&b, "alice", &other), None);
        assert_eq!(decode(&b, "mallory", &ok), None);
        let mut forged: Envelope = serde_json::from_slice(&b).unwrap();
        forged.body = forged.body.replace("\"me\"", "\"public\"");
        assert_eq!(
            decode(&serde_json::to_vec(&forged).unwrap(), "alice", &ok),
            None
        );
    }

    // the member's storage, in memory
    struct Mem {
        key: Arc<commonty_storage::keys::FileDeviceKey>,
        files: BTreeMap<String, Vec<u8>>,
        dir: std::path::PathBuf,
    }

    use std::sync::Arc;

    impl Storage for Mem {
        fn owner(&self) -> Key {
            [1; 32]
        }
        fn signers(&self) -> Signers {
            Signers {
                owner: [1; 32],
                root: None,
                devices: vec![self.key.public()],
                left: Default::default(),
            }
        }
        fn device_key(&self) -> Arc<dyn commonty_storage::keys::DeviceKey> {
            self.key.clone()
        }
        fn dir(&self) -> &Path {
            &self.dir
        }
        fn boxes(&self) -> &[commonty_storage::catalog::BoxRec] {
            &[]
        }
        fn store(&self, _: u64) -> Option<&Arc<dyn commonty_storage::boxes::PieceStore>> {
            None
        }
        fn list(&self) -> Vec<commonty_storage::client::Listed> {
            self.files
                .iter()
                .map(|(n, b)| commonty_storage::client::Listed {
                    name: n.clone(),
                    path: n.clone(),
                    version: commonty_storage_core::index::VersionId { device: 1, seq: 1 },
                    size: b.len() as u64,
                    time: 0,
                    conflict: false,
                })
                .collect()
        }
        fn get(&self, name: &str) -> Result<Vec<u8>, String> {
            self.files
                .get(name)
                .cloned()
                .ok_or_else(|| format!("{name}: none"))
        }
        fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
            self.files.insert(name.into(), data.to_vec());
            Ok(())
        }
        fn delete(&mut self, name: &str) -> Result<(), String> {
            self.files.remove(name);
            Ok(())
        }
        fn sync(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn put_reader(&mut self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
            let mut b = Vec::new();
            r.read_to_end(&mut b).map_err(|e| e.to_string())?;
            self.put(name, &b)
        }
        fn reader(&self, name: &str) -> Result<Box<dyn std::io::Read + '_>, String> {
            Ok(Box::new(std::io::Cursor::new(self.get(name)?)))
        }
    }

    #[test]
    fn the_library_kept_in_storage() {
        let mut c = Mem {
            key: Arc::new(commonty_storage::keys::FileDeviceKey::from_secret([3; 32])),
            files: BTreeMap::new(),
            dir: std::env::temp_dir(),
        };
        let y = "name: dev\nbase: ubuntu-24.04\nuse: [computers]\npackages: [git]\n";
        let e = save(&mut c, "alice", y, None, "first", 10).unwrap();
        assert_eq!((e.versions.len(), e.visibility), (1, Visibility::Me));
        // the same again is no new version; a change is
        assert_eq!(
            save(&mut c, "alice", y, None, "", 11)
                .unwrap()
                .versions
                .len(),
            1
        );
        let e = save(
            &mut c,
            "alice",
            &y.replace("[git]", "[git, vim]"),
            None,
            "vim",
            12,
        )
        .unwrap();
        assert_eq!(e.versions.len(), 2);
        assert_eq!(
            bundle(&c, &e.versions[1].definition).unwrap().definition,
            y.replace("[git]", "[git, vim]")
        );
        assert!(save(&mut c, "alice", y, Some(Visibility::Public), "", 13).is_err());
        assert!(change(
            &mut c,
            "alice",
            "dev",
            &json!({ "visibility": "public" }),
            false
        )
        .is_err());
        // what the picker offers: the fleet's NixOS first, then this
        let p = library::picker(&usable(&c, "alice"), library::FLEET_NIXOS);
        assert_eq!(
            p.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["commonty/nixos", "alice/dev"]
        );
        // a base of another image takes that image's OS
        let d2 = save(
            &mut c,
            "alice",
            "name: dev2\nbase: alice/dev\n",
            None,
            "",
            14,
        )
        .unwrap();
        assert_eq!(d2.versions[0].os, library::Os::Ubuntu);
        assert!(save(&mut c, "alice", "name: dev3\nbase: bob/dev\n", None, "", 15).is_err());
        // a record another key signed, or one that drops a version, is not taken
        let mut forged = entries(&c, "alice")
            .into_iter()
            .find(|e| e.name == "dev")
            .unwrap();
        forged.versions.pop();
        forged.seq += 10;
        let stranger = commonty_storage::keys::FileDeviceKey::from_secret([4; 32]);
        let b = encode(&forged, &stranger).unwrap();
        c.put(&format!("{ENTRIES}/dev/{}", hex(&id_of(&b))), &b)
            .unwrap();
        let mut c2 = Mem {
            key: c.key.clone(),
            files: c.files.clone(),
            dir: c.dir.clone(),
        };
        put_entry(&mut c2, &forged).unwrap();
        assert_eq!(
            entries(&c2, "alice")
                .into_iter()
                .find(|e| e.name == "dev")
                .unwrap()
                .versions
                .len(),
            2
        );
        // deleted, it is gone from the picker, and its name can be used again
        change(&mut c, "alice", "dev2", &json!({ "deleted": true }), false).unwrap();
        assert!(!usable(&c, "alice").iter().any(|e| e.name == "dev2"));
        assert_eq!(
            save(
                &mut c,
                "alice",
                "name: dev2\nbase: nixos-25.11\n",
                None,
                "",
                16
            )
            .unwrap()
            .versions
            .len(),
            1
        );
        assert_eq!(
            usable(&c, "alice")
                .iter()
                .find(|e| e.name == "dev2")
                .map(|e| e.versions[0].os),
            Some(library::Os::Nixos)
        );
    }
}
