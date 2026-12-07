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

// the open pull request whose branch `pr` is based on: the one below it
pub fn below(prs: &[Pr], pr: &Pr) -> Option<u64> {
    let mut best: Option<u64> = None;
    for p in prs {
        if p.number != pr.number && p.head_ok && p.head.as_deref() == Some(pr.base.as_slice()) {
            // two open pull requests from one branch: the older (lower number)
            if best.is_none_or(|b| p.number < b) {
                best = Some(p.number);
            }
        }
    }
    best
}

// whether `pr` must wait for the one below it to merge
pub fn stacked(prs: &[Pr], pr: &Pr) -> bool {
    below(prs, pr).is_some()
}

fn find(prs: &[Pr], n: u64) -> Option<&Pr> {
    prs.iter().find(|p| p.number == n)
}

// The stack `n` is in, bottom first, then up through those based on each.
// A cycle (branches based on each other) is cut where it closes.
pub fn stack(prs: &[Pr], n: u64) -> Vec<u64> {
    let mut bottom = n;
    let mut seen = vec![n];
    while let Some(b) = find(prs, bottom).and_then(|p| below(prs, p)) {
        if seen.contains(&b) {
            break;
        }
        seen.push(b);
        bottom = b;
    }
    let mut out = vec![bottom];
    let mut i = 0;
    while i < out.len() {
        let cur = out[i];
        let mut ups: Vec<u64> = prs
            .iter()
            .filter(|p| !out.contains(&p.number) && below(prs, p) == Some(cur))
            .map(|p| p.number)
            .collect();
        ups.sort();
        out.extend(ups);
        i += 1;
    }
    out
}

// Those to rebase, in order, after `changed` got a new revision: everything
// above it, each after the one it is based on.
pub fn to_rebase(prs: &[Pr], changed: u64) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    let mut frontier = vec![changed];
    while let Some(cur) = frontier.first().copied() {
        frontier.remove(0);
        let mut ups: Vec<u64> = prs
            .iter()
            .filter(|p| p.number != changed && !out.contains(&p.number) && below(prs, p) == Some(cur))
            .map(|p| p.number)
            .collect();
        ups.sort();
        for u in ups {
            out.push(u);
            frontier.push(u);
        }
    }
    out
}

// After `merged` merged: those based on it move to its base, as GitHub
// retargets them when the branch goes.
pub fn retarget(prs: &[Pr], merged: u64) -> Vec<(u64, Vec<u8>)> {
    let Some(m) = find(prs, merged) else { return vec![] };
    let mut out = Vec::new();
    for p in prs {
        if p.number != merged && below(prs, p) == Some(merged) {
            out.push((p.number, m.base.clone()));
        }
    }
    out
}

// whether an approval of the change as it was at one revision still counts
// for the revision now: the same patch id, or stale approvals kept
pub fn approval_holds(approved_patch: &[u8], now_patch: &[u8], dismiss_stale: bool) -> bool {
    !dismiss_stale || approved_patch == now_patch
}
