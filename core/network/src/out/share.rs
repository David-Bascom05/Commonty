//! How much of a home's upload the way out takes (docs/design/network-way-out.md,
//! So that it does not crowd out the box): all of it while nobody else needs
//! it, half while somebody does. Nobody has to say how fast the line is, and
//! nobody else in the home has to say that they use it: when the line is
//! full, what is sent waits in its queue or is lost there, and answers from the
//! device come later. The way out then gives way, down to half of the most it
//! has carried, and no further.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

/// the wait in the line's queue that counts as full
const FULL: Duration = Duration::from_millis(25);
/// and what is lost of it, of one
const LOST: f64 = 0.005;
/// a datagram later than this is of no use
const LATE: Duration = Duration::from_millis(100);
const TURN: Duration = Duration::from_millis(100);
/// what it keeps of the most it has carried while others need the line: a
/// little under half, as the most is a little over what the line holds
const KEEPS: f64 = 0.45;
/// a line that is full while less than this of the most gets through carries
/// somebody else's too
const ALONE: f64 = 0.92;
/// how long it then grows slowly, so that theirs can
const SHY: Duration = Duration::from_secs(10);
/// it never goes under this, in bytes a second: a page still loads
pub const LEAST: f64 = 125_000.0;
/// and it begins with this, until it knows the line
const FIRST: f64 = 500_000.0;
/// how long the shortest answer is remembered: the way there may change
const SHORTEST: Duration = Duration::from_secs(10 * 60);
/// and the most it carried
const MOST_KEPT: Duration = Duration::from_secs(12 * 3600);

// the least or the most of the last one to two spans
#[derive(Clone, Copy)]
struct Kept {
    now: f64,
    before: f64,
    since: Instant,
}

impl Kept {
    fn new(none: f64, at: Instant) -> Kept {
        Kept { now: none, before: none, since: at }
    }

    fn put(&mut self, x: f64, none: f64, span: Duration, at: Instant, better: fn(f64, f64) -> f64) -> f64 {
        if at.duration_since(self.since) >= span {
            (self.before, self.now, self.since) = (self.now, none, at);
        }
        self.now = better(self.now, x);
        better(self.now, self.before)
    }
}

struct Way {
    shortest: Kept,
    // how long an answer waits in queues now, in seconds
    waits: f64,
    // bytes sent to it and those lost, as its connection counts them, and
    // both of the last ten times it was heard
    sent: u64,
    lost: u64,
    lately: VecDeque<(u64, u64)>,
    heard: Instant,
}

struct State {
    // bytes a second, and those that may go now: under 0 it waits
    rate: f64,
    room: f64,
    filled: Instant,
    turned: Instant,
    ways: HashMap<u64, Way>,
    most: Kept,
    // when somebody else was last seen on the line
    others: Option<Instant>,
    // what was let go and what got through, in each turn of the last second
    asked: u64,
    through: u64,
    second: VecDeque<(u64, u64)>,
}

/// One for all of a box's devices: they share the one line, and the program's
/// memory by how many connections there may be
pub struct Share {
    line: Mutex<State>,
    pub(super) ways: Arc<Semaphore>,
}

/// connections and datagrams' ways of all devices together
const WAYS: usize = 2048;

impl Default for Share {
    fn default() -> Share {
        Share::of(WAYS)
    }
}

impl Share {
    /// With another number of connections at once
    pub fn of(ways: usize) -> Share {
        Share { ways: Arc::new(Semaphore::new(ways)), ..Share::at(Instant::now()) }
    }

    fn at(now: Instant) -> Share {
        let line = Mutex::new(State {
            rate: FIRST,
            room: 0.0,
            filled: now,
            turned: now,
            ways: HashMap::new(),
            most: Kept::new(0.0, now),
            others: None,
            asked: 0,
            through: 0,
            second: VecDeque::new(),
        });
        Share { line, ways: Arc::new(Semaphore::new(WAYS)) }
    }

    /// `n` bytes for the line, to a device or to a site: false when they have
    /// to wait
    pub fn spend(&self, n: usize) -> bool {
        self.spend_at(n, Instant::now())
    }

    /// The same for a datagram, which waits its turn for a moment only: false
    /// when it is lost
    pub async fn turn(&self, n: usize) -> bool {
        let until = Instant::now() + LATE;
        while !self.spend(n) {
            if Instant::now() >= until {
                return false;
            }
            tokio::time::sleep(self.wait()).await;
        }
        true
    }

    /// Bytes of those that a site took
    pub fn through(&self, n: usize) {
        self.lock().through += n as u64;
    }

    /// What device `way`'s connection says of itself, about ten times a
    /// second: how long its answers take, and the bytes sent to it and those
    /// lost since it began
    pub fn hear(&self, way: u64, answer: Duration, sent: u64, lost: u64) {
        self.hear_at(way, answer, sent, lost, Instant::now())
    }

    pub fn gone(&self, way: u64) {
        self.lock().ways.remove(&way);
    }

