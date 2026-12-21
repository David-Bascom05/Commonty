//! Mass changes (files-drive.md, From the folder to storage): when one
//! program deletes or rewrites more than 200 files in five minutes, the
//! drive stops committing that program's deletions and asks: "Delete them
//! / Put them back". Rewrites go on (history keeps the old versions) and
//! are shown in the same notice.
use crate::store::Spot;
use commonty_storage_core::index::VersionId;
use std::collections::{HashMap, VecDeque};

pub const WINDOW: u64 = 300;
pub const MOST: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub program: String,
    pub deletions: usize,
    pub rewrites: usize,
}

#[derive(Clone, Debug, Default)]
struct Seen {
    deletes: VecDeque<u64>,
    rewrites: VecDeque<u64>,
    holding: bool,
    // told "Delete them": its deletions go on until then
    allowed_until: u64,
    // deletions committed within the window, put back with the rest
    committed: Vec<(Spot, VersionId, u64)>,
}

impl Seen {
    fn trim(&mut self, now: u64) {
        let from = now.saturating_sub(WINDOW);
        while self.deletes.front().is_some_and(|t| *t < from) {
            self.deletes.pop_front();
        }
        while self.rewrites.front().is_some_and(|t| *t < from) {
            self.rewrites.pop_front();
        }
        // kept while the question waits, however long, to be put back
        if !self.holding {
            self.committed.retain(|c| c.2 >= from);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Guard {
    programs: HashMap<String, Seen>,
}

impl Guard {
    /// A program deleted a file: whether its deletions are held now
    pub fn deleted(&mut self, program: &str, now: u64) -> bool {
        let s = self.programs.entry(program.to_string()).or_default();
        s.trim(now);
        s.deletes.push_back(now);
        if s.deletes.len() > MOST && now >= s.allowed_until {
            s.holding = true;
        }
        s.holding
    }

    /// A program rewrote a file: counted and reported, never held
    pub fn rewrote(&mut self, program: &str, now: u64) {
        let s = self.programs.entry(program.to_string()).or_default();
        s.trim(now);
        s.rewrites.push_back(now);
    }

    /// A deletion of this program committed: kept for "Put them back"
    pub fn committed(&mut self, program: &str, at: Spot, version: VersionId, now: u64) {
        let s = self.programs.entry(program.to_string()).or_default();
        s.committed.push((at, version, now));
    }

    pub fn holding(&self, program: &str) -> bool {
        self.programs.get(program).is_some_and(|s| s.holding)
    }

    /// The questions to ask now, one a program held, and programs whose
    /// rewrites are over the line (reported in the same notice)
    pub fn questions(&mut self, now: u64) -> Vec<Question> {
        let mut q: Vec<Question> = self
            .programs
            .iter_mut()
            .filter_map(|(p, s)| {
                s.trim(now);
                (s.holding || s.rewrites.len() > MOST).then(|| Question { program: p.clone(), deletions: s.deletes.len(), rewrites: s.rewrites.len() })
            })
            .collect();
        q.sort_by(|a, b| a.program.cmp(&b.program));
        q
    }

    /// "Delete them": the program's deletions go on for the window
    pub fn allow(&mut self, program: &str, now: u64) {
        if let Some(s) = self.programs.get_mut(program) {
            s.holding = false;
            s.allowed_until = now + WINDOW;
        }
    }

    /// "Delete these ones", for a program that cannot be told apart from
    /// another: the deletions held go, the count starts again, and its next
    /// ones are held past the line as before
    pub fn allow_held(&mut self, program: &str) {
        if let Some(s) = self.programs.get_mut(program) {
            s.holding = false;
            s.deletes.clear();
            s.rewrites.clear();
        }
    }

    /// "Put them back": the count starts again, and the deletions already
    /// committed within the window come back to be restored
    pub fn put_back(&mut self, program: &str) -> Vec<(Spot, VersionId)> {
        let Some(s) = self.programs.remove(program) else { return vec![] };
        s.committed.into_iter().map(|(a, v, _)| (a, v)).collect()
    }
}
