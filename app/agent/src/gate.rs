//! Who may use what, and how often a program may ask (docs/design/agent.md,
//! Locked, and asking). Allow and Deny last until the app locks; a program
//! has at most one question waiting, at most 3 a minute said no to or left
//! unanswered, then a quiet minute; at most 16 wait in all. Times are
//! seconds, given by the caller
use crate::peer::Program;
use crate::proto::Service;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub const MOST_WAITING: usize = 16;
pub const MOST_ASKS_A_MINUTE: usize = 3;
/// all programs together, said no to or left unanswered
pub const MOST_ASKS_A_MINUTE_IN_ALL: usize = 20;
pub const QUIET_SECS: u64 = 60;
const MOST_REMEMBERED: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Denied,
    Ask,
}

#[derive(Debug, Clone, Default)]
struct Used {
    services: BTreeSet<Service>,
    last: u64,
}

/// A row of Developer settings' programs list
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub key: String,
    pub name: String,
    pub path: String,
    /// what it used, by name
    pub services: Vec<String>,
    /// when it last used anything, seconds since 1970
    pub last: u64,
    /// allowed now: Stop is offered
    pub allowed: bool,
}

#[derive(Debug, Default)]
pub struct Gate {
    epoch: Option<u64>,
    // None is exhausted: fail closed instead of wrapping a Stop revision.
    revisions: BTreeMap<Program, Option<u64>>,
    allowed: BTreeMap<Program, BTreeSet<Service>>,
    denied: BTreeMap<Program, BTreeSet<Service>>,
    // counted by the program's file, not its process: a program that starts
    // itself again and again is still one program asking
    asked: BTreeMap<PathBuf, Vec<u64>>,
    quiet: BTreeMap<PathBuf, u64>,
    waiting: BTreeSet<PathBuf>,
    asked_all: Vec<u64>,
    used: BTreeMap<Program, Used>,
}

impl Gate {
    /// Reconcile at admission and dispatch, not just from the polling cleanup.
    pub fn session(&mut self, epoch: Option<u64>) {
        if self.epoch != epoch {
            self.lock();
            self.epoch = epoch;
        }
    }

    pub fn revision(&self, p: &Program) -> Option<u64> {
        self.revisions.get(p).copied().unwrap_or(Some(0))
    }

    pub fn current(&self, p: &Program, epoch: u64, revision: u64) -> bool {
        self.epoch == Some(epoch) && self.revision(p) == Some(revision)
    }

    pub fn decide(&self, p: &Program, s: Service) -> Decision {
        if self.allowed.get(p).is_some_and(|a| a.contains(&s)) {
            Decision::Allowed
        } else if self.denied.get(p).is_some_and(|d| d.contains(&s)) {
            Decision::Denied
        } else {
            Decision::Ask
        }
    }

    pub fn allowed(&self, p: &Program, s: Service) -> bool {
        self.decide(p, s) == Decision::Allowed
    }

