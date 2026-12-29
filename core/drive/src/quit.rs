//! What a quit in the middle leaves (files-drive.md, What a quit leaves). The
//! platform layer keeps every closed file's bytes on the disk. A rename or a
//! deletion not sent yet is forgotten: the file is back where it was. One
//! that was sent may have been made, so each call is written down before it is
//! sent, with what it makes; after the restart the first listing tells which
//! were made, as it does for a call whose answer was lost (`Stage::listed`).
use crate::commit::Kept;
use crate::stage::{stored_as, versions, Batch, Event, Op, Target};
use crate::store::{number_or_none, DriveStore, Made, Root, Spot, Step, StoreError};
use crate::tree::{Kind, Tree};
use crate::VersionId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// One line of what was sent, in the order it was written
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Entry {
    /// a call about to be made for the program `by`. `next`: the first version
    /// it can make, in the person's own files, where this device numbers them
    Call { op: Op, by: String, aside: bool, #[serde(with = "number_or_none")] next: Option<VersionId> },
    /// what the call before this makes in a space, written just before it is
    /// sent. A call there without one was never sent
    Makes(Made),
    /// a line that cannot be read: what follows is not about the call before it
    Unread,
}

impl Entry {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(self).map_err(|e| e.to_string())
    }
    /// `Unread` for one that another version of the app wrote, or that did not
    /// open (storage gives it empty)
    pub fn decode(line: &[u8]) -> Entry {
        serde_json::from_slice(line).unwrap_or(Entry::Unread)
    }
}

/// Where the lines are kept (storage's sent.rs). A line that cannot be written
/// is an error, and its call is not made
pub trait Log {
    fn add(&self, line: &Entry) -> Result<(), String>;
}

/// The batch's calls that `pick` takes, each written down before it is made
pub(crate) fn run(batch: &mut Batch, store: &mut dyn DriveStore, log: &dyn Log, pick: &dyn Fn(&Op) -> bool) {
    while let Some(op) = batch.next(pick) {
        let (by, aside) = batch.given().map_or((String::new(), false), |(by, aside)| (by.to_string(), aside));
        let line = Entry::Call { op: op.clone(), by, aside, next: store.next_version() };
        let r = match log.add(&line) {
            Ok(()) => op.call(store),
            Err(e) => Err(StoreError::Later(e)),
        };
        batch.answer(r);
    }
}

/// The roots the calls written down touch: each has to be listed anew before
/// `after` can tell what became of them
pub fn roots(log: &[Entry]) -> BTreeSet<Root> {
    log.iter().flat_map(|l| if let Entry::Call { op, .. } = l { op.roots().into_iter().cloned().collect() } else { vec![] }).collect()
}

/// What is left to do after a quit
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// files put aside out of a circle of names, from where to where and at
    /// which version: first each goes back to its name (`put_back`)
    pub back: Vec<(Spot, Spot, VersionId)>,
    /// the saves not stored yet, each on the version its file has by now
    pub saves: Vec<Kept>,
    /// the renames and deletions sent and not made, with their programs: they
    /// are staged again (`Stage::record_again`) once the saves are listed, which
    /// may have taken the name or gone on the file
    pub again: Vec<Again>,
}

/// A change sent before a quit and not made
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Again {
    pub change: Event,
    pub by: String,
    /// the version of the file it was sent for (None: a folder)
    pub was: Option<VersionId>,
    /// the version it was to replace at its new name
    pub over: Option<VersionId>,
}

// a call written down, and what it made if it was made
struct Sent<'a> {
    op: &'a Op,
    by: &'a str,
    aside: bool,
    made: Vec<Step>,
    own: bool,
    makes: Vec<&'a Made>,
}

impl Sent<'_> {
    // the place this call takes its file or folder from, where it was sent
    fn leaves(&self) -> Option<&Spot> {
        match self.op {
            Op::Rename { from, .. } | Op::RenameFolder { from, .. } => Some(from),
            Op::Delete { at, .. } => Some(at),
            _ => None,
        }
        .filter(|_| self.own || !self.makes.is_empty())
    }
    // the version a file at `was` was renamed to by this call: its old name
    // is deleted and the new one made in one go
    fn moved(&self, was: VersionId) -> Option<VersionId> {
        let i = self.made.iter().position(|s| s.deleted && s.parent == Some(was))?;
        self.made.get(i + 1).filter(|s| !s.deleted).map(|s| s.version)
    }
    // the version a save of `path` made: not one renamed there just before
    fn saved(&self, path: &str) -> Option<VersionId> {
        let new = |i: usize| i == 0 || !self.made[i - 1].deleted;
        (0..self.made.len()).find(|i| !self.made[*i].deleted && self.made[*i].path == path && new(*i)).map(|i| self.made[i].version)
    }
}

fn read<'a>(log: &'a [Entry], own: &dyn DriveStore) -> Vec<Sent<'a>> {
    let mut out: Vec<Sent> = Vec::new();
    let mut known = false;
    for (i, line) in log.iter().enumerate() {
        match line {
            Entry::Call { op, by, aside, next } => {
                let until = log[i + 1..].iter().find_map(|l| if let Entry::Call { next: Some(n), .. } = l { Some(*n) } else { None });
                let made = next.map_or(vec![], |n| own.made_since(n, until));
                known = true;
                out.push(Sent { op, by, aside: *aside, made, own: next.is_some(), makes: vec![] });
            }
            Entry::Makes(m) => {
                if let Some(call) = out.last_mut().filter(|_| known) {
                    call.makes.push(m);
                }
            }
            Entry::Unread => known = false,
        }
    }
    out
}

