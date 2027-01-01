//! Who may write. The list itself is a signed, ordered chain (the account
//! chain, or a space's); this is what it resolves to.
use crate::{Hash, LogId};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// how many changes made this list; a checkpoint holds only at its own
    pub version: u64,
    /// each admitted log, with where it was cut: the batches that count and
    /// the hash of the last of them
    logs: BTreeMap<LogId, Option<(u64, Hash)>>,
    /// the version that admitted each log
    since: BTreeMap<LogId, u64>,
    /// what each log must have applied before its first write
    starts: BTreeMap<LogId, Vec<(LogId, u64)>>,
    /// the checkpoints a listed device vouched for, each with who could write
    /// when it settled
    vouched: BTreeMap<Hash, Vec<LogId>>,
}

impl Access {
    /// Admits `log`. `start` is what the admitting device had applied: the new
    /// writer sees at least that before it writes, so it has seen everything
    /// forgotten before it joined.
    pub fn admit(&mut self, log: LogId, start: Vec<(LogId, u64)>) {
        if let std::collections::btree_map::Entry::Vacant(v) = self.logs.entry(log) {
            v.insert(None);
            self.starts.insert(log, start);
            self.version += 1;
            self.since.insert(log, self.version);
        }
    }
    /// Takes `log` as this device's own before the list names it, so a device
    /// that has reached no box can write. It is no writer to anyone else: the
    /// version stays, and no agreement of its is waited for.
    pub fn expect(&mut self, log: LogId) {
        self.logs.entry(log).or_insert(None);
    }
    /// The version that admitted `log`
    pub fn since(&self, log: &LogId) -> Option<u64> {
        self.since.get(log).copied()
    }
    /// Removes `log`, keeping its first `count` batches. A log is cut once:
    /// a second removal changes nothing.
    pub fn remove(&mut self, log: LogId, count: u64, last: Hash) {
        if let Some(cut @ None) = self.logs.get_mut(&log) {
            *cut = Some((count, last));
            self.version += 1;
        }
    }
    /// Reads `log` as if it ended there, though no list says so yet: for one that
    /// makes its changes again before it says that. The version stays
    pub fn end_at(&mut self, log: LogId, count: u64, last: Hash) {
        if let Some(open @ None) = self.logs.get_mut(&log) {
            *open = Some((count, last));
        }
    }

    /// Takes the word of a listed device that the checkpoint `id` settled under
    /// a list since lost, when `writers` could write
    pub fn vouch(&mut self, id: Hash, writers: Vec<LogId>) {
        self.vouched.entry(id).or_insert(writers);
        self.version += 1;
    }
    /// Who could write when the checkpoint `id` settled, if one vouched for it
    pub fn vouched(&self, id: &Hash) -> Option<&[LogId]> {
        self.vouched.get(id).map(Vec::as_slice)
    }
    /// A change this version does not know and may pass over: counted, so that
    /// all devices number the list alike
    pub fn pass(&mut self) {
        self.version += 1;
    }
    /// How many batches of `log` may count: none for a log never admitted
    pub fn upto(&self, log: &LogId) -> u64 {
        match self.logs.get(log) {
            None => 0,
            Some(None) => u64::MAX,
            Some(Some((count, _))) => *count,
        }
    }
    pub fn cut(&self, log: &LogId) -> Option<(u64, Hash)> {
        self.logs.get(log).copied().flatten()
    }
    /// The removed logs, each with how many of its batches count
    pub fn removed(&self) -> impl Iterator<Item = (&LogId, u64)> {
        self.logs.iter().filter_map(|(log, cut)| cut.map(|c| (log, c.0)))
    }
    pub fn start(&self, log: &LogId) -> &[(LogId, u64)] {
        self.starts.get(log).map_or(&[], Vec::as_slice)
    }
    /// How much of `log` some writer must have seen before its first write
    pub fn named(&self, log: &LogId) -> u64 {
        self.starts.values().flatten().filter(|(of, _)| of == log).map(|(_, count)| *count).max().unwrap_or(0)
    }
    /// The logs that may still write
    pub fn open(&self) -> impl Iterator<Item = &LogId> {
        self.logs.iter().filter(|(_, cut)| cut.is_none()).map(|(log, _)| log)
    }
}
