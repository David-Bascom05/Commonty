//! A space's Files as the drive commits them (files-drive.md, Spaces and
//! permissions): writes, renames and deletions through the space's own
//! shared content, each namespace opened for the call, with the rung its
//! content and the gate check; a move between a space and the person's own
//! files as a copy and a deletion. A save goes on the version it began
//! from: if another member saved since, it lands beside as a conflict,
//! under the first conflict name holding no file, never over bytes it did
//! not see. The platform layer opens namespaces (`Spaces`); the tests open
//! real shared content.
use crate::client::unread;
use crate::store::{DriveStore, Held, Listing, Made, Moved, Root, Spot, StageId, StoreError};
use crate::tree::Space;
use crate::VersionId;
use std::collections::BTreeMap;
use std::io::Read;

/// The shared content's word for a name it holds no file under
pub const NO_FILE: &str = "no such shared file";

/// One shared namespace, opened
pub trait SharedFiles {
    /// A file's content (its length and chunks) and the time it was saved;
    /// None only when there is no such file
    fn head(&self, name: &str) -> Result<Option<([u8; 32], u64)>, String>;
    fn get(&self, name: &str) -> Result<Vec<u8>, String>;
    fn put(&mut self, name: &str, from: &mut dyn Read, time: u64) -> Result<(), String>;
    fn remove(&mut self, name: &str) -> Result<(), String>;
    fn commit(&mut self) -> Result<(), String>;
}

/// What a space's calls need of the device
pub trait Spaces {
    /// The namespace `thing` of space `record`, opened for `run`
    fn open(&self, record: &str, thing: &str, writing: bool, run: &mut dyn FnMut(&mut dyn SharedFiles) -> Result<(), String>) -> Result<(), String>;
    /// The namespace's name for a top folder (or top file) of space `record`
    /// that none holds yet. The same every time it is asked: a save tried
    /// again is the same request, and leaves the service holding no more
    fn new_thing(&self, record: &str, top: &str) -> Result<String, String>;
    /// The person's own side of a move between a space and their files
    /// a file's bytes, while it is still at `base`: gone is `Missing` and
    /// another version `Changed`, never tried again as they are
    fn own_get(&self, path: &str, base: Option<VersionId>) -> Result<Vec<u8>, StoreError>;
    /// saved on `over`: beside another version there
    fn own_put(&self, path: &str, bytes: &[u8], over: Option<VersionId>) -> Result<VersionId, String>;
    /// a file deleted if it is still at `base`; whether it was
    fn own_delete(&self, path: &str, base: Option<VersionId>) -> Result<bool, String>;
    fn now(&self) -> u64;
}

/// A shared file's version as the drive carries it: its content and when it
/// was saved, so the same bytes put back later are another version, and its
/// name: files alike saved in one second (the empty ones of an archive) are
/// each their own, and one there says nothing of another
pub fn version_id(name: &str, content: [u8; 32], time: u64) -> VersionId {
    let mut h = blake3::Hasher::new();
    h.update(&content);
    h.update(&time.to_le_bytes());
    h.update(name.as_bytes());
    let v = h.finalize();
    let half = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap_or([0; 8]));
    VersionId { device: half(&v.as_bytes()[..8]), seq: half(&v.as_bytes()[8..16]) }
}

// "report.pdf" -> "report (conflict).pdf", then "report (conflict 2).pdf"
// and on
fn conflict_name(path: &str, n: u32) -> String {
    let (dir, name) = match path.rsplit_once('/') {
        Some((d, n)) => (format!("{d}/"), n),
        None => (String::new(), path),
    };
    let mark = if n < 2 { " (conflict)".to_string() } else { format!(" (conflict {n})") };
    match name.rfind('.') {
        Some(i) if i > 0 => format!("{dir}{}{mark}{}", &name[..i], &name[i..]),
        _ => format!("{dir}{name}{mark}"),
    }
}

/// Where a save on `base` goes: its own name while that is still the
/// version it began from, or holds no file (nothing there to replace), else
/// the first conflict name that holds no file. An error reading a head fails
/// the save: it is never taken for no file
pub fn save_target(path: &str, base: Option<VersionId>, head: &dyn Fn(&str) -> Result<Option<VersionId>, String>) -> Result<String, String> {
    let there = head(path)?;
    if there.is_none() || there == base {
        return Ok(path.to_string());
    }
    for n in 1..1000 {
        let name = conflict_name(path, n);
        if head(&name)?.is_none() {
            return Ok(name);
        }
    }
    Err("too many conflicts beside this file".into())
}

