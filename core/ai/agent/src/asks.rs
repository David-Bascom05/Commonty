//! Queued asks (docs/design/ai.md, Agent, cloud sessions): when a call needs
//! the member and nobody is there, the ask waits here and the member is
//! told by a notification that carries no content. An ask is answered once,
//! only by the id the member was given, and expires unanswered as a refusal:
//! silence never runs a call.
use crate::Answer;
use std::collections::BTreeMap;

pub const MAX_WAITING: usize = 32;
/// seconds an ask waits for the member
pub const WAITS: u64 = 24 * 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub id: String,
    pub call_id: String,
    /// what the member is shown when they open it, not what a notification says
    pub summary: String,
    pub since: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    TooMany,
    Unknown,
}

#[derive(Debug, Default)]
pub struct Asks {
    waiting: BTreeMap<String, Waiting>,
    next: u64,
}

impl Asks {
    /// Keep an ask; the id returned is the only way to answer it
    pub fn keep(&mut self, call_id: &str, summary: &str, now: u64) -> Result<String, Refused> {
        if self.waiting.len() >= MAX_WAITING {
            return Err(Refused::TooMany);
        }
        self.next += 1;
        let id = format!("ask-{}-{}", now, self.next);
        self.waiting.insert(id.clone(), Waiting { id: id.clone(), call_id: call_id.into(), summary: summary.chars().take(500).collect(), since: now });
        Ok(id)
    }

    pub fn list(&self) -> impl Iterator<Item = &Waiting> {
        self.waiting.values()
    }

    /// The member's answer, once; a `Later` answer keeps it waiting
    pub fn answer(&mut self, id: &str, a: Answer) -> Result<Option<Waiting>, Refused> {
        if !self.waiting.contains_key(id) {
            return Err(Refused::Unknown);
        }
        if a == Answer::Later {
            return Ok(None);
        }
        Ok(self.waiting.remove(id))
    }

    /// Asks that waited too long: each is a refusal, never a yes
    pub fn expire(&mut self, now: u64) -> Vec<Waiting> {
        let old: Vec<String> = self.waiting.values().filter(|w| now.saturating_sub(w.since) >= WAITS).map(|w| w.id.clone()).collect();
        old.iter().filter_map(|id| self.waiting.remove(id)).collect()
    }
}

/// What a notification says: that something waits, never what it is
pub fn notification(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "One request is waiting for you.".into(),
        n => format!("{n} requests are waiting for you."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ask_is_answered_once_by_its_own_id() {
        let mut a = Asks::default();
        let id = a.keep("c1", "run make", 100).unwrap();
        assert_eq!(a.answer("ask-guess", Answer::Yes), Err(Refused::Unknown));
        assert_eq!(a.answer(&id, Answer::Yes).unwrap().unwrap().call_id, "c1");
        assert_eq!(a.answer(&id, Answer::Yes), Err(Refused::Unknown), "never twice");
    }

    #[test]
    fn later_keeps_it_waiting_and_silence_expires_as_a_refusal() {
        let mut a = Asks::default();
        let id = a.keep("c1", "x", 100).unwrap();
        assert_eq!(a.answer(&id, Answer::Later), Ok(None));
        assert_eq!(a.list().count(), 1);
        assert!(a.expire(100 + WAITS - 1).is_empty());
        let gone = a.expire(100 + WAITS);
        assert_eq!(gone.len(), 1);
        assert_eq!(a.answer(&id, Answer::Yes), Err(Refused::Unknown), "an expired ask cannot be said yes to");
    }

    #[test]
    fn the_queue_is_bounded_and_the_notification_names_nothing() {
        let mut a = Asks::default();
        for i in 0..MAX_WAITING {
            a.keep(&format!("c{i}"), "x", 1).unwrap();
        }
        assert_eq!(a.keep("c", "x", 1), Err(Refused::TooMany));
        assert_eq!(notification(1), "One request is waiting for you.");
        assert!(notification(3).starts_with("3 requests"));
        let long = "é".repeat(2000);
        let mut b = Asks::default();
        b.keep("c", &long, 1).unwrap();
        assert_eq!(b.list().next().unwrap().summary.chars().count(), 500);
    }
}
