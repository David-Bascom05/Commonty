//! One queue per device or box, by class, and the resident set
//! (dictation.md, Shared runtime, Scheduling; docs/design/ai.md). A job
//! takes a permit for one of the backend's slots; a waiting job of a higher
//! class always goes first, so interactive work never waits behind
//! background work, and background work starts only when nothing else
//! waits. The resident set keeps models loaded while used and decides
//! what to unload to make room, or after five idle minutes.
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// automatic transcripts, subtitles, indexing: mains power, never while
    /// anything interactive runs
    Background = 0,
    /// clean-up, a requested transcript, an embedding for a search
    Foreground = 1,
    /// dictation, a chat answer being read
    Interactive = 2,
}

struct State {
    slots: u32,
    busy: u32,
    /// waiting jobs per class
    waiting: BTreeMap<Class, u32>,
    interactive_running: u32,
}

pub struct Scheduler {
    state: Mutex<State>,
    turn: Condvar,
}

pub struct Permit {
    s: Arc<Scheduler>,
    class: Class,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut st = self.s.state.lock().unwrap_or_else(|e| e.into_inner());
        st.busy -= 1;
        if self.class == Class::Interactive {
            st.interactive_running -= 1;
        }
        drop(st);
        self.s.turn.notify_all();
    }
}

impl Scheduler {
    pub fn new(slots: u32) -> Arc<Scheduler> {
        Arc::new(Scheduler {
            state: Mutex::new(State { slots: slots.max(1), busy: 0, waiting: BTreeMap::new(), interactive_running: 0 }),
            turn: Condvar::new(),
        })
    }

    fn may_start(st: &State, class: Class) -> bool {
        if st.busy >= st.slots {
            return false;
        }
        if st.waiting.range(class..).any(|(c, n)| *c > class && *n > 0) {
            return false;
        }
        !(class == Class::Background && st.interactive_running > 0)
    }

