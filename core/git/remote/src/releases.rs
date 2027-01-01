// Releases (docs/design/ci.md, Releases): a release on a tag, its notes and
// files, as signed records beside the repository's (signed.rs); its files
// kept as Git LFS objects are, by SHA-256: in the clear on every box for a
// public repository, encrypted in the owner's storage for a private one.
// A public repository's draft, its record and its files, is in the owner's
// storage, encrypted, until it is published. They count against the owner's
// storage and never expire.

use crate::record::Key;
use crate::repo::{area, locate, Fresh};
use crate::signed::{self, Record};
use crate::storage::Storage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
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

// Each tag's newest record, deleted ones too, and those of them, or behind
// them, that lie in the clear: a public repository's drafts are in the
// owner's storage, and of the two places the higher number counts
struct Held {
    newest: BTreeMap<String, Release>,
    clear: BTreeMap<String, Release>,
}

impl Held {
    fn read(c: &mut dyn Storage, repo: &str, public: bool) -> Held {
        let owner = c.owner();
        let signers = c.signers();
        let mut newest = signed::newest::<Release>(area(c, repo, false).as_mut(), &owner, repo, &signers);
        let mut clear = BTreeMap::new();
        if public {
            clear = signed::newest::<Release>(area(c, repo, true).as_mut(), &owner, repo, &signers);
            for (tag, r) in &clear {
                if newest.get(tag).is_none_or(|p| p.seq <= r.seq) {
                    newest.insert(tag.clone(), r.clone());
                }
            }
        }
        Held { newest, clear }
    }
    // whether a tag's newest record, and so its files, lie in the clear
    fn in_clear(&self, tag: &str) -> bool {
        self.clear.contains_key(tag) && self.clear.get(tag) == self.newest.get(tag)
    }
    // what the clear still says of a tag, when that is a release or a draft
    fn shown(&self, tag: &str) -> Option<&Release> {
        self.clear.get(tag).filter(|r| !r.deleted)
    }
}

