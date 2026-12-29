//! A writer that stays away, and its return (docs/design/records.md,
//! Checkpoints and clean-up). After 180 days in which a device has itself seen
//! nothing new from a writer, it removes that writer's log at what it holds.
//! The writer, still a device of the account, joins again with a new log:
//! what it had not sent is written again where nobody changed it since, and
//! the rest is kept for the person to choose.
use crate::files::{check, journals, log_of, State, LINKED};
use crate::journal::Journal;
use crate::syncing::Syncing;
use commonty_records::Disk;
use crate::store::There;
use crate::store::{get, number, names, journal_path, lock, own, Accepts, Error, Store};
use crate::seal::Keys;
use commonty_records::replica::{clean, Cleaned};
use std::fs::File;
use commonty_records::codec::{Reader, Writer};
use commonty_records::{rules, Kind, LogId, Op, Replica, Seal};
use crate::chain::Chain;
use crate::files::sure;
use commonty_storage::boxes::{atomic_write, PieceStore};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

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

/// When a count asked about was written, and what its log had counted then
#[derive(Clone, Debug)]
struct Count {
    time: u64,
    total: u64,
}

/// What a journal that would not open gave up
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recovered {
    /// the journal as it was, kept under this name in the store's folder
    pub aside: Option<PathBuf>,
    /// the stretches of it nothing could be read from, as (from, length)
    pub unreadable: Vec<(usize, usize)>,
    /// files of the folder that were not there
    pub missing: Vec<&'static str>,
    /// batches that were whole and still did not open, as (log, number)
    pub unopened: Vec<(LogId, u64)>,
    /// the settled checkpoint could not be read: it comes back from a box
    pub settled_lost: bool,
}

/// Puts something in each place a file was not, so that the store can be read
/// with what there is, and says which they were
fn mend(dir: &Path, keys: &Keys) -> Result<Vec<&'static str>, Error> {
    let mut missing = Vec::new();
    loop {
        // one that does not open is set aside whole, and then it is missing
        whole_or_aside(dir, keys)?;
        let what = match check(dir, keys) {
            Ok(Some(_)) => return Ok(missing),
            Ok(None) => return Err(Error::Missing("log")),
            Err(Error::Missing(what)) => what,
            Err(e) => return Err(e),
        };
        if missing.contains(&what) {
            return Err(Error::Missing(what));
        }
        missing.push(what);
        match what {
            "log" => {
                let log = match journals(dir)?.last() {
                    Some(longest) => longest.1,
                    None => commonty_storage::crypto::random_bytes::<16>().map_err(|_| Error::Keys)?,
                };
                sure(dir, atomic_write(dir, "log", &log, None))?;
            }
            "state" => State::load(dir, keys)?.save()?,
            "journal" => {
                let log = log_of(dir)?.ok_or(Error::Missing("log"))?;
                Journal::new(journal_path(dir, &log))?;
            }
            // the links come back from a box
            _ => State::load(dir, keys)?.put(LINKED, &[])?,
        }
    }
}

/// Sets aside `state` and `access` where they are damaged, each under a name of
/// its own. Nothing is touched for want of a key ([`Error::Keys`]) or where a
/// newer app wrote what this one does not know ([`Error::Chain`])
fn whole_or_aside(dir: &Path, keys: &Keys) -> Result<(), Error> {
    for file in ["state", "access"] {
        let Some(held) = commonty_storage::kept::read(&dir.join(file))? else { continue };
        let mut again = Vec::new();
        let whole = match file {
            "state" => match keys.open_damaged(&held)? {
                Some(plain) => {
                    again = keys.seal_local(&plain);
                    true
                }
                None => false,
            },
            _ => {
                let (mut r, mut chain, mut w) = (Reader(&held), Chain::default(), Writer::default());
                loop {
                    if r.done() {
                        again = w.0;
                        break true;
                    }
                    let Some(sealed) = r.bytes() else { break false };
                    let Some(plain) = keys.open_damaged(sealed)? else { break false };
                    if !chain.take(&plain) {
                        return Err(Error::Chain);
                    }
                    w.bytes(&keys.seal_local(&plain));
                }
            }
        };
        if whole && (file == "state" && keys.open_local(&held).is_some() || file == "access" && crate::store::read_links(dir, keys).is_ok()) {
            continue;
        }
        let name = (1..).map(|i| format!("damaged-{i}-{file}")).find(|n| !dir.join(n).exists()).ok_or(Error::Keys)?;
        atomic_write(dir, &name, &held, None)?;
        match whole {
            // only the number of the key was damaged
            true => sure(dir, atomic_write(dir, file, &again, None))?,
            false => std::fs::remove_file(dir.join(file))?,
        };
    }
    Ok(())
}

/// The part of a counter that holds what an old log had counted as `was` from
/// its batch `from` on, made again by `new`: under a name only `new` may write.
/// One made again before keeps the rest of its name, so that it can be told
/// wherever it went, through logs too that no box ever heard of
fn part(was: &[u8], new: &LogId, from: u64) -> Vec<u8> {
    let told = commonty_records::hash(&[&b"made again"[..], &from.to_le_bytes(), was].concat());
    let origin = was.get(new.len()..).filter(|rest| rest.len() == 16).unwrap_or(&told[..16]);
    [&new[..], origin].concat()
}

/// What a counter's cell stands at
fn standing(values: &[commonty_records::state::Value]) -> u64 {
    values.last().and_then(|v| v.bytes.as_slice().try_into().ok()).map_or(0, u64::from_le_bytes)
}

/// What this device last saw of each writer, and since when by its own clock
type Heard = BTreeMap<LogId, (u64, u64)>;

/// The last change to each cell: an amount is all that was added until then, so
/// that asked with an earlier one it would count twice
fn latest(ops: Vec<Op>) -> Vec<Op> {
    let mut last: Vec<Op> = Vec::new();
    for op in ops {
        last.retain(|o| !(o.table == op.table && o.record == op.record && o.field == op.field && o.member == op.member));
        last.push(op);
    }
    last
}

/// What tells a batch of a log from any other under its number
fn tag(n: u64, sealed: &[u8]) -> (u64, [u8; 16]) {
    let mut tag = [0; 16];
    tag.copy_from_slice(&commonty_records::hash(sealed)[..16]);
    (n, tag)
}

fn same_cell(a: &Op, b: &Op) -> bool {
    a.kind == b.kind && a.table == b.table && a.record == b.record && a.field == b.field && a.member == b.member
}

fn amount(o: &Op) -> u64 {
    o.value.as_deref().and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes)
}

impl Store {
    /// The way back into a store that refuses to open because of its journal.
    /// The journal is set aside under a name of its own, every entry that
    /// proves itself is kept, and the device goes on with a new log, its
    /// unsent changes made again in it. Nothing is thrown away for want of a
    /// key: that is [`Error::Keys`], and nothing is touched.
    pub fn recover(dir: &Path, keys: Keys, accepts: Accepts) -> Result<(Store, Recovered), Error> {
        let lock = lock(dir)?;
        Store::recover_locked(dir, keys, accepts, lock)
    }