    /// Waits for a slot, at most `wait`; none if it did not come
    pub fn acquire(self: &Arc<Self>, class: Class, wait: Duration) -> Option<Permit> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *st.waiting.entry(class).or_default() += 1;
        let deadline = std::time::Instant::now() + wait;
        loop {
            if Self::may_start(&st, class) {
                *st.waiting.get_mut(&class).unwrap() -= 1;
                st.busy += 1;
                if class == Class::Interactive {
                    st.interactive_running += 1;
                }
                return Some(Permit { s: self.clone(), class });
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                *st.waiting.get_mut(&class).unwrap() -= 1;
                drop(st);
                self.turn.notify_all();
                return None;
            }
            st = self.turn.wait_timeout(st, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    pub fn try_acquire(self: &Arc<Self>, class: Class) -> Option<Permit> {
        self.acquire(class, Duration::ZERO)
    }

    /// Slots in use, and waiting per class
    pub fn load(&self) -> (u32, u32, Vec<(Class, u32)>) {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (st.busy, st.slots, st.waiting.iter().map(|(c, n)| (*c, *n)).collect())
    }
}

/// Models kept loaded, by file hash
#[derive(Debug, Clone, PartialEq)]
pub struct Resident {
    pub sha256: String,
    pub bytes: u64,
    pub last_used: u64,
    pub in_use: bool,
}

pub const IDLE_SECONDS: u64 = 5 * 60;

#[derive(Debug, Default)]
pub struct ResidentSet {
    pub budget: u64,
    pub loaded: Vec<Resident>,
}

impl ResidentSet {
    pub fn new(budget: u64) -> ResidentSet {
        ResidentSet { budget, loaded: vec![] }
    }

    fn used(&self) -> u64 {
        self.loaded.iter().map(|r| r.bytes).sum()
    }

    /// What to unload so `sha256` of `bytes` fits, least recently used
    /// first, never one in use; none if it cannot fit
    pub fn make_room(&self, sha256: &str, bytes: u64) -> Option<Vec<String>> {
        if self.loaded.iter().any(|r| r.sha256 == sha256) {
            return Some(vec![]);
        }
        if bytes > self.budget {
            return None;
        }
        let mut free = self.budget.saturating_sub(self.used());
        let mut idle: Vec<&Resident> = self.loaded.iter().filter(|r| !r.in_use).collect();
        idle.sort_by_key(|r| r.last_used);
        let mut out = vec![];
        for r in idle {
            if free >= bytes {
                break;
            }
            free += r.bytes;
            out.push(r.sha256.clone());
        }
        (free >= bytes).then_some(out)
    }

    pub fn loaded_now(&mut self, sha256: &str, bytes: u64, now: u64) {
        self.loaded.retain(|r| r.sha256 != sha256);
        self.loaded.push(Resident { sha256: sha256.into(), bytes, last_used: now, in_use: false });
    }

    pub fn unloaded(&mut self, sha256: &str) {
        self.loaded.retain(|r| r.sha256 != sha256);
    }

    pub fn using(&mut self, sha256: &str, in_use: bool, now: u64) {
        if let Some(r) = self.loaded.iter_mut().find(|r| r.sha256 == sha256) {
            r.in_use = in_use;
            r.last_used = now;
        }
    }

    /// Idle five minutes, or the system short of memory: these go
    pub fn to_unload(&self, now: u64, pressure: bool) -> Vec<String> {
        self.loaded
            .iter()
            .filter(|r| !r.in_use && (pressure || now.saturating_sub(r.last_used) >= IDLE_SECONDS))
            .map(|r| r.sha256.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc;
    use std::thread;

    #[test]
    fn interactive_goes_ahead_of_waiting_background() {
        let s = Scheduler::new(1);
        let first = s.try_acquire(Class::Foreground).unwrap();
        let order = Arc::new(Mutex::new(Vec::new()));
        let (ready_tx, ready_rx) = mpsc::channel();
        let mut hs = vec![];
        for class in [Class::Background, Class::Interactive] {
            let (s, order, ready_tx) = (s.clone(), order.clone(), ready_tx.clone());
            hs.push(thread::spawn(move || {
                // registered as waiting before the slot frees
                let s2 = s.clone();
                let h = thread::spawn(move || {
                    let p = s2.acquire(class, Duration::from_secs(10)).unwrap();
                    order.lock().unwrap().push(class);
                    drop(p);
                });
                ready_tx.send(()).unwrap();
                h.join().unwrap();
            }));
        }
        ready_rx.recv().unwrap();
        ready_rx.recv().unwrap();
        // both are waiting once the load says so
        while s.load().2.iter().map(|(_, n)| n).sum::<u32>() < 2 {
            thread::yield_now();
        }
        drop(first);
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(*order.lock().unwrap(), vec![Class::Interactive, Class::Background]);
    }

    #[test]
    fn background_never_starts_while_interactive_runs() {
        let s = Scheduler::new(4);
        let i = s.try_acquire(Class::Interactive).unwrap();
        assert!(s.try_acquire(Class::Background).is_none());
        assert!(s.try_acquire(Class::Foreground).is_some());
        drop(i);
        assert!(s.try_acquire(Class::Background).is_some());
    }

    #[test]
    fn slots_bound_what_runs_at_once() {
        let s = Scheduler::new(2);
        let running = Arc::new(AtomicU32::new(0));
        let most = Arc::new(AtomicU32::new(0));
        let hs: Vec<_> = (0..8)
            .map(|_| {
                let (s, running, most) = (s.clone(), running.clone(), most.clone());
                thread::spawn(move || {
                    let _p = s.acquire(Class::Foreground, Duration::from_secs(10)).unwrap();
                    let n = running.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(n, Ordering::SeqCst);
                    thread::yield_now();
                    running.fetch_sub(1, Ordering::SeqCst);
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
        assert!(most.load(Ordering::SeqCst) <= 2);
        assert_eq!(s.load().0, 0);
    }

    #[test]
    fn a_wait_that_runs_out_gives_none_and_leaves_no_waiter() {
        let s = Scheduler::new(1);
        let _p = s.try_acquire(Class::Interactive).unwrap();
        assert!(s.acquire(Class::Interactive, Duration::from_millis(5)).is_none());
        assert_eq!(s.load().2.iter().map(|(_, n)| n).sum::<u32>(), 0);
    }

    #[test]
    fn the_resident_set_unloads_least_recent_idle_models_and_never_one_in_use() {
        let mut r = ResidentSet::new(10);
        r.loaded_now("a", 4, 1);
        r.loaded_now("b", 4, 2);
        r.using("a", true, 3);
        assert_eq!(r.make_room("c", 4), Some(vec!["b".to_string()]));
        assert_eq!(r.make_room("c", 7), None);
        assert_eq!(r.make_room("a", 4), Some(vec![]));
        assert_eq!(r.make_room("big", 11), None);
        r.using("a", false, 3);
        assert!(r.to_unload(1 + IDLE_SECONDS, false).is_empty());
        assert_eq!(r.to_unload(2 + IDLE_SECONDS, false), vec!["b".to_string()]);
        assert_eq!(r.to_unload(4, true), vec!["a".to_string(), "b".to_string()]);
    }
}
