// Stacked pull requests (git.md, Pull requests): a pull request may be based
// on another's branch. The bottom one merges first; when one changes, those
// above it are rebased onto it, bottom up; when one merges, those based on
// it move to its base. An approval sticks to the change it approved: a
// rebase that leaves the change as it was (the same patch id) keeps it.

// an open pull request, as far as stacks go
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pr {
    pub number: u64,
    pub base: Vec<u8>,
    // its branch, in this repository; a fork's branches stack on nothing here
    pub head: Option<Vec<u8>>,
    // whether its branch may hold others up at all (`head_ok`): without this
    // anyone could open a pull request "from" main and stop every other
    pub head_ok: bool,
}

// Whether a pull request's branch may be the one others are stacked on: a
// branch that is in this repository, is not the default branch nor its own
// base, is covered by no ruleset, and whose tip its author was allowed to
// write (they pushed it, or they have Write).
pub fn head_ok(head: &[u8], base: &[u8], default_branch: &[u8], exists: bool, protected: bool, author_may_write_tip: bool) -> bool {
    exists && !protected && author_may_write_tip && head != default_branch && head != base
}

// each branch others may stack on, and the open pull request from it (the
// older, lower number, when two are)
fn heads(prs: &[Pr]) -> std::collections::BTreeMap<&[u8], u64> {
    let mut m: std::collections::BTreeMap<&[u8], u64> = std::collections::BTreeMap::new();
    for p in prs.iter().filter(|p| p.head_ok) {
        if let Some(h) = &p.head {
            let e = m.entry(h.as_slice()).or_insert(p.number);
            if p.number < *e {
                *e = p.number;
            }
        }
    }
    m
}

fn below_in(heads: &std::collections::BTreeMap<&[u8], u64>, pr: &Pr) -> Option<u64> {
    heads.get(pr.base.as_slice()).copied().filter(|n| *n != pr.number)
}

// the open pull request whose branch `pr` is based on: the one below it
pub fn below(prs: &[Pr], pr: &Pr) -> Option<u64> {
    below_in(&heads(prs), pr)
}

// whether `pr` must wait for the one below it to merge
pub fn stacked(prs: &[Pr], pr: &Pr) -> bool {
    below(prs, pr).is_some()
}

// each pull request's number, and those directly above it
fn above(prs: &[Pr]) -> std::collections::BTreeMap<u64, Vec<u64>> {
    let h = heads(prs);
    let mut m: std::collections::BTreeMap<u64, Vec<u64>> = std::collections::BTreeMap::new();
    for p in prs {
        if let Some(b) = below_in(&h, p) {
            m.entry(b).or_default().push(p.number);
        }
    }
    for v in m.values_mut() {
        v.sort();
    }
    m
}

// The stack `n` is in, bottom first, then up through those based on each.
// A cycle (branches based on each other) is cut where it closes.
pub fn stack(prs: &[Pr], n: u64) -> Vec<u64> {
    let h = heads(prs);
    let by: std::collections::BTreeMap<u64, &Pr> = prs.iter().map(|p| (p.number, p)).collect();
    let mut bottom = n;
    let mut seen = std::collections::BTreeSet::from([n]);
    while let Some(b) = by.get(&bottom).and_then(|p| below_in(&h, p)) {
        if !seen.insert(b) {
            break;
        }
        bottom = b;
    }
    let ups = above(prs);
    let mut out = vec![bottom];
    let mut placed = std::collections::BTreeSet::from([bottom]);
    let mut i = 0;
    while i < out.len() {
        for u in ups.get(&out[i]).into_iter().flatten() {
            if placed.insert(*u) {
                out.push(*u);
            }
        }
        i += 1;
    }
    out
}

// Those to rebase, in order, after `changed` got a new revision: everything
// above it, each after the one it is based on.
pub fn to_rebase(prs: &[Pr], changed: u64) -> Vec<u64> {
    let ups = above(prs);
    let mut out: Vec<u64> = Vec::new();
    let mut placed = std::collections::BTreeSet::from([changed]);
    let mut frontier = std::collections::VecDeque::from([changed]);
    while let Some(cur) = frontier.pop_front() {
        for u in ups.get(&cur).into_iter().flatten() {
            if placed.insert(*u) {
                out.push(*u);
                frontier.push_back(*u);
            }
        }
    }
    out
}

// After `merged` merged: those based on it move to its base, as GitHub
// retargets them when the branch goes.
pub fn retarget(prs: &[Pr], merged: u64) -> Vec<(u64, Vec<u8>)> {
    let Some(m) = prs.iter().find(|p| p.number == merged) else { return vec![] };
    above(prs).get(&merged).into_iter().flatten().map(|n| (*n, m.base.clone())).collect()
}

// whether an approval of the change as it was at one revision still counts
// for the revision now: the same patch id, or stale approvals kept
pub fn approval_holds(approved_patch: &[u8], now_patch: &[u8], dismiss_stale: bool) -> bool {
    !dismiss_stale || approved_patch == now_patch
}