    pub(crate) fn recover_locked(dir: &Path, keys: Keys, accepts: Accepts, lock: File) -> Result<(Store, Recovered), Error> {
        let missing = mend(dir, &keys)?;
        let log = log_of(dir)?.ok_or(Error::Missing("log"))?;
        let path = journal_path(dir, &log);
        let journal = commonty_storage::kept::read(&path)?.unwrap_or_default();
        Store::expect_writers(dir, &keys, log)?;
        let Cleaned { journal: whole, passed, unopened, base_unopened, no_base } = clean(&journal, &keys, &Journal::new(path.clone())?.pages());
        // whole bytes that do not open, sealed under a key not held: the key is
        // what is missing
        let keyless = |sealed: &[u8], name: &str| crate::envelope::read(name, sealed).is_some_and(|e| !keys.has(e.generation));
        let local_keyless = |sealed: &[u8]| sealed.get(..8).is_some_and(|g| !keys.has(u64::from_le_bytes(g.try_into().unwrap_or_default())));
        if unopened.iter().any(|(l, n, sealed)| keyless(sealed, &keys.batch_name(l, *n))) || base_unopened.as_deref().is_some_and(local_keyless) {
            return Err(Error::Keys);
        }
        let damaged = !unopened.is_empty() || base_unopened.is_some() || commonty_records::disk::entries(&journal).damaged;
        // a journal that was not there leaves a log to close, as a damaged one does
        if !damaged && !missing.contains(&"journal") {
            return Ok((Store::open_locked(dir, keys, accepts, lock)?, Recovered { missing, ..Recovered::default() }));
        }
        // the copy first: whatever stops this, the journal as it was is there
        let name = (1..).map(|i| format!("damaged-{i}-{}", commonty_storage::stripe::hex(&log))).find(|n| !dir.join(n).exists()).ok_or(Error::Keys)?;
        atomic_write(dir, &name, &journal, None)?;
        // noted before the journal is replaced: whatever stops this, the next
        // open goes on from here
        let mut note = log.to_vec();
        note.push(u8::from(!no_base));
        State::load(dir, &keys)?.put("recovering", &note)?;
        sure(dir, atomic_write(dir, path.file_name().and_then(|n| n.to_str()).ok_or(Error::Keys)?, &whole, None))?;
        let store = Store::open_locked(dir, keys, accepts, lock)?;
        let report = Recovered {
            aside: Some(dir.join(name)),
            missing,
            unreadable: passed,
            unopened: unopened.iter().map(|x| (x.0, x.1)).collect(),
            settled_lost: no_base && base_unopened.is_some(),
        };
        Ok((store, report))
    }

    /// Finishes a recovery that replaced the journal
    pub(crate) fn finish_recovery(&mut self) -> Result<(), Error> {
        let note = self.read_local("recovering");
        match note.split_last() {
            Some((counted, log)) if log == self.replica.log => self.move_on(*counted != 0, false, There::default())?,
            Some(_) => {}
            None => return Ok(()),
        }
        self.keep_local("recovering", &[])
    }

    /// Goes on with a new log without a box: what was on one stays in the old
    /// log, closed at the next sync; what was not is made again here
    /// `closing`: whether the first box answers, so the old log is closed in
    /// this sync; else what never reached a box is made again too
    pub(crate) fn move_on(&mut self, counted: bool, closing: bool, there: There) -> Result<(), Error> {
        let cut = self.chain.access.cut(&self.replica.log).map(|c| c.0);
        let mut ends = [cut, self.fork()].into_iter().flatten().min();
        if let (Some(noted), Some(_)) = (&mut ends, self.fork()) {
            let mut at = *noted;
            // noted lower than it need be where all that was known is that it
            // parted: what a box holds the same is not made again. Not so what can
            // never count, wherever it is
            let shut = self.replica.own_shut_out().unwrap_or(u64::MAX);
            let log = self.replica.log;
            let on_box = |n: u64| there.batches.iter().filter(move |x| x.0 == log && x.1 == n);
            let same = |n: u64| self.replica.batches().any(|(l, m, mine)| l == log && m == n && on_box(n).any(|x| x.2 == mine));
            while at < shut.min(cut.unwrap_or(u64::MAX)) && same(at) && on_box(at).all(|x| self.replica.wrote(&log, at, &x.2)) {
                at += 1;
            }
            // closed at a batch written here: all up to that counts, whatever
            // another self of this folder left on a box under these numbers
            if let Some((end, _)) = self.chain.access.cut(&log).filter(|(end, last)| self.replica.own_ends_at(*end, last)) {
                at = at.max(end.min(shut));
            }
            // another stands right there: nothing of it was counted unseen
            let there_too = on_box(at).any(|x| !self.replica.wrote(&log, at, &x.2));
            // else what counts under these numbers may be others that no box
            // holds any more: that this one's are there tells nothing then
            let others = self.chain.access.cut(&log).is_some_and(|(count, last)| self.replica.own_ends_otherwise(count, &last, self.sent()))
                || there.heads.iter().any(|head| self.replica.own_differs(head, self.sent()).is_some());
            // nor does it where a checkpoint counted another before that: what is
            // on the box beside is what an earlier self left there
            let gone = there.heads.iter().any(|head| self.replica.own_differs(head, self.sent()).is_some_and(|count| count <= at));
            let there_too = there_too && !gone;
            if there_too {
                self.keep_local("uncounted", &[])?;
            }
            if there_too || !others {
                *noted = at;
            }
            self.keep_fork(*noted)?;
        }
        // what may have reached a box goes on under the old log and is sent
        // from there; if that is closed below it, it is made again then
        let left = match closing {
            true => rules::Left { from: ends.unwrap_or(0), sure: true },
            false => rules::leave(rules::Leaving { ends: ends.unwrap_or(u64::MAX), sent: self.sent().max(self.replica.came_back()), tried: self.tried(), whole: self.replica.own_whole_to() }),
        };
        self.note_fork(left.from)?;
        self.close_later(&self.replica.log, left.from)?;
        self.switch(counted && left.sure, there)
    }

    /// After a sync that broke off: it may have read that what was written here
    /// can never count under its log, and not come to begin a new one. Nothing
    /// would be shown of that, and nothing more could be written until a sync
    /// goes through. A new log needs no box
    pub(crate) fn go_on_alone(&mut self) -> Result<(), Error> {
        let log = self.replica.log;
        let Some(counts) = self.replica.own_shut_out().filter(|n| self.replica.batches().any(|x| x.0 == log && x.1 >= *n)) else { return Ok(()) };
        if !self.listed() || !self.chain.signers.contains_key(&log) || self.chain.access.cut(&log).is_some() {
            return Ok(());
        }
        self.note_fork(counts)?;
        // what never counts is left from there on, wherever it is. Not all was
        // read: a box may hold the same count under what does
        self.move_on(false, true, There { ahead: true, ..There::default() })
    }

    /// Makes again what was taken to count under an own earlier log that is not
    /// closed yet, once it is known that it never can: closing takes the first
    /// box, and until that answers nothing of it would show
    pub(crate) fn make_again_shut_out(&mut self) -> Result<(), Error> {
        for entry in self.read_local("close").chunks_exact(24) {
            let (Ok(log), Ok(sent)) = (LogId::try_from(&entry[..16]), entry[16..].try_into().map(u64::from_le_bytes)) else { continue };
            let path = journal_path(&self.dir, &log);
            // or closed below that just now, and the sync broke off
            let ends = [self.replica.never_from(&log), self.chain.access.cut(&log).map(|c| c.0)];
            let Some(end) = ends.into_iter().flatten().min().filter(|end| *end < sent && log != self.replica.log && path.exists()) else { continue };
            self.keys.expect(&self.chain, &[self.replica.log, log]);
            let old = Replica::open(log, Journal::new(path)?, self.keys.clone(), own(&self.chain, log));
            self.keys.expect(&self.chain, &[self.replica.log]);
            let mut old = old?;
            old.drop_own_from(sent);
            let own: Vec<(u64, [u8; 16])> = old.batches().filter(|(l, n, sealed)| *l == log && *n >= end && old.wrote(l, *n, sealed)).map(|(_, n, sealed)| tag(n, sealed)).collect();
            let whole = (end..sent).all(|n| own.iter().any(|x| x.0 == n));
            self.remake(&old, end, whole && !self.ahead, true)?;
            self.note_made(log, own.into_iter())?;
            self.taken_to_count(&log, end)?;
        }
        Ok(())
    }

    /// Notes for a log to close how many of its batches were taken to count
    fn taken_to_count(&self, log: &LogId, taken: u64) -> Result<(), Error> {
        let mut close = self.read_local("close");
        match close.chunks_exact_mut(24).find(|c| c.starts_with(log)) {
            Some(entry) if entry[16..] != taken.to_le_bytes() => entry[16..].copy_from_slice(&taken.to_le_bytes()),
            _ => return Ok(()),
        }
        self.keep_local("close", &close)
    }

    /// Notes an own log to close; its first `sent` batches were taken to
    /// count when its unsent changes were made again
    fn close_later(&self, log: &LogId, sent: u64) -> Result<(), Error> {
        let mut close = self.read_local("close");
        if !close.chunks_exact(24).any(|c| c.starts_with(log)) {
            close.extend_from_slice(log);
            close.extend_from_slice(&sent.to_le_bytes());
        }
        self.keep_local("close", &close)
    }



