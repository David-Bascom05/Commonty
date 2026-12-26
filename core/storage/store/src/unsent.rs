//! How many files are on this device alone: saved here, and not yet on the
//! boxes with the other devices told. Said in the clear in the note `unsent`
//! beside the catalog (a number, no name), because it is asked while the
//! device is locked: setting it up again (Forgot PIN) leaves those files
//! behind, sealed to the key that goes, and the person is told first.
use crate::boxes::{atomic_write, write_whole};
use crate::catalog::{BundleState, Entry};
use crate::client::{Client, UNSENT};
use crate::{Error, VersionId};
use commonty_storage_core::index::{contains_id, Version};
use std::path::Path;

#[derive(Default)]
pub(crate) struct Alone {
    // read from the note once, at the first write
    known: Option<Known>,
    // what the note says now
    said: Option<Known>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Known {
    // this device's versions up to `told` are told, and so many files are
    // here alone: kept by the change, no save looks at the whole library
    Files { told: u64, count: usize },
    // an app from before this number left the note
    Not,
}

impl Known {
    // "<told> <count>"; "1" alone is what an app before this one wrote
    fn read(note: &[u8]) -> Known {
        let two = || {
            let (told, count) = std::str::from_utf8(note).ok()?.split_once(' ')?;
            Some(Known::Files { told: told.parse().ok()?, count: count.parse().ok()? })
        };
        two().unwrap_or(Known::Not)
    }

    fn text(self) -> String {
        match self {
            Known::Files { told, count } => format!("{told} {count}"),
            Known::Not => "1".into(),
        }
    }
}

/// The files that are on this device alone, by the note in its storage
/// folder, no key needed; none when that is not known
pub fn files_alone(dir: &Path) -> Option<usize> {
    match crate::kept::read(&dir.join(UNSENT)) {
        Ok(None) => Some(0),
        Ok(Some(b)) => match Known::read(&b) {
            Known::Files { count, .. } => Some(count),
            Known::Not => None,
        },
        Err(_) => None,
    }
}

impl Client {
    // `first`: the first version made since the note was last looked at
    fn known_alone(&mut self, first: u64) -> Known {
        let note = || match crate::kept::read(&self.dir.join(UNSENT)) {
            Ok(None) => Known::Files { told: first.saturating_sub(1), count: 0 },
            Ok(Some(b)) => Known::read(&b),
            Err(_) => Known::Not,
        };
        let known = self.alone.known.unwrap_or_else(note);
        self.alone.known = Some(known);
        known
    }

    // whether this version, saved here, is nowhere else
    fn here_alone(&self, v: &Version, told: u64) -> bool {
        let stored = |bundle| self.cat.bundles.get(bundle).is_some_and(|b| b.state == BundleState::Stored);
        !v.deleted
            && v.id.device == self.cat.device
            && !v.path.starts_with(b".")
            && !contains_id(&self.cat.index.forgotten, &v.id)
            && (v.id.seq > told
                || self.cat.manifests.get(&v.content).is_some_and(|refs| refs.iter().any(|c| self.cat.chunks.get(&c.id).is_some_and(|at| !stored(&at.bundle)))))
    }

    // versions just made here, before they are on the disk; what was known
    // before them, should they not get there
    pub(crate) fn note_alone(&mut self, new: &[VersionId]) -> impl FnOnce(&mut Client) + use<> {
        let known = self.known_alone(new.iter().map(|v| v.seq).min().unwrap_or(self.cat.seq + 1));
        if let Known::Files { told, mut count } = known {
            // on their way to the disk, with their names
            let made = self.pending.iter().filter_map(|e| match e {
                Entry::Version(v) if new.contains(&v.id) => Some(v.path.as_slice()),
                _ => None,
            });
            let mut paths: Vec<&[u8]> = made.collect();
            paths.sort_unstable();
            paths.dedup();
            for path in paths {
                let all = self.cat.index.versions.of_path(path);
                let replaced = |v: &Version| all.iter().any(|w| w.parent == Some(v.id) && !new.contains(&w.id));
                let was = all.iter().any(|v| !new.contains(&v.id) && !replaced(v) && self.here_alone(v, told));
                let is = all.iter().any(|v| !self.cat.index.versions.is_replaced(&v.id) && self.here_alone(v, told));
                count = (count + usize::from(is)).saturating_sub(usize::from(was));
            }
            self.alone.known = Some(Known::Files { told, count });
        }
        move |c| c.alone.known = Some(known)
    }

    // the files here alone, counted anew: nothing is kept of them
    fn count_alone(&self, told: u64) -> usize {
        if told >= self.cat.seq && !self.cat.bundles.values().any(|b| b.state != BundleState::Stored) {
            return 0;
        }
        // in the order of their names
        let (mut count, mut last) = (0, None);
        for v in self.cat.index.versions.iter() {
            if last != Some(&v.path) && self.here_alone(v, told) && !self.cat.index.versions.is_replaced(&v.id) {
                count += 1;
                last = Some(&v.path);
            }
        }
        count
    }

    // the boxes and the other devices have this device's catalog as it is now
    pub(crate) fn told_alone(&mut self) {
        let told = self.cat.seq;
        self.alone.known = Some(Known::Files { told, count: self.count_alone(told) });
        self.say_alone_again();
    }

    // files gone for good
    pub(crate) fn purged_alone(&mut self) {
        if let Some(Known::Files { told, .. }) = self.alone.known {
            self.alone.known = Some(Known::Files { told, count: self.count_alone(told) });
            self.say_alone_again();
        }
    }

    fn say_alone_again(&mut self) {
        if self.dir.join(UNSENT).exists() {
            if let Err(e) = self.say_alone() {
                eprintln!("how many files are on this device alone was not noted: {e}");
            }
        }
    }

    // The note there is, saying what is known now. There before the change it
    // is of is on the disk; its number may be one write old after a power cut
    pub(crate) fn say_alone(&mut self) -> Result<(), Error> {
        let known = self.known_alone(self.cat.seq + 1);
        let there = self.dir.join(UNSENT).exists();
        if there && self.alone.said == Some(known) {
            return Ok(());
        }
        match there {
            true => write_whole(&self.dir, UNSENT, known.text().as_bytes(), None, false)?,
            false => atomic_write(&self.dir, UNSENT, known.text().as_bytes(), None)?,
        }
        self.alone.said = Some(known);
        Ok(())
    }
}