// a shared content error: the edge refusing (a view-only member, a grant
// taken back) stays on this device marked; anything else is tried again
fn space_err(e: String) -> StoreError {
    let refused = ["may only read", "may not", "not allowed", "invalid shared filename", "too many files"];
    if refused.iter().any(|r| e.contains(r)) {
        StoreError::Refused(e)
    } else {
        StoreError::Later(e)
    }
}

fn head_of(c: &dyn SharedFiles, name: &str) -> Result<Option<VersionId>, String> {
    Ok(c.head(name)?.map(|(content, time)| version_id(name, content, time)))
}

// a call on a file still at the version it was planned on, checked in the
// same opening its commit is made in
fn still<T>(c: &mut dyn SharedFiles, name: &str, base: Option<VersionId>, f: impl FnOnce(&mut dyn SharedFiles) -> Result<T, String>) -> Result<Result<T, StoreError>, String> {
    match head_of(c, name)? {
        None => Ok(Err(StoreError::Missing(name.into()))),
        Some(v) if base.is_some_and(|b| b != v) => Ok(Err(StoreError::Changed(name.into()))),
        Some(_) => f(c).map(Ok),
    }
}

/// The spaces' store: the listing and which namespace each file is in, as
/// last read
pub struct SpaceStore<'a> {
    pub spaces: &'a dyn Spaces,
    pub listing: &'a [Space],
    pub things: &'a BTreeMap<Spot, String>,
    pub staged: &'a dyn Fn(StageId) -> std::io::Result<Box<dyn Read>>,
    /// told what a call is about to make, before it is sent (`quit::Log`):
    /// where that fails nothing is sent
    pub sending: &'a dyn Fn(&Made) -> Result<(), String>,
}

impl SpaceStore<'_> {
    // the shared namespace a path is in: its own, else the one its top
    // folder is in, else a new one
    fn thing(&self, at: &Spot) -> Result<String, StoreError> {
        let top = at.path.split('/').next().unwrap_or_default();
        let known = self.things.get(at).cloned().or_else(|| {
            self.things.iter().find(|(s, _)| s.root == at.root && s.path.split('/').next() == Some(top)).map(|(_, t)| t.clone())
        });
        match known {
            Some(t) => Ok(t),
            None => match &at.root {
                Root::Space(record) => self.spaces.new_thing(record, top).map_err(StoreError::Later),
                Root::Own => Err(StoreError::Refused("not a space".into())),
            },
        }
    }

    // `f` in an opened namespace. It tells what its commit makes just before
    // committing: an error after that leaves it unsure whether it landed
    fn with<T>(&self, at: &Spot, writing: bool, f: impl FnOnce(&mut dyn SharedFiles, &mut Option<Made>) -> Result<T, String>) -> Result<T, StoreError> {
        let Root::Space(record) = &at.root else { return Err(StoreError::Refused("not a space".into())) };
        let thing = self.thing(at)?;
        let mut f = Some(f);
        let mut out = None;
        let mut committing = None;
        let r = self.spaces.open(record, &thing, writing, &mut |c| {
            let f = f.take().ok_or("opened twice")?;
            out = Some(f(c, &mut committing)?);
            Ok(())
        });
        match (r.map_err(space_err), committing) {
            (Ok(()), _) => out.ok_or_else(|| StoreError::Later("not opened".into())),
            (Err(StoreError::Later(e)), Some(made)) => Err(StoreError::Unsure(e, made)),
            (Err(e), _) => Err(e),
        }
    }

    fn told(&self, made: Made) -> Result<Made, String> {
        (self.sending)(&made).map(|()| made)
    }

    // a file's bytes, at the version a call was planned on
    fn bytes(&self, at: &Spot, base: Option<VersionId>) -> Result<Vec<u8>, StoreError> {
        match at.root {
            Root::Own => self.spaces.own_get(&at.path, base),
            Root::Space(_) => self.with(at, false, |c, _| still(c, &at.path, base, |c| c.get(&at.path)))?,
        }
    }

    // bytes saved at `at` on `base`: beside as a conflict if it moved on
    fn save(&self, at: &Spot, from: &mut dyn Read, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        if at.root == Root::Own {
            let mut bytes = Vec::new();
            from.read_to_end(&mut bytes).map_err(|e| StoreError::Later(e.to_string()))?;
            return self.spaces.own_put(&at.path, &bytes, base).map_err(StoreError::Later);
        }
        let now = self.spaces.now();
        self.with(at, true, |c, committing| {
            let to = save_target(&at.path, base, &|name| head_of(c, name))?;
            c.put(&to, from, now)?;
            let made = head_of(c, &to)?.ok_or("the save is not there")?;
            *committing = Some(self.told(made.into())?);
            c.commit()?;
            Ok(made)
        })
    }
}