    /// The number this device's writes go on past
    pub(crate) fn after(&self) -> u64 {
        self.read_local("after").try_into().map_or(0, u64::from_le_bytes).max(self.read_local("top").try_into().map_or(0, u64::from_le_bytes))
    }

    pub(crate) fn read_local(&self, name: &str) -> Vec<u8> {
        self.state.get(name)
    }

    pub(crate) fn keep_local(&self, name: &str, value: &[u8]) -> Result<(), Error> {
        self.state.put(name, value)
    }

    /// Puts to the person, once, what this device wrote that no longer counts
    /// and that it may not write again
    pub(crate) fn tell_uncounted(&mut self) -> Result<(), Error> {
        let log = self.replica.log;
        let Some((cut, _)) = self.chain.access.cut(&log) else { return Ok(()) };
        if self.read_local("told") == log {
            return Ok(());
        }
        // where two stand under a number, from there on, and by what is in those
        // that count: some may have been sent, joined into fewer, before this
        // folder was put back from a copy
        let twice = self.replica.batches().filter(|x| x.0 == log && x.1 < cut).find(|x| self.replica.batches().any(|y| y.0 == log && y.1 == x.1 && y.2 != x.2)).map(|x| x.1);
        let (safe, mut unsure) = self.replica.unsent(twice.unwrap_or(cut), &self.replica).ok_or(Error::Keys)?;
        unsure.extend(safe);
        if !unsure.is_empty() {
            // apart from the rest: were it let in again, it makes them again itself
            self.keep_asked("asked", &self.replica, &unsure)?;
        }
        self.keep_local("told", &self.replica.log)
    }

    /// The changes waiting for the person, after this device came back
    pub fn unsent(&self) -> Vec<Unsent> {
        ["unsent", "asked"].iter().flat_map(|name| self.questions(name)).map(|q| q.0).collect()
    }

