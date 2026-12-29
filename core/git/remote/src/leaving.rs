//! Release files that are to leave the clear (docs/design/ci.md, Releases):
//! nothing is deleted while a box is away or a record cannot be read, and a
//! box that is away keeps what it has. So what a change takes out is written
//! down in the device's folder first (`git-leaving/`), said on the release's
//! page, and taken off the boxes once all of them answer.
//!
//! Another of the owner's devices may be storing the same file for a release
//! just then. It says so on the boxes first (`storing/`), and what is only
//! listed under a draft may be a release in a moment: both wait a day from
//! when this device first saw them, by its own clock.
use crate::record::{hex, id_of};
use crate::releases::{Asset, Release};
use crate::repo::{area, locate, Fresh};
use crate::storage::Storage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a file is left alone that a release may be about to name
const DAY: u64 = 86_400;
/// What was read of the boxes counts this long for the next file to go
const JUST_READ: Duration = Duration::from_secs(1);

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Left {
    repo: String,
    tag: String,
    name: String,
    oid: String,
    /// not before
    after: u64,
    /// the marks on the boxes this device has waited for
    marks: BTreeSet<String>,
}

fn dir(c: &dyn Storage) -> PathBuf {
    c.dir().join("git-leaving")
}

fn at(c: &dyn Storage, repo: &str, oid: &str) -> PathBuf {
    dir(c).join(format!("{}-{oid}", commonty_git_core::name::repo_key(repo)))
}

fn write(c: &dyn Storage, l: &Left) -> Result<(), String> {
    std::fs::create_dir_all(dir(c)).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(l).map_err(|e| e.to_string())?;
    commonty_storage::kept::write(&at(c, &l.repo, &l.oid), &bytes).map_err(|e| e.to_string())
}

fn read(at: &Path) -> Result<Option<Left>, String> {
    let Some(b) = commonty_storage::kept::read(at).map_err(|e| format!("{}: {e}", at.display()))? else { return Ok(None) };
    serde_json::from_slice(&b).map(Some).map_err(|e| format!("{}: {e}", at.display()))
}

// a half-written one has another name
fn all(c: &dyn Storage) -> Result<Vec<Left>, String> {
    let files = match std::fs::read_dir(dir(c)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        files => files.map_err(|e| e.to_string())?,
    };
    let mut out = Vec::new();
    for f in files {
        let f = f.map_err(|e| e.to_string())?;
        if f.file_name().to_string_lossy().rsplit('-').next().is_some_and(|o| commonty_git_core::lfs::oid_ok(o.as_bytes())) {
            out.extend(read(&f.path())?);
        }
    }
    Ok(out)
}

fn of(c: &dyn Storage, repo: &str) -> Result<Vec<Left>, String> {
    Ok(all(c)?.into_iter().filter(|l| l.repo == repo).collect())
}

fn forget(c: &dyn Storage, repo: &str, oid: &str) {
    let _ = std::fs::remove_file(at(c, repo, oid));
}

/// Written down before the record that no longer names them
pub(crate) fn note(c: &dyn Storage, repo: &str, tag: &str, files: &[Asset]) -> Result<(), String> {
    files.iter().try_for_each(|f| write(c, &Left { repo: repo.into(), tag: tag.into(), name: f.name.clone(), oid: f.oid.clone(), after: 0, marks: BTreeSet::new() }))
}

// Where a device says on the boxes, before it stores a file in the clear, that
// a release is to name it: each mark is named by its hash
const MARKS: &str = "storing";

#[derive(Serialize, Deserialize)]
struct Mark {
    oid: String,
    by: String,
    at: u64,
}

/// A file about to be stored in the clear, for a release to name: said on the
/// boxes, where the owner's every device sees it before it takes a file off
pub(crate) fn storing(c: &mut dyn Storage, repo: &str, oid: &str, now: u64) -> Result<(), String> {
    let mark = Mark { oid: oid.into(), by: hex(&c.device_key().public()), at: now };
    let bytes = serde_json::to_vec(&mark).map_err(|e| e.to_string())?;
    area(c, repo, true).put_all(None, &[(format!("{MARKS}/{}", hex(&id_of(&bytes))), bytes)])
}

/// The marks on the boxes, by file. Read before the records are: a device
/// takes its marks away only once its record is there. An error while a box
/// does not say what it holds
pub(crate) fn marks(c: &mut dyn Storage, repo: &str) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let mut a = area(c, repo, true);
    let (names, silent) = a.names_and_silent(MARKS);
    if silent > 0 {
        return Err("a box does not say what is being stored".into());
    }
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let read = a.get_many(&names.iter().map(|n| format!("{MARKS}/{n}")).collect::<Vec<_>>());
    for (name, b) in names.into_iter().zip(read) {
        // one taken away since, or that is none
        if let Some(m) = b.ok().and_then(|b| serde_json::from_slice::<Mark>(&b).ok()) {
            out.entry(m.oid).or_default().insert(name);
        }
    }
    Ok(out)
}

/// The release these were stored for is written, in the clear or as a draft:
/// this device's marks go
pub(crate) fn stored(c: &mut dyn Storage, repo: &str, files: &[Asset]) {
    let me = hex(&c.device_key().public());
    let mut a = area(c, repo, true);
    let names: Vec<String> = a.names(MARKS).into_iter().map(|n| format!("{MARKS}/{n}")).collect();
    for (name, b) in names.iter().zip(a.get_many(&names)) {
        let mark = b.ok().and_then(|b| serde_json::from_slice::<Mark>(&b).ok());
        if mark.is_some_and(|m| m.by == me && files.iter().any(|f| f.oid == m.oid)) {
            let _ = a.delete(name);
        }
    }
}

