//! Whose turn it is to ask a box over the transport. At most PLACES requests
//! are open to one box; the others wait here, those somebody waits for first,
//! the small ones of them before the large. Background work has one place at
//! most, so a request somebody waits for always has another to come to.
//!
//! Waiting is no error while the box answers. One that falls silent fails
//! everyone who waits for it at once: each goes on to its next route when it
//! would have, had it asked by itself.

use commonty_transport::NodeKey;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PLACES: usize = crate::resource::PER_CONNECTION;
// turns given to others, at most, while background work waits for one
const OTHERS_FIRST: u32 = 8;
// a connection on which nothing is answered for this long is given up for a new one
const SAYS_NOTHING: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// somebody waits for it, and it is soon done
    Small,
    /// somebody waits for it
    Large,
    /// nobody does: a sync, a repair
    Background,
}

type Told = Result<Turn, String>;

#[derive(Default)]
struct Line {
    open: usize,
    background: usize,
    passed: u32,
    waiting: [VecDeque<SyncSender<Told>>; 3],
    // signs of life: answers that came to any request, and refusals
    answers: u64,
    // since when none was answered, on the connection there is
    refusing: Option<Instant>,
}

impl Line {
    // who is next, its place taken; None when nobody can have one now
    fn next(&mut self, shared: bool) -> Option<(SyncSender<Told>, Class)> {
        if self.open >= PLACES {
            return None;
        }
        let [small, large, background] = &mut self.waiting;
        let late = !background.is_empty() && (shared || self.background == 0);
        let first = if late && self.passed >= OTHERS_FIRST { None } else { small.pop_front().map(|t| (t, Class::Small)).or_else(|| large.pop_front().map(|t| (t, Class::Large))) };
        let next = match first {
            Some(n) => {
                self.passed = if late { self.passed + 1 } else { 0 };
                n
            }
            None if late => {
                self.passed = 0;
                self.background += 1;
                (background.pop_front()?, Class::Background)
            }
            None => return None,
        };
        self.open += 1;
        Some(next)
    }
}

pub struct Turns {
    lines: Mutex<HashMap<NodeKey, Line>>,
    // whether background work may have every place: where all work is
    // background (a box), nobody is kept waiting by it. Asked each time: an
    // app says what it is after its link is made
    shared: fn() -> bool,
}

/// A place among the requests open to one box, given back when dropped
pub struct Turn {
    turns: Arc<Turns>,
    key: NodeKey,
    class: Class,
    // the answers there had been when it began
    answers: u64,
}

impl Turns {
    pub fn new(shared: fn() -> bool) -> Arc<Turns> {
        Arc::new(Turns { lines: Mutex::default(), shared })
    }

    fn line<T>(&self, key: &NodeKey, f: impl FnOnce(&mut Line) -> T) -> T {
        f(self.lines.lock().unwrap_or_else(|e| e.into_inner()).entry(*key).or_default())
    }

    /// Waits for a place, as long as the box answers those who have one
    pub fn take(self: &Arc<Turns>, key: &NodeKey, class: Class) -> io::Result<Turn> {
        let (tell, told) = sync_channel(1);
        self.line(key, |l| l.waiting[class as usize].push_back(tell));
        self.give(key);
        match told.recv() {
            Ok(Ok(turn)) => Ok(turn),
            Ok(Err(why)) => Err(io::Error::new(io::ErrorKind::NotConnected, why)),
            Err(_) => Err(io::Error::new(io::ErrorKind::NotConnected, "no turn")),
        }
    }

    // the free places given to those who wait; told with the lock let go,
    // since a turn nobody takes gives its place back
    fn give(self: &Arc<Turns>, key: &NodeKey) {
        let shared = (self.shared)();
        while let Some((next, class, answers)) = self.line(key, |l| l.next(shared).map(|(t, c)| (t, c, l.answers))) {
            let _ = next.send(Ok(Turn { turns: self.clone(), key: *key, class, answers }));
        }
    }

    /// How many wait for a place
    pub fn waiting(&self, key: &NodeKey) -> usize {
        self.line(key, |l| l.waiting.iter().map(VecDeque::len).sum())
    }
}

impl Turn {
    /// The box answered it
    pub fn answered(&self) {
        self.turns.line(&self.key, |l| {
            l.answers += 1;
            l.refusing = None;
        });
    }