/// The repository's releases, newest first; deleted ones left out.
pub fn list(c: &mut dyn Storage, repo: &str) -> Result<Vec<Release>, String> {
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let mut out: Vec<Release> = Held::read(c, repo, public).newest.into_values().filter(|r| !r.deleted).collect();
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
/// files must be stored already, each by its SHA-256. A draft becoming a
/// release takes its files into the clear with it, a release becoming a draft
/// takes them out: each is copied before the new record names it, and the old
/// place's record and copies go after.
pub fn publish(c: &mut dyn Storage, repo: &str, new: New, fresh: &Fresh) -> Result<Release, String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository: push to it first")?;
    let clear = public && !new.draft;
    let held = Held::read(c, repo, public);
    // in the clear, but a draft from here on
    let hide = if clear { None } else { held.shown(&new.tag).cloned() };
    if clear || hide.is_some() {
        fresh.may_publish(c, Some(&m))?;
    }
    let owner = c.owner();
    let signers = c.signers();
    let target = crate::repo::Loaded::load(area(c, repo, public).as_mut(), &owner, repo, &signers).target(&format!("refs/tags/{}", new.tag));
    let commit = target.ok_or_else(|| format!("no tag {} in {repo}: push the tag first", new.tag))?;
    let here: BTreeSet<String> = area(c, repo, clear).lfs_objects().into_iter().collect();
    let there: BTreeSet<String> = if public { area(c, repo, !clear).lfs_objects().into_iter().collect() } else { BTreeSet::new() };
    if let Some(missing) = new.assets.iter().find(|a| !here.contains(&a.oid) && !there.contains(&a.oid)) {
        return Err(format!("{}: not stored yet", missing.name));
    }
    // into the clear, all the owner's storage holds, whatever the boxes list:
    // one may lack what it lists, or be the only one that has it
    let copied: Vec<Asset> = new.assets.iter().filter(|a| if clear { there.contains(&a.oid) } else { !here.contains(&a.oid) }).cloned().collect();
    let before = held.newest.get(&new.tag);
    let mut seq = before.map_or(0, |r| r.seq) + 1;
    // the number between is the clear's, saying it is gone there
    let gone = hide.map(|r| Release { seq, deleted: true, name: String::new(), notes: String::new(), assets: vec![], ..r });
    seq += u64::from(gone.is_some());
    // a draft's day is the one it is published on
    let created = before.filter(|r| !r.deleted && (new.draft || !r.draft)).map_or(new.now, |r| r.created);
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
    // what may leave the place the release is no longer in
    let mut leaving = copied.clone();
    let left = public && (gone.is_some() || (clear && before.is_some() && !held.in_clear(&r.tag)));
    // a draft's, still in the clear since a box was away
    if public && !clear {
        leaving.extend(r.assets.iter().filter(|a| there.contains(&a.oid)).cloned());
    }
    if left {
        leaving.extend(before.iter().flat_map(|b| b.assets.iter().cloned()));
        leaving.extend(held.shown(&r.tag).iter().flat_map(|b| b.assets.iter().cloned()));
    }
    // a box that is away stops nobody from publishing: what may leave stays
    // then, and the next change looks again
    let mut others = if leaving.is_empty() { None } else { others(c, repo, &r.tag, "Publishing").ok() };
    // the record about to be written names these in the clear, also if no box
    // answers when that is looked up after
    if let Some(o) = others.as_mut().filter(|_| clear) {
        o.clear.extend(copied.iter().map(|a| a.oid.clone()));
    }
    if public {
        // out of the clear: what was shown there and is not any more
        let named: BTreeSet<&str> = held
            .clear
            .iter()
            .filter(|(tag, o)| **tag != r.tag && !o.deleted)
            .flat_map(|(_, o)| &o.assets)
            .chain(r.assets.iter().filter(|_| clear))
            .map(|a| a.oid.as_str())
            .collect();
        let was = held.shown(&r.tag).into_iter().flat_map(|o| &o.assets).chain(r.assets.iter().filter(|a| !clear && there.contains(&a.oid)));
        let out: Vec<Asset> = was.filter(|a| !named.contains(a.oid.as_str())).cloned().collect();
        crate::leaving::note(c, repo, &r.tag, &out)?;
        for a in copied.iter().filter(|_| clear) {
            crate::leaving::storing(c, repo, &a.oid, crate::repo::now())?;
        }
    }
    copy_files(c, repo, &copied, clear)?;
    let key = c.device_key();
    signed::put(area(c, repo, clear).as_mut(), &r, key.as_ref())?;
    if public && clear {
        // one another device took off just before it could see the mark
        let there: BTreeSet<String> = area(c, repo, true).lfs_objects().into_iter().collect();
        let lost: Vec<Asset> = copied.iter().filter(|a| !there.contains(&a.oid)).cloned().collect();
        copy_files(c, repo, &lost, true)?;
    }
    if public {
        crate::leaving::stored(c, repo, &r.assets);
    }
    if let Some(gone) = gone {
        signed::put(area(c, repo, true).as_mut(), &gone, key.as_ref())?;
    }
    if left {
        drop_records(c, repo, &r.tag, !clear, fresh)?;
    }
    if let Some(others) = others {
        drop_files(c, repo, &leaving, others, fresh)?;
    }
    if public {
        crate::leaving::settle(c, repo);
    }
    Ok(r)
}

// Files from the repository's one place to its other, each checked against
// its oid on the way, through a file in the device's folder
fn copy_files(c: &mut dyn Storage, repo: &str, files: &[Asset], to_clear: bool) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    let tmp = c.dir().join("git-lfs-tmp");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    for f in files {
        let at = tmp.join(format!("release-{}-{}", f.oid, std::process::id()));
        let got = area(c, repo, !to_clear).lfs_get(&f.oid, f.size, &at);
        let r = got.and_then(|_| crate::ci::put(c, repo, to_clear, &at));
        let _ = std::fs::remove_file(&at);
        r.map_err(|e| format!("{}: {e}", f.name))?;
    }
    Ok(())
}

// Whether the boxes give the file back whole from the clear, read and checked
// against its oid
fn reads_back(c: &mut dyn Storage, repo: &str, f: &Asset) -> bool {
    let tmp = c.dir().join("git-lfs-tmp");
    let at = tmp.join(format!("release-back-{}-{}", f.oid, std::process::id()));
    let got = std::fs::create_dir_all(&tmp).is_ok() && area(c, repo, true).lfs_get(&f.oid, f.size, &at).is_ok();
    let _ = std::fs::remove_file(&at);
    got
}

// A tag's records in the place it left: all of them in the owner's storage,
// where the clear's newer one counts now. In the clear, those of drafts, with
// the versions the boxes keep of them; what says it is gone stays, and what
// was published was public
fn drop_records(c: &mut dyn Storage, repo: &str, tag: &str, clear: bool, fresh: &Fresh) -> Result<(), String> {
    let owner = c.owner();
    let signers = c.signers();
    let mut a = area(c, repo, clear);
    let mut drops = Vec::new();
    for n in a.names(Release::DIR) {
        let name = format!("{}/{n}", Release::DIR);
        let Ok(b) = a.get(&name) else { continue };
        let Some(r) = signed::decode::<Release>(&b, &owner, repo, &signers) else { continue };
        if r.tag == tag && (!clear || (r.draft && !r.deleted)) {
            a.delete(&name)?;
            drops.push((name, n));
        }
    }
    a.done()?;
    drop(a);
    if clear && !drops.is_empty() {
        crate::repo::purge_history(c, repo, drops, fresh.seen());
    }
    Ok(())
}

