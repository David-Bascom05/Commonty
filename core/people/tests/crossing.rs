//! Two people choosing at the same time, with what they send arriving late
//! (each one's own in the order sent) and more than once: once all of it arrived both lists say
//! the same, and a yes needs both of them.

use commonty_people::item::{Item, Pass};
use commonty_people::link::Link;
use commonty_people::list::*;
use commonty_people::Key;
use proptest::prelude::*;

const T: u64 = 1_800_000_000;

struct Side {
    pair: Pair,
    record: Record,
    links: Vec<Link>,
    who: Who,
    // every item that reached this inbox and was written, for replays
    seen: Vec<(Item, Option<Door>)>,
}

struct World {
    sides: [Side; 2],
    // on the way: to whom, what, written with
    way: Vec<(usize, Item, With)>,
    now: u64,
}

impl World {
    fn new() -> World {
        let side = |me: u8, them: u8| Side {
            pair: Pair { me: [me; 32], them: [them; 32], secret: [me + 30; 32] },
            record: Record::default(),
            links: vec![],
            who: Who::Anyone,
            seen: vec![],
        };
        World { sides: [side(1, 2), side(2, 1)], way: vec![], now: T }
    }

    fn apply(&mut self, i: usize, c: Change) {
        self.sides[i].record = c.record;
        if let Some(s) = c.send {
            // taking an ask back replaces it on the box, under the same key
            if let With::Sent(key) = s.with {
                self.way.retain(|(_, _, w)| *w != With::Stamp(key));
            }
            self.way.push((1 - i, s.item, s.with));
        }
    }

    fn choose(&mut self, i: usize, what: u8) {
        let (now, s) = (self.now, &self.sides[i]);
        let (r, p) = (&s.record, s.pair);
        let c = match what {
            0..=2 => r.ask(p, now),
            3 | 4 => r.accept(p, now),
            5 => r.decline(now),
            6 => r.withdraw(p, now),
            7 => r.remove(p, now),
            8 => r.block(p, now),
            9 => r.unblock(now),
            10 => {
                self.sides[i].links.push(Link::new(p.me, now).unwrap());
                return;
            }
            _ => {
                let Some(code) = self.sides[1 - i].links.last().and_then(|l| l.code()) else { return };
                r.open_link(p, &code, now)
            }
        };
        if let Ok(c) = c {
            self.apply(i, c);
        }
    }

    // what the box does (its own rules: core/storage/net), then the device
    fn deliver(&mut self, n: usize) {
        // the oldest thing on its way to one of the two
        let at = self.way.iter().position(|(i, _, _)| *i == n % 2).unwrap_or(0);
        let (i, item, with) = self.way.remove(at);
        let now = self.now;
        let s = &mut self.sides[i];
        let door = match with {
            With::Stamp(_) | With::Sent(_) => Some(Door::Stamp),
            With::Pass(p) => {
                let key: Key = p.public();
                if !passes([&s.record], &s.pair.secret, now).unwrap().contains(&key) {
                    self.refuse(i, item, with);
                    return;
                }
                Some(Door::Pass)
            }
            With::Link => {
                if !s.links.iter().any(|l| l.open(now) && l.code().unwrap().id() == item.id) {
                    self.refuse(i, item, with);
                    return;
                }
                None
            }
        };
        s.seen.push((item, door));
        self.take_in(i, item, door);
    }

    fn refuse(&mut self, i: usize, item: Item, with: With) {
        let from = &mut self.sides[1 - i];
        if let Some(r) = from.record.refused(&Send { item, with }) {
            from.record = r;
        }
    }

    fn take_in(&mut self, i: usize, item: Item, door: Option<Door>) {
        let now = self.now;
        let s = &mut self.sides[i];
        let c = match door {
            Some(d) => s.record.receive(s.pair, &item, d, s.who, now),
            None => {
                let Some(n) = s.links.iter().position(|l| l.code().unwrap().id() == item.id) else { return };
                let c = s.record.link_answered(s.pair, &item, &s.links[n], s.who, now);
                s.links[n].closed = true;
                c
            }
        };
        if let Some(c) = c {
            self.apply(i, c);
        }
    }

    fn settle(&mut self) {
        for _ in 0..200 {
            if self.way.is_empty() {
                return;
            }
            self.now += 1;
            self.deliver(0);
        }
        panic!("it never settles: {:?} {:?}", self.sides[0].record, self.sides[1].record);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 4000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn once_all_arrived_both_say_the_same(steps in prop::collection::vec((0usize..2, 0u8..20, any::<u8>()), 1..24)) {
        let mut w = World::new();
        for (i, what, at) in steps {
            w.now += 1;
            match what {
                0..=11 => w.choose(i, what),
                // something on the way arrives, not in order
                12..=17 if !w.way.is_empty() => {
                    w.deliver(at as usize);
                }
                // a box hands over again what it handed over before
                18 | 19 if !w.sides[i].seen.is_empty() => {
                    let (item, door) = w.sides[i].seen[at as usize % w.sides[i].seen.len()];
                    w.take_in(i, item, door);
                }
                _ => {}
            }
        }
        w.settle();
        let [a, b] = &w.sides;
        let friend = |r: &Record| r.state == State::Friend;
        prop_assert_eq!(friend(&a.record), friend(&b.record), "{:?} / {:?}", a.record, b.record);
        if friend(&a.record) {
            prop_assert_eq!(a.record.mine, b.record.theirs);
            prop_assert_eq!(b.record.mine, a.record.theirs);
            // either can end it, and the other's list follows
            w.now += 1;
            w.choose(0, 7);
            w.settle();
            prop_assert!(!friend(&w.sides[1].record));
        }
    }

    // merging in any order, any number of times, gives one record
    #[test]
    fn merging_is_the_same_whichever_way_round(rs in prop::collection::vec((0u8..7, 0u64..4, 0u64..4, 0u64..4, 0u8..3), 3)) {
        let rs: Vec<Record> = rs.into_iter().map(|(s, chosen, at, floor, id)| Record {
            state: [State::Nothing, State::Wants, State::Asked, State::Friend, State::Declined, State::Removed, State::Blocked][s as usize],
            chosen, at, floor, id: [id; 16], mine: Some(Pass([id; 32]).0), theirs: None, sent: None,
        }).collect();
        let (a, b, c) = (&rs[0], &rs[1], &rs[2]);
        prop_assert_eq!(a.merge(b), b.merge(a));
        prop_assert_eq!(a.merge(b).merge(c), a.merge(&b.merge(c)));
        prop_assert_eq!(&a.merge(a), a);
    }
}
