//! The rules that decide what counts and what may be forgotten
//! (docs/design/records.md). Plain data and index loops, so the code itself is
//! translated to Lean and proved (proofs/code/records-lean).
#![no_std]

/// What a batch's writer had seen of one log, against what it had to
#[derive(Clone, Copy)]
pub struct Need {
    /// batches of that log the writer had applied
    pub seen: u64,
    /// batches it had to have applied
    pub need: u64,
    /// batches of that log that count at all
    pub upto: u64,
}

fn least(a: u64, b: u64) -> u64 {
    if a < b {
        a
    } else {
        b
    }
}

fn most(a: u64, b: u64) -> u64 {
    if a < b {
        b
    } else {
        a
    }
}

/// What a device knows of its own log as it goes on with a new one
#[derive(Clone, Copy)]
pub struct Leaving {
    /// where the log is known to end: at a cut or a fork; none: `u64::MAX`
    pub ends: u64,
    /// batches a box is known to have
    pub sent: u64,
    /// batches that were tried and may have reached a box
    pub tried: u64,
    /// batches held with none lacking before them
    pub whole: u64,
}

/// Where the old log ends for now
#[derive(Clone, Copy)]
pub struct Left {
    /// batches before this stay in the old log, and those from here on are
    /// made again in the new one
    pub from: u64,
    /// whether none that is made again may have reached a box: if not, what
    /// was counted is put to the person
    pub sure: bool,
}

/// Where a log ends that cannot be closed now. All before it is on a box, or
/// here to be sent; none that may have reached one is made again beside it,
/// unless one before it is lacking: then none after can count as it stands
pub fn leave(l: Leaving) -> Left {
    let gone = most(l.sent, l.tried);
    let from = least(l.ends, most(l.sent, least(l.whole, gone)));
    Left { from, sure: l.whole >= gone }
}

/// Whether a writer had seen all it had to: never more than counts
pub fn saw_all(needs: &[Need]) -> bool {
    let mut i = 0;
    while i < needs.len() {
        if needs[i].seen < least(needs[i].need, needs[i].upto) {
            return false;
        }
        i += 1;
    }
    true
}

/// A removed log: how many of its batches a checkpoint covers, and how many
/// count
#[derive(Clone, Copy)]
pub struct Cut {
    pub covered: u64,
    pub counted: u64,
}

/// An open writer: how many of its batches a checkpoint covers, and the number
/// of the batch in which it agreed to the settled one
#[derive(Clone, Copy)]
pub struct Agreed {
    pub covered: u64,
    pub ack: u64,
}

fn removed_covered(removed: &[Cut]) -> bool {
    let mut i = 0;
    while i < removed.len() {
        if removed[i].covered < removed[i].counted {
            return false;
        }
        i += 1;
    }
    true
}

fn agreements_covered(open: &[Agreed]) -> bool {
    let mut i = 0;
    while i < open.len() {
        if open[i].covered <= open[i].ack {
            return false;
        }
        i += 1;
    }
    true
}

/// Whether a checkpoint may forget what was deleted under the settled one: it
/// covers every open writer's agreement, and all that counts of every removed
/// log. An open writer that did not agree is given `u64::MAX`, which nothing
/// covers.
pub fn may_forget(removed: &[Cut], open: &[Agreed]) -> bool {
    removed_covered(removed) && agreements_covered(open)
}

/// The most one writer's batch may add to the order
pub const MOST_STEP: u64 = 1 << 20;

/// What one open writer agreed to, of two checkpoints after the same one
#[derive(Clone, Copy)]
pub struct Vote {
    /// to the one this writer agreed to
    pub held: bool,
    /// to the other
    pub other: bool,
}

/// Whether a writer that agreed to one checkpoint may agree to another in its
/// place: only to a lower one (`lower`, by their hashes), and only once an open
/// writer has agreed to that one and never to the first. That writer never
/// will, for it would have to go up: so the first can never be agreed by all,
/// and two are never settled after the same one
pub fn may_switch(lower: bool, votes: &[Vote]) -> bool {
    if !lower {
        return false;
    }
    let mut i = 0;
    while i < votes.len() {
        if votes[i].other && !votes[i].held {
            return true;
        }
        i += 1;
    }
    false
}

/// A writer, as a link that vouches for a settled checkpoint and the list of
/// who may write speak of it
#[derive(Clone, Copy)]
pub struct Word {
    /// the link names it as one that could write when the checkpoint settled
    pub then: bool,
    /// it may write now
    pub now: bool,
    /// its own signed agreement comes with the checkpoint
    pub agreed: bool,
    /// how many of its batches the checkpoint covers
    pub covered: u64,
}

