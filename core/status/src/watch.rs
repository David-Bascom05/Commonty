//! The rule by which control decides, and the history it keeps. Pure.

use crate::{with_service, Error, Kinds, Service, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// What one looker found of one service: its errors, typed
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seen {
    pub service: Service,
    #[serde(default)]
    pub errors: Vec<Value>,
}

/// How a service is, and which operations that touches
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub state: State,
    pub ops: BTreeSet<String>,
}

impl Seen {
    /// An error no enum of this service names is refused, never read as fine
    pub fn verdict(&self) -> Result<Verdict, String> {
        with_service!(self.service, K => judge::<K>(&self.errors))
    }
}

fn judge<K: Kinds>(errors: &[Value]) -> Result<Verdict, String> {
    let mut v = Verdict { state: State::Working, ops: BTreeSet::new() };
    for e in errors {
        let error: Error<K::Own> = serde_json::from_value(e.clone()).map_err(|e| e.to_string())?;
        let (level, ops) = error.meaning::<K>();
        v.state = v.state.max(level.into());
        v.ops.extend(ops.iter().filter_map(|op| Some(serde_json::to_value(op).ok()?.as_str()?.to_string())));
    }
    Ok(v)
}

/// `votes`: the boxes that could look; one that could not is not in them. A
/// service is what more than half of them say at least (of two, both). None:
/// nobody checked
pub fn decide(votes: &[Verdict]) -> Option<Verdict> {
    let mut states: Vec<State> = votes.iter().map(|v| v.state).collect();
    states.sort_by(|a, b| b.cmp(a));
    states.get(states.len() / 2).map(|&state| Verdict {
        state,
        ops: votes.iter().filter(|v| state != State::Working && v.state >= state).flat_map(|v| v.ops.clone()).collect(),
    })
}

/// The worse of what a service says of itself and what was seen of it
pub fn worse(a: Option<Verdict>, b: Option<Verdict>) -> Option<Verdict> {
    match (a, b) {
        (Some(mut a), Some(b)) => {
            a.state = a.state.max(b.state);
            a.ops.extend(b.ops);
            Some(a)
        }
        (a, b) => a.or(b),
    }
}

/// A stretch in which a service was not working (`state`), or nobody checked
/// it (no state). Time in no period, since the service was first checked, it
/// worked
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Period {
    pub service: Service,
    pub state: Option<State>,
    pub ops: BTreeSet<String>,
    pub from: u64,
    pub to: Option<u64>,
    /// told after the controller was away
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub late: bool,
}

/// What `now`'s verdict does to the service's open period: whether that one
/// ends, and the one that begins. Nothing is written while nothing changes
pub fn record(service: Service, open: Option<&Period>, verdict: Option<&Verdict>, now: u64) -> (bool, Option<Period>) {
    let next = match verdict {
        Some(v) if v.state == State::Working => None,
        v => Some(Period { service, state: v.map(|v| v.state), ops: v.map(|v| v.ops.clone()).unwrap_or_default(), from: now, to: None, late: false }),
    };
    match (open, &next) {
        (Some(o), Some(n)) if o.state == n.state && o.ops == n.ops => (false, None),
        _ => (open.is_some(), next),
    }
}

/// What replaces a stretch nobody checked (`gap`, ended), once the boxes have
/// told what they saw in it: `told` is (box, when, what it says), and what a
/// box said holds until it says otherwise. Before anybody saw anything it
/// stays not checked
pub fn fill(gap: &Period, told: &[(u64, u64, Seen)]) -> Vec<Period> {
    let Some(end) = gap.to else { return vec![gap.clone()] };
    let mine: Vec<_> = told.iter().filter(|(_, at, s)| s.service == gap.service && *at < end).collect();
    let mut times: Vec<u64> = mine.iter().map(|(_, at, _)| (*at).max(gap.from)).chain([gap.from]).collect();
    times.sort_unstable();
    times.dedup();
    let mut out = Vec::new();
    let mut open: Option<Period> = None;
    for t in times {
        let mut latest = std::collections::BTreeMap::new();
        for (b, at, seen) in mine.iter().filter(|(_, at, _)| *at <= t) {
            if latest.get(b).is_none_or(|(was, _)| was <= at) {
                latest.insert(*b, (*at, seen));
            }
        }
        let votes: Vec<Verdict> = latest.values().filter_map(|(_, seen)| seen.verdict().ok()).collect();
        let (close, begun) = record(gap.service, open.as_ref(), decide(&votes).as_ref(), t);
        if close {
            out.extend(open.take().map(|p| Period { to: Some(t), ..p }));
        }
        open = begun.or(open);
    }
    out.extend(open.map(|p| Period { to: Some(end), ..p }));
    out.retain(|p| p.to > Some(p.from));
    for p in &mut out {
        p.late = p.state.is_some();
    }
    out
}
