//! The box's queue (docs/design/ai.md, Queueing and scheduling on a box;
//! Abuse limits; The box owner's view). Classes, highest first: owner,
//! family, earned, base. A free slot goes to the highest class waiting;
//! nothing running is ever cut. Within a class, sessions take turns by the
//! output tokens they were served, so one member's long answers do not
//! starve another's. Base requests run only in a slot nothing higher
//! wants (answer 3). Others are held to the owner's cap; the owner never
//! is. A session's requests go to the slot it had, and a slot another
//! session used is cleared first.
use commonty_ai::allowance::Class;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

/// Fleet settings' abuse limits, for community requests
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub concurrent_per_session: u32,
    pub context: u32,
    pub output: u32,
    pub per_minute: u32,
    pub images: u32,
    pub queue: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { concurrent_per_session: 2, context: 32_768, output: 8192, per_minute: 20, images: 8, queue: 256 }
    }
}

/// The owner's cap on sharing (answer 7): on by default, all of it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cap {
    Off,
    All,
    Half,
    Quarter,
    /// 00:00 to 07:00 in the box's time zone
    Night,
}

impl Cap {
    /// Slots others may hold at `hour` (0-23, box time)
    pub fn for_others(self, slots: u32, hour: u32) -> u32 {
        match self {
            Cap::Off => 0,
            Cap::All => slots,
            Cap::Half => (slots / 2).max(1),
            Cap::Quarter => (slots / 4).max(1),
            Cap::Night => if hour < 7 { slots } else { 0 },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub id: u64,
    pub class: Class,
    /// the random id a device picks per chat per day
    pub session: [u8; 16],
    pub context: u32,
    pub output: u32,
    pub images: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    TooLong,
    TooMuchOutput,
    TooManyImages,
    SessionBusy,
    TooFast,
    QueueFull,
    NotShared,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub id: u64,
    pub slot: u32,
    /// another session used this slot: clear it first
    pub clear: bool,
}

#[derive(Default)]
struct Session {
    running: u32,
    served: u64,
    recent: VecDeque<u64>,
}

pub struct Queue {
    pub limits: Limits,
    pub cap: Cap,
    pub family_allowed: bool,
    slots: Vec<Option<(u64, [u8; 16], Class)>>,
    last: Vec<Option<[u8; 16]>>,
    waiting: Vec<Asked>,
    sessions: BTreeMap<[u8; 16], Session>,
}

impl Queue {
    pub fn new(slots: u32, limits: Limits, cap: Cap) -> Queue {
        let n = slots.max(1) as usize;
        Queue { limits, cap, family_allowed: true, slots: vec![None; n], last: vec![None; n], waiting: vec![], sessions: BTreeMap::new() }
    }

    fn others(c: Class) -> bool {
        matches!(c, Class::Earned | Class::Base)
    }

    /// Checked on arrival; queued, or refused with why. `now` in seconds
    pub fn ask(&mut self, a: Asked, now: u64, hour: u32) -> Result<usize, Refused> {
        let community = Self::others(a.class) || (a.class == Class::Family && !self.family_allowed);
        if a.class == Class::Family && !self.family_allowed {
            return Err(Refused::NotShared);
        }
        if community {
            if self.cap.for_others(self.slots.len() as u32, hour) == 0 {
                return Err(Refused::NotShared);
            }
            if a.context > self.limits.context {
                return Err(Refused::TooLong);
            }
            if a.output > self.limits.output {
                return Err(Refused::TooMuchOutput);
            }
            if a.images > self.limits.images {
                return Err(Refused::TooManyImages);
            }
            let s = self.sessions.entry(a.session).or_default();
            while s.recent.front().is_some_and(|t| now.saturating_sub(*t) >= 60) {
                s.recent.pop_front();
            }
            if s.recent.len() as u32 >= self.limits.per_minute {
                return Err(Refused::TooFast);
            }
            let queued = self.waiting.iter().filter(|w| w.session == a.session).count() as u32;
            if s.running + queued >= self.limits.concurrent_per_session {
                return Err(Refused::SessionBusy);
            }
            s.recent.push_back(now);
        }
        if self.waiting.len() >= self.limits.queue {
            return Err(Refused::QueueFull);
        }
        self.waiting.push(a);
        Ok(self.waiting.len())
    }

    fn held_by_others(&self) -> u32 {
        self.slots.iter().flatten().filter(|(_, _, c)| Self::others(*c)).count() as u32
    }

    /// The next request to start, if a slot is free and one may take it
    pub fn next(&mut self, hour: u32) -> Option<Start> {
        let free = self.slots.iter().position(Option::is_none)?;
        let room_for_others = self.held_by_others() < self.cap.for_others(self.slots.len() as u32, hour);
        let top = self.waiting.iter().filter(|w| !Self::others(w.class) || room_for_others).map(|w| w.class).max()?;
        // within the class: the session served least, then the oldest
        let pick = self
            .waiting
            .iter()
            .enumerate()
            .filter(|(_, w)| w.class == top && (!Self::others(w.class) || room_for_others))
            .min_by_key(|(i, w)| (self.sessions.get(&w.session).map_or(0, |s| s.served), *i))
            .map(|(i, _)| i)?;
        let a = self.waiting.remove(pick);
        // the session's own slot if free, else any free one
        let slot = self.last.iter().enumerate().position(|(i, l)| *l == Some(a.session) && self.slots[i].is_none()).unwrap_or(free);
        let clear = self.last[slot].is_some_and(|s| s != a.session);
        self.slots[slot] = Some((a.id, a.session, a.class));
        self.last[slot] = Some(a.session);
        self.sessions.entry(a.session).or_default().running += 1;
        Some(Start { id: a.id, slot: slot as u32, clear })
    }

    /// A request finished: its slot frees, its session is charged its output
    pub fn done(&mut self, id: u64, output: u32) {
        for s in self.slots.iter_mut() {
            if let Some((rid, session, _)) = *s {
                if rid == id {
                    *s = None;
                    let ses = self.sessions.entry(session).or_default();
                    ses.running = ses.running.saturating_sub(1);
                    ses.served += u64::from(output);
                }
            }
        }
    }

    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Counts per class for the controller: never a session or a request
    pub fn counts(&self) -> BTreeMap<String, u32> {
        let mut out = BTreeMap::new();
        for w in &self.waiting {
            *out.entry(format!("{:?}", w.class).to_lowercase()).or_default() += 1;
        }
        out.insert("free".into(), self.slots.iter().filter(|s| s.is_none()).count() as u32);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(id: u64, class: Class, s: u8) -> Asked {
        Asked { id, class, session: [s; 16], context: 4096, output: 1024, images: 0 }
    }

    #[test]
    fn the_owner_goes_first_and_base_takes_only_what_is_left() {
        let mut q = Queue::new(1, Limits::default(), Cap::All);
        q.ask(ask(1, Class::Base, 1), 0, 12).unwrap();
        q.ask(ask(2, Class::Earned, 2), 0, 12).unwrap();
        q.ask(ask(3, Class::Owner, 3), 0, 12).unwrap();
        assert_eq!(q.next(12).unwrap().id, 3);
        assert!(q.next(12).is_none(), "nothing running is cut");
        q.done(3, 10);
        assert_eq!(q.next(12).unwrap().id, 2);
        q.done(2, 10);
        assert_eq!(q.next(12).unwrap().id, 1);
    }

    #[test]
    fn a_half_cap_holds_others_to_half_the_slots_and_never_the_owner() {
        let mut q = Queue::new(4, Limits::default(), Cap::Half);
        for i in 0..3 {
            q.ask(ask(i, Class::Earned, i as u8), 0, 12).unwrap();
        }
        q.ask(ask(9, Class::Owner, 9), 0, 12).unwrap();
        let started: Vec<u64> = std::iter::from_fn(|| q.next(12).map(|s| s.id)).collect();
        assert_eq!(started, vec![9, 0, 1], "the third of four slots for others is refused while the owner still runs");
        assert_eq!(q.waiting(), 1);
    }

    #[test]
    fn sharing_off_or_night_only_refuses_others_by_day() {
        let mut q = Queue::new(2, Limits::default(), Cap::Off);
        assert_eq!(q.ask(ask(1, Class::Earned, 1), 0, 3), Err(Refused::NotShared));
        assert!(q.ask(ask(2, Class::Owner, 2), 0, 3).is_ok());
        let mut q = Queue::new(2, Limits::default(), Cap::Night);
        assert!(q.ask(ask(1, Class::Earned, 1), 0, 3).is_ok());
        assert_eq!(q.ask(ask(2, Class::Earned, 2), 0, 12), Err(Refused::NotShared));
    }

    #[test]
    fn sessions_take_turns_by_output_served() {
        let mut q = Queue::new(1, Limits::default(), Cap::All);
        q.ask(ask(1, Class::Earned, 1), 0, 12).unwrap();
        let s = q.next(12).unwrap();
        q.done(s.id, 5000);
        q.ask(ask(2, Class::Earned, 1), 1, 12).unwrap();
        q.ask(ask(3, Class::Earned, 2), 1, 12).unwrap();
        assert_eq!(q.next(12).unwrap().id, 3, "the session served less goes first");
    }

    #[test]
    fn a_slot_another_session_used_is_cleared_and_a_session_keeps_its_slot() {
        let mut q = Queue::new(2, Limits::default(), Cap::All);
        q.ask(ask(1, Class::Earned, 1), 0, 12).unwrap();
        let a = q.next(12).unwrap();
        assert!(!a.clear);
        q.done(1, 1);
        q.ask(ask(2, Class::Earned, 2), 0, 12).unwrap();
        let b = q.next(12).unwrap();
        assert!(b.clear && b.slot == a.slot, "a fresh session in a used slot clears it first");
        q.done(2, 1);
        q.ask(ask(3, Class::Earned, 2), 0, 12).unwrap();
        let c = q.next(12).unwrap();
        assert_eq!((c.slot, c.clear), (b.slot, false));
    }

    #[test]
    fn the_abuse_limits_hold_for_others() {
        let l = Limits::default();
        let mut q = Queue::new(4, l, Cap::All);
        let mut big = ask(1, Class::Earned, 1);
        big.context = l.context + 1;
        assert_eq!(q.ask(big, 0, 12), Err(Refused::TooLong));
        let mut out = ask(1, Class::Earned, 1);
        out.output = l.output + 1;
        assert_eq!(q.ask(out, 0, 12), Err(Refused::TooMuchOutput));
        let mut pics = ask(1, Class::Base, 1);
        pics.images = 9;
        assert_eq!(q.ask(pics, 0, 12), Err(Refused::TooManyImages));
        q.ask(ask(1, Class::Earned, 5), 0, 12).unwrap();
        q.ask(ask(2, Class::Earned, 5), 0, 12).unwrap();
        assert_eq!(q.ask(ask(3, Class::Earned, 5), 0, 12), Err(Refused::SessionBusy));
        // twenty a minute
        let mut q = Queue::new(64, Limits { concurrent_per_session: 100, ..l }, Cap::All);
        for i in 0..20 {
            q.ask(ask(i, Class::Earned, 7), 10, 12).unwrap();
        }
        assert_eq!(q.ask(ask(99, Class::Earned, 7), 30, 12), Err(Refused::TooFast));
        assert!(q.ask(ask(100, Class::Earned, 7), 70, 12).is_ok());
        // the owner is never held to them
        let mut owner = ask(5, Class::Owner, 1);
        owner.context = 1 << 20;
        assert!(q.ask(owner, 70, 12).is_ok());
    }

    #[test]
    fn counts_carry_no_session() {
        let mut q = Queue::new(2, Limits::default(), Cap::All);
        q.ask(ask(1, Class::Base, 1), 0, 12).unwrap();
        let c = q.counts();
        assert_eq!(c.get("base"), Some(&1));
        assert_eq!(c.get("free"), Some(&2));
    }
}
