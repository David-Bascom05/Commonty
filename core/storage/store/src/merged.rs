//! One file that every device writes: read all its live versions, merge
//! them, write the result on the version that holds the name. Storage keeps
//! one version of a path current and another device's as a conflict copy;
//! reading only the current one loses what the other did.
//!
//! The merge is three-way. What each side was made from is in the history
//! (a version's parent, and the conflict copies a merge took the place of:
//! `Client::put_over`), so a change is told from a stale value, and a mark
//! taken off stays off. Nothing is added to the file, so an older release
//! that reads and writes it carries on unharmed.
//!
//! What cannot be read is never taken as empty: the file is left as it is.
use crate::client::Client;
use crate::Error;
use commonty_storage_core::index::{Version, VersionId};
use std::collections::{BTreeMap, BTreeSet};

pub trait Mergeable: Sized + Clone {
    /// none if these are not the file (never an empty one in its place)
    fn decode(bytes: &[u8]) -> Option<Self>;
    fn encode(&self) -> Vec<u8>;
    /// two sides made from `base` (none when that is not known), joined.
    /// The same either way round, and `merge(base, a, a)` is `a`
    fn merge(base: Option<&Self>, a: &Self, b: &Self) -> Self;
}

pub struct Merged<T> {
    /// none only for a file never saved
    pub value: Option<T>,
    /// the version that holds the name, and the copies merged into `value`
    base: Option<VersionId>,
    over: Vec<VersionId>,
    /// conflict copies not read this time (not here yet, or not the file):
    /// they stay as they are
    pub unread: usize,
}

impl<T> Merged<T> {
    /// whether there are conflict copies to fold in
    pub fn conflicted(&self) -> bool {
        !self.over.is_empty()
    }

    /// what it was read from: the version that holds the name, and the
    /// copies merged in
    pub fn versions(&self) -> (Option<VersionId>, &[VersionId]) {
        (self.base, &self.over)
    }
}

/// The file at `path` with every version of it merged in. An error means it
/// is there and cannot be read now: write nothing over it
pub fn read<T: Mergeable>(c: &Client, path: &str) -> Result<Merged<T>, Error> {
    read_by(c, path, &Rules::typed(), &[])
}

/// How a file is read, written and joined: a type's own way, or a record's join
pub struct Rules<'a, T> {
    pub decode: Decode<'a, T>,
    pub encode: Encode<'a, T>,
    pub merge: Merge<'a, T>,
}

type Decode<'a, T> = Box<dyn Fn(&[u8]) -> Option<T> + 'a>;
type Encode<'a, T> = Box<dyn Fn(&T) -> Vec<u8> + 'a>;
type Merge<'a, T> = Box<dyn Fn(Option<&T>, &T, &T) -> T + 'a>;

impl<'a, T: Mergeable + 'a> Rules<'a, T> {
    pub fn typed() -> Self {
        Rules { decode: Box::new(T::decode), encode: Box::new(T::encode), merge: Box::new(T::merge) }
    }
}

impl Rules<'_, Vec<u8>> {
    pub fn joined(join: Join) -> Self {
        Rules {
            decode: Box::new(move |b| join(None, b, b).map(|_| b.to_vec())),
            encode: Box::new(Vec::clone),
            merge: Box::new(move |base, a, b| join(base.map(Vec::as_slice), a, b).unwrap_or_else(|| a.clone())),
        }
    }
}