/// A file stored as the repository's object, for a release to name.
pub fn upload(c: &mut dyn Storage, repo: &str, name: &str, path: &Path) -> Result<Asset, String> {
    let (_, public) = locate(c, repo);
    store(c, repo, public, name, path)
}

/// The same for a release that is there: a draft's file into the owner's
/// storage, and into the clear only as the draft is published.
pub fn upload_to(c: &mut dyn Storage, repo: &str, tag: &str, name: &str, path: &Path) -> Result<Asset, String> {
    let r = list(c, repo)?.into_iter().find(|r| r.tag == tag).ok_or("no such release")?;
    let (_, public) = locate(c, repo);
    store(c, repo, public && !r.draft, name, path)
}

fn store(c: &mut dyn Storage, repo: &str, clear: bool, name: &str, path: &Path) -> Result<Asset, String> {
    if !asset_name_ok(name) {
        return Err(format!("{name}: not a release file's name"));
    }
    locate(c, repo).0.ok_or("no such repository")?;
    if clear {
        let (oid, _) = crate::area::sha256_file(path)?;
        crate::leaving::storing(c, repo, &oid, crate::repo::now())?;
    }
    let (oid, size) = crate::ci::put(c, repo, clear, path)?;
    Ok(Asset { name: name.into(), oid, size })
}

/// Files added to a release that is there, each already stored (`upload`);
/// one of the same name takes the place of the file before.
pub fn add(c: &mut dyn Storage, repo: &str, tag: &str, files: Vec<Asset>, now: u64, fresh: &Fresh) -> Result<Release, String> {
    let names: BTreeSet<&str> = files.iter().map(|f| f.name.as_str()).collect();
    if names.len() != files.len() {
        return Err("two of the files have the same name".into());
    }
    change_files(c, repo, tag, now, fresh, |old| {
        let mut all: Vec<Asset> = old.iter().filter(|a| files.iter().all(|f| f.name != a.name)).cloned().collect();
        all.extend(files.iter().cloned());
        Ok(all)
    })
}

/// A file taken out of a release.
pub fn remove(c: &mut dyn Storage, repo: &str, tag: &str, name: &str, now: u64, fresh: &Fresh) -> Result<Release, String> {
    change_files(c, repo, tag, now, fresh, |old| {
        let left: Vec<Asset> = old.iter().filter(|a| a.name != name).cloned().collect();
        if left.len() == old.len() { Err("no such file in this release".into()) } else { Ok(left) }
    })
}

// The release with other files, the rest as it was; then the bytes of those
// nothing names any more
fn change_files(c: &mut dyn Storage, repo: &str, tag: &str, now: u64, fresh: &Fresh, to: impl Fn(&[Asset]) -> Result<Vec<Asset>, String>) -> Result<Release, String> {
    let old = list(c, repo)?.into_iter().find(|r| r.tag == tag).ok_or("no such release")?;
    let new = New {
        tag: old.tag.clone(),
        name: old.name.clone(),
        notes: old.notes.clone(),
        draft: old.draft,
        prerelease: old.prerelease,
        assets: to(&old.assets)?,
        now,
    };
    let leaving: Vec<Asset> = old.assets.iter().filter(|a| new.assets.iter().all(|n| n.oid != a.oid)).cloned().collect();
    let others = match leaving.is_empty() {
        true => None,
        // taken out: the bytes go, or nothing changes and it says why
        false if new.assets.len() < old.assets.len() => Some(others(c, repo, tag, "Taking the file out")?),
        false => others(c, repo, tag, "Adding the files").ok(),
    };
    let r = publish(c, repo, new, fresh)?;
    if let Some(others) = others {
        drop_files(c, repo, &leaving, others, fresh)?;
        if locate(c, repo).1 {
            crate::leaving::settle(c, repo);
        }
    }
    Ok(r)
}

