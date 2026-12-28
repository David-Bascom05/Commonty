//! Mass changes (files-drive.md, From the folder to storage): when one
//! program, or all programs together, delete more than 200 files in five
//! minutes, the drive stops committing those deletions and asks: "Delete
//! them / Put them back". The count across all programs is what a program
//! cannot dodge by renaming itself, starting a new process for each batch
//! or running as several programs. Each deletion has a number; a question
//! covers the deletions up to one, its count is exactly those, and its
//! answer settles exactly those: what comes after stays held and is asked
//! about anew. Rewrites go on (history keeps the old versions) and are
//! shown in the same notice when one program rewrites more than 200.
use crate::store::Spot;
use commonty_storage_core::index::VersionId;
use std::collections::{BTreeMap, VecDeque};

pub const WINDOW: u64 = 300;
pub const MOST: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub program: String,
    /// the deletions held and covered, exactly those an answer settles
    pub deletions: usize,
    pub rewrites: usize,
    /// the last deletion it covers: an answer goes up to it and no further
    pub upto: u64,
}

#[derive(Clone, Debug, Default)]
struct Seen {
    deletes: VecDeque<u64>,
    rewrites: VecDeque<u64>,
    // over the line on its own, or caught in all programs together: its
    // deletions not answered yet are held
    held: bool,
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
        if !self.held {
            self.committed.retain(|c| c.2 >= from);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Guard {
    programs: BTreeMap<String, Seen>,
    // every deletion not answered yet: its number, when, and whose
    log: VecDeque<(u64, u64, String)>,
    // all programs together went over the line: held until each is answered
    all_holding: bool,
    next: u64,
}

impl Guard {
    // deletions of programs not held age out of the window; held ones stay
    // however long, so nothing ages out of a question
    fn trim_log(&mut self, now: u64) {
        if self.all_holding {
            return;
        }
        let from = now.saturating_sub(WINDOW);
        let programs = &self.programs;
        self.log.retain(|(_, t, p)| *t >= from || programs.get(p).is_some_and(|s| s.held));
    }

    fn unanswered(&self, program: &str) -> impl Iterator<Item = u64> + '_ {
        let program = program.to_string();
        self.log.iter().filter(move |(_, _, p)| *p == program).map(|(id, _, _)| *id)
    }

    /// A program deleted a file: the deletion's number
    pub fn deleted(&mut self, program: &str, now: u64) -> u64 {
        self.trim_log(now);
        self.next += 1;
        let id = self.next;
        self.log.push_back((id, now, program.to_string()));
        if self.log.len() > MOST {
            self.all_holding = true;
        }
        let s = self.programs.entry(program.to_string()).or_default();
        s.trim(now);
        s.deletes.push_back(now);
        if s.deletes.len() > MOST {
            s.held = true;
        }
        id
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

    /// Whether the program's deletions are held now
    pub fn holding(&self, program: &str) -> bool {
        self.all_holding || self.programs.get(program).is_some_and(|s| s.held)
    }

    /// Whether deletion number `id` of the program is held: not answered
    /// yet, and the program or all programs together are over the line
    pub fn holds(&self, program: &str, id: u64) -> bool {
        self.holding(program) && self.log.iter().any(|(i, _, p)| *i == id && p == program)
    }

    /// The questions to ask now: each program with deletions held, and
    /// programs whose rewrites are over the line (reported in the same
    /// notice)
    pub fn questions(&mut self, now: u64) -> Vec<Question> {
        self.trim_log(now);
        let all = self.all_holding;
        let mut held: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
        for (id, _, p) in &self.log {
            if all || self.programs.get(p).is_some_and(|s| s.held) {
                let e = held.entry(p.as_str()).or_default();
                e.0 += 1;
                e.1 = e.1.max(*id);
            }
        }
        let mut q: Vec<Question> = Vec::new();
        for (p, s) in &self.programs {
            let (deletions, upto) = held.get(p.as_str()).copied().unwrap_or_default();
            let rewrites = s.rewrites.iter().filter(|t| **t >= now.saturating_sub(WINDOW)).count();
            if deletions > 0 || rewrites > MOST {
                q.push(Question { program: p.clone(), deletions, rewrites, upto });
            }
        }
        q.sort_by(|a, b| a.program.cmp(&b.program));
        q
    }

    // the program's deletions up to `upto` answered: they leave the log; a
    // program with none left waiting is no longer held, nor are all
    // programs once none waits
    fn settle(&mut self, program: &str, upto: u64) {
        self.log.retain(|(id, _, p)| !(p == program && *id <= upto));
        if self.unanswered(program).next().is_none() {
            if let Some(s) = self.programs.get_mut(program) {
                s.held = false;
                s.deletes.clear();
            }
        }
        if self.log.is_empty() {
            self.all_holding = false;
        }
    }

    /// The newest deletion of a program not answered yet
    pub fn last(&self, program: &str) -> u64 {
        self.unanswered(program).max().unwrap_or(0)
    }

    /// "Delete them": the program's deletions up to `upto` go; the ones
    /// after stay held and are asked about anew
    pub fn allow(&mut self, program: &str, upto: u64) {
        self.settle(program, upto);
    }

    /// "Put them back" for the deletions up to `upto`: they leave the
    /// count, and those already committed within the window come back to
    /// be restored
    pub fn put_back(&mut self, program: &str, upto: u64) -> Vec<(Spot, VersionId)> {
        self.settle(program, upto);
        let Some(s) = self.programs.get_mut(program) else { return vec![] };
        let back = std::mem::take(&mut s.committed);
        if !s.held {
            self.programs.remove(program);
        }
        back.into_iter().map(|(a, v, _)| (a, v)).collect()
    }
}
