//! The drive's journal (files-drive.md, The journal): what was changed here
//! and not sent yet. `record`: sealed, chained segments and what is read
//! back of them after a stop. `replay`: the entries folded into where each
//! file and folder ends, and that applied once to the tree as it is now.
mod record;
mod replay;
pub use record::*;
pub use replay::*;

/// A place in the drive: a path in one's own files (`space` None) or in a
/// shared space
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub space: Option<String>,
    pub path: String,
}

impl Place {
    pub fn own(path: &str) -> Place {
        Place { space: None, path: path.to_string() }
    }
    pub fn space(space: &str, path: &str) -> Place {
        Place { space: Some(space.to_string()), path: path.to_string() }
    }
    /// The rest of the path when it is below `dir`
    pub fn below(&self, dir: &Place) -> Option<&str> {
        if self.space != dir.space {
            return None;
        }
        self.path.strip_prefix(dir.path.as_str())?.strip_prefix('/')
    }
    pub fn join(&self, rest: &str) -> Place {
        Place { space: self.space.clone(), path: format!("{}/{rest}", self.path) }
    }
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
    pub fn parent(&self) -> Option<Place> {
        self.path.rsplit_once('/').map(|(p, _)| Place { space: self.space.clone(), path: p.to_string() })
    }
}

/// What is at a place. It says whether a place still holds what was met
/// there; it never says where something is (two files may be the same)
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ident {
    Nothing,
    /// a stored file's version
    Stored(u64, u64),
    /// a file written here: its scratch
    Scratch(u64),
    Folder,
}

/// Whose change: the file or folder entry `seq` is about (`part` 0), the one
/// its move went over (1, and from 128 on), or a folder joined to it (from 2)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Of {
    pub seq: u64,
    pub part: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// a segment's first record: the lowest segment still needed, and the
    /// last entry that was written along with it. This one and the next two
    /// are not numbered: they bear the last entry's number that was on the
    /// disk then
    Start { oldest: u64, upto: u64 },
    /// a segment's last record: the next one is on the disk
    End,
    Mark,
    /// an entry that was lost, and said to be
    Lost,
    Made { at: Place },
    Wrote { at: Place, scratch: u64, base: Ident, map: [u8; 32] },
    Moved { from: Place, to: Place, met_from: Ident, met_to: Ident },
    /// `guarded`: held back by the guard against mass changes until an
    /// answer naming it is read
    Deleted { at: Place, met: Ident, guarded: bool },
    /// changes held back, and the question asked
    Held { seqs: Vec<u64> },
    /// the person's answer: put back, or go ahead
    Answered { seqs: Vec<u64>, put_back: bool },
    /// the change up to entry `of` of its file is about to be sent, on the
    /// disk before it is; `id`: the version it will be (none in a space),
    /// `what`: the content meant, a scratch or a version stored before
    Sending { of: Of, id: Option<(u64, u64)>, what: Ident },
    /// that call changed nothing; `unsure`: nobody can say it did (a new
    /// file's first upload into a space: sent again unasked, once)
    Unsent { of: Of, unsure: bool },
    /// that change is sent: where it landed and as what (None: gone);
    /// `left`: the place it came from is cleared too (a move between two
    /// storages is a copy, then a deletion)
    Retired { of: Of, landed: Option<(Place, Ident)>, left: bool },
    /// and the places it had left are cleared since, or may hold another
    /// member's; `whole`: those in one's own files too
    Cleared { of: Of, whole: bool },
    /// what a replay changed of what was recorded: files that stand
    /// elsewhere now (by their last entry), and changes dropped
    Settled { at: Vec<(Of, Place)>, dropped: Vec<Of> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub seq: u64,
    pub program: String,
    pub action: Action,
}