/// Whether a checkpoint that settled under a list since lost may be taken on
/// the word of a link: every writer the link names agreed by its own hand, one
/// of them may still write, and whoever writes now and is not named has
/// nothing under it
pub fn vouched(writers: &[Word]) -> bool {
    let mut stands = false;
    let mut i = 0;
    while i < writers.len() {
        if writers[i].then {
            if !writers[i].agreed {
                return false;
            }
            if writers[i].now {
                stands = true;
            }
        } else if writers[i].now && writers[i].covered > 0 {
            return false;
        }
        i += 1;
    }
    stands
}

/// What a writer had seen, as far as it counts, added to `total`
fn add_seen(total: u64, seen: &[Need]) -> u64 {
    let mut total = total;
    let mut i = 0;
    while i < seen.len() {
        total = total.saturating_add(least(seen[i].seen, seen[i].upto));
        i += 1;
    }
    total
}

/// The greatest number a batch may carry: a step for each batch its writer had
/// written and seen, of those that count, and [`MOST_STEP`] more steps for each
/// log that is closed. Those are for who had seen more of it before it was
/// closed, and the same for everyone: were they given for claiming so, a reader
/// of that claim could not write past it.
// the prover models neither saturating_mul nor unwrap_or (proofs/code/SUBSET.md)
#[allow(clippy::manual_unwrap_or, clippy::manual_saturating_arithmetic)]
pub fn most_num(n: u64, seen: &[Need], closed: u64) -> u64 {
    let more = match closed.checked_mul(MOST_STEP) {
        Some(v) => v,
        None => u64::MAX,
    };
    let total = add_seen(n.saturating_add(1), seen).saturating_add(more);
    match total.checked_mul(MOST_STEP) {
        Some(v) => v,
        None => u64::MAX,
    }
}

/// The place of one write: the batch of a log, and the change in it
#[derive(Clone, Copy)]
pub struct Place {
    pub log: u128,
    pub n: u64,
    pub index: u32,
}

/// Where a write stands among all: its number, then a fixed tie-break
#[derive(Clone, Copy)]
pub struct Stamp {
    pub num: u64,
    pub log: u128,
    pub n: u64,
    pub index: u32,
}

/// Whether `a` stands before `b`
pub fn stamp_before(a: Stamp, b: Stamp) -> bool {
    if a.num != b.num {
        return a.num < b.num;
    }
    if a.log != b.log {
        return a.log < b.log;
    }
    if a.n != b.n {
        return a.n < b.n;
    }
    a.index < b.index
}

/// One write as it is ranked: the stamp of its own batch, and where a deleted
/// record brought back holds it once more, the stamp of the write it repeats
#[derive(Clone, Copy)]
pub struct Ranked {
    pub own: Stamp,
    pub repeats: bool,
    pub first: Stamp,
}

/// The stamp a write counts by. One said to repeat a write that is not older
/// than its own batch repeats nothing
pub fn counts_as(w: Ranked) -> Stamp {
    if w.repeats && w.first.num < w.own.num {
        w.first
    } else {
        w.own
    }
}

/// Whether `a` gives way to `b`: a write repeated stands right after the one it
/// repeats, and before every write that stood after that one
pub fn gives_way(a: Ranked, b: Ranked) -> bool {
    let first = counts_as(a);
    let second = counts_as(b);
    if stamp_before(first, second) {
        return true;
    }
    if stamp_before(second, first) {
        return false;
    }
    stamp_before(a.own, b.own)
}

/// A log its writer has moved on from: how many of its batches count, and from
/// which on they have been made again in a later log
#[derive(Clone, Copy)]
pub struct Past {
    pub counts: u64,
    pub made: u64,
}

/// Whether its batch `n` is to be made again now, or asked about: it counts no
/// more, and that was not done before
pub fn make_again(p: Past, n: u64) -> bool {
    p.counts <= n && n < p.made
}

/// From which on they have been, once that is done
pub fn made_now(p: Past) -> u64 {
    if p.counts < p.made { p.counts } else { p.made }
}

/// Whether a change written again replaces the value at `there`, which shows
/// now: only one of its `own` log, written before it, or one that its version
/// before this replaced too (`before`). What came meanwhile its writer had not
/// seen, though the batch that holds it now says so
pub fn replaces_again(own: u128, there: Place, before: &[Place]) -> bool {
    if there.log == own {
        return true;
    }
    let mut i = 0;
    while i < before.len() {
        if before[i].log == there.log && before[i].n == there.n && before[i].index == there.index {
            return true;
        }
        i += 1;
    }
    false
}
