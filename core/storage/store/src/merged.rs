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
}

/// The file at `path` with every version of it merged in. An error means it
/// is there and cannot be read now: write nothing over it
pub fn read<T: Mergeable>(c: &Client, path: &str) -> Result<Merged<T>, Error> {
    let heads = c.heads_of(path);
    let Some(first) = heads.first() else {
        // never saved (or purged); or every version deleted, and then the
        // last one there was
        let history = History::new(c.versions_of(path));
        let value = match history.last(c) {
            Some(v) => Some(load(c, v)?),
            None => None,
        };
        return Ok(Merged { value, base: None, over: vec![], unread: 0 });
    };
    let mut value: T = load(c, first)?;
    if heads.len() == 1 {
        return Ok(Merged { value: Some(value), base: Some(first.id), over: vec![], unread: 0 });
    }
    let history = History::new(c.versions_of(path));
    let mut over = Vec::new();
    let mut unread = 0;
    // by id, so the result does not depend on which copy holds the name
    let mut copies: Vec<(VersionId, Option<T>)> = heads[1..].iter().map(|v| (v.id, load(c, v).ok())).collect();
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
                let base = history.base(c, &seen, &theirs)?;
                seen.extend(theirs);
                (seen, T::merge(base.as_ref(), &so_far, &copy))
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

fn load<T: Mergeable>(c: &Client, v: &Version) -> Result<T, Error> {
    T::decode(&c.read_version(v)?).ok_or(Error::Corrupt("a file that does not read as what it is"))
}

struct History {
    versions: BTreeMap<VersionId, Version>,
    // the copies a merge took the place of
    over: BTreeMap<VersionId, Vec<VersionId>>,
}

impl History {
    fn new(versions: Vec<Version>) -> History {
        let versions: BTreeMap<VersionId, Version> = versions.into_iter().map(|v| (v.id, v)).collect();
        let mut over: BTreeMap<VersionId, Vec<VersionId>> = BTreeMap::new();
        // ids run by device and then by its counter, so a merge and the
        // deletes it made at once are next to each other
        let mut merge: Option<(&Version, u64)> = None;
        for v in versions.values() {
            match (merge, v.parent) {
                (Some((m, last)), Some(p)) if v.deleted && p != m.id && v.id.device == m.id.device && v.id.seq == last + 1 && v.time == m.time => {
                    over.entry(m.id).or_default().push(p);
                    merge = Some((m, v.id.seq));
                }
                _ => merge = (!v.deleted).then_some((v, v.id.seq)),
            }
        }
        History { versions, over }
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

    // what two sides were both made from: the latest versions they share,
    // merged if there is more than one (two devices merged the same two).
    // None when there is none, or history has let it go
    fn base<T: Mergeable>(&self, c: &Client, a: &BTreeSet<VersionId>, b: &BTreeSet<VersionId>) -> Result<Option<T>, Error> {
        let shared: BTreeSet<VersionId> = a.intersection(b).copied().collect();
        let older: BTreeSet<VersionId> = shared.iter().flat_map(|id| self.parents(*id)).collect();
        let mut out: Option<(BTreeSet<VersionId>, T)> = None;
        for id in shared.difference(&older) {
            let Some(v) = self.versions.get(id).filter(|v| !v.deleted) else { continue };
            let value: T = match load(c, v) {
                Ok(v) => v,
                Err(_) if c.is_forgotten(v.id) => return Ok(None),
                Err(e) => return Err(e),
            };
            out = Some(match out {
                None => (self.ancestry(*id), value),
                Some((mut seen, so_far)) => {
                    let theirs = self.ancestry(*id);
                    let below = self.base(c, &seen, &theirs)?;
                    seen.extend(theirs);
                    (seen, T::merge(below.as_ref(), &so_far, &value))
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
