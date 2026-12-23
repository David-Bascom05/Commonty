//! A writer that stays away, and its return (docs/design/records.md,
//! Checkpoints and clean-up). After 180 days in which a device has itself seen
//! nothing new from a writer, it removes that writer's log at what it holds.
//! The writer, still a device of the account, joins again with a new log:
//! what it had not sent is written again where nobody changed it since, and
//! the rest is kept for the person to choose.
use crate::journal::Journal;
use crate::store::{journal_path, own, Error, Store};
use commonty_records::codec::{Reader, Writer};
use commonty_records::{Kind, LogId, Op, Replica, Seal};
use commonty_storage::boxes::{atomic_write, PieceStore};
use std::collections::BTreeMap;

/// How long a writer may be silent before its log is set aside
pub const AWAY_MS: u64 = 180 * 24 * 3600 * 1000;
// changes written again in one batch
const AT_ONCE: usize = 1000;

/// A change a returning device could not make by itself
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsent {
    pub table: String,
    pub record: [u8; 16],
    pub field: String,
    /// a set's member
    pub member: Vec<u8>,
    pub value: Option<Vec<u8>>,
}

/// What this device last saw of each writer, and since when by its own clock
type Heard = BTreeMap<LogId, (u64, u64)>;

impl Store {
    pub(crate) fn read_local(&self, file: &str) -> Vec<u8> {
        let held = std::fs::read(self.dir.join(file)).unwrap_or_default();
        self.keys.open_local(&held).unwrap_or_default()
    }

    pub(crate) fn keep_local(&self, file: &str, plain: &[u8]) -> Result<(), Error> {
        atomic_write(&self.dir, file, &self.keys.seal_local(plain), None)?;
        Ok(())
    }

    /// The changes waiting for the person, after this device came back
    pub fn unsent(&self) -> Vec<Unsent> {
        let plain = self.read_local("unsent");
        let mut r = Reader(&plain);
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        std::iter::from_fn(|| {
            let table = text(r.bytes()?);
            let record = r.array()?;
            let field = text(r.bytes()?);
            let member = r.bytes()?.to_vec();
            let value = match r.u8()? {
                0 => None,
                _ => Some(r.bytes()?.to_vec()),
            };
            Some(Unsent { table, record, field, member, value })
        })
        .collect()
    }

    /// The person has chosen: nothing is waiting any more
    pub fn dismiss_unsent(&mut self) -> Result<(), Error> {
        self.keep_local("unsent", &[])
    }

    fn keep_unsent(&self, more: &[Op]) -> Result<(), Error> {
        let mut w = Writer(self.read_local("unsent"));
        for op in more {
            w.bytes(op.table.as_bytes());
            w.raw(&op.record);
            w.bytes(op.field.as_bytes());
            w.bytes(&op.member);
            w.u8(u8::from(op.value.is_some()));
            if let Some(v) = &op.value {
                w.bytes(v);
            }
        }
        self.keep_local("unsent", &w.0)
    }

    /// Notes what each writer has sent, and removes those silent too long
    pub(crate) fn set_aside(&mut self, first: &dyn PieceStore, now: u64) -> Result<(), Error> {
        if !self.admitted() {
            return Ok(());
        }
        let held = self.read_local("heard");
        let mut r = Reader(&held);
        let before: Heard = std::iter::from_fn(|| Some((r.array()?, (r.varint()?, r.varint()?)))).collect();
        let mut after = Heard::new();
        let mut silent = Vec::new();
        for log in self.chain.access.open().filter(|l| **l != self.replica.log) {
            let count = self.replica.applied().get(log).map_or(0, |h| h.count);
            match before.get(log) {
                Some(&(c, since)) if c == count => {
                    after.insert(*log, (c, since));
                    if now.saturating_sub(since) >= AWAY_MS {
                        silent.push(*log);
                    }
                }
                _ => {
                    after.insert(*log, (count, now));
                }
            }
        }
        if after != before {
            let mut w = Writer::default();
            for (log, (count, since)) in &after {
                w.raw(log);
                w.varint(*count);
                w.varint(*since);
            }
            self.keep_local("heard", &w.0)?;
        }
        for log in silent {
            let head = self.replica.applied().get(&log).copied().unwrap_or_default();
            // another change first: the next sync tries again
            self.append(first, crate::chain::Change::SetAside { log, count: head.count, last: head.last })?;
        }
        Ok(())
    }