impl DriveStore for SpaceStore<'_> {
    fn list(&self, root: &Root) -> Result<Listing, StoreError> {
        let Root::Space(record) = root else { return Err(StoreError::Later("own files list through the client".into())) };
        let s = self.listing.iter().find(|s| s.record == *record).ok_or_else(|| StoreError::Missing(record.clone()))?;
        Ok(Listing { files: s.files.clone(), folders: s.folders.clone() })
    }
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        let mut r = (self.staged)(stage).map_err(unread)?;
        self.save(at, &mut r, base)
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        if from.root == to.root && self.thing(from)? == self.thing(to)? {
            let now = self.spaces.now();
            return self.with(from, true, |c, committing| {
                still(c, &from.path, base, |c| {
                    let bytes = c.get(&from.path)?;
                    let target = save_target(&to.path, over, &|name| head_of(c, name))?;
                    c.put(&target, &mut std::io::Cursor::new(bytes), now)?;
                    c.remove(&from.path)?;
                    let made = head_of(c, &target)?.ok_or("the rename is not there")?;
                    *committing = Some(self.told(made.into())?);
                    c.commit()?;
                    Ok(made)
                })
            })?;
        }
        let bytes = self.bytes(from, base)?;
        let v = self.save(to, &mut std::io::Cursor::new(bytes), over)?;
        // changed between the two: both stay
        match self.delete(from, base) {
            Ok(()) | Err(StoreError::Missing(_) | StoreError::Changed(_)) => Ok(v),
            Err(e) => Err(e),
        }
    }
    // file by file, each on its own: the stage plans a space's folder so,
    // and the Files screen's rename comes this way
    fn rename_folder(&mut self, from: &Spot, to: &Spot, holds: &[Held]) -> Result<Vec<Moved>, StoreError> {
        let mut inside: Vec<Spot> = self.things.keys().filter(|s| s.inside(from)).cloned().collect();
        inside.sort();
        let mut moved = Vec::new();
        for s in inside {
            let base = holds.iter().find(|h| h.path == s.path).and_then(|h| h.version);
            let to = s.moved(from, to);
            let now = self.rename(&s, &to, None, base)?;
            moved.extend(base.map(|was| Moved { from: s, was, to, now }));
        }
        Ok(moved)
    }
    fn copy(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        let bytes = self.bytes(from, base)?;
        self.save(to, &mut std::io::Cursor::new(bytes), over)
    }
    fn delete(&mut self, at: &Spot, base: Option<VersionId>) -> Result<(), StoreError> {
        if at.root == Root::Own {
            return match self.spaces.own_delete(&at.path, base).map_err(StoreError::Later)? {
                true => Ok(()),
                false => Err(StoreError::Changed(at.path.clone())),
            };
        }
        self.with(at, true, |c, committing| {
            still(c, &at.path, base, |c| {
                c.remove(&at.path)?;
                *committing = Some(self.told(Made::default())?);
                c.commit()
            })
        })?
    }
    fn delete_folder(&mut self, _at: &Spot) -> Result<(), StoreError> {
        Ok(())
    }
    // a space keeps no empty folders: one shows while it has files
    fn make_folder(&mut self, _at: &Spot) -> Result<(), StoreError> {
        Ok(())
    }
    fn restore(&mut self, _at: &Spot, _version: VersionId) -> Result<VersionId, StoreError> {
        Err(StoreError::Refused("a space's files are restored in the app".into()))
    }
}
