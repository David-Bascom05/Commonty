// A branch's tip is a set of signed records, never one file rewritten: each
// push adds a record naming the record it follows. Every device and box
// folds the records it holds the same way, so they agree on the tip whatever
// order the records came in, and the fold only moves forward as records are
// added: holding more records never gives an older tip (proofs/model/Git).
//
// The tip is the record with the highest sequence number, ties broken by the
// higher record id. Two devices that pushed while apart write two records
// with one number: one is the tip, the other a conflict, kept and shown
// until a later push settles it (git.md, Decided).

pub type Id = [u8; 32];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tip {
    // the record's own id, the hash of its signed bytes
    pub id: Id,
    pub seq: u64,
    // the record this push followed, as its device saw the branch
    pub prev: Option<Id>,
    // conflicting records this push took in (their commits are in it) or
    // overwrote on purpose (a force-push)
    pub settles: Vec<Id>,
    // false for a deleted branch
    pub live: bool,
}

// where a reader has seen a branch: the tip record it was at
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub seq: u64,
    pub id: Id,
}

pub fn id_less(a: &Id, b: &Id) -> bool {
    let mut i = 0;
    while i < 32 {
        if a[i] < b[i] {
            return true;
        }
        if a[i] > b[i] {
            return false;
        }
        i += 1;
    }
    false
}

// whether (seq, id) comes after (seq2, id2) in the order tips are chosen by
pub fn after(seq: u64, id: &Id, seq2: u64, id2: &Id) -> bool {
    seq > seq2 || (seq == seq2 && id_less(id2, id))
}

// The tip: the last record in that order. Records are told apart by id, so
// a record held twice counts once.
pub fn winner(tips: &[Tip]) -> Option<usize> {
    if tips.len() == 0 {
        return None;
    }
    let mut best = 0;
    let mut i = 1;
    while i < tips.len() {
        if after(tips[i].seq, &tips[i].id, tips[best].seq, &tips[best].id) {
            best = i;
        }
        i += 1;
    }
    Some(best)
}

fn names(ids: &Vec<Id>, id: &Id) -> bool {
    let mut i = 0;
    while i < ids.len() {
        if ids[i] == *id {
            return true;
        }
        i += 1;
    }
    false
}

// a record a later one followed or settled
pub fn superseded(tips: &[Tip], i: usize) -> bool {
    let id = tips[i].id;
    let mut j = 0;
    while j < tips.len() {
        let follows = match tips[j].prev {
            Some(p) => p == id,
            None => false,
        };
        if follows || names(&tips[j].settles, &id) {
            return true;
        }
        j += 1;
    }
    false
}

// Conflicts: live records nothing followed or settled, other than the tip.
// Their commits are kept, shown beside the branch.
pub fn conflicts(tips: &[Tip]) -> Vec<usize> {
    let mut out = Vec::new();
    let w = match winner(tips) {
        Some(w) => w,
        None => return out,
    };
    let mut i = 0;
    while i < tips.len() {
        if i != w && tips[i].live && tips[i].id != tips[w].id && !superseded(tips, i) {
            out.push(i);
        }
        i += 1;
    }
    out
}

// The number the next push takes: one past the tip's, or 1 for a new
// branch. None only past u64's end.
pub fn next_seq(tips: &[Tip]) -> Option<u64> {
    match winner(tips) {
        Some(w) => tips[w].seq.checked_add(1),
        None => Some(1),
    }
}

// Whether a branch seen at `seen` and now at `now` has not gone back. A
// reader that saw a tip refuses any later answer behind it: records it was
// shown cannot have gone unless someone withheld them.
pub fn not_behind(seen: &Mark, now: &Mark) -> bool {
    now.seq > seen.seq || (now.seq == seen.seq && !id_less(&now.id, &seen.id))
}

pub fn mark(t: &Tip) -> Mark {
    Mark {
        seq: t.seq,
        id: t.id,
    }
}