    /// Whether this device's log was set aside while the device may still
    /// write
    pub(crate) fn set_aside_itself(&self) -> bool {
        self.chain.aside.contains(&self.replica.log) && (self.accepts)(&self.keys.device.public()) == crate::store::Standing::Now
    }

    /// The first batch of this log that a box holds differently, noted until
    /// the device has moved to a new log
    pub(crate) fn fork(&self) -> Option<u64> {
        let plain = self.read_local("fork");
        let mut r = Reader(&plain);
        let log: LogId = r.array()?;
        r.varint().filter(|_| log == self.replica.log)
    }

    pub(crate) fn note_fork(&self, from: u64) -> Result<(), Error> {
        let mut w = Writer::default();
        w.raw(&self.replica.log);
        w.varint(self.fork().map_or(from, |f| f.min(from)));
        self.keep_local("fork", &w.0)
    }

    /// Joins again with a new log: this one was set aside, or is no longer
    /// what a box holds under its name. Nothing is switched until all of it is
    /// written: a failure leaves the old log, and the next sync begins again
    /// with the same new one.
    pub(crate) fn rejoin(&mut self, able: &[&dyn PieceStore]) -> Result<(), Error> {
        let Some(&first) = able.first() else { return Err(Error::NoBox) };
        let cut = self.chain.access.cut(&self.replica.log).map(|c| c.0);
        // what counts of this log as this device holds it
        let Some(from) = [cut, self.fork()].into_iter().flatten().min() else { return Ok(()) };
        let log: LogId = match self.read_local("next").try_into() {
            Ok(log) => log,
            Err(_) => {
                let log = match &mut self.logs {
                    Some(next) => next(),
                    None => commonty_storage::crypto::random_bytes::<16>().map_err(|_| Error::Keys)?,
                };
                self.keep_local("next", &log)?;
                log
            }
        };
        self.keys.expect(&self.chain, log);
        let path = journal_path(&self.dir, &log);
        let _ = std::fs::remove_file(&path);
        let fresh = Replica::open(log, Journal::new(path)?, self.keys.clone(), own(&self.chain, log))?;
        let old = std::mem::replace(&mut self.replica, fresh);
        match self.carry_over(&old, from, first, able) {
            Ok(()) => {}
            Err(e) => {
                self.replica = old;
                self.keys.expect(&self.chain, self.replica.log);
                return Err(e);
            }
        }
        atomic_write(&self.dir, "log", &log, None)?;
        let _ = std::fs::remove_file(journal_path(&self.dir, &old.log));
        let _ = std::fs::remove_file(self.dir.join("next"));
        let _ = std::fs::remove_file(self.dir.join("fork"));
        Ok(())
    }

    fn carry_over(&mut self, old: &Replica<Journal, crate::seal::Keys>, from: u64, first: &dyn PieceStore, able: &[&dyn PieceStore]) -> Result<(), Error> {
        self.replica.take_over(old);
        // a forked log is closed at what the boxes hold of it
        for _ in 0..64 {
            self.read_chain(first)?;
            if self.chain.access.cut(&old.log).is_some() || !self.chain.signers.contains_key(&old.log) {
                break;
            }
            for b in able {
                self.pull(*b)?;
            }
            let head = self.replica.applied().get(&old.log).copied().unwrap_or_default();
            self.append(first, crate::chain::Change::SetAside { log: old.log, count: head.count, last: head.last })?;
        }
        self.admit(first)?;
        for b in able {
            self.pull(*b)?;
        }
        // what it holds that counts is not lost with its log
        for (log, n, sealed) in old.batches() {
            if n < self.chain.access.upto(&log) && !(log == old.log && n >= from) {
                first.put(&self.keys.batch_name(&log, n), sealed).or_else(|e| match first.exists(&self.keys.batch_name(&log, n)) {
                    Ok(true) => Ok(()),
                    _ => Err(e),
                })?;
                self.replica.receive(log, n, sealed);
            }
        }
        let (safe, mut unsure) = old.unsent(from, &self.replica);
        let mut again = Vec::new();
        for mut op in safe {
            if op.kind == Kind::Counter {
                // what was added, under the new log's own count
                op.member = self.replica.log.to_vec();
            }
            // the last change to a cell is the change
            again.retain(|o: &Op| !(o.table == op.table && o.record == op.record && o.field == op.field && o.member == op.member));
            again.push(op);
        }
        for some in again.chunks(AT_ONCE) {
            self.write(some.to_vec(), 0)?;
        }
        unsure.retain(|o| o.kind != Kind::Counter);
        if !unsure.is_empty() {
            self.keep_unsent(&unsure)?;
        }
        Ok(())
    }
}