/// `read` by these rules, as if the versions `gone` were deleted already
pub fn read_by<T: Clone>(c: &Client, path: &str, rules: &Rules<T>, gone: &[VersionId]) -> Result<Merged<T>, Error> {
    let mut heads = c.heads_of(path);
    heads.retain(|v| !gone.contains(&v.id));
    let Some(first) = heads.first() else {
        // never saved (or purged); or every version deleted, and then the
        // last one there was
        let history = History::new(c.versions_of(path));
        let value = match history.last(c) {
            Some(v) => Some(load(c, v, rules)?),
            None => None,
        };
        return Ok(Merged { value, base: None, over: vec![], unread: 0 });
    };
    let mut value: T = load(c, first, rules)?;
    if heads.len() == 1 {
        return Ok(Merged { value: Some(value), base: Some(first.id), over: vec![], unread: 0 });
    }
    let history = History::new(c.versions_of(path));
    let mut over = Vec::new();
    let mut unread = 0;
    // by id, so the result does not depend on which copy holds the name
    let mut copies: Vec<(VersionId, Option<T>)> = heads[1..].iter().map(|v| (v.id, load(c, v, rules).ok())).collect();
    copies.push((first.id, Some(value.clone())));
    copies.sort_by_key(|(id, _)| *id);
    let mut folded: Option<(BTreeSet<VersionId>, T)> = None;
    for (id, copy) in copies {
        let Some(copy) = copy else {
            unread += 1;
            continue;
        };
        if id != first.id {
            over.push(id);
        }
        folded = Some(match folded {
            None => (history.ancestry(id), copy),
            Some((mut seen, so_far)) => {
                let theirs = history.ancestry(id);
                let base = history.base(c, rules, &seen, &theirs)?;
                seen.extend(theirs);
                (seen, (rules.merge)(base.as_ref(), &so_far, &copy))
            }
        });
    }
    if let Some((_, v)) = folded {
        value = v;
    }
    Ok(Merged { value: Some(value), base: Some(first.id), over, unread })
}

/// `value` saved over what `read` gave, its conflict copies let go in the
/// same commit
pub fn write<T: Mergeable>(c: &mut Client, path: &str, read: &Merged<T>, value: &T) -> Result<VersionId, Error> {
    c.put_over(path, &value.encode(), read.base, &read.over)
}

/// Conflict copies folded in, if there are any; whether it wrote
pub fn settle<T: Mergeable>(c: &mut Client, path: &str) -> Result<bool, Error> {
    // one version: nothing to fold in, and nothing read
    if c.heads_of(path).len() < 2 {
        return Ok(false);
    }
    let r: Merged<T> = read(c, path)?;
    match &r.value {
        Some(v) if r.conflicted() => write(c, path, &r, v).map(|_| true),
        _ => Ok(false),
    }
}

/// Two sides of a record made from `base` (none when not known), joined: the
/// same either way round; none if a side is not the record
pub type Join = fn(Option<&[u8]>, &[u8], &[u8]) -> Option<Vec<u8>>;

/// What a change makes of a record as it is (none: there is none): the new
/// bytes, or none to leave it as it is
pub type Change<'a> = dyn FnMut(Option<&[u8]>) -> Result<Option<Vec<u8>>, String> + 'a;

/// One record every device writes: every version of it read and joined,
/// `change`d, and written over what was read, the conflict copies let go with
/// it. Folded copies are written even when `change` leaves the record. The
/// record as it now is; one that cannot be read is an error, left as it is
pub fn update(c: &mut Client, path: &str, join: Join, change: &mut Change) -> Result<Option<Vec<u8>>, String> {
    let made = prepare(c, path, join, change)?;
    made.write(c, path)?;
    Ok(made.now)
}

/// What `update` writes, read and made with any copy of the client: `write`
/// needs the client only for a moment
pub struct Made {
    /// The record as it is once written
    pub now: Option<Vec<u8>>,
    // the versions it was made from
    heads: Vec<VersionId>,
    // the conflict copies in it, when it is to be written
    over: Option<Vec<VersionId>>,
}

/// `update` up to its writing
pub fn prepare(c: &Client, path: &str, join: Join, change: &mut Change) -> Result<Made, String> {
    let heads = ids(&c.heads_of(path));
    let r = read_by(c, path, &Rules::joined(join), &[]).map_err(|e| e.to_string())?;
    let new = change(r.value.as_deref())?;
    let changed = new.is_some() && new != r.value;
    let over = (changed || r.conflicted()).then_some(r.over);
    Ok(Made { now: new.or(r.value), heads, over })
}