    fn questions(&self, name: &str) -> Vec<(Unsent, Count)> {
        let plain = self.read_local(name);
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
            Some((Unsent { table, record, field, member, value }, Count { time: r.varint()?, total: r.varint()? }))
        })
        .collect()
    }

    /// The person has chosen: nothing is waiting any more
    pub fn dismiss_unsent(&mut self) -> Result<(), Error> {
        self.keep_local("asked", &[])?;
        self.keep_local("unsent", &[])
    }

    /// `old`: the log they were written in
    fn keep_asked(&self, name: &str, old: &Replica<Journal, crate::seal::Keys>, more: &[Op]) -> Result<(), Error> {
        let written = if more.iter().any(|o| o.kind == Kind::Counter) { old.own_from(0) } else { Vec::new() };
        let new = more.iter().map(|op| {
            let total = written.iter().rev().find(|o| o.time == op.time && same_cell(o, op)).map_or(0, amount);
            (Unsent { table: op.table.clone(), record: op.record, field: op.field.clone(), member: op.member.clone(), value: op.value.clone() }, Count { time: op.time, total })
        });
        let all: Vec<_> = self.questions(name).into_iter().chain(new).collect();
        self.keep_questions(name, &all)
    }

    fn keep_questions(&self, name: &str, all: &[(Unsent, Count)]) -> Result<(), Error> {
        let mut w = Writer::default();
        for (op, count) in all {
            w.bytes(op.table.as_bytes());
            w.raw(&op.record);
            w.bytes(op.field.as_bytes());
            w.bytes(&op.member);
            w.u8(u8::from(op.value.is_some()));
            if let Some(v) = &op.value {
                w.bytes(v);
            }
            w.varint(count.time);
            w.varint(count.total);
        }
        self.keep_local(name, &w.0)
    }

    /// Takes back the questions that what is here by now answers: the value
    /// shows, or the count is in the log it was written in, or another self of
    /// this folder made it again
    pub(crate) fn answered(&self) -> Result<(), Error> {
        let me = self.keys.device.public();
        // the logs this folder wrote in: what they hold was here as it was asked
        let mine = self.read_local("mine");
        let mine: Vec<LogId> = mine.chunks_exact(16).filter_map(|l| l.try_into().ok()).chain([self.replica.log]).collect();
        let others: Vec<&LogId> = self.chain.signers.iter().filter(|(log, s)| **s == me && !mine.contains(log)).map(|x| x.0).collect();
        for name in ["unsent", "asked"] {
            let asked = self.questions(name);
            let open = |(q, count): &(Unsent, Count)| {
                let cells = self.replica.cells();
                if cells.is_deleted(&q.table, &q.record) {
                    return true;
                }
                !cells.record(&q.table, &q.record).iter().filter(|(key, _)| *key.field == *q.field).any(|(key, values)| {
                    let Some(there) = values.last() else { return false };
                    if key.kind != Kind::Counter {
                        return key.member == q.member && Some(&there.bytes) == q.value.as_ref();
                    }
                    let number = |b: &[u8]| b.try_into().map_or(0, u64::from_le_bytes);
                    let (is, added) = (number(&there.bytes), number(q.value.as_deref().unwrap_or_default()));
                    if key.member == q.member {
                        return there.time == count.time && is == count.total && count.total > 0;
                    }
                    // from which batch on it was made again there is not told
                    let to = self.signed_to.get(q.member.as_slice()).copied().unwrap_or(0);
                    there.time >= count.time && is >= added && others.iter().any(|log| key.member.starts_with(*log) && (0..=to).any(|n| part(&q.member, log, n) == key.member))
                })
            };
            let left: Vec<_> = asked.iter().filter(|q| open(q)).cloned().collect();
            if left.len() < asked.len() {
                self.keep_questions(name, &left)?;
            }
        }
        Ok(())
    }


    /// Whether this device's log was set aside while the device may still
    /// write
    pub(crate) fn set_aside_here(&self) -> bool {
        self.chain.aside.contains(&self.replica.log)
    }

    pub(crate) fn set_aside_itself(&self) -> bool {
        self.set_aside_here() && (self.accepts)(&self.keys.device.public()) == crate::store::Standing::Now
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
        self.keep_fork(self.fork().map_or(from, |f| f.min(from)))
    }

    fn keep_fork(&self, from: u64) -> Result<(), Error> {
        let mut w = Writer::default();
        w.raw(&self.replica.log);
        w.varint(from);
        self.keep_local("fork", &w.0)
    }




    /// What another log of this device's own made again of these counts of
    /// `old`: a later self of this folder wrote it, before the folder was put
    /// back from a copy. By the count's place, its time and amount there
    fn counted_again(&self, old: &Replica<Journal, crate::seal::Keys>, counts: &[Op]) -> Vec<Option<(u64, Vec<u8>)>> {
        let me = self.keys.device.public();
        let mine: Vec<&LogId> = self.chain.signers.iter().filter(|(log, s)| **s == me && **log != old.log && **log != self.replica.log).map(|x| x.0).collect();
        let applied = |log: &LogId| self.replica.applied().get(log).map_or(0, |h| h.count);
        let lacking = mine.iter().any(|log| self.replica.batches().any(|(l, n, _)| l == **log && n >= applied(log) && n < self.chain.access.upto(log)));
        // from which batch on it was made again there is not told: any
        let mut names: BTreeMap<&[u8], std::collections::BTreeSet<Vec<u8>>> = BTreeMap::new();
        counts
            .iter()
            .map(|op| {
                if mine.is_empty() || op.kind != Kind::Counter {
                    return None;
                }
                let named = names.entry(&op.member).or_insert_with(|| mine.iter().flat_map(|log| (0..=old.own_whole_to()).map(|n| part(&op.member, log, n))).collect());
                let there = self.replica.cells().record(&op.table, &op.record);
                let told = there.iter().filter(|(key, _)| key.kind == Kind::Counter && *key.field == *op.field && named.contains(&key.member)).find_map(|(_, v)| v.last().map(|v| (v.time, v.bytes.clone())));
                // or the first of all counts by now, in the log it was written in
                let first = || mine.iter().filter(|_| op.member.len() == 32).find_map(|log| {
                    let from = (0..applied(log)).find(|n| part(&log[..], &old.log, *n)[16..] == op.member[16..])?;
                    let v = there.iter().find(|(key, _)| key.kind == Kind::Counter && *key.field == *op.field && key.member == log[..])?.1.last()?;
                    match v.time.cmp(&op.time) {
                        std::cmp::Ordering::Equal => Some((op.time, op.value.clone()?)),
                        // it holds what was counted before that too
                        std::cmp::Ordering::Less if from > 0 => None,
                        _ => Some((v.time, v.bytes.clone())),
                    }
                });
                let told = told.or_else(first);
                // or it may be in what of such a log is not here, or not readable
                told.or_else(|| lacking.then(|| (0, Vec::new())))
            })
            .collect()
    }

    /// Makes again what `old` held from its batch `from` on: written where
    /// nothing changed it meanwhile, else left for the person. `over`: of a log
    /// this one was moved on from before, which had part of it made again then
    fn remake(&mut self, old: &Replica<Journal, crate::seal::Keys>, from: u64, counted: bool, over: bool) -> Result<(), Error> {
        let (safe, mut unsure) = old.unsent(from, &self.replica).ok_or(Error::Keys)?;
        // the last count of each is all of it
        let last: Vec<Op> = latest(safe.iter().filter(|o| o.kind == Kind::Counter).cloned().collect());
        let again = self.counted_again(old, &last);
        let mut safe: Vec<Op> = safe.into_iter().filter(|o| o.kind != Kind::Counter).collect();
        for (op, there) in last.into_iter().zip(again) {
            match there {
                Some((time, bytes)) if time == op.time && Some(&bytes) == op.value.as_ref() => {}
                // how much of the one is in the other, only the person knows
                Some(_) if !over => unsure.push(op),
                _ => safe.push(op),
            }
        }
        self.make_again(old, safe, unsure, from, counted)
    }

    /// Makes again what another self of this folder wrote in `old`, from its
    /// batch `from` on, and that counts for nobody. That one may be gone, where
    /// the folder was put back from a copy, so it is not left to it. Were it
    /// still there, it would make the same again: that harms nothing, but a count
    /// would add up twice. So the person is asked about those, until the count is
    /// seen to be there ([`Store::answered`])
    fn remake_other(&mut self, old: &Replica<Journal, crate::seal::Keys>, theirs: &[(u64, Vec<u8>)], from: u64) -> Result<(), Error> {
        let log = old.log;
        let mut other = self.laid_out(log)?;
        other.take_over(old);
        let apart = theirs.iter().map(|x| x.0).min().unwrap_or(u64::MAX);
        let before = old.batches().filter(|(l, n, sealed)| *l == log && *n < apart && old.wrote(l, *n, sealed)).map(|(_, n, sealed)| (n, sealed.to_vec()));
        for (n, sealed) in before.chain(theirs.iter().cloned()) {
            other.take_back(n, &sealed);
        }
        let mine = old.own_from(0);
        // what was written here too is made again already, or asked about: but
        // not what then still counted in the other's batches, which now do not
        let logs = self.read_local("mine");
        let since: Vec<LogId> = logs.chunks_exact(16).filter_map(|l| l.try_into().ok()).skip_while(|l| *l != log).filter(|l| *l != log).chain([self.replica.log]).collect();
        let made: Option<Vec<Op>> = since.iter().map(|l| self.replica.held_of(l)).collect::<Option<Vec<_>>>().map(|v| v.concat());
        let asked = self.questions("unsent");
        let again = |o: &Op| {
            let there = |m: &Op| m.time == o.time && m.table == o.table && m.record == o.record && m.field == o.field && m.kind == o.kind && (o.kind == Kind::Counter || m.member == o.member && m.value == o.value);
            let waits = |q: &Unsent| q.table == o.table && q.record == o.record && q.field == o.field && q.member == o.member && (o.kind == Kind::Counter || q.value == o.value);
            made.as_ref().is_none_or(|made| made.iter().any(there)) || asked.iter().any(|(q, _)| waits(q))
        };
        let twin = |o: &Op| mine.iter().any(|m| m.time == o.time && m.value == o.value && same_cell(m, o)) && again(o);
        let written = other.own_from(0);
        let (safe, unsure) = other.unsent(from, &self.replica).ok_or(Error::Keys)?;
        let (counts, safe): (Vec<Op>, Vec<Op>) = safe.into_iter().partition(|o| o.kind == Kind::Counter);
        let (more, unsure): (Vec<Op>, Vec<Op>) = unsure.into_iter().partition(|o| o.kind == Kind::Counter);
        let safe: Vec<Op> = safe.into_iter().filter(|o| !twin(o)).collect();
        let mut unsure: Vec<Op> = unsure.into_iter().filter(|o| !twin(o)).collect();
        for mut op in latest(counts.into_iter().chain(more).collect()) {
            // both went on from the same: what was written here too is no question
            let of_it = |o: &&Op| same_cell(o, &op);
            let total = written.iter().rev().find(|o| of_it(o) && o.time == op.time).map_or(0, amount);
            let both = written.iter().rev().filter(of_it).find(|o| twin(o)).map(amount);
            let more = both.map_or(amount(&op), |both| total.saturating_sub(both).min(amount(&op)));
            op.value = Some(more.to_le_bytes().to_vec());
            unsure.push(op);
        }
        self.make_again(&other, safe, unsure, from, true)?;
        drop(other);
        std::fs::remove_file(self.dir.join("again"))?;
        Ok(())
    }

    /// Which batches of each earlier log of this device it made again, or asked
    /// about. Each by itself: one that only a box had may come here later
    fn made_again(&self) -> BTreeMap<LogId, BTreeSet<(u64, [u8; 16])>> {
        let held = self.read_local("shut");
        let mut r = Reader(&held);
        let mut out: BTreeMap<LogId, BTreeSet<(u64, [u8; 16])>> = BTreeMap::new();
        while let Some((log, n, tag)) = (|| Some((r.array()?, r.varint()?, r.array()?)))() {
            out.entry(log).or_default().insert((n, tag));
        }
        out
    }

    fn note_made(&self, log: LogId, batches: impl Iterator<Item = (u64, [u8; 16])>) -> Result<(), Error> {
        let mut done = self.made_again();
        let before = done.get(&log).map_or(0, BTreeSet::len);
        let of_it = done.entry(log).or_default();
        of_it.extend(batches);
        if of_it.len() == before {
            return Ok(());
        }
        let mut w = Writer::default();
        for (log, batches) in &done {
            for (n, tag) in batches {
                w.raw(log);
                w.varint(*n);
                w.raw(tag);
            }
        }
        self.keep_local("shut", &w.0)
    }

    /// What the counters of each earlier log of this device stand at, where a
    /// checkpoint about to be taken up counts more of that log, all of it made
    /// again already: it settled among devices that did not know of its end
    pub(crate) fn made_again_under(&self, head: &[u8]) -> BTreeMap<LogId, BTreeMap<commonty_records::Key, u64>> {
        let done = self.made_again();
        let mut out = BTreeMap::new();
        for (log, tags) in &done {
            let more = self.replica.counted_only_under(head, log).unwrap_or_default();
            if *log != self.replica.log && !more.is_empty() && more.iter().all(|(n, sealed)| tags.contains(&tag(*n, sealed))) {
                out.insert(*log, self.counts_of(log));
            }
        }
        out
    }

    fn counts_of(&self, log: &LogId) -> BTreeMap<commonty_records::Key, u64> {
        let mut out = BTreeMap::new();
        self.replica.cells().each(|key, values| {
            if key.kind == Kind::Counter && key.member.starts_with(log) {
                out.insert(key.clone(), standing(values));
            }
        });
        out
    }

    /// Notes by how much each stands higher now that the checkpoint is taken up
    pub(crate) fn note_twice(&mut self, before: BTreeMap<LogId, BTreeMap<commonty_records::Key, u64>>) {
        for (log, was) in before {
            let more = self.counts_of(&log).into_iter().map(|(key, now)| (now.saturating_sub(was.get(&key).copied().unwrap_or(0)), key));
            self.twice.extend(more.filter(|x| x.0 > 0).map(|(more, key)| (key, more)));
        }
    }

    /// Takes off what this log made again and a checkpoint counts by itself now.
    /// Only where it can be told which part of the counter that is, and nobody
    /// is asked about it: else it stays, as one too many is better than one lost
    pub(crate) fn take_off_twice(&mut self) -> Result<(), Error> {
        let mut ops = Vec::new();
        for (key, more) in std::mem::take(&mut self.twice) {
            if self.unsent().iter().any(|u| u.table == *key.table && u.record == key.record && u.field == *key.field) {
                continue;
            }
            let Some(upto) = key.member.first_chunk::<16>().and_then(|log| self.replica.applied().get(log)).map(|h| h.count) else { continue };
            let names: BTreeSet<Vec<u8>> = (0..=upto).map(|from| part(&key.member, &self.replica.log, from)).collect();
            let parts: Vec<(commonty_records::Key, u64, u64)> = names.into_iter().filter_map(|member| {
                let key = commonty_records::Key { member, ..key.clone() };
                let values = self.replica.cells().get(&key)?;
                Some((key, standing(&values), values.last()?.time))
            }).collect();
            if let [(key, there, time)] = parts.as_slice() {
                let left = there.saturating_sub(more).to_le_bytes().to_vec();
                ops.push(Op { table: key.table.to_string(), record: key.record, field: key.field.to_string(), member: key.member.clone(), kind: key.kind, time: *time, creates: false, value: Some(left), replaces: Vec::new(), extra: None });
            }
        }
        if !ops.is_empty() && self.admitted() {
            self.write_again(ops)?;
        }
        Ok(())
    }

    /// An empty store of `log`, to read what was written in it
    fn laid_out(&self, log: LogId) -> Result<Replica<Journal, crate::seal::Keys>, Error> {
        let path = self.dir.join("again");
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        Ok(Replica::open(log, Journal::new(path)?, self.keys.clone(), own(&self.chain, log))?)
    }

    fn make_again(&mut self, old: &Replica<Journal, crate::seal::Keys>, safe: Vec<Op>, mut unsure: Vec<Op>, from: u64, counted: bool) -> Result<(), Error> {
        let mut again = Vec::new();
        // the version of a table is no person's: the highest stands
        let version = |o: &Op| o.value.as_deref().and_then(|v| v.try_into().ok()).map_or(0, u64::from_le_bytes);
        let (versions, others): (Vec<Op>, Vec<Op>) = unsure.into_iter().partition(|o| o.table == crate::app::TABLES);
        unsure = others;
        let versions: Vec<Op> = versions.into_iter().filter(|o| self.replica.cells().record(&o.table, &o.record).iter().flat_map(|(_, v)| v.iter()).all(|v| v.bytes.as_slice().try_into().is_ok_and(|there| u64::from_le_bytes(there) < version(o)))).collect();
        // a line this device has written anew since, in whichever log, is not
        // replaced by the older one: one clock wrote both times
        let me = self.keys.device.public();
        let anew = |o: &Op| {
            let key = commonty_records::Key { table: o.table.as_str().into(), record: o.record, field: o.field.as_str().into(), member: o.member.clone(), kind: o.kind };
            o.kind == Kind::Latest && self.replica.cells().get(&key).and_then(|v| v.last().map(|v| v.time > o.time && self.chain.signers.get(&v.at.log) == Some(&me))) == Some(true)
        };
        let safe: Vec<Op> = safe.into_iter().filter(|o| !anew(o)).collect();
        // with the count before unknown, adding again could count twice: the
        // person says
        let (safe, doubtful): (Vec<Op>, Vec<Op>) = safe.into_iter().partition(|o| counted || o.kind != Kind::Counter);
        if !doubtful.is_empty() {
            self.keep_asked("unsent", old, &latest(doubtful))?;
        }
        for mut op in safe.into_iter().chain(versions) {
            // what was added stands beside the new log's own count, under a name
            // of its own: made again once more, after a stop, it is the same
            if op.kind == Kind::Counter {
                op.member = part(&op.member, &self.replica.log, from);
                // all that was added from there on, so what is there already may
                // be the more: written with what is made again only now in it
                let key = commonty_records::Key { table: op.table.as_str().into(), record: op.record, field: op.field.as_str().into(), member: op.member.clone(), kind: op.kind };
                let there = self.replica.cells().get(&key).and_then(|v| v.last()?.bytes.as_slice().try_into().ok()).map_or(0, u64::from_le_bytes);
                if there >= amount(&op) {
                    continue;
                }
            }
            // the last change to a cell is the change
            again.retain(|o: &Op| !(o.table == op.table && o.record == op.record && o.field == op.field && o.member == op.member));
            again.push(op);
        }
        for some in again.chunks(AT_ONCE) {
            self.write_again(some.to_vec())?;
        }
        // an amount of nothing needs no word
        unsure.retain(|o| o.kind != Kind::Counter || o.value.as_deref() != Some(&[0; 8]));
        if !unsure.is_empty() {
            self.keep_asked("unsent", old, &latest(unsure))?;
        }
        Ok(())
    }
}