    /// How long until something may go
    pub fn wait(&self) -> Duration {
        let s = self.lock();
        Duration::from_secs_f64(((1.0 - s.room) / s.rate).clamp(0.0005, 0.05))
    }

    /// What it goes by now, for whoever measures it
    pub fn says(&self) -> String {
        let s = self.lock();
        let m = |x: f64| x / 125_000.0;
        let (asked, through) = s.second.iter().fold((0, 0), |(a, t), x| (a + x.0, t + x.1));
        let ways: Vec<String> = s.ways.values().map(|w| {
            let lost = w.lately.iter().fold((0, 0), |(a, b), x| (a + x.0, b + x.1));
            format!("{:.0} ms over {:.0}, lost {} of {}", w.waits * 1e3, w.shortest.now.min(w.shortest.before) * 1e3, lost.1, lost.0)
        }).collect();
        format!("limit {:.1} Mbit/s, most {:.1}, asked {:.1}, through {:.1}; {}", m(s.rate), m(s.most.now.max(s.most.before)), m(asked as f64), m(through as f64), ways.join("; "))
    }

    /// Bytes a second now
    pub fn rate(&self) -> f64 {
        self.lock().rate
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.line.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn spend_at(&self, n: usize, now: Instant) -> bool {
        let mut s = self.lock();
        s.look(now);
        let went = now.saturating_duration_since(s.filled).as_secs_f64();
        s.filled = now;
        // a pause saves up 10 ms of it, or two packets, and no more
        s.room = (s.room + went * s.rate).min((s.rate * 0.01).max(3000.0));
        if s.room <= 0.0 {
            return false;
        }
        s.room -= n as f64;
        s.asked += n as u64;
        true
    }

    fn hear_at(&self, way: u64, answer: Duration, sent: u64, lost: u64, now: Instant) {
        let mut s = self.lock();
        let answer = answer.as_secs_f64();
        let w = s.ways.entry(way).or_insert(Way { shortest: Kept::new(f64::MAX, now), waits: 0.0, sent, lost, lately: VecDeque::new(), heard: now });
        let shortest = w.shortest.put(answer, f64::MAX, SHORTEST, now, f64::min);
        (w.waits, w.heard) = (answer - shortest, now);
        let new = (sent.saturating_sub(w.sent), lost.saturating_sub(w.lost));
        (w.sent, w.lost) = (sent, lost);
        w.lately.push_back(new);
        if w.lately.len() > 10 {
            w.lately.pop_front();
        }
        s.through += new.0.saturating_sub(new.1);
        s.look(now);
    }
}

impl Way {
    // how full the line looks from here: 1 is full
    fn full(&self) -> f64 {
        let (sent, lost) = self.lately.iter().fold((0, 0), |(a, b), x| (a + x.0, b + x.1));
        let waits = self.waits / FULL.as_secs_f64();
        if lost as f64 > LOST * sent as f64 { waits.max(1.5) } else { waits }
    }
}

impl State {
    fn look(&mut self, now: Instant) {
        if now.saturating_duration_since(self.turned) < TURN {
            return;
        }
        self.turned = now;
        self.second.push_back((std::mem::take(&mut self.asked), std::mem::take(&mut self.through)));
        if self.second.len() > 10 {
            self.second.pop_front();
        }
        let whole = self.second.len() == 10;
        let (asked, through) = self.second.iter().fold((0.0, 0.0), |(a, t), x| (a + x.0 as f64, t + x.1 as f64));
        let carried = if whole { through.min(asked) } else { 0.0 };
        let most = self.most.put(carried, 0.0, MOST_KEPT, now, f64::max);
        // the line is one: what only some see is in those devices' own networks
        let heard = self.ways.values().filter(|w| now.saturating_duration_since(w.heard) < Duration::from_secs(1));
        let over = heard.map(Way::full).reduce(f64::min).unwrap_or(0.0) - 1.0;
        let over = if whole && over > -0.4 && carried < ALONE * most && self.rate > KEEPS * most {
            self.others = Some(now);
            over.max(0.5)
        } else {
            over
        };
        let shy = self.others.is_some_and(|t| now.duration_since(t) < SHY);
        if over > 0.0 {
            self.rate *= 1.0 - 0.1 * over.min(1.0);
        } else if self.second.back().is_some_and(|x| x.0 as f64 >= 0.07 * self.rate) {
            // used, or nearly
            self.rate *= 1.0 - if shy { 0.01 } else { 0.1 } * over;
        }
        self.rate = self.rate.max(KEEPS * most);
        // more than its connections can send is no use, whatever the line did
        // for another device or at another place
        if whole && asked > 1.2 * through && through > 0.0 {
            self.rate = self.rate.min(1.2 * through);
        }
        self.rate = self.rate.max(LEAST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A home's line with one queue, as a plain router has: what comes over
    // its room is lost. `other` is somebody else's big upload: it sends more
    // and more until something is lost, then three tenths less, as TCP does
    struct Line {
        share: Share,
        now: Instant,
        speed: f64,
        // how far each device is, what was sent to it and what was lost
        ways: Vec<(Duration, f64, f64)>,
        ours: f64,
        others: f64,
        window: f64,
        less: u32,
        // how fast the other upload grows, of what TCP does
        grows: f64,
    }

    impl Line {
        fn new(mbit: f64) -> Line {
            let now = Instant::now();
            Line { share: Share::at(now), now, speed: mbit * 125_000.0, ways: vec![(Duration::from_millis(20), 0.0, 0.0)], ours: 0.0, others: 0.0, window: 15_000.0, less: 0, grows: 1.0 }
        }

        // `seconds` with the way out wanting `wants` bytes a second; what it
        // and the others got, in Mbit/s
        fn goes(&mut self, seconds: u32, wants: f64, other: bool) -> (f64, f64) {
            let (mut got, mut theirs) = (0.0, 0.0);
            for ms in 0..seconds * 1000 {
                self.now += Duration::from_millis(1);
                let (mut want, mut new) = (wants / 1000.0, 0.0);
                while want > 0.0 && self.share.spend_at(1280, self.now) {
                    new += 1280.0;
                    want -= 1280.0;
                }
                // what of its window is not in the queue is on its way
                let more = if other { (self.window - self.speed * 0.02 - self.others).max(0.0) } else { 0.0 };
                // 100 ms of queue
                let room = (self.speed * 0.1 - self.ours - self.others).max(0.0);
                let fits = (room / (new + more).max(1.0)).min(1.0);
                self.ours += new * fits;
                self.others += more * fits;
                self.less = self.less.saturating_sub(1);
                if more > 0.0 && fits < 1.0 && self.less == 0 {
                    self.window *= 0.7;
                    self.less = 120;
                } else {
                    self.window += 1448.0 * 0.05 * self.grows;
                }
                let n = self.ways.len() as f64;
                self.ways.iter_mut().for_each(|w| (w.1, w.2) = (w.1 + new / n, w.2 + new * (1.0 - fits) / n));
                let all = self.ours + self.others;
                if all > 0.0 {
                    let out = (self.speed / 1000.0).min(all);
                    let (a, b) = (out * self.ours / all, out * self.others / all);
                    (self.ours, self.others) = (self.ours - a, self.others - b);
                    got += a;
                    theirs += b;
                }
                if ms % 100 == 0 {
                    let queue = Duration::from_secs_f64((self.ours + self.others) / self.speed);
                    for (i, (way, sent, lost)) in self.ways.iter().enumerate() {
                        self.share.hear_at(i as u64, *way + queue, *sent as u64, *lost as u64, self.now);
                    }
                }
            }
            (got / seconds as f64 / 125_000.0, theirs / seconds as f64 / 125_000.0)
        }
    }

    const ALL: f64 = 1e9;

    #[test]
    fn alone_it_takes_the_line_and_beside_others_half() {
        for mbit in [5.0, 20.0, 100.0] {
            let mut l = Line::new(mbit);
            l.goes(20, ALL, false);
            let (alone, _) = l.goes(20, ALL, false);
            assert!(alone > 0.85 * mbit, "alone {alone} of {mbit}");
            l.goes(5, ALL, true);
            let (ours, theirs) = l.goes(60, ALL, true);
            assert!(theirs > 0.5 * mbit, "the others got {theirs} of {mbit}");
            assert!(ours > 0.3 * mbit, "and it {ours} of {mbit}");
            l.goes(10, ALL, false);
            let (again, _) = l.goes(20, ALL, false);
            assert!(again > 0.85 * mbit, "alone again {again} of {mbit}");
        }
    }

    // it does not settle where a slow one gets a tenth of the line
    #[test]
    fn an_upload_that_grows_slowly_gets_its_half_too() {
        let mut l = Line::new(20.0);
        l.grows = 0.1;
        l.goes(20, ALL, false);
        l.goes(60, ALL, true);
        let (ours, theirs) = l.goes(60, ALL, true);
        assert!(theirs > 9.0, "the other got {theirs}, and it {ours}");
    }

    #[test]
    fn a_line_never_seen_free_is_left_to_the_others() {
        let mut l = Line::new(20.0);
        let (_, theirs) = l.goes(60, ALL, true);
        assert!(theirs > 9.0, "{theirs}");
        // a page still loads
        assert!(l.share.rate() >= LEAST);
    }

    #[test]
    fn a_little_beside_others_is_not_held_back() {
        let mut l = Line::new(20.0);
        l.goes(20, ALL, false);
        let (ours, _) = l.goes(30, 2.0 * 125_000.0, true);
        assert!(ours > 1.8, "{ours} of 2");
    }

    // a device on a bad network of its own is no sign of the home's line
    #[test]
    fn one_devices_own_queue_does_not_slow_the_rest() {
        let mut l = Line::new(20.0);
        l.ways.push((Duration::from_millis(30), 0.0, 0.0));
        l.goes(20, ALL, false);
        l.ways[1].0 = Duration::from_millis(400);
        let (got, _) = l.goes(20, ALL, false);
        assert!(got > 17.0, "{got}");
    }
}