impl Made {
    /// Whether anything is to be written
    pub fn writes(&self) -> bool {
        self.over.is_some() && self.now.is_some()
    }

    /// Written over what it was made from, and the version that has it now;
    /// none, and nothing written, when that is not what there is any more
    pub fn write(&self, c: &mut Client, path: &str) -> Result<Option<VersionId>, String> {
        if ids(&c.heads_of(path)) != self.heads {
            return Ok(None);
        }
        let head = self.heads.first().copied();
        match (&self.over, &self.now) {
            (Some(over), Some(bytes)) => c.put_over(path, bytes, head, over).map(Some).map_err(|e| e.to_string()),
            _ => Ok(head),
        }
    }
}

/// `mine`, made from `before`, which is the version `seen`, saved with no box
/// asked: on `seen`, if that is what there is; joined with what is there, if
/// it is all on this device; else beside it, as another device's save would
/// be, for the next `update` to join. The version that has it, and the record
/// as that is
pub fn change_on(c: &mut Client, path: &str, join: Join, seen: Option<VersionId>, before: &[u8], mine: &[u8]) -> Result<(VersionId, Vec<u8>), String> {
    let gone = "another device removed it";
    let heads = ids(&c.heads_of(path));
    let head = *heads.first().ok_or(gone)?;
    if heads.len() == 1 && Some(head) == seen {
        let id = c.put_over(path, mine, seen, &[]).map_err(|e| e.to_string())?;
        return Ok((id, mine.to_vec()));
    }
    if here(c, path) {
        let made = prepare(c, path, join, &mut |now| {
            join(Some(before), now.ok_or(gone)?, mine).map(Some).ok_or_else(|| format!("{path} does not read, so it is left as it is"))
        })?;
        let id = made.write(c, path)?.ok_or("it changed meanwhile")?;
        return Ok((id, made.now.ok_or(gone)?));
    }
    let id = c.put_beside(path, mine, seen).map_err(|e| e.to_string())?;
    Ok((id, mine.to_vec()))
}

/// `update` with no box asked: of what is there if it is all on this device,
/// else of what this device itself last saved beside it, or as if there were
/// nothing, and saved beside it: one copy, however often it is changed
pub fn update_here(c: &mut Client, path: &str, join: Join, change: &mut Change) -> Result<Option<Vec<u8>>, String> {
    if here(c, path) {
        return update(c, path, join, change);
    }
    let own = c.heads_of(path).into_iter().find(|v| v.id.device == c.cat.device && c.version_here(v));
    let was = own.as_ref().map(|v| c.read_version(v)).transpose().map_err(|e| e.to_string())?;
    let made = change(was.as_deref())?;
    if let Some(bytes) = made.as_ref().filter(|b| was.as_ref() != Some(*b)) {
        c.put_beside(path, bytes, own.map(|v| v.id)).map_err(|e| e.to_string())?;
    }
    Ok(made)
}

/// Whether `update` reads the record at `path` wholly from this device: its
/// one version, or of several each and what they were made from; of a deleted
/// one the last there was
pub fn here(c: &Client, path: &str) -> bool {
    let heads = c.heads_of(path);
    if !heads.iter().all(|v| c.version_here(v)) {
        return false;
    }
    if heads.len() == 1 {
        return true;
    }
    // as `read_by` goes through them
    let history = History::new(c.versions_of(path));
    if heads.is_empty() {
        return history.last(c).is_none_or(|v| c.version_here(v));
    }
    let mut sides = ids(&heads);
    sides.sort();
    let (mut seen, mut bases) = (BTreeSet::new(), BTreeSet::new());
    for id in sides {
        let theirs = history.ancestry(id);
        history.bases(&seen, &theirs, &mut bases);
        seen.extend(theirs);
    }
    bases.iter().filter_map(|id| history.versions.get(id)).all(|v| v.deleted || c.version_here(v) || (c.is_forgotten(v.id) && !c.version_listed(v)))
}

