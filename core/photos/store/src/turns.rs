//! Whose turn it is to be read from storage: a few at a time, what was asked
//! for last first. The scroll bar dragged through years asks for every month
//! it passes; read in that order, the month it stopped at came last (6.8 s
//! over a line of 50 Mbit/s, 20,000 photos, 2026-12-26).
use std::collections::HashMap;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// At once: some, for the wait on each answer; few, for they share the line
const MOST: usize = 3;

#[derive(Default)]
pub(crate) struct Turns { state: Mutex<State>, changed: Condvar }
#[derive(Default)]
struct State { asks: u64, reading: usize, waiting: HashMap<String, u64> }

/// A read under way; the next goes when it is dropped.
pub(crate) struct Turn<'a>(&'a Turns);

impl Turns {
    fn state(&self) -> MutexGuard<'_, State> { self.state.lock().unwrap_or_else(PoisonError::into_inner) }

    /// Asked for again: one that waits goes before all others now.
    pub fn again(&self, name: &str) {
        let mut s = self.state();
        s.asks += 1;
        let last = s.asks;
        if let Some(at) = s.waiting.get_mut(name) { *at = last; self.changed.notify_all(); }
    }

    /// Waits until it may be read. One caller a name at a time (`one_fetch`).
    pub fn wait(&self, name: &str) -> Turn<'_> {
        let mut s = self.state();
        s.asks += 1;
        let last = s.asks;
        s.waiting.insert(name.to_string(), last);
        while s.reading >= MOST || s.waiting.values().max() != s.waiting.get(name) {
            s = self.changed.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
        s.waiting.remove(name);
        s.reading += 1;
        // the one asked for before it may have a place too
        self.changed.notify_all();
        Turn(self)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.state().reading -= 1;
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn what_was_asked_for_last_is_read_first_and_few_at_once() {
        let t = Turns::default();
        let mut under_way: Vec<_> = (0..MOST).map(|i| t.wait(&format!("first {i}"))).collect();
        let (tell, told) = channel();
        std::thread::scope(|s| {
            for (n, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
                let (t, tell) = (&t, tell.clone());
                s.spawn(move || { let turn = t.wait(name); tell.send(name).unwrap(); drop(turn); });
                while t.state().waiting.len() <= n { std::thread::yield_now(); }
            }
            assert!(told.try_recv().is_err(), "none before one is done");
            t.again("b");
            t.again("not waiting");
            under_way.pop();
            assert_eq!(told.iter().take(4).collect::<Vec<_>>(), ["b", "d", "c", "a"]);
        });
        drop(under_way);
        let s = t.state();
        assert_eq!((s.reading, s.waiting.len()), (0, 0));
    }
}