/// A release file's bytes into `dest`, checked against its oid and size.
pub fn asset(c: &mut dyn Storage, repo: &str, tag: &str, name: &str, dest: &Path) -> Result<u64, String> {
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let held = Held::read(c, repo, public);
    let r = held.newest.get(tag).filter(|r| !r.deleted).ok_or("no such release")?;
    let a = r.assets.iter().find(|a| a.name == name).ok_or("no such file in this release")?;
    let clear = held.in_clear(tag);
    let got = area(c, repo, clear).lfs_get(&a.oid, a.size, dest);
    match got {
        // the owner's copy stays until the boxes give the file back
        Err(e) if clear => area(c, repo, false).lfs_get(&a.oid, a.size, dest).map_err(|_| e),
        r => r,
    }
}

/// Deletes a release: a newer record saying so, then its files, but none
/// another release, a run, or a pointer in the commits still names. The tag
/// stays (deleting a tag is git's).
pub fn delete(c: &mut dyn Storage, repo: &str, tag: &str, fresh: &Fresh) -> Result<(), String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository")?;
    let held = Held::read(c, repo, public);
    let old = held.newest.get(tag).filter(|r| !r.deleted).ok_or("no such release")?.clone();
    let shown = held.shown(tag).cloned();
    if shown.is_some() {
        fresh.may_publish(c, Some(&m))?;
    }
    let others = others(c, repo, tag, "Deleting the release")?;
    let gone = Release { seq: old.seq + 1, deleted: true, assets: vec![], ..old.clone() };
    let key = c.device_key();
    let mut files = old.assets;
    if let Some(shown) = shown {
        crate::leaving::note(c, repo, tag, &shown.assets)?;
        signed::put(area(c, repo, true).as_mut(), &Release { name: shown.name, notes: shown.notes, ..gone.clone() }, key.as_ref())?;
        files.extend(shown.assets);
    }
    if !held.in_clear(tag) {
        signed::put(area(c, repo, false).as_mut(), &gone, key.as_ref())?;
    }
    drop_files(c, repo, &files, others, fresh)?;
    if public {
        crate::leaving::settle(c, repo);
    }
    Ok(())
}

// What everything but the release `tag` names, in the clear and in the owner's
// storage
struct Others {
    clear: BTreeSet<String>,
    private: BTreeSet<String>,
}

// Asked for before a record changes: a record that cannot be read or does not
// count here (`left_out`) is an error, and nothing has changed or gone
fn others(c: &mut dyn Storage, repo: &str, tag: &str, doing: &str) -> Result<Others, String> {
    let (_, public) = locate(c, repo);
    let mut of = |clear: bool| {
        let held = crate::left_out::none(c, repo, clear, doing, None)?;
        held.named(c, repo, clear, &|dir, name| dir == Release::DIR && name == tag)
    };
    Ok(Others { private: of(false)?, clear: if public { of(true)? } else { BTreeSet::new() } })
}

// Of `files`, once a newer record no longer names them where they are: the
// bytes, but none a release there or anything of `others` still names
fn drop_files(c: &mut dyn Storage, repo: &str, files: &[Asset], others: Others, fresh: &Fresh) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    let (_, public) = locate(c, repo);
    // what another device is storing for a release stays: it is written down
    // to leave, and waits (leaving.rs). Read before the records
    let storing = if public { crate::leaving::marks(c, repo) } else { Ok(BTreeMap::new()) };
    let held = Held::read(c, repo, public);
    let named = |clear: bool| -> BTreeSet<String> {
        let here = held.newest.iter().filter(|(tag, r)| !r.deleted && held.in_clear(tag) == clear).map(|(_, r)| r);
        here.flat_map(|r| r.assets.iter().map(|a| a.oid.clone())).collect()
    };
    if public {
        let mut kept = named(false);
        kept.extend(others.private.iter().cloned());
        let there: BTreeSet<String> = area(c, repo, false).lfs_objects().into_iter().collect();
        // one named in the clear goes only once the boxes give it back
        // whole; until then both stay, and the next change looks again
        let clear = named(true);
        let gone: BTreeSet<&str> = files
            .iter()
            .filter(|f| !kept.contains(&f.oid) && there.contains(&f.oid))
            .filter(|f| !(clear.contains(&f.oid) || others.clear.contains(&f.oid)) || reads_back(c, repo, f))
            .map(|f| f.oid.as_str())
            .collect();
        let mut a = area(c, repo, false);
        for oid in gone {
            a.lfs_delete(oid)?;
        }
        a.done()?;
    }
    let mut kept = if public { others.clear } else { others.private };
    kept.extend(named(public));
    match storing {
        Ok(marks) => kept.extend(marks.into_keys()),
        Err(e) => {
            eprintln!("git {repo}: files to leave the boxes wait: {e}");
            kept.extend(files.iter().map(|f| f.oid.clone()));
        }
    }
    let mut a = area(c, repo, public);
    let mut drops = Vec::new();
    for asset in files {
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
