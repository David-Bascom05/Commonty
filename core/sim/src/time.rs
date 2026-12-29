use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Simulated milliseconds since the run began
pub type Time = u64;

struct Item<E>(Time, u64, E);
impl<E> PartialEq for Item<E> {
    fn eq(&self, o: &Item<E>) -> bool {
        (self.0, self.1) == (o.0, o.1)
    }
}
impl<E> Eq for Item<E> {}
impl<E> PartialOrd for Item<E> {
    fn partial_cmp(&self, o: &Item<E>) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl<E> Ord for Item<E> {
    fn cmp(&self, o: &Item<E>) -> std::cmp::Ordering {
        (self.0, self.1).cmp(&(o.0, o.1))
    }
}

/// Events in time order, ties in the order pushed. Time jumps, never ticks
pub struct Schedule<E> {
    heap: BinaryHeap<Reverse<Item<E>>>,
    now: Time,
    pushed: u64,
}

impl<E> Default for Schedule<E> {
    fn default() -> Schedule<E> {
        Schedule { heap: BinaryHeap::new(), now: 0, pushed: 0 }
    }
}

impl<E> Schedule<E> {
    pub fn new() -> Schedule<E> {
        Schedule::default()
    }
    pub fn now(&self) -> Time {
        self.now
    }
    /// A time already past means now
    pub fn at(&mut self, when: Time, e: E) {
        self.pushed += 1;
        self.heap.push(Reverse(Item(when.max(self.now), self.pushed, e)));
    }
    pub fn after(&mut self, delay: Time, e: E) {
        self.at(self.now.saturating_add(delay), e);
    }
    /// The next event, moving `now` to it
    pub fn next_event(&mut self) -> Option<E> {
        let Reverse(Item(t, _, e)) = self.heap.pop()?;
        self.now = t;
        Some(e)
    }
    /// The next event due by `t`
    pub fn next_until(&mut self, t: Time) -> Option<E> {
        if self.heap.peek()?.0 .0 > t {
            return None;
        }
        self.next_event()
    }
    /// The clock moved on, past no waiting event
    pub fn advance(&mut self, to: Time) {
        let first = self.heap.peek().map_or(to, |i| i.0 .0);
        self.now = self.now.max(to.min(first));
    }
    pub fn len(&self) -> usize {
        self.heap.len()
    }
    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }
}

/// A device's or box's wall clock, wrong by an offset and a drift
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub offset_ms: i64,
    pub drift_ppm: i32,
}

impl Clock {
    pub fn wall(&self, now: Time) -> u64 {
        let drift = now as i128 * self.drift_ppm as i128 / 1_000_000;
        (now as i128 + self.offset_ms as i128 + drift).clamp(0, u64::MAX as i128) as u64
    }
}