impl Syncing<'_> {
    /// Closes an own log at what is held of it, if that is all `b` has under
    /// it: a cut any lower would take confirmed writes from everyone
    fn close(&mut self, b: &dyn PieceStore, log: LogId) -> Result<bool, Error> {
        let head = self.replica.applied().get(&log).copied().unwrap_or_default();
        let mut at: BTreeMap<u64, u32> = BTreeMap::new();
        for name in {
                let dir = self.keys.log_dir(&log);
                self.away(|| names(b, &dir))
            }? {
            // a stray file is no batch, and keeps no log open
            let Some(n) = number(&name).filter(|n| *n >= head.count) else { continue };
            if self.away(|| b.get(&name)).is_ok_and(|bytes| self.keys.signed(&log, n, &name, &bytes)) {
                *at.entry(n).or_default() += 1;
            }
        }
        // two selves of this folder may have written there: what this one wrote
        // it makes again. The other may be gone, where the folder was put back
        // from a copy, so the log ends where that one did
        if let Some(end) = self.other_self(log)? {
            return self.append(b, crate::chain::Change::SetAside { log, count: end.count, last: end.last });
        }
        // else two batches stand at the next number: neither counts, and
        // what each copy wrote from there on is its own to make again
        // nor does one that can never count, or any after it
        let ends = at.get(&head.count).is_some_and(|held| *held >= 2) || self.replica.never_from(&log).is_some_and(|n| n <= head.count);
        if head.count < at.keys().next_back().map_or(0, |n| n + 1) && !ends {
            return Ok(false);
        }
        self.append(b, crate::chain::Change::SetAside { log, count: head.count, last: head.last })
    }

    /// The end of what another self of this folder wrote in `log`, where that and
    /// what was written here part
    fn other_self(&mut self, log: LogId) -> Result<Option<commonty_records::checkpoint::Head>, Error> {
        let path = journal_path(&self.dir, &log);
        if self.replica.branch(&log, |_, _| false).is_none() || !path.exists() {
            return Ok(None);
        }
        self.keys.expect(&self.chain, &[self.replica.log, log]);
        let old = Replica::open(log, Journal::new(path)?, self.keys.clone(), own(&self.chain, log));
        self.keys.expect(&self.chain, &[self.replica.log]);
        let old = old?;
        Ok(self.replica.branch(&log, |n, sealed| old.wrote(&log, n, sealed)))
    }

    /// What a box holds of this device's own batches that the end of their log
    /// left out: those sent from here, and those sent before this folder was
    /// put back from an older copy
    fn closed_out(&mut self, b: &dyn PieceStore, log: LogId) -> Result<BTreeMap<u64, Vec<Vec<u8>>>, Error> {
        let mut out: BTreeMap<u64, Vec<Vec<u8>>> = BTreeMap::new();
        let Some((cut, _)) = self.chain.access.cut(&log) else { return Ok(out) };
        // another box may have had it: then it is here
        for (_, n, bytes) in self.replica.batches().filter(|x| x.0 == log && x.1 >= cut) {
            out.entry(n).or_default().push(bytes.to_vec());
        }
        let dir = self.keys.log_dir(&log);
        for name in self.away(|| names(b, &dir))? {
            let Some(n) = number(&name).filter(|n| *n >= cut) else { continue };
            if let Some(bytes) = self.away(|| get(b, &name))?.filter(|bytes| self.keys.signed(&log, n, &name, bytes)) {
                let there = out.entry(n).or_default();
                if !there.contains(&bytes) {
                    there.push(bytes);
                }
            }
        }
        Ok(out)
    }

    /// Closes the logs a recovery or a fork left, where it can by now
    pub(crate) fn close_left(&mut self, first: &dyn PieceStore) -> Result<(), Error> {
        let held = self.read_local("close");
        if held.is_empty() || !self.admitted() {
            return Ok(());
        }
        let mut left = Vec::new();
        for entry in held.chunks_exact(24) {
            let (Ok(log), Ok(sent)) = (LogId::try_from(&entry[..16]), entry[16..].try_into().map(u64::from_le_bytes)) else { continue };
            let path = journal_path(&self.dir, &log);
            let listed = self.chain.signers.contains_key(&log);
            if listed && self.chain.access.cut(&log).is_none() && !self.close(first, log)? {
                left.extend_from_slice(entry);
                continue;
            }
            if path.exists() {
                // the list may not name it: this device wrote it all the same
                self.keys.expect(&self.chain, &[self.replica.log, log]);
                let back = self.closed_out(first, log)?;
                self.keys.expect(&self.chain, &[self.replica.log, log]);
                let gone_over = self.go_over(log, sent, listed, back);
                self.keys.expect(&self.chain, &[self.replica.log]);
                let (over, cut) = gone_over?;
                // not known to be anywhere else: the journal stays
                if !over {
                    left.extend_from_slice(&log);
                    left.extend_from_slice(&cut.to_le_bytes());
                    continue;
                }
            }
            let _ = std::fs::remove_file(path);
        }
        self.keep_local("close", &left)
    }

    /// Makes again what a box has of this device's own earlier logs and never
    /// can count: a checkpoint settled among devices that had not heard of that
    /// log, and what it had not seen is forgotten; or it came to the box as the
    /// log was set aside, and the folder was put back from a copy made before it
    /// had that log. Once for each batch
    pub(crate) fn shut_since(&mut self) -> Result<(), Error> {
        let me = self.keys.device.public();
        let closing = self.read_local("close");
        let done = self.made_again();
        let mine: Vec<LogId> = self.chain.signers.iter().filter(|(log, s)| **s == me && **log != self.replica.log).map(|x| *x.0).collect();
        for log in mine {
            // one still open may be past counting too: another self of this folder
            // wrote it, and the folder was put back since
            let cut = self.chain.access.cut(&log).map(|c| c.0);
            let Some(from) = [self.replica.shut_out(&log), cut].into_iter().flatten().min() else { continue };
            let before = done.get(&log).cloned().unwrap_or_default();
            let made = |n: u64, sealed: &[u8]| before.contains(&tag(n, sealed));
            // one not gone over yet is made again from its journal
            // what this folder wrote where another self's counted is made again already
            let batches = self.replica.closed_batches(&log);
            if !batches.iter().any(|(n, sealed)| rules::make_again(rules::Past { counts: from, n: *n, held: true, made: made(*n, sealed) })) || closing.chunks_exact(24).any(|c| c.starts_with(&log)) {
                continue;
            }
            // no journal: only what is held here, laid out to be read as that log
            let mut old = self.laid_out(log)?;
            old.take_over(&self.replica);
            let batches: Vec<(u64, Vec<u8>)> = batches.into_iter().filter(|(n, sealed)| !made(*n, sealed)).collect();
            for (n, sealed) in &batches {
                old.take_back(*n, sealed);
            }
            // of a count, what was made again before may be in these too, unless
            // it was all written after them
            let last = batches.last().map_or(0, |x| x.0);
            let whole = cut.is_some() && old.own_whole_to() >= from && before.iter().all(|x| x.0 > last);
            self.remake(&old, from, whole, false)?;
            drop(old);
            self.note_made(log, batches.iter().filter(|x| x.0 >= from).map(|(n, sealed)| tag(*n, sealed)))?;
            std::fs::remove_file(self.dir.join("again"))?;
        }
        self.passed_over()
    }

    /// Makes again what two or more other selves of this folder wrote under the
    /// same numbers of an earlier log, but for those that count: each had
    /// reached another box, and the folder was put back from before both. One of
    /// them may be a copy still there, which makes it again itself: so of counts
    /// the person is asked
    fn passed_over(&mut self) -> Result<(), Error> {
        let me = self.keys.device.public();
        let closing = self.read_local("close");
        let mine: Vec<LogId> = self.chain.signers.iter().filter(|(log, s)| **s == me && **log != self.replica.log).map(|x| *x.0).collect();
        for log in mine.into_iter().filter(|log| !closing.chunks_exact(24).any(|c| c.starts_with(log))) {
            for line in self.replica.passed_over(&log) {
                let done = self.made_again().remove(&log).unwrap_or_default();
                let line: Vec<(u64, Vec<u8>)> = line.into_iter().filter(|(n, sealed)| !done.contains(&tag(*n, sealed))).collect();
                let Some(from) = line.first().map(|x| x.0) else { continue };
                let mut other = self.laid_out(log)?;
                other.take_over(&self.replica);
                for (n, sealed) in self.replica.closed_batches(&log).iter().filter(|x| x.0 < from).chain(&line) {
                    other.take_back(*n, sealed);
                }
                let (safe, mut unsure) = other.unsent(from, &self.replica).ok_or(Error::Keys)?;
                let (counts, safe): (Vec<Op>, Vec<Op>) = safe.into_iter().partition(|o| o.kind == Kind::Counter);
                unsure.extend(latest(counts));
                self.make_again(&other, safe, unsure, from, true)?;
                drop(other);
                self.note_made(log, line.iter().map(|(n, sealed)| tag(*n, sealed)))?;
                std::fs::remove_file(self.dir.join("again"))?;
            }
        }
        Ok(())
    }

    /// Makes again what only a box has of this device's own earlier logs, under
    /// numbers the settled checkpoint covers and by another batch: this folder
    /// was put back from a copy, sent it without knowing, and was put back once
    /// more. Counts are asked about, as in [`Syncing::passed_over`]
    pub(crate) fn left_on(&mut self, b: &dyn PieceStore) -> Result<(), Error> {
        let me = self.keys.device.public();
        let closing = self.read_local("close");
        let mine: Vec<LogId> = self.chain.signers.iter().filter(|(log, s)| **s == me && **log != self.replica.log && self.chain.access.cut(log).is_some()).map(|x| *x.0).collect();
        for log in mine.into_iter().filter(|log| !closing.chunks_exact(24).any(|c| c.starts_with(log))) {
            let done = self.made_again().remove(&log).unwrap_or_default();
            let mut left = Vec::new();
            for name in self.under_settled(b, &log)?.1 {
                let Some(n) = number(&name) else { continue };
                // told by its name, without reading it again
                let said = |sealed: &[u8; 16]| name.ends_with(&commonty_storage::stripe::hex(&sealed[..8]));
                if done.iter().any(|(at, tag)| *at == n && said(tag)) {
                    continue;
                }
                if let Some(bytes) = self.away(|| get(b, &name))? {
                    left.push((n, bytes));
                }
            }
            // each by itself: which of them followed which is of no matter for
            // what they changed, and the last change to a cell comes last
            for (n, sealed) in left {
                let mut other = self.laid_out(log)?;
                other.take_back(n, &sealed);
                let (safe, mut unsure) = other.unsent(n, &self.replica).ok_or(Error::Keys)?;
                let (counts, safe): (Vec<Op>, Vec<Op>) = safe.into_iter().partition(|o| o.kind == Kind::Counter);
                unsure.extend(latest(counts));
                self.make_again(&other, safe, unsure, n, true)?;
                drop(other);
                self.note_made(log, [tag(n, &sealed)].into_iter())?;
                std::fs::remove_file(self.dir.join("again"))?;
            }
        }
        Ok(())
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
            // what this app cannot read was still written: by a newer app, or
            // under keys that are yet to come
            let signed = self.signed_to.get(log).copied().unwrap_or(0).max(before.get(log).map_or(0, |b| b.0));
            let count = self.replica.applied().get(log).map_or(0, |h| h.count).max(signed);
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
        // one that knows of a settled state it has no keys for yet cannot tell
        // where a log ends: closed at what is here, what the others settled past
        // that would be shut out, and they would never come together again
        if self.ahead {
            return Ok(());
        }
        for log in silent {
            let head = self.replica.applied().get(&log).copied().unwrap_or_default();
            // another change first: the next sync tries again
            self.append(first, crate::chain::Change::SetAside { log, count: head.count, last: head.last })?;
        }
        Ok(())
    }
}

