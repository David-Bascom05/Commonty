//! Questions to the person: how often a program or a key may put one, and a
//! question that waits on their devices when nobody is at the asker's side.
//! Silence is no.

use std::collections::{BTreeMap, BTreeSet};

pub const MOST_WAITING: usize = 16;
pub const MOST_ASKS_A_MINUTE: usize = 3;
/// all askers together, said no to or left unanswered
pub const MOST_ASKS_A_MINUTE_IN_ALL: usize = 20;
pub const QUIET_SECS: u64 = 60;
/// How long a queued question waits for an answer.
pub const ASK_LASTS: u64 = 24 * 60 * 60;

/// How often askers may ask: at most one question waiting each, at most
/// [`MOST_ASKS_A_MINUTE`] said no to or left unanswered, then a quiet minute.
#[derive(Debug)]
pub struct Limits<K> {
    asked: BTreeMap<K, Vec<u64>>,
    quiet: BTreeMap<K, u64>,
    waiting: BTreeSet<K>,
    asked_all: Vec<u64>,
}

impl<K> Default for Limits<K> {
    fn default() -> Self {
        Limits { asked: BTreeMap::new(), quiet: BTreeMap::new(), waiting: BTreeSet::new(), asked_all: Vec::new() }
    }
}

impl<K: Ord + Clone> Limits<K> {
    /// A question may be put to the person for `k`, now: it is counted, and
    /// waits until [`Limits::end`]. Why not, otherwise
    pub fn begin(&mut self, k: &K, now: u64) -> Result<(), &'static str> {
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

    /// The question is over. One the person allowed does not count against the
    /// asker: only those said no to or left unanswered do
    pub fn end(&mut self, k: &K, allowed: bool) {
        self.waiting.remove(k);
        if allowed {
            if let Some(t) = self.asked.get_mut(k) {
                t.pop();
            }
            self.asked_all.pop();
        }
    }

    /// Counts start over (locking); questions still up stay counted as waiting
    pub fn forget(&mut self) {
        self.asked.clear();
        self.quiet.clear();
        self.asked_all.clear();
    }
}

/// A question waiting on the person's devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    /// Who asks: a key's id.
    pub asker: String,
    /// What, as shown.
    pub what: String,
    pub ends: u64,
    pub answer: Option<bool>,
}

#[derive(Debug, Default)]
pub struct Queue {
    next: u64,
    open: BTreeMap<u64, Queued>,
    limits: Limits<String>,
}

impl Queue {
    pub fn post(&mut self, asker: &str, what: &str, now: u64) -> Result<u64, &'static str> {
        self.expire(now);
        self.limits.begin(&asker.to_string(), now)?;
        self.next += 1;
        let q = Queued { asker: asker.into(), what: what.into(), ends: now.saturating_add(ASK_LASTS), answer: None };
        self.open.insert(self.next, q);
        Ok(self.next)
    }

    pub fn waiting(&self, now: u64) -> impl Iterator<Item = (u64, &Queued)> {
        self.open.iter().filter(move |(_, q)| q.answer.is_none() && now < q.ends).map(|(i, q)| (*i, q))
    }

    /// The person's answer: taken once, and only in time.
    pub fn answer(&mut self, id: u64, yes: bool, now: u64) -> bool {
        match self.open.get_mut(&id) {
            Some(q) if q.answer.is_none() && now < q.ends => {
                q.answer = Some(yes);
                self.limits.end(&q.asker, yes);
                true
            }
            _ => false,
        }
    }

    /// The asker takes the answer, once. None: still waiting. A question past
    /// its end, or unknown, or already taken, is a no.
    pub fn take(&mut self, asker: &str, id: u64, now: u64) -> Option<bool> {
        match self.open.get(&id) {
            Some(q) if q.asker == asker && q.answer.is_none() && now < q.ends => None,
            Some(q) if q.asker == asker => {
                let yes = q.answer == Some(true) && now < q.ends;
                self.close(id);
                Some(yes)
            }
            _ => Some(false),
        }
    }

    /// A cancelled key's questions go with it.
    pub fn stop(&mut self, asker: &str) {
        let ids: Vec<u64> = self.open.iter().filter(|(_, q)| q.asker == asker).map(|(i, _)| *i).collect();
        ids.into_iter().for_each(|i| self.close(i));
    }

    /// A question that is about nothing any more.
    pub fn close(&mut self, id: u64) {
        if let Some(q) = self.open.remove(&id) {
            if q.answer.is_none() {
                self.limits.end(&q.asker, false);
            }
        }
    }

    fn expire(&mut self, now: u64) {
        let over: Vec<u64> = self.open.iter().filter(|(_, q)| now >= q.ends).map(|(i, _)| *i).collect();
        over.into_iter().for_each(|i| self.close(i));
    }
}