    /// It ended with nothing said. Whether none was answered for so long that
    /// the connection is better given up
    pub fn untaken(&self) -> bool {
        self.turns.line(&self.key, |l| {
            l.answers += 1;
            let long = l.refusing.get_or_insert_with(Instant::now).elapsed() >= SAYS_NOTHING;
            if long {
                l.refusing = None;
            }
            long
        })
    }

    /// No answer came. When none came to anyone since it began, the box is
    /// silent, and nobody waits for it any longer
    pub fn failed(&self, why: &io::Error) {
        let left = self.turns.line(&self.key, |l| if l.answers == self.answers { std::mem::take(&mut l.waiting) } else { Default::default() });
        for w in left.into_iter().flatten() {
            let _ = w.send(Err(format!("the box does not answer: {why}")));
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.turns.line(&self.key, |l| {
            l.open -= 1;
            if self.class == Class::Background {
                l.background -= 1;
            }
        });
        self.turns.clone().give(&self.key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, Sender};

    const BOX: NodeKey = NodeKey([7; 32]);

    // asks in its own thread, says when it has its turn, keeps it until told
    fn ask(t: &Arc<Turns>, class: Class, name: &'static str, said: &Sender<(&'static str, Option<Turn>)>) {
        let (before, turns, said) = (t.waiting(&BOX), t.clone(), said.clone());
        std::thread::spawn(move || said.send((name, turns.take(&BOX, class).ok())));
        // in the order they were asked: each stands in line before the next
        let began = Instant::now();
        while t.waiting(&BOX) == before && began.elapsed() < Duration::from_millis(50) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn next(r: &Receiver<(&'static str, Option<Turn>)>) -> (&'static str, Option<Turn>) {
        r.recv_timeout(Duration::from_secs(10)).expect("nobody had a turn")
    }

    #[test]
    fn who_is_waited_for_goes_first_and_background_work_leaves_a_place() {
        let t = Turns::new(|| false);
        let (said, r) = channel();
        ask(&t, Class::Background, "sync 1", &said);
        ask(&t, Class::Background, "sync 2", &said);
        let sync = next(&r);
        assert_eq!((sync.0, t.waiting(&BOX)), ("sync 1", 1), "the second place is kept for people");
        ask(&t, Class::Large, "large 1", &said);
        let large = next(&r);
        ask(&t, Class::Large, "large 2", &said);
        ask(&t, Class::Small, "small", &said);
        assert_eq!((large.0, t.waiting(&BOX)), ("large 1", 3));
        drop(large);
        let small = next(&r);
        assert_eq!(small.0, "small");
        drop(small);
        assert_eq!(next(&r).0, "large 2");
        drop(sync);
        assert_eq!(next(&r).0, "sync 2");
    }

    #[test]
    fn background_work_is_not_put_off_for_ever() {
        let t = Turns::new(|| false);
        let (said, r) = channel();
        let held = [t.take(&BOX, Class::Large).unwrap(), t.take(&BOX, Class::Large).unwrap()];
        ask(&t, Class::Background, "sync", &said);
        for _ in 0..20 {
            ask(&t, Class::Small, "small", &said);
        }
        let [a, _b] = held;
        drop(a);
        let order: Vec<&str> = (0..21).map(|_| next(&r).0).collect();
        assert_eq!(order.iter().position(|n| *n == "sync"), Some(OTHERS_FIRST as usize), "{order:?}");
    }

    #[test]
    fn a_silent_box_keeps_nobody_waiting_and_one_that_answers_does() {
        let t = Turns::new(|| false);
        let (said, r) = channel();
        let none = io::Error::other("no answer");
        let (a, b) = (t.take(&BOX, Class::Large).unwrap(), t.take(&BOX, Class::Large).unwrap());
        ask(&t, Class::Small, "one", &said);
        // another request was answered meanwhile: the box is there
        a.answered();
        b.failed(&none);
        assert_eq!(t.waiting(&BOX), 1);
        drop(b);
        let (_, one) = next(&r);
        let one = one.expect("its turn");
        ask(&t, Class::Small, "two", &said);
        ask(&t, Class::Background, "three", &said);
        one.failed(&none);
        assert!(next(&r).1.is_none() && next(&r).1.is_none());
        assert_eq!(t.waiting(&BOX), 0);
    }
}