/// The calls written down before a quit, told by the first listing after it
/// (`tree`, with every one of their `roots`), for the saves it left. `own`:
/// the person's own files
pub fn after(log: &[Entry], saves: Vec<Kept>, own: &dyn DriveStore, tree: &Tree) -> Left {
    let at = |s: &Spot| stored_as(tree, s, Kind::File).and_then(|n| n.version);
    let there: BTreeSet<(Root, (u64, u64))> = versions(tree).collect();
    // there now, or a later call went on from it: that one was sent only once
    // this one had its answer
    let went_on: BTreeSet<(u64, u64)> = log.iter().filter_map(|l| if let Entry::Call { op, .. } = l { op.base().map(|v| (v.device, v.seq)) } else { None }).collect();
    let listed = |root: &Root, v: VersionId| there.contains(&(root.clone(), (v.device, v.seq))) || went_on.contains(&(v.device, v.seq));
    let mut left = Left { saves, ..Left::default() };
    for call in read(log, own) {
        let first = call.makes.first().and_then(|m| m.version);
        // sent for the same file again since: only the last counts
        if let Some(from) = call.leaves() {
            left.again.retain(|a| !matches!(&a.change, Event::Renamed { from: Target::Store(s), .. } | Event::Deleted { at: Target::Store(s) } if s == from));
        }
        match call.op {
            Op::Put { at: s, stage, .. } if call.own => {
                // which bytes that version has, storage tells as it is given again
                if let Some(v) = call.saved(&s.path) {
                    left.saves.iter_mut().filter(|k| k.stage == *stage).for_each(|k| k.made = Some(v));
                }
            }
            Op::Put { at: s, stage, .. } => {
                if first.is_some_and(|v| listed(&s.root, v)) {
                    left.saves.retain(|k| k.stage != *stage);
                }
            }
            Op::Rename { from, to, over, base: Some(was) } => {
                let now = if call.own { call.moved(*was) } else { first.filter(|v| listed(&to.root, *v)) };
                left.back.retain(|(s, _, v)| now.is_none() || s != from || v != was);
                match now {
                    Some(now) => {
                        goes_on(&mut left.saves, *was, now, &|s| s == to);
                        if call.aside {
                            left.back.push((to.clone(), from.clone(), now));
                        }
                    }
                    None if call.aside || !call.own && first.is_none() => {}
                    None => {
                        if at(from) == Some(*was) && at(to).is_none_or(|v| Some(v) == *over) {
                            again(&mut left, Event::Renamed { from: Target::Store(from.clone()), to: Target::Store(to.clone()) }, call.by, (Some(*was), *over));
                        }
                    }
                }
            }
            Op::RenameFolder { from, to, holds } => {
                let mut made = false;
                for h in holds {
                    let now = h.version.and_then(|was| Some((was, call.moved(was)?)));
                    if let Some((was, now)) = now {
                        made = true;
                        let s = Spot { root: from.root.clone(), path: h.path.clone() }.moved(from, to);
                        goes_on(&mut left.saves, was, now, &|k| *k == s);
                    }
                }
                // all that was in it, nothing more, and its new name free
                let same = holds.iter().all(|h| at(&Spot { root: from.root.clone(), path: h.path.clone() }) == h.version);
                let inside = |d: &Spot| stored_as(tree, d, Kind::Folder).map_or(0, |n| tree.files_in(&n.id).len());
                let there = at(to).is_some() || stored_as(tree, to, Kind::Folder).is_some();
                let waiting = left.saves.iter().any(|k| k.at.inside(from));
                if !made && !holds.is_empty() && same && inside(from) == holds.len() && !there && !waiting {
                    again(&mut left, Event::Renamed { from: Target::Store(from.clone()), to: Target::Store(to.clone()) }, call.by, (None, None));
                }
            }
            Op::Delete { at: s, folder: false, base: Some(was) } => {
                // sent at all, and still there
                if (call.own || !call.makes.is_empty()) && at(s) == Some(*was) {
                    again(&mut left, Event::Deleted { at: Target::Store(s.clone()) }, call.by, (Some(*was), None));
                }
            }
            // a folder without files, and copies: they show for themselves
            _ => {}
        }
    }
    left.back.retain(|(s, _, v)| at(s) == Some(*v));
    left
}

impl Left {
    /// The files put aside given their names again, in the roots `pick` takes:
    /// beside another file there by now. Whether all were
    pub fn put_back(&self, store: &mut dyn DriveStore, pick: &dyn Fn(&Root) -> bool) -> bool {
        let mut all = true;
        for (from, to, v) in self.back.iter().filter(|b| pick(&b.0.root)) {
            all &= matches!(store.rename(from, to, None, Some(*v)), Ok(_) | Err(StoreError::Missing(_) | StoreError::Changed(_)));
        }
        all
    }
}

fn again(left: &mut Left, change: Event, by: &str, (was, over): (Option<VersionId>, Option<VersionId>)) {
    if !left.again.iter().any(|a| a.change == change) {
        left.again.push(Again { change, by: by.to_string(), was, over });
    }
}

// the saves at a file's new place that were made on its old version
fn goes_on(saves: &mut [Kept], was: VersionId, now: VersionId, there: &dyn Fn(&Spot) -> bool) {
    for k in saves.iter_mut().filter(|k| there(&k.at) && (k.base == Some(was) || k.moved == Some(was))) {
        (k.base, k.moved) = (Some(now), None);
    }
}
