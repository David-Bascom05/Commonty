// The merge queue (docs/design/ci.md, Merge queue). A queued pull request is
// tested as the very commit that will land: a merge of the base (or of the
// candidate ahead of it) and the head that was queued, on the branch
// `queue/<number>`. Passing, the base moves forward to that commit and nowhere
// else, so only a tree that was tested is ever merged.
//
// `plan` is the whole decision, from facts the caller gathers afresh each
// pass; nothing is remembered between passes, so any device may run any pass.
// The candidate branches are the only state, and each says by its parents and
// its date what it holds.

pub const MOST_DEPTH: u8 = 16;

// a pull request queued for one base branch
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub number: u64,
    // the head it was queued at, and the one its branch is at now (empty when
    // the branch is gone): nothing is pushed to a queued pull request
    pub head: Vec<u8>,
    pub now: Vec<u8>,
    // when it was queued; the queue's order
    pub since: u64,
    pub draft: bool,
}

// what the checks of a candidate say. A run cancelled, lost or never given a
// runner is no result: it is Pending, never Failed
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tested {
    Pending,
    Passed,
    Failed(String),
    // it can never pass as it is, with why
    Never(String),
}

// a `queue/<number>` branch as it stands
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub number: u64,
    pub commit: Vec<u8>,
    // its parents: what it was made on, and the head it holds
    pub on: Vec<u8>,
    pub head: Vec<u8>,
    pub made: u64,
    pub tested: Tested,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    // out of the queue, saying why; only a person queues it again
    Eject { number: u64, why: String },
    // make `queue/<number>`: the merge of `on` and `head`, then test it
    Build { number: u64, on: Vec<u8>, head: Vec<u8> },
    // move the base to exactly this commit
    Merge { number: u64, commit: Vec<u8> },
    // delete `queue/<number>`
    Drop { number: u64 },
}

// What to do now for the queue of a base branch at `base`, testing at most
// `depth` candidates at once. Only the front one is ever merged or taken out
// for failing: one further back may fail because of what is ahead of it.
pub fn plan(base: &[u8], entries: &[Entry], candidates: &[Candidate], depth: u8) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut order: Vec<&Entry> = entries.iter().collect();
    order.sort_by_key(|e| (e.since, e.number));
    let mut waiting = Vec::new();
    for e in order {
        if e.now.is_empty() {
            steps.push(Step::Eject { number: e.number, why: "its branch is gone".into() });
        } else if e.now != e.head {
            steps.push(Step::Eject {
                number: e.number,
                why: "its head moved while it was queued, so it was not finished; nothing of the new head was tested or merged".into(),
            });
        } else if e.draft {
            steps.push(Step::Eject { number: e.number, why: "it is a draft".into() });
        } else {
            waiting.push(e);
        }
    }
    let depth = depth.clamp(1, MOST_DEPTH) as usize;
    let mut on = base.to_vec();
    let mut kept = Vec::new();
    for (i, e) in waiting.iter().take(depth).enumerate() {
        let held = candidates.iter().find(|c| c.number == e.number && c.on == on && c.head == e.head && c.made >= e.since);
        let Some(c) = held else {
            // those behind are made on this one, so they wait for it
            steps.push(Step::Build { number: e.number, on: on.clone(), head: e.head.clone() });
            kept.push(e.number);
            break;
        };
        kept.push(e.number);
        if i == 0 {
            match &c.tested {
                Tested::Passed => {
                    steps.push(Step::Merge { number: e.number, commit: c.commit.clone() });
                }
                Tested::Failed(why) | Tested::Never(why) => {
                    steps.push(Step::Eject { number: e.number, why: why.clone() });
                    // everything behind holds it: made again next pass
                    kept.pop();
                    break;
                }
                Tested::Pending => {}
            }
        }
        on = c.commit.clone();
    }
    for c in candidates {
        if !kept.contains(&c.number) {
            steps.push(Step::Drop { number: c.number });
        }
    }
    steps
}
