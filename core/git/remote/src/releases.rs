// Releases (docs/design/ci.md, Releases): a release on a tag, its notes and
// files, as signed records beside the repository's (signed.rs); its files
// kept as Git LFS objects are, by SHA-256: in the clear on every box for a
// public repository, encrypted in the owner's storage for a private one.
// They count against the owner's storage and never expire.

use crate::record::Key;
use crate::repo::{area, locate, Fresh};
use crate::signed::{self, Record};
use crate::storage::Storage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub name: String,
    pub oid: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub owner: Key,
    pub repo: String,
    pub tag: String,
    pub commit: String,
    pub name: String,
    pub notes: String,
    pub draft: bool,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
    pub created: u64,
    pub seq: u64,
    pub deleted: bool,
}

fn asset_name_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 255 && !n.contains(['/', '\\', '\0']) && n != "." && n != ".." && !n.chars().any(char::is_control)
}

impl Record for Release {
    const DIR: &'static str = "releases";
    fn owner(&self) -> Key {
        self.owner
    }
    fn repo(&self) -> &str {
        &self.repo
    }
    fn name(&self) -> String {
        self.tag.clone()
    }
    fn seq(&self) -> u64 {
        self.seq
    }
    fn objects(&self) -> Vec<(String, u64)> {
        self.assets.iter().map(|a| (a.oid.clone(), a.size)).collect()
    }
    fn renamed(&self, to: &str) -> Self {
        Release { repo: to.into(), ..self.clone() }
    }
    fn shape_ok(&self) -> bool {
        let names: BTreeSet<&str> = self.assets.iter().map(|a| a.name.as_str()).collect();
        commonty_git_core::name::ref_ok(format!("refs/tags/{}", self.tag).as_bytes())
            && self.commit.len() == 40
            && self.commit.bytes().all(|b| b.is_ascii_hexdigit())
            && self.name.chars().count() <= 1024
            && self.notes.len() <= 125_000
            && self.assets.len() <= 1000
            && names.len() == self.assets.len()
            && self.assets.iter().all(|a| asset_name_ok(&a.name) && a.oid.len() == 64 && a.oid.bytes().all(|b| b.is_ascii_hexdigit()))
            && self.seq > 0
    }
}

/// The repository's releases, newest first; deleted ones left out.
pub fn list(c: &mut dyn Storage, repo: &str) -> Result<Vec<Release>, String> {
    let owner = c.owner();
    let signers = c.signers();
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let mut a = area(c, repo, public);
    let mut out: Vec<Release> = signed::newest::<Release>(a.as_mut(), &owner, repo, &signers)
        .into_values()
        .filter(|r| !r.deleted)
        .collect();
    out.sort_by(|a, b| b.created.cmp(&a.created).then(a.tag.cmp(&b.tag)));
    Ok(out)
}

pub struct New {
    pub tag: String,
    pub name: String,
    pub notes: String,
    pub draft: bool,
    pub prerelease: bool,
    /// files already stored as the repository's objects (git.lfsUpload)
    pub assets: Vec<Asset>,
    pub now: u64,
}

/// Publishes (or replaces) the release on a tag the repository has; its
/// files must be stored already, each by its SHA-256.
pub fn publish(c: &mut dyn Storage, repo: &str, new: New, fresh: &Fresh) -> Result<Release, String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository: push to it first")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let owner = c.owner();
    let signers = c.signers();
    let (before, target, held) = {
        let mut a = area(c, repo, public);
        let before = signed::newest::<Release>(a.as_mut(), &owner, repo, &signers);
        let l = crate::repo::Loaded::load(a.as_mut(), &owner, repo, &signers);
        let target = l.target(&format!("refs/tags/{}", new.tag));
        let held: BTreeSet<String> = a.lfs_objects().into_iter().collect();
        (before, target, held)
    };
    let commit = target.ok_or_else(|| format!("no tag {} in {repo}: push the tag first", new.tag))?;
    if let Some(missing) = new.assets.iter().find(|a| !held.contains(&a.oid)) {
        return Err(format!("{}: not stored yet", missing.name));
    }
    let seq = before.get(&new.tag).map_or(0, |r| r.seq) + 1;
    let created = before.get(&new.tag).map_or(new.now, |r| r.created);
    let r = Release {
        owner,
        repo: repo.into(),
        tag: new.tag,
        commit,
        name: new.name,
        notes: new.notes,
        draft: new.draft,
        prerelease: new.prerelease,
        assets: new.assets,
        created,
        seq,
        deleted: false,
    };
    if !r.shape_ok() {
        return Err("not a release: file names plain and once each, notes up to 125,000 bytes".into());
    }
    let key = c.device_key();
    signed::put(area(c, repo, public).as_mut(), &r, key.as_ref())?;
    Ok(r)
}

/// A file stored as the repository's object, for a release to name.
pub fn upload(c: &mut dyn Storage, repo: &str, name: &str, path: &Path) -> Result<Asset, String> {
    if !asset_name_ok(name) {
        return Err(format!("{name}: not a release file's name"));
    }
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let (oid, size) = crate::ci::put(c, repo, public, path)?;
    Ok(Asset { name: name.into(), oid, size })
}

/// A release file's bytes into `dest`, checked against its oid and size.
pub fn asset(c: &mut dyn Storage, repo: &str, tag: &str, name: &str, dest: &Path) -> Result<u64, String> {
    let r = list(c, repo)?.into_iter().find(|r| r.tag == tag).ok_or("no such release")?;
    let a = r.assets.iter().find(|a| a.name == name).ok_or("no such file in this release")?;
    let (_, public) = locate(c, repo);
    area(c, repo, public).lfs_get(&a.oid, a.size, dest)
}

/// Deletes a release: a newer record saying so, then its files, but none
/// another release, a run, or a pointer in the commits still names. The tag
/// stays (deleting a tag is git's).
pub fn delete(c: &mut dyn Storage, repo: &str, tag: &str, fresh: &Fresh) -> Result<(), String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let all = list(c, repo)?;
    let old = all.iter().find(|r| r.tag == tag).ok_or("no such release")?.clone();
    crate::left_out::none(c, repo, public, "Deleting the release", None)?;
    let gone = Release { seq: old.seq + 1, deleted: true, assets: vec![], ..old.clone() };
    let mut kept: BTreeSet<String> = all
        .iter()
        .filter(|r| r.tag != tag)
        .flat_map(|r| r.assets.iter().map(|a| a.oid.clone()))
        .collect();
    kept.extend(crate::ci::runs(c, repo)?.values().filter(|r| !r.deleted).flat_map(|r| r.outputs.iter().map(|o| o.oid.clone())));
    kept.extend(crate::packages::named(c, repo)?);
    kept.extend(crate::repo::named_objects(c, repo)?);
    let key = c.device_key();
    let mut a = area(c, repo, public);
    let mut drops = Vec::new();
    signed::put(a.as_mut(), &gone, key.as_ref())?;
    for asset in &old.assets {
        if !kept.contains(&asset.oid) {
            if public {
                drops.extend(crate::repo::lfs_versions(a.as_mut(), &asset.oid));
            }
            a.lfs_delete(&asset.oid)?;
        }
    }
    a.done()?;
    drop(a);
    // in the clear, exactly those files' retained versions go too (git.md,
    // Purging the public copy)
    if !drops.is_empty() {
        crate::repo::purge_history(c, repo, drops, fresh.seen());
    }
    Ok(())
}