/// What is off every box now is done with. A box that does not say what it
/// holds may hold it still
pub(crate) fn settle(c: &mut dyn Storage, repo: &str) {
    let left = match of(c, repo) {
        Ok(left) if !left.is_empty() => left,
        Ok(_) => return,
        Err(e) => return eprintln!("git {repo}: {e}"),
    };
    let (names, silent) = area(c, repo, true).names_and_silent("lfs");
    for l in left.iter().filter(|_| silent == 0) {
        if !names.iter().any(|n| n.starts_with(&format!("{}.", l.oid))) {
            forget(c, repo, &l.oid);
        }
    }
}

/// The files that are to be off the boxes and may not be, by their release's
/// tag: what this device wrote down, and a draft's that a box still lists,
/// whichever device made it one. `all`: the repository's releases
pub fn behind(c: &mut dyn Storage, repo: &str, all: &[Release]) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if !locate(c, repo).1 {
        return Ok(out);
    }
    let shown: BTreeSet<&str> = all.iter().filter(|r| !r.draft).flat_map(|r| r.assets.iter().map(|a| a.oid.as_str())).collect();
    for l in of(c, repo)?.into_iter().filter(|l| !shown.contains(l.oid.as_str())) {
        out.entry(l.tag).or_default().insert(l.name);
    }
    for (tag, a) in listed_of_drafts(c, repo, all).into_iter().filter(|(_, a)| !shown.contains(a.oid.as_str())) {
        out.entry(tag).or_default().insert(a.name);
    }
    Ok(out)
}

fn listed_of_drafts(c: &mut dyn Storage, repo: &str, all: &[Release]) -> Vec<(String, Asset)> {
    let drafts: Vec<(String, Asset)> = all.iter().filter(|r| r.draft).flat_map(|r| r.assets.iter().map(|a| (r.tag.clone(), a.clone()))).collect();
    if drafts.is_empty() {
        return drafts;
    }
    let there: BTreeSet<String> = area(c, repo, true).lfs_objects().into_iter().collect();
    drafts.into_iter().filter(|(_, a)| there.contains(&a.oid)).collect()
}

/// Takes off the boxes what is to leave a public repository's clear and
/// nothing there names any more. An error, and nothing gone, while a box does
/// not answer or a record of it cannot be read
pub fn clear(c: &mut dyn Storage, repo: &str, fresh: &Fresh, now: u64) -> Result<(), String> {
    match locate(c, repo).0 {
        Some((_, m)) if m.public => {}
        // its whole public copy goes instead
        Some((_, m)) => {
            if fresh.may_purge(c, &m).is_ok() {
                of(c, repo)?.iter().for_each(|l| forget(c, repo, &l.oid));
            }
            return Ok(());
        }
        None => return Ok(()),
    }
    let all = crate::releases::list(c, repo)?;
    let known: BTreeSet<String> = of(c, repo)?.into_iter().map(|l| l.oid).collect();
    for (tag, a) in listed_of_drafts(c, repo, &all) {
        if !known.contains(&a.oid) {
            write(c, &Left { repo: repo.into(), tag, name: a.name, oid: a.oid, after: now + DAY, marks: BTreeSet::new() })?;
        }
    }
    let left: Vec<Left> = of(c, repo)?.into_iter().filter(|l| l.after <= now).collect();
    if left.is_empty() {
        return Ok(());
    }
    let mut drops = Vec::new();
    let mut read = None;
    for l in left {
        // looked at again just before each goes, the marks first
        let (marks, named) = match read.take().filter(|(at, _)| Instant::elapsed(at) < JUST_READ) {
            Some((_, seen)) => seen,
            None => {
                let marks = marks(c, repo)?;
                let held = crate::left_out::none(c, repo, true, "Taking files off the boxes", None)?;
                (marks, held.named(c, repo, true, &|_, _| false)?)
            }
        };
        let at = Instant::now();
        let its = marks.get(&l.oid).cloned().unwrap_or_default();
        if named.contains(&l.oid) {
            forget(c, repo, &l.oid);
        } else if !its.is_subset(&l.marks) {
            write(c, &Left { after: now + DAY, marks: its, ..l })?;
        } else {
            let mut a = area(c, repo, true);
            drops.extend(crate::repo::lfs_versions(a.as_mut(), &l.oid));
            a.lfs_delete(&l.oid)?;
            for m in its {
                a.delete(&format!("{MARKS}/{m}"))?;
            }
            a.done()?;
        }
        read = Some((at, (marks, named)));
    }
    if !drops.is_empty() {
        crate::repo::purge_history(c, repo, drops, fresh.seen());
    }
    settle(c, repo);
    Ok(())
}

/// Whether anything is written down to leave the boxes
pub fn waits(c: &dyn Storage) -> Result<bool, String> {
    Ok(!all(c)?.is_empty())
}

/// `clear` for every repository with something written down, once every box
/// answers. One this device does not find now waits
pub fn retry(c: &mut dyn Storage, seen: &dyn Fn(&str) -> Result<u64, String>) {
    let repos: BTreeSet<String> = match all(c) {
        Ok(all) => all.into_iter().map(|l| l.repo).collect(),
        Err(e) => return eprintln!("git: files to leave the boxes wait: {e}"),
    };
    if repos.is_empty() || !crate::repo::all_answer(c) {
        return;
    }
    for repo in repos {
        let r = seen(&repo).and_then(|s| {
            let fresh = Fresh::with(crate::repo::reached_all(c), s, crate::order::get(&c.owner()));
            clear(c, &repo, &fresh, crate::repo::now())
        });
        if let Err(e) = r {
            eprintln!("git {repo}: files to leave the boxes wait: {e}");
        }
    }
}