impl Store {
    /// To a new log, with no box asked; `counted`: whether what this log had
    /// counted before can still be told. Nothing is switched until all of it is
    /// written: a failure leaves the old log, and the next sync begins again
    /// with the same new one.
    fn switch(&mut self, counted: bool, there: There) -> Result<(), Error> {
        let cut = self.chain.access.cut(&self.replica.log).map(|c| c.0);
        // what counts of this log as this device holds it
        let Some(from) = [cut, self.fork()].into_iter().flatten().min() else { return Ok(()) };
        let log: LogId = match self.read_local("next").try_into() {
            // never the log in use: its journal is removed below
            Ok(log) if log != self.replica.log => log,
            _ => {
                let log = match &mut self.logs {
                    Some(next) => next(),
                    None => commonty_storage::crypto::random_bytes::<16>().map_err(|_| Error::Keys)?,
                };
                self.keep_local("next", &log)?;
                log
            }
        };
        self.keys.expect(&self.chain, &[self.replica.log, log]);
        let path = journal_path(&self.dir, &log);
        let _ = std::fs::remove_file(&path);
        let fresh = Replica::open(log, Journal::new(path)?, self.keys.clone(), own(&self.chain, log))?;
        let old = std::mem::replace(&mut self.replica, fresh);
        let taken = match self.carry_over(&old, from, there, counted && self.read_local("uncounted").is_empty()) {
            Ok(taken) => taken,
            Err(e) => {
                self.replica = old;
                self.keys.expect(&self.chain, &[self.replica.log]);
                return Err(e);
            }
        };
        // so much was not made again, as it counts where a box has it: if the
        // log is closed below that, it is made again then
        self.taken_to_count(&old.log, taken)?;
        self.note_made(old.log, old.batches().filter(|(l, n, sealed)| *l == old.log && *n >= taken && old.wrote(l, *n, sealed)).map(|(_, n, sealed)| tag(n, sealed)))?;
        self.keep_local("mine", &[self.read_local("mine"), old.log.to_vec()].concat())?;
        sure(&self.dir, atomic_write(&self.dir, "log", &log, None))?;
        // whether all that was sent counts is not known yet: the journal stays
        // until the log's close is read
        if !self.chain.signers.contains_key(&old.log) && self.all_over(&old, from) && self.on_disk() {
            let _ = std::fs::remove_file(journal_path(&self.dir, &old.log));
        }
        self.switched()
    }