/// A record that stands though another device deleted it, neither having
/// known of the other: a change made apart from a deletion is not undone by it
/// (`Client::put_beside`), and whose record it is says whether that is right
pub struct Outlived {
    pub name: String,
    /// this device wrote what stands
    pub own: bool,
    pub now: Vec<u8>,
    /// what the change and the deletion were both made from, if there was any
    pub before: Option<Vec<u8>>,
    /// what was deleted
    pub was: Option<Vec<u8>>,
}

/// Those under `prefix`, but for one with copies still to join. What is not on
/// this device is read from the boxes; where that fails, the rest are left out
/// for now, so a silent box is waited for once
pub fn outlived(c: &Client, prefix: &str) -> Vec<Outlived> {
    // none where history has let it go
    let read = |id: Option<VersionId>, history: &History| -> Result<Option<Vec<u8>>, Error> {
        let Some(v) = id.and_then(|id| history.versions.get(&id)).filter(|v| !v.deleted) else { return Ok(None) };
        match c.read_version(v) {
            Err(_) if c.is_forgotten(v.id) => Ok(None),
            read => read.map(Some),
        }
    };
    let mut out = Vec::new();
    for name in c.outlived_under(prefix) {
        let heads = c.heads_of(&name);
        let [head] = &heads[..] else { continue };
        let history = History::new(c.versions_of(&name));
        let unknown = history.unknown(head.id);
        let Some(d) = unknown.last().and_then(|d| history.versions.get(d)) else { continue };
        let before = history.latest_shared(&history.ancestry(head.id), &history.ancestry(d.id)).pop_last();
        let all = || Ok::<_, Error>((c.read_version(head)?, read(before, &history)?, read(d.parent, &history)?));
        let (now, before, was) = match all() {
            Ok(all) => all,
            Err(e) => {
                eprintln!("{name}, deleted elsewhere and changed, is looked at again: {e}");
                break;
            }
        };
        out.push(Outlived { own: head.id.device == c.cat.device, name, now, before, was });
    }
    out
}

/// The record at `path` stands: the deletions it did not know of are its past
/// from here on, on every device, and `outlived` has it no more
pub fn stands(c: &mut Client, path: &str) -> Result<(), Error> {
    let heads = c.heads_of(path);
    let [head] = &heads[..] else { return Ok(()) };
    let unknown = History::new(c.versions_of(path)).unknown(head.id);
    if unknown.is_empty() {
        return Ok(());
    }
    let now = c.read_version(head)?;
    c.put_over(path, &now, Some(head.id), &unknown).map(drop)
}

/// A version as text, as `Blobs::list` gives it, and back
pub fn stamp(id: VersionId) -> String {
    format!("{}.{}", id.device, id.seq)
}
pub fn of_stamp(stamp: &str) -> Option<VersionId> {
    let (device, seq) = stamp.split_once('.')?;
    Some(VersionId { device: device.parse().ok()?, seq: seq.parse().ok()? })
}

fn ids(heads: &[Version]) -> Vec<VersionId> {
    heads.iter().map(|v| v.id).collect()
}

fn load<T>(c: &Client, v: &Version, rules: &Rules<T>) -> Result<T, Error> {
    (rules.decode)(&c.read_version(v)?).ok_or(Error::Corrupt("a file that does not read as what it is"))
}

struct History {
    versions: BTreeMap<VersionId, Version>,
    // the copies a merge took the place of
    over: BTreeMap<VersionId, Vec<VersionId>>,
    // the deletes that say so: no deletion of the record
    merges: BTreeSet<VersionId>,
}

impl History {
    fn new(versions: Vec<Version>) -> History {
        let versions: BTreeMap<VersionId, Version> = versions.into_iter().map(|v| (v.id, v)).collect();
        let mut over: BTreeMap<VersionId, Vec<VersionId>> = BTreeMap::new();
        let mut merges = BTreeSet::new();
        // ids run by device and then by its counter, so a merge and the
        // deletes it made at once are next to each other
        let mut merge: Option<(&Version, u64)> = None;
        for v in versions.values() {
            match (merge, v.parent) {
                (Some((m, last)), Some(p)) if v.deleted && p != m.id && v.id.device == m.id.device && v.id.seq == last + 1 && v.time == m.time => {
                    over.entry(m.id).or_default().push(p);
                    merges.insert(v.id);
                    merge = Some((m, v.id.seq));
                }
                _ => merge = (!v.deleted).then_some((v, v.id.seq)),
            }
        }
        History { versions, over, merges }
    }

