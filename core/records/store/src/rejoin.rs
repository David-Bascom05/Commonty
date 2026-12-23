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
    fn read_local(&self, file: &str) -> Vec<u8> {
        let held = std::fs::read(self.dir.join(file)).unwrap_or_default();
        self.keys.open_local(&held).unwrap_or_default()
    }

    fn keep_local(&self, file: &str, plain: &[u8]) -> Result<(), Error> {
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

    pub(crate) fn keep_unsent(&self, more: &[Op]) -> Result<(), Error> {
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
        if !self.admitted() || self.limited() {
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

    /// Joins again with a new log. Nothing is switched until all of it is
    /// written: a failure leaves the old log, and the next sync begins again
    /// with the same new one.
    pub(crate) fn rejoin(&mut self, able: &[&dyn PieceStore]) -> Result<(), Error> {
        let Some(&first) = able.first() else { return Err(Error::NoBox) };
        let Some((cut, _)) = self.chain.access.cut(&self.replica.log) else { return Ok(()) };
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
        match self.carry_over(&old, cut, first, able) {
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
        Ok(())
    }

    fn carry_over(&mut self, old: &Replica<Journal, crate::seal::Keys>, cut: u64, first: &dyn PieceStore, able: &[&dyn PieceStore]) -> Result<(), Error> {
        self.replica.take_over(old);
        self.admit(first)?;
        for b in able {
            self.pull(*b)?;
        }
        // what it holds that counts is not lost with its log
        for (log, n, sealed) in old.batches() {
            if n < self.chain.access.upto(&log) {
                first.put(&self.keys.batch_name(&log, n), sealed).or_else(|e| match first.exists(&self.keys.batch_name(&log, n)) {
                    Ok(true) => Ok(()),
                    _ => Err(e),
                })?;
                self.replica.receive(log, n, sealed);
            }
        }
        let (safe, mut unsure) = old.unsent(cut, &self.replica);
        let mut again = Vec::new();
        for mut op in safe {
            if op.kind == Kind::Counter {
                // the old log's total, less what of it still counts
                let total = |b: &[u8]| b.try_into().map_or(0, u64::from_le_bytes);
                let key = self.replica.cells().record(&op.table, &op.record).find(|(k, _)| *k.field == *op.field && k.member == op.member);
                let counted = key.and_then(|(k, _)| self.replica.cells().shown(k)).map_or(0, |v| total(&v.bytes));
                let more = total(op.value.as_deref().unwrap_or_default()).saturating_sub(counted);
                op.member = self.replica.log.to_vec();
                op.value = Some(more.to_le_bytes().to_vec());
            }
            // the last change to a cell is the change
            again.retain(|o: &Op| !(o.table == op.table && o.record == op.record && o.field == op.field && o.member == op.member));
            again.push(op);
        }
        // what a limit set meanwhile forbids is kept for the person
        if let Some(limits) = self.replica.access().limits(&self.replica.log).cloned() {
            let (may, may_not): (Vec<Op>, Vec<Op>) = again.into_iter().partition(|o| limits.table(&o.table));
            again = may;
            unsure.extend(may_not);
        }
        for some in again.chunks(AT_ONCE) {
            match self.write(some.to_vec(), 0) {
                Err(Error::Refused(commonty_records::Refused::NotAllowed)) => unsure.extend_from_slice(some),
                written => written?,
            }
        }
        unsure.retain(|o| o.kind != Kind::Counter);
        if !unsure.is_empty() {
            self.keep_unsent(&unsure)?;
        }
        Ok(())
    }
}
