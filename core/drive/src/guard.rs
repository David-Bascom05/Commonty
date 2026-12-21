//! Mass changes (files-drive.md, From the folder to storage): when one
//! program, or all programs together, delete more than 200 files in five
//! minutes, the drive stops committing those deletions and asks: "Delete
//! them / Put them back". The count across all programs is what a program
//! cannot dodge by renaming itself, starting a new process for each batch
//! or running as several programs. Rewrites go on (history keeps the old
//! versions) and are shown in the same notice when one program rewrites
//! more than 200.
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
    // told "Delete them" at this time: what it deleted until then goes,
    // even while all programs together are held
    answered: Option<u64>,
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
    // every deletion of every program not answered yet, in the window
    all: VecDeque<(u64, String)>,
    // all programs together went over the line: held until each is answered
    all_holding: bool,
}

impl Guard {
    fn trim_all(&mut self, now: u64) {
        // kept while held, however long, so nothing ages out of the question
        if self.all_holding {
            return;
        }
        let from = now.saturating_sub(WINDOW);
        while self.all.front().is_some_and(|(t, _)| *t < from) {
            self.all.pop_front();
        }
    }

    /// A program deleted a file: whether its deletions are held now
    pub fn deleted(&mut self, program: &str, now: u64) -> bool {
        self.trim_all(now);
        self.all.push_back((now, program.to_string()));
        if self.all.len() > MOST {
            self.all_holding = true;
        }
        let s = self.programs.entry(program.to_string()).or_default();
        s.trim(now);
        s.deletes.push_back(now);
        if s.deletes.len() > MOST && now >= s.allowed_until {
            s.holding = true;
        }
        s.holding || self.all_holding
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

    /// Whether the program's deletions are held
    pub fn holding(&self, program: &str) -> bool {
        self.holds(program, u64::MAX)
    }

    /// Whether a deletion the program recorded at `at` is held: the
    /// program is over the line, or all programs together are and it was
    /// not answered for since
    pub fn holds(&self, program: &str, at: u64) -> bool {
        let s = self.programs.get(program);
        s.is_some_and(|s| s.holding) || (self.all_holding && !s.and_then(|s| s.answered).is_some_and(|a| at <= a))
    }

    /// The questions to ask now: each program held, each program with
    /// deletions waiting while all programs together are held, and
    /// programs whose rewrites are over the line (reported in the same
    /// notice)
    pub fn questions(&mut self, now: u64) -> Vec<Question> {
        self.trim_all(now);
        let waiting: std::collections::HashSet<&String> = if self.all_holding { self.all.iter().map(|(_, p)| p).collect() } else { Default::default() };
        let mut q: Vec<Question> = self
            .programs
            .iter_mut()
            .filter_map(|(p, s)| {
                s.trim(now);
                (s.holding || waiting.contains(p) || s.rewrites.len() > MOST).then(|| Question { program: p.clone(), deletions: s.deletes.len(), rewrites: s.rewrites.len() })
            })
            .collect();
        q.sort_by(|a, b| a.program.cmp(&b.program));
        q
    }

    // a program answered: its deletions leave the count of all programs,
    // which is no longer held once none waits
    fn answered(&mut self, program: &str) {
        self.all.retain(|(_, p)| p != program);
        if self.all.is_empty() {
            self.all_holding = false;
        }
    }

    /// "Delete them": what the program deleted so far goes; on its own
    /// count its deletions go on for the window, but while all programs
    /// together are held its next ones wait for the next answer
    pub fn allow(&mut self, program: &str, now: u64) {
        if let Some(s) = self.programs.get_mut(program) {
            s.holding = false;
            s.allowed_until = now + WINDOW;
            s.answered = Some(now);
        }
        self.answered(program);
    }

    /// "Delete these ones", for a program that cannot be told apart from
    /// another: the deletions held go, the count starts again, and its next
    /// ones are held past the line as before
    pub fn allow_held(&mut self, program: &str, now: u64) {
        if let Some(s) = self.programs.get_mut(program) {
            s.holding = false;
            s.deletes.clear();
            s.rewrites.clear();
            s.answered = Some(now);
        }
        self.answered(program);
    }

    /// "Put them back": the count starts again, and the deletions already
    /// committed within the window come back to be restored
    pub fn put_back(&mut self, program: &str) -> Vec<(Spot, VersionId)> {
        self.answered(program);
        let Some(s) = self.programs.remove(program) else { return vec![] };
        s.committed.into_iter().map(|(a, v, _)| (a, v)).collect()
    }
}
