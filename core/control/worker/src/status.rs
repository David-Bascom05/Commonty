//! The controller's part of uptime (docs/design/uptime.md): it places the
//! status instances like any service (contracts.rs, Mode::Fixed), takes what
//! each saw along with its box's report, decides, and keeps the history. Only
//! the instances it has placed count, so one that comes back after it was
//! replaced says nothing.
use crate::contracts::Adapter;
use crate::scheduler::State;
use commonty_status::{decide, record, worse, Period, Seen, Service, Verdict};
use serde_json::Value;
use std::collections::BTreeSet;

/// a report names no more services than there are
const MOST: usize = 16;
/// a box not heard this long says nothing any more
const SILENT: u64 = 360;

impl State {
    fn instance(&self, box_id: u64) -> bool {
        self.assignments.values().any(|a| {
            a.desired && a.box_id == box_id && self.services.get(&a.service).is_some_and(|s| s.contract.adapter == Adapter::Status)
        })
    }
    /// What is kept of a report's `seen`: only what the types name, of the
    /// services a box runs itself, and of the others from an instance only
    pub(crate) fn would_see(&self, box_id: u64, seen: Option<&[Value]>) -> Option<Vec<Seen>> {
        let instance = self.instance(box_id);
        let typed = |v: &Value| serde_json::from_value::<Seen>(v.clone()).ok().filter(|s| (instance || s.service.on_box()) && s.verdict().is_ok());
        let kept: Vec<Seen> = seen?.iter().take(MOST).filter_map(typed).collect();
        (!kept.is_empty()).then_some(kept)
    }
    pub fn saw(&mut self, box_id: u64, seen: Option<&[Value]>) {
        match self.would_see(box_id, seen) {
            Some(seen) => self.seen.insert(box_id, seen),
            None => self.seen.remove(&box_id),
        };
    }
    /// How `service` is at `now`: the worse of its `own` answer and what the
    /// boxes heard lately that may say
    pub fn verdict(&self, service: Service, own: &[Seen], now: u64) -> Option<Verdict> {
        let votes: Vec<Verdict> = self
            .seen
            .iter()
            .filter(|(b, _)| (service.on_box() || self.instance(**b)) && self.nodes.get(b).is_some_and(|n| n.seen.saturating_add(SILENT) >= now))
            .filter_map(|(_, seen)| seen.iter().find(|s| s.service == service)?.verdict().ok())
            .collect();
        worse(own.iter().find(|s| s.service == service).and_then(|s| s.verdict().ok()), decide(&votes))
    }
}

/// The names of failing checks that are kept: short, and not many
pub(crate) fn checks(named: &[String]) -> Vec<String> {
    named.iter().filter(|n| !n.is_empty() && n.len() <= 32 && n.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')).take(MOST).cloned().collect()
}

impl State {
    pub fn ails(&mut self, box_id: u64, unwell: &[String]) {
        match checks(unwell) {
            c if c.is_empty() => self.unwell.remove(&box_id),
            c => self.unwell.insert(box_id, c),
        };
    }
    /// Each box of an admin's list: when it was last heard and what fails on it
    pub(crate) fn box_health(&self, answer: &mut Value) {
        for b in answer["boxes"].as_array_mut().into_iter().flatten() {
            let Some((id, node)) = self.nodes.iter().find(|(_, n)| b["box"] == n.key.as_str()) else { continue };
            b["heard"] = node.seen.into();
            b["unwell"] = self.unwell.get(id).cloned().unwrap_or_default().into();
        }
    }
}

/// at most this many times from one box's report, and none older than a week
pub const LATE_MOST: usize = 24;
pub const LATE_KEPT: u64 = 7 * 86400;

impl State {
    /// What of a box's late word is kept: when, and what it may say
    pub fn told_late(&self, box_id: u64, late: &[crate::engine::Late], now: u64) -> Vec<(u64, Vec<Seen>)> {
        late.iter()
            .take(LATE_MOST)
            .filter(|l| l.at <= now && now - l.at <= LATE_KEPT)
            .filter_map(|l| Some((l.at, self.would_see(box_id, Some(&l.seen))?)))
            .collect()
    }
}

/// The services asked a question of their own, with the binding to the
/// Durable Object that answers it and the object's name (wrangler.toml)
pub const ASKED: [(Service, &str, &str); 3] =
    [(Service::SignIn, "SIGN_IN", "users"), (Service::Mail, "MAIL_QUEUE", "health"), (Service::Network, "BOX_LIST", "fleet")];

/// What an answer says of `service`: `status` is none when none came in time.
/// A Worker that does not know the question yet (a 4xx) has said nothing
pub fn answered(service: Service, status: Option<u16>, body: &str) -> Option<Seen> {
    #[derive(serde::Deserialize)]
    struct Said {
        errors: Vec<Value>,
    }
    let unreachable = || Seen { service, errors: vec![serde_json::json!({ "kind": "unreachable" })] };
    match status {
        Some(400..=499) => None,
        Some(200) => {
            let said = serde_json::from_str::<Said>(body).ok().map(|s| Seen { service, errors: s.errors });
            Some(said.filter(|s| s.verdict().is_ok()).unwrap_or_else(unreachable))
        }
        _ => Some(unreachable()),
    }
}

/// What one service's history takes now
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub service: Service,
    /// its open period ends
    pub close: bool,
    pub begun: Option<Period>,
    /// checked for the first time: its history begins
    pub born: bool,
}

/// Only what changed: a quiet fleet writes nothing. A service nobody ever
/// checked has no history to be missing from
pub fn settle(state: &State, own: &[Seen], open: &[Period], born: &BTreeSet<Service>, now: u64) -> Vec<Change> {
    Service::ALL
        .iter()
        .filter_map(|&service| {
            let verdict = state.verdict(service, own, now);
            let new = !born.contains(&service);
            if new && verdict.is_none() {
                return None;
            }
            let (close, begun) = record(service, open.iter().find(|p| p.service == service), verdict.as_ref(), now);
            (new || close || begun.is_some()).then_some(Change { service, close, begun, born: new })
        })
        .collect()
}