    /// A question may be put to the person for `p`, now: it is counted, and
    /// waits until [`Gate::asked`]. Why not, otherwise
    pub fn begin_ask(&mut self, p: &Program, now: u64) -> Result<(), &'static str> {
        let k = &p.path;
        if self.quiet.get(k).is_some_and(|&until| now < until) {
            return Err("it asked too often: try again in a minute");
        }
        if self.waiting.contains(k) {
            return Err("it is already waiting for an answer");
        }
        if self.waiting.len() >= MOST_WAITING {
            return Err("too many programs are waiting for an answer");
        }
        self.asked_all.retain(|&t| now < t + QUIET_SECS && t <= now);
        if self.asked_all.len() >= MOST_ASKS_A_MINUTE_IN_ALL {
            return Err("programs asked too often: try again in a minute");
        }
        let times = self.asked.entry(k.clone()).or_default();
        times.retain(|&t| now < t + QUIET_SECS && t <= now);
        if times.len() >= MOST_ASKS_A_MINUTE {
            self.quiet.insert(k.clone(), now + QUIET_SECS);
            return Err("it asked too often: try again in a minute");
        }
        times.push(now);
        self.asked_all.push(now);
        self.waiting.insert(k.clone());
        Ok(())
    }

    /// The question is over. One the person allowed does not count
    /// against the program: only those said no to or left unanswered do
    pub fn end_ask(&mut self, p: &Program, allowed: bool) {
        self.waiting.remove(&p.path);
        if allowed {
            if let Some(t) = self.asked.get_mut(&p.path) {
                t.pop();
            }
            self.asked_all.pop();
        }
    }

    /// The person's answer to "<Program> wants to use <Service>", taken
    /// only if nothing locked since the question went up
    pub fn answer(&mut self, p: &Program, s: Service, allow: bool) {
        let (to, from) = if allow { (&mut self.allowed, &mut self.denied) } else { (&mut self.denied, &mut self.allowed) };
        to.entry(p.clone()).or_default().insert(s);
        if let Some(f) = from.get_mut(p) {
            f.remove(&s);
        }
    }

    /// Locking: no approval, no denial, no question counts any more
    pub fn lock(&mut self) {
        self.epoch = None;
        self.revisions.clear();
        self.allowed.clear();
        self.denied.clear();
        self.asked.clear();
        self.quiet.clear();
        self.asked_all.clear();
    }

    /// Stop: the program's approvals end; true when it had any
    pub fn stop(&mut self, key: &str) -> Option<Program> {
        let p = self.allowed.keys().find(|p| p.key() == key).cloned()?;
        self.allowed.remove(&p);
        self.revisions.insert(p.clone(), self.revision(&p).and_then(|n| n.checked_add(1)));
        Some(p)
    }

    /// Programs whose process ended keep their row, not their approval
    pub fn forget_ended(&mut self, alive: impl Fn(&Program) -> bool) {
        self.allowed.retain(|p, _| alive(p));
        self.denied.retain(|p, _| alive(p));
    }

    pub fn used(&mut self, p: &Program, s: Service, now: u64) {
        let u = self.used.entry(p.clone()).or_default();
        u.services.insert(s);
        u.last = now;
        if self.used.len() > MOST_REMEMBERED {
            if let Some(oldest) = self.used.iter().min_by_key(|(_, u)| u.last).map(|(p, _)| p.clone()) {
                self.used.remove(&oldest);
            }
        }
    }

    /// Developer settings' list: every program that used something, and
    /// every one allowed now, the latest first
    pub fn rows(&self) -> Vec<Row> {
        let mut ps: BTreeSet<&Program> = self.used.keys().collect();
        ps.extend(self.allowed.keys());
        let mut rows: Vec<Row> = ps
            .into_iter()
            .map(|p| {
                let u = self.used.get(p).cloned().unwrap_or_default();
                let mut services = u.services.clone();
                services.extend(self.allowed.get(p).into_iter().flatten());
                Row {
                    key: p.key(),
                    name: p.name(),
                    path: p.shown_path(),
                    services: services.iter().map(|s| s.name().to_string()).collect(),
                    last: u.last,
                    allowed: self.allowed.get(p).is_some_and(|a| !a.is_empty()),
                }
            })
            .collect();
        rows.sort_by(|a, b| b.last.cmp(&a.last).then(a.name.cmp(&b.name)));
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn prog(pid: u32) -> Program {
        Program { pid, start: 7, path: PathBuf::from(format!("/usr/bin/prog{pid}")) }
    }

    #[test]
    fn allow_and_deny_last_until_the_lock() {
        let mut g = Gate::default();
        let (a, b) = (prog(1), prog(2));
        assert_eq!(g.decide(&a, Service::Git), Decision::Ask);
        g.answer(&a, Service::Git, true);
        g.answer(&b, Service::Git, false);
        assert_eq!(g.decide(&a, Service::Git), Decision::Allowed);
        assert_eq!(g.decide(&a, Service::Mail), Decision::Ask, "one service at a time");
        assert_eq!(g.decide(&b, Service::Git), Decision::Denied, "not asked again");
        g.lock();
        assert_eq!(g.decide(&a, Service::Git), Decision::Ask);
        assert_eq!(g.decide(&b, Service::Git), Decision::Ask);
    }

    #[test]
    fn asking_is_limited() {
        let mut g = Gate::default();
        let a = prog(1);
        g.begin_ask(&a, 100).unwrap();
        assert!(g.begin_ask(&a, 100).is_err(), "one question waiting per program");
        g.end_ask(&a, false);
        // allowed ones do not count
        for t in 101..110 {
            g.begin_ask(&a, t).unwrap();
            g.end_ask(&a, true);
        }
        g.begin_ask(&a, 111).unwrap();
        g.end_ask(&a, false);
        g.begin_ask(&a, 112).unwrap();
        g.end_ask(&a, false);
        assert!(g.begin_ask(&a, 113).is_err(), "a fourth said no to in a minute");
        assert!(g.begin_ask(&a, 150).is_err(), "quiet for a minute after");
        g.begin_ask(&a, 200).unwrap();
        // the same file started again is the same program asking
        let again = Program { pid: 2, start: 9, path: a.path.clone() };
        g.begin_ask(&again, 201).unwrap_err();
        g.end_ask(&a, true);
        for i in 10..10 + MOST_WAITING as u32 {
            g.begin_ask(&prog(i), 300).unwrap();
        }
        assert_eq!(g.begin_ask(&prog(99), 300).unwrap_err(), "too many programs are waiting for an answer");
        // all programs together, said no to: at most twenty a minute
        let mut g = Gate::default();
        for i in 0..MOST_ASKS_A_MINUTE_IN_ALL as u32 {
            g.begin_ask(&prog(i), 400).unwrap();
            g.end_ask(&prog(i), false);
        }
        assert_eq!(g.begin_ask(&prog(77), 401).unwrap_err(), "programs asked too often: try again in a minute");
    }

    #[test]
    fn stop_and_the_list() {
        let mut g = Gate::default();
        let (a, b) = (prog(1), prog(2));
        g.answer(&a, Service::Git, true);
        g.used(&a, Service::Git, 50);
        g.used(&b, Service::Files, 60);
        let rows = g.rows();
        assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["prog2", "prog1"]);
        assert!(rows[1].allowed && !rows[0].allowed);
        assert_eq!(rows[1].services, ["Git"]);
        assert!(g.stop(&b.key()).is_none(), "nothing to stop");
        assert_eq!(g.stop(&a.key()), Some(a.clone()));
        assert!(!g.allowed(&a, Service::Git));
        assert!(!g.rows().iter().any(|r| r.allowed));
        g.answer(&a, Service::Git, true);
        g.forget_ended(|_| false);
        assert!(!g.allowed(&a, Service::Git));
    }
}
