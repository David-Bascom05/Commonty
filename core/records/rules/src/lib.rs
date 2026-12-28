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

/// The greatest number a batch may carry: a step for each batch its writer had
/// written and seen. `seen` holds, for each log it saw, how many batches and
/// how many of that log count.
// the prover models neither saturating_mul nor unwrap_or (proofs/code/SUBSET.md)
#[allow(clippy::manual_unwrap_or)]
pub fn most_num(n: u64, seen: &[Need]) -> u64 {
    let mut total = n.saturating_add(1);
    let mut i = 0;
    while i < seen.len() {
        let upto = seen[i].upto;
        if upto != 0 {
            total = total.saturating_add(least(seen[i].seen, upto.saturating_add(MOST_STEP)));
        }
        i += 1;
    }
    match total.checked_mul(MOST_STEP) {
        Some(v) => v,
        None => u64::MAX,
    }
}
