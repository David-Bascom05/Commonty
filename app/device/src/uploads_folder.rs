//! Which folder an upload goes into (docs/design/files.md, Uploads). A folder
//! in storage is only the first part of its files' names, so it is known by
//! one stored version in it: its own entry, or else its oldest file. Where
//! that went, the folder went, and the rest of the upload goes there too.
use crate::files;
use commonty_app_core::names;
use commonty_storage::client::{Client, Since};
use commonty_storage::VersionId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// What a folder is known by
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Known {
    /// where it is stored
    at: String,
    device: u64,
    seq: u64,
    /// its name below the folder, "" for the folder's own entry
    below: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Folder {
    Here(Known),
    /// called this now, with a slash; `left`: this device's own files that
    /// whoever moved it did not know of, still under the old name
    Now(String, Known, Vec<String>),
    /// thrown away, or nothing in it is left
    Gone,
}

impl Known {
    pub(crate) fn new(at: String, id: VersionId, below: String) -> Known {
        Known { at, device: id.device, seq: id.seq, below }
    }

    fn id(&self) -> VersionId {
        VersionId { device: self.device, seq: self.seq }
    }
}

// all that is under `folder` (its name with a slash), its own entry first and
// then the oldest: name, path, version, time
fn under(c: &Client, folder: &str) -> Vec<(String, String, VersionId, u64)> {
    let mut all = Vec::new();
    for at in BTreeSet::from([folder.to_string(), names::place(folder)]) {
        // `list_under` has no entries of folders
        let entry = c.versions_of(&at).into_iter().filter(|v| c.since(&at, v.id) == Since::Here).max_by_key(|v| (v.time, v.id));
        all.extend(entry.map(|v| (names::shown(&at), at.clone(), v.id, v.time)));
        all.extend(c.list_under(&at).into_iter().filter(|l| names::keeper(&l.path).is_none()).map(|l| (names::shown(&l.name), l.path, l.version, l.time)));
    }
    all.retain(|l| l.0.starts_with(folder));
    all.sort_by_key(|l| (l.0 != folder, l.3, l.2.seq));
    all.dedup_by(|a, b| a.2 == b.2);
    all
}

/// The folder as it is now, for the first time; none: it is not there
pub(crate) fn know(c: &Client, folder: &str) -> Option<Known> {
    let (name, at, id, _) = under(c, folder).into_iter().find(|l| names::shown(&l.1) == l.0)?;
    Some(Known::new(at, id, name[folder.len()..].to_string()))
}

/// Where the folder is that was known by `known` as `folder`
pub(crate) fn find(c: &Client, folder: &str, known: &Known) -> Folder {
    let again = || know(c, folder).map_or(Folder::Gone, Folder::Here);
    let mut now = known.clone();
    // bounded: a hostile catalog's parents could make a ring
    for _ in 0..1000 {
        match c.since(&now.at, now.id()) {
            Since::Here => return Folder::Here(now),
            Since::Changed(id) => now = Known::new(now.at, id, now.below),
            Since::Gone => return again(),
            Since::Moved { path, id, by } => {
                let name = names::shown(&path);
                if let Some(below) = name.strip_prefix(folder) {
                    now = Known::new(path, id, below.to_string());
                    continue;
                }
                let Some(to) = name.strip_suffix(now.below.as_str()).filter(|t| t.ends_with('/')) else { return again() };
                let to = to.to_string();
                return match left(c, folder, &now, by, &to) {
                    Some(left) => Folder::Now(to, Known::new(path, id, now.below), left),
                    None => again(),
                };
            }
        }
    }
    again()
}

// whether the whole folder went, and not a file or two out of it: then this
// device's own files that came into it unseen by whoever moved it
fn left(c: &Client, folder: &str, known: &Known, by: VersionId, to: &str) -> Option<Vec<String>> {
    let still = under(c, folder);
    let me = c.this_device();
    let mine: Vec<_> = still.iter().filter(|l| l.2.device == me && l.0 != folder).collect();
    let unseen = || {
        if by.device == me {
            return mine.iter().all(|l| l.2.seq > by.seq);
        }
        // another device's: what came after it, or after two and more that
        // it took along to one place
        let when = c.version(by).map_or(u64::MAX, |v| v.time);
        let took: Vec<VersionId> = c.moved_by(by.device, &names::place(folder), &names::place(to));
        let last = took.iter().filter(|id| id.device == me).map(|id| id.seq).max();
        mine.iter().all(|l| l.3 >= when) || (took.len() > 1 && last.is_some_and(|last| mine.iter().all(|l| l.2.seq > last)))
    };
    let whole = still.is_empty() || known.below.is_empty() || (mine.len() == still.len() && unseen());
    whole.then(|| mine.iter().map(|l| l.0.clone()).collect())
}

/// This device's files left under the old name, taken along
pub(crate) fn take_along(c: &mut Client, folder: &str, to: &str, left: &[String]) -> Result<(), String> {
    let moves: Vec<(String, String)> = left.iter().map(|n| (n.clone(), format!("{to}{}", &n[folder.len()..]))).collect();
    if moves.is_empty() { Ok(()) } else { files::relocate(c, &moves, false).map(|_| ()) }
}

/// The folders a name is in, the innermost first, each with its slash
pub(crate) fn above(name: &str) -> impl Iterator<Item = &str> {
    name.trim_end_matches('/').rmatch_indices('/').map(|(i, _)| &name[..=i])
}
