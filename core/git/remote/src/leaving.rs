//! Release files that are to leave the clear (docs/design/ci.md, Releases):
//! nothing is deleted while a box is away or a record cannot be read, and a
//! box that is away keeps what it has. So what a change takes out is written
//! down in the device's folder first (`git-leaving/`), said on the release's
//! page, and taken off the boxes once all of them answer.
use crate::releases::{Asset, Release};
use crate::repo::{area, locate, Fresh};
use crate::storage::Storage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// How long a file being stored again is left alone: the release that names
/// it is written only after
const STORING: u64 = 86_400;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Left {
    repo: String,
    tag: String,
    name: String,
    oid: String,
    /// not before
    after: u64,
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
    files.iter().try_for_each(|f| write(c, &Left { repo: repo.into(), tag: tag.into(), name: f.name.clone(), oid: f.oid.clone(), after: 0 }))
}

/// A file about to be stored in the clear again, for a release to name
pub(crate) fn storing(c: &dyn Storage, repo: &str, oid: &str, now: u64) -> Result<(), String> {
    match read(&at(c, repo, oid)) {
        Ok(Some(l)) => write(c, &Left { after: now + STORING, ..l }),
        Ok(None) => Ok(()),
        // while it cannot be read nothing is taken off: storing goes on
        Err(e) => {
            eprintln!("git {repo}: {e}");
            Ok(())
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
            note(c, repo, &tag, &[a])?;
        }
    }
    let left: Vec<Left> = of(c, repo)?.into_iter().filter(|l| l.after <= now).collect();
    if left.is_empty() {
        return Ok(());
    }
    let held = crate::left_out::none(c, repo, true, "Taking files off the boxes", None)?;
    let named = held.named(c, repo, true, &|_, _| false)?;
    let mut drops = Vec::new();
    let mut a = area(c, repo, true);
    let (named, gone): (Vec<_>, Vec<_>) = left.into_iter().partition(|l| named.contains(&l.oid));
    for l in &gone {
        drops.extend(crate::repo::lfs_versions(a.as_mut(), &l.oid));
        a.lfs_delete(&l.oid)?;
    }
    a.done()?;
    drop(a);
    named.iter().for_each(|l| forget(c, repo, &l.oid));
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