    /// What was noted for a change of log, forgotten once the new one is named
    fn switched(&self) -> Result<(), Error> {
        self.keep_local("fork", &[])?;
        self.keep_local("uncounted", &[])?;
        // what the person was asked about as the old log counted no more is made
        // again in the new one, or asked about anew
        self.keep_local("asked", &[])?;
        // last: while it is there, the next open does this again
        self.keep_local("next", &[])
    }

    /// Finishes a change of log that stopped once the new one was named
    pub(crate) fn finish_switch(&mut self) -> Result<(), Error> {
        match self.read_local("next") == self.replica.log {
            true => self.switched(),
            false => Ok(()),
        }
    }

    /// Takes over what the journal of `log`, an earlier one, still has to give:
    /// what counts and is not here, and again what was taken to count (its
    /// first `sent` batches) and does not. Whether nothing is there alone any
    /// more, and from which batch on it was made again
    fn go_over(&mut self, log: LogId, sent: u64, listed: bool, back: BTreeMap<u64, Vec<Vec<u8>>>) -> Result<(bool, u64), Error> {
        // the first box's list, read just now, does not name it: what was sent
        // counts for nobody, and is made again with the rest
        let end = if listed { self.chain.access.cut(&log).map_or(sent, |c| c.0) } else { 0 };
        let cut = end.min(sent);
        let mut old = Replica::open(log, Journal::new(journal_path(&self.dir, &log))?, self.keys.clone(), own(&self.chain, log))?;
        // the list may have been lacking when the log was left
        let counts: Vec<(LogId, u64, Vec<u8>)> = old.batches().filter(|x| x.1 < self.chain.access.upto(&x.0)).map(|(l, n, b)| (l, n, b.to_vec())).collect();
        for (l, n, sealed) in counts {
            self.replica.receive(l, n, &sealed);
        }
        let over = self.all_over(&old, cut);
        // closed below what was taken to count, by a device that had not read
        // all of it: that part is made again too
        // what a damaged journal lost of that is still where it was sent, and so
        // is what was sent before the folder was put back. Past where another self
        // of this folder went its own way, that one's is made again apart
        // But where what that copy wrote can never count, it may be gone too: the
        // folder may have been put back from it
        let here: BTreeMap<u64, bool> = old.batches().filter(|x| x.0 == log).fold(BTreeMap::new(), |mut here, (_, n, sealed)| {
            *here.entry(n).or_default() |= old.wrote(&log, n, sealed);
            here
        });
        let mine = |n: u64, sealed: &[u8]| old.wrote(&log, n, sealed);
        let wrote = |n: u64| here.get(&n).copied().unwrap_or(false);
        let apart = back.iter().find(|(n, there)| wrote(**n) && !there.iter().any(|s| mine(**n, s)));
        let gone = apart.is_some_and(|(n, there)| there.iter().all(|s| self.replica.never_counts(&log, *n, s)));
        let apart = apart.filter(|_| !gone).map_or(u64::MAX, |x| *x.0);
        // once: the log may have to be gone over again
        let done = self.made_again().remove(&log).unwrap_or_default();
        let made = |n: u64, sealed: &[u8]| done.contains(&tag(n, sealed));
        let theirs: Vec<(u64, Vec<u8>)> = back.iter().filter(|(n, _)| !gone && **n >= apart).flat_map(|(n, there)| there.iter().filter(|s| !mine(*n, s) && !made(*n, s)).map(|s| (*n, s.clone()))).collect();
        // what was written here is made again already, or below
        let back: Vec<(u64, Vec<u8>)> = back.iter().filter(|(n, _)| **n < apart && (gone || !wrote(**n))).filter_map(|(n, there)| {
            // of two, one is a copy's, which makes it again itself
            let others: Vec<&Vec<u8>> = there.iter().filter(|s| !mine(*n, s) && !made(*n, s)).collect();
            match others.as_slice() {
                [one] => Some((*n, (*one).clone())),
                _ => None,
            }
        }).collect();
        // and what was written here past what was taken to count is made again
        // since the change of log
        let own: Vec<(u64, [u8; 16])> = old.batches().filter(|(l, n, sealed)| *l == log && *n >= cut && old.wrote(l, *n, sealed)).map(|(_, n, sealed)| tag(n, sealed)).collect();
        let now: Vec<(u64, [u8; 16])> = own.into_iter().chain(theirs.iter().chain(&back).map(|(n, sealed)| tag(*n, sealed))).collect();
        if !theirs.is_empty() {
            self.remake_other(&old, &theirs, end)?;
        }
        if cut < sent || !back.is_empty() {
            let missing = back.iter().any(|x| !here.contains_key(&x.0)) || (cut..sent).any(|n| !here.contains_key(&n));
            old.drop_own_from(sent);
            for (n, sealed) in &back {
                old.take_back(*n, sealed);
            }
            self.remake(&old, end, listed && !missing && !gone, true)?;
        }
        self.note_made(log, now.into_iter())?;
        Ok((over && self.on_disk(), cut))
    }