    // The deletions of the record that `head` was made without knowing of. Not
    // one by a device that had another version of it standing, before or
    // after: that let a copy go, or knows of `head`
    fn unknown(&self, head: VersionId) -> Vec<VersionId> {
        let mine = self.ancestry(head);
        let replaced: BTreeSet<VersionId> = self.versions.values().filter_map(|v| v.parent).collect();
        let deleted = self.versions.values().filter(|v| v.deleted && !self.merges.contains(&v.id) && !mine.contains(&v.id) && !replaced.contains(&v.id));
        deleted.map(|v| v.id).filter(|d| {
            let theirs = self.ancestry(*d);
            !mine.iter().any(|v| v.device == d.device && !theirs.contains(v))
        }).collect()
    }

    fn parents(&self, id: VersionId) -> impl Iterator<Item = VersionId> + '_ {
        let own = self.versions.get(&id).and_then(|v| v.parent);
        own.into_iter().chain(self.over.get(&id).into_iter().flatten().copied())
    }

    fn ancestry(&self, id: VersionId) -> BTreeSet<VersionId> {
        let mut seen = BTreeSet::new();
        let mut next = vec![id];
        while let Some(id) = next.pop() {
            if seen.insert(id) {
                next.extend(self.parents(id));
            }
        }
        seen
    }

    fn latest_shared(&self, a: &BTreeSet<VersionId>, b: &BTreeSet<VersionId>) -> BTreeSet<VersionId> {
        let shared: BTreeSet<VersionId> = a.intersection(b).copied().collect();
        let older: BTreeSet<VersionId> = shared.iter().flat_map(|id| self.parents(*id)).collect();
        shared.difference(&older).copied().collect()
    }

    // every version `base` reads
    fn bases(&self, a: &BTreeSet<VersionId>, b: &BTreeSet<VersionId>, out: &mut BTreeSet<VersionId>) {
        let mut seen = BTreeSet::new();
        for id in self.latest_shared(a, b).into_iter().filter(|id| self.versions.get(id).is_some_and(|v| !v.deleted)) {
            let theirs = self.ancestry(id);
            self.bases(&seen, &theirs, out);
            seen.extend(theirs);
            out.insert(id);
        }
    }

    // what two sides were both made from: the latest versions they share,
    // merged if there is more than one (two devices merged the same two).
    // None when there is none, or history has let it go
    fn base<T: Clone>(&self, c: &Client, rules: &Rules<T>, a: &BTreeSet<VersionId>, b: &BTreeSet<VersionId>) -> Result<Option<T>, Error> {
        let mut out: Option<(BTreeSet<VersionId>, T)> = None;
        for id in &self.latest_shared(a, b) {
            let Some(v) = self.versions.get(id).filter(|v| !v.deleted) else { continue };
            let value: T = match load(c, v, rules) {
                Ok(v) => v,
                Err(_) if c.is_forgotten(v.id) => return Ok(None),
                Err(e) => return Err(e),
            };
            out = Some(match out {
                None => (self.ancestry(*id), value),
                Some((mut seen, so_far)) => {
                    let theirs = self.ancestry(*id);
                    let below = self.base(c, rules, &seen, &theirs)?;
                    seen.extend(theirs);
                    (seen, (rules.merge)(below.as_ref(), &so_far, &value))
                }
            });
        }
        Ok(out.map(|(_, v)| v))
    }

    // the last version that was not a delete
    fn last(&self, c: &Client) -> Option<&Version> {
        self.versions.values().filter(|v| !v.deleted && !c.is_forgotten(v.id)).max_by_key(|v| (v.time, v.id))
    }
}
