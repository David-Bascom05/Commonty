// CI caches (docs/design/ci.md, Artifacts and caches), as signed records
// beside the repository's (signed.rs), each naming its archive, kept as Git
// LFS objects are. GitHub's rules: a run restores from its own ref's caches,
// then its base branch's, then the default branch's, by key then restore-key
// prefix, newest first (commonty_ci_workflow::cache); it saves only where
// `may_save` lets it, and a saved entry never changes. Nothing expires
// unless the owner set the repository's cache expiry.

use crate::record::Key;
use crate::repo::{area, locate, Fresh};
use crate::signed::{self, Record};
use crate::storage::Storage;
use commonty_ci_workflow::cache::{self as rules, Entry};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cache {
    pub owner: Key,
    pub repo: String,
    pub scope: String,
    pub key: String,
    pub version: String,
    pub oid: String,
    pub size: u64,
    pub created: u64,
    pub seq: u64,
    pub deleted: bool,
}

impl Record for Cache {
    const DIR: &'static str = "caches";
    fn owner(&self) -> Key {
        self.owner
    }
    fn repo(&self) -> &str {
        &self.repo
    }
    fn name(&self) -> String {
        format!("{}\0{}\0{}", self.scope, self.key, self.version)
    }
    fn seq(&self) -> u64 {
        self.seq
    }
    fn objects(&self) -> Vec<(String, u64)> {
        if self.deleted { vec![] } else { vec![(self.oid.clone(), self.size)] }
    }
    fn renamed(&self, to: &str) -> Self {
        Cache { repo: to.into(), ..self.clone() }
    }
    fn shape_ok(&self) -> bool {
        let pull = self
            .scope
            .strip_prefix("refs/pull/")
            .and_then(|s| s.strip_suffix("/head"))
            .is_some_and(|n| !n.is_empty() && n.len() <= 20 && n.bytes().all(|b| b.is_ascii_digit()));
        let named = (self.scope.starts_with("refs/heads/") || self.scope.starts_with("refs/tags/"))
            && commonty_git_core::name::ref_ok(self.scope.as_bytes());
        rules::key_ok(&self.key)
            && (pull || named)
            && !self.version.is_empty()
            && self.version.len() <= 128
            && self.oid.len() == 64
            && self.oid.bytes().all(|b| b.is_ascii_hexdigit())
            && self.seq > 0
    }
}

fn entry(c: &Cache) -> Entry {
    Entry {
        scope: c.scope.clone(),
        key: c.key.clone(),
        version: c.version.clone(),
        object: c.oid.clone(),
        size: c.size,
        created: c.created,
    }
}

/// Every cache entry kept, newest first.
pub fn list(c: &mut dyn Storage, repo: &str) -> Result<Vec<Cache>, String> {
    let owner = c.owner();
    let signers = c.signers();
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let mut a = area(c, repo, public);
    let mut out: Vec<Cache> = signed::newest::<Cache>(a.as_mut(), &owner, repo, &signers)
        .into_values()
        .filter(|e| !e.deleted)
        .collect();
    out.sort_by(|a, b| b.created.cmp(&a.created).then(a.key.cmp(&b.key)));
    Ok(out)
}

/// The entry a run restores, by GitHub's lookup over `scopes`.
pub fn lookup(c: &mut dyn Storage, repo: &str, scopes: &[String], key: &str, restore_keys: &[String], version: &str) -> Result<Option<Cache>, String> {
    let all = list(c, repo)?;
    let entries: Vec<Entry> = all.iter().map(entry).collect();
    Ok(rules::restore(&entries, scopes, key, restore_keys, version)
        .and_then(|e| all.iter().find(|c| c.scope == e.scope && c.key == e.key && c.version == e.version))
        .cloned())
}

/// Saves an archive under `scope`; the caller has checked `may_save` for
/// the run's event. An entry already saved there stays.
#[allow(clippy::too_many_arguments)]
pub fn save(c: &mut dyn Storage, repo: &str, scope: &str, key: &str, version: &str, archive: &Path, now: u64, fresh: &Fresh) -> Result<Cache, String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let mut entries: Vec<Entry> = list(c, repo)?.iter().map(entry).collect();
    let (oid, size) = crate::ci::put(c, repo, public, archive)?;
    let new = Entry { scope: scope.into(), key: key.into(), version: version.into(), object: oid.clone(), size, created: now };
    rules::save(&mut entries, new)?;
    let rec = Cache {
        owner: c.owner(),
        repo: repo.into(),
        scope: scope.into(),
        key: key.into(),
        version: version.into(),
        oid,
        size,
        created: now,
        seq: 1,
        deleted: false,
    };
    if !rec.shape_ok() {
        return Err("not a cache entry: a key of 1 to 512 characters, a ref's scope, a version".into());
    }
    let k = c.device_key();
    signed::put(area(c, repo, public).as_mut(), &rec, k.as_ref())?;
    Ok(rec)
}

pub fn read(c: &mut dyn Storage, repo: &str, e: &Cache, dest: &Path) -> Result<u64, String> {
    let (_, public) = locate(c, repo);
    area(c, repo, public).lfs_get(&e.oid, e.size, dest)
}

/// Deletes the entries `pick` chooses (by hand, or past the owner's expiry):
/// newer records saying so, then archives nothing else names.
pub fn delete(c: &mut dyn Storage, repo: &str, pick: &dyn Fn(&Cache) -> bool, fresh: &Fresh) -> Result<usize, String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let all = list(c, repo)?;
    let (gone, stay): (Vec<Cache>, Vec<Cache>) = all.into_iter().partition(|e| pick(e));
    if gone.is_empty() {
        return Ok(0);
    }
    crate::left_out::none(c, repo, public, "Deleting the cache", None)?;
    let mut kept: BTreeSet<String> = stay.iter().map(|e| e.oid.clone()).collect();
    kept.extend(crate::ci::runs(c, repo)?.values().filter(|r| !r.deleted).flat_map(|r| r.outputs.iter().map(|o| o.oid.clone())));
    kept.extend(crate::releases::list(c, repo)?.into_iter().flat_map(|r| r.assets.into_iter().map(|a| a.oid)));
    kept.extend(crate::packages::named(c, repo)?);
    kept.extend(crate::repo::named_objects(c, repo)?);
    let k = c.device_key();
    let mut a = area(c, repo, public);
    let mut drops = Vec::new();
    for e in &gone {
        let rec = Cache { seq: e.seq + 1, deleted: true, ..e.clone() };
        signed::put(a.as_mut(), &rec, k.as_ref())?;
        if !kept.contains(&e.oid) {
            if public {
                drops.extend(crate::repo::lfs_versions(a.as_mut(), &e.oid));
            }
            a.lfs_delete(&e.oid)?;
        }
    }
    a.done()?;
    drop(a);
    // in the clear, exactly those files' retained versions go too (git.md,
    // Purging the public copy)
    if !drops.is_empty() {
        crate::repo::purge_history(c, repo, drops, fresh.seen());
    }
    Ok(gone.len())
}

/// The owner's optional expiry: entries older than `days` go.
pub fn expire(c: &mut dyn Storage, repo: &str, days: Option<u32>, now: u64, fresh: &Fresh) -> Result<usize, String> {
    let Some(d) = days else { return Ok(0) };
    let cutoff = now.saturating_sub(u64::from(d) * 86_400);
    delete(c, repo, &|e| e.created < cutoff, fresh)
}