    /// Makes again what the settled state left behind counted of this device's
    /// earlier logs past their end. Its batches are gone from everywhere, and a
    /// later self of this folder may have written them: only that state has them
    fn left_in_settled(&mut self, old: &Replica<Journal, crate::seal::Keys>) -> Result<(), Error> {
        let me = self.keys.device.public();
        let settled = old.settled().map(|c| c.frontier.clone()).unwrap_or_default();
        let mine: Vec<_> = settled.into_iter().filter(|(log, _)| *log != old.log && self.chain.signers.get(log) == Some(&me)).collect();
        for (log, head) in mine {
            let Some(cut) = self.chain.access.cut(&log).map(|c| c.0).filter(|cut| *cut < head.count) else { continue };
            // where the new log stands on that state too, it still counts
            if self.replica.settled().is_some_and(|c| c.frontier.get(&log).is_some_and(|h| h.count >= head.count)) {
                continue;
            }
            let mut earlier = self.laid_out(log)?;
            earlier.take_over(old);
            self.remake(&earlier, cut, true, false)?;
            drop(earlier);
            std::fs::remove_file(self.dir.join("again"))?;
        }
        Ok(())
    }

    /// Whether all that `old`, an earlier log of this device, holds is here as
    /// well: its batches, and what its settled checkpoint covers. Its own from
    /// `from` on were made again or put to the person; what is past a cut
    /// counts nowhere. A log the list does not name is not taken for one that
    /// was never sent: the list may be lacking
    fn all_over(&self, old: &Replica<Journal, crate::seal::Keys>, from: u64) -> bool {
        let applied = self.replica.applied();
        let covered = old.settled().is_none_or(|c| c.frontier.iter().all(|(log, h)| applied.get(log).map_or(0, |a| a.count) >= h.count.min(self.chain.access.cut(log).map_or(u64::MAX, |c| c.0))));
        let held: std::collections::BTreeSet<(LogId, u64, &[u8])> = self.replica.batches().collect();
        let settled = self.replica.settled();
        covered && old.batches().all(|(log, n, sealed)| {
            let again = log == old.log && n >= from && old.wrote(&log, n, sealed);
            let past = self.chain.signers.contains_key(&log) && n >= self.chain.access.upto(&log);
            let under = settled.is_some_and(|c| c.frontier.get(&log).is_some_and(|h| n < h.count));
            again || past || under || held.contains(&(log, n, sealed))
        })
    }

    /// Whether all this log holds is on the disk
    fn on_disk(&mut self) -> bool {
        self.replica.keep().is_ok()
    }

    /// Gives how many of the old log's batches were taken to count
    fn carry_over(&mut self, old: &Replica<Journal, crate::seal::Keys>, from: u64, there: There, counted: bool) -> Result<u64, Error> {
        // numbered past all the old log had, read back yet or not
        let after = old.top().max(self.after());
        self.replica.raise(after);
        self.keep_local("after", &after.to_le_bytes())?;
        // one that counts past where the list closed a log is not what the
        // others stand on, if a box has another: that comes first, and what of
        // this device's own it leaves out is made again on it
        let past = old.settled().is_some_and(|c| c.frontier.iter().any(|(log, h)| self.chain.access.cut(log).is_some_and(|(end, _)| h.count > end)));
        self.tell_still_here();
        if !past {
            self.replica.take_over(old);
        }
        // what the boxes held: a checkpoint the old log would not take, since
        // it counts another copy's batches, is this one's to stand on
        for head in &there.heads {
            // the last of those that follow one another
            self.replica.start_from_head(head, |_| None);
        }
        if past && self.replica.settled().is_none() {
            self.replica.take_over(old);
        }
        for (log, n, sealed) in &there.batches {
            if *n < self.chain.access.upto(log) {
                self.replica.receive(*log, *n, sealed);
            }
        }
        // what it holds that counts is not lost with its log: the next sync
        // sends what a box does not have. Under its own old name, from the
        // fork on only what came from elsewhere: a copy wrote that, and what
        // was written here is made again on top of it
        for (log, n, sealed) in old.batches() {
            if n < self.chain.access.upto(&log) && !(log == old.log && n >= from && old.wrote(&log, n, sealed)) {
                self.replica.receive(log, n, sealed);
            }
        }
        // what the boxes had settled meanwhile may shut out what was taken to go
        // on under the old log: made again now, not only once that is closed
        let from = from.min(self.replica.never_from(&old.log).unwrap_or(from));
        // another self of this folder wrote on in the old log, which ends where
        // that one did ([`Syncing::close`]): made again on top of it
        let other = self.replica.branch(&old.log, |n, sealed| old.wrote(&old.log, n, sealed));
        if let Some(end) = other {
            let mut access = own(&self.chain, self.replica.log);
            access.end_at(old.log, end.count, end.last);
            self.replica.replace_access(access);
        }
        let counted = counted || !there.ahead && old.along(from, &self.replica).known;
        // the very same batches only: joined with others on a box, they have
        // other numbers there than here
        let same = |n: u64| old.batches().any(|(l, m, sealed)| l == old.log && m == n && old.wrote(&l, m, sealed) && self.replica.counts_as(&l, m, sealed));
        let taken = (from..).find(|n| !same(*n)).unwrap_or(from);
        let remade = self.remake(old, from, counted, false);
        if other.is_some() {
            self.replica.replace_access(own(&self.chain, self.replica.log));
        }
        remade?;
        self.left_in_settled(old)?;
        // what was only taken in, too: the new log is about to be named
        self.replica.keep().map_err(Error::Refused)?;
        Ok(taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_records::Kind;
    use commonty_storage::keys::{GenKeys, Ring};
    use std::sync::Arc;

    /// A recovery stopped once it had noted itself is finished by the next open
    #[test]
    fn a_stopped_recovery_is_finished_on_opening() {
        let dir = tempfile::TempDir::new().unwrap();
        let open = || {
            let mut ring = Ring::default();
            ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
            let keys = Keys::new(Arc::new(ring), Arc::new(ed25519_dalek::SigningKey::from_bytes(&[11; 32])), "personal");
            Store::open(dir.path(), keys, Box::new(|_| crate::store::Standing::Now)).unwrap()
        };
        let mut a = open();
        let write = |a: &mut Store, text: &[u8]| {
            let op = Op { table: "t".into(), record: [1; 16], field: "f".into(), kind: Kind::Latest, member: Vec::new(), value: Some(text.to_vec()), creates: false, replaces: Vec::new(), time: 0, extra: None };
            a.write(vec![op], 1).unwrap();
        };
        write(&mut a, b"one");
        let old = a.log();
        a.keep_local("recovering", &[&old[..], &[1]].concat()).unwrap();
        drop(a);
        let mut a = open();
        assert_ne!(a.log(), old);
        assert!(a.read_local("recovering").is_empty());
        let held = |a: &Store| a.replica.cells().record("t", &[1; 16]).first().and_then(|(_, v)| v.last().map(|v| v.bytes.clone()));
        assert_eq!(held(&a).as_deref(), Some(&b"one"[..]));
        write(&mut a, b"two");
        assert_eq!(held(&a).as_deref(), Some(&b"two"[..]));
    }

    /// A change of log that finds the log in use noted as the new one, as one
    /// stopped once the new one was named: its journal is no left-over
    #[test]
    fn the_journal_in_use_is_never_taken_for_a_left_over() {
        let dir = tempfile::TempDir::new().unwrap();
        let open = || {
            let mut ring = Ring::default();
            ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
            let keys = Keys::new(Arc::new(ring), Arc::new(ed25519_dalek::SigningKey::from_bytes(&[11; 32])), "personal");
            Store::open(dir.path(), keys, Box::new(|_| crate::store::Standing::Now)).unwrap()
        };
        let mut a = open();
        let op = Op { table: "t".into(), record: [1; 16], field: "f".into(), kind: Kind::Latest, member: Vec::new(), value: Some(b"one".to_vec()), creates: false, replaces: Vec::new(), time: 0, extra: None };
        a.write(vec![op], 1).unwrap();
        a.keep_local("next", &a.log()).unwrap();
        a.move_on(true, false, There::default()).unwrap();
        drop(a);
        let held = open().replica.cells().record("t", &[1; 16]).first().and_then(|(_, v)| v.last().map(|v| v.bytes.clone()));
        assert_eq!(held.as_deref(), Some(&b"one"[..]));
    }
}
