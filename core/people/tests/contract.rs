//! What commonty-people promises, one test for each threat of
//! docs/design/people.md that this crate answers.

use commonty_people::item::{Item, Pass, Refused, Say, SEALED};
use commonty_people::link::{Code, Link, ADDRESS, LIFE};
use commonty_people::list::*;
use commonty_people::{Facts, Key};
use ed25519_dalek::{Signer, SigningKey};

const T: u64 = 1_800_000_000;

// accounts [1; 32] and [2; 32] are people, 9 a guest; each has one device
struct World;
impl Facts for World {
    fn is_person(&self, a: &Key) -> bool {
        a[0] < 9
    }
    fn has_device(&self, a: &Key, d: &Key) -> bool {
        *d == device(a[0]).verifying_key().to_bytes()
    }
}

fn device(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n + 100; 32])
}
fn mail(n: u8) -> ([u8; 32], Key) {
    let s = [n + 50; 32];
    (s, crypto_box::SecretKey::from_bytes(s).public_key().to_bytes())
}
fn pair(me: u8, them: u8) -> Pair {
    Pair { me: [me; 32], them: [them; 32], secret: [me + 30; 32] }
}
fn seal_by(item: &Item, to: u8, by: u8) -> Vec<u8> {
    let d = device(by);
    item.seal(&mail(to).1, &d.verifying_key().to_bytes(), &|m| d.sign(m).to_bytes()).unwrap()
}
fn open(b: &[u8], me: u8) -> Result<Item, Refused> {
    Item::open(b, &[[7; 32], mail(me).0], &[me; 32], &World, T)
}
fn ask() -> Change {
    Record::default().ask(pair(1, 2), T).unwrap()
}
fn wants() -> Record {
    Record::default().receive(pair(2, 1), &ask().send.unwrap().item, Door::Stamp, Who::Anyone, T).unwrap().record
}
fn friends() -> (Record, Record) {
    let a = ask();
    let b = Record::default().receive(pair(2, 1), &a.send.unwrap().item, Door::Stamp, Who::Anyone, T).unwrap().record;
    let yes = b.accept(pair(2, 1), T + 1).unwrap();
    let a = a.record.receive(pair(1, 2), &yes.send.unwrap().item, Door::Pass, Who::Anyone, T + 1).unwrap().record;
    (a, yes.record)
}

#[test]
fn an_ask_says_nothing_to_who_carries_it_and_all_are_one_length() {
    let a = ask().send.unwrap().item;
    let says = [a.say, Say::Yes(Pass([5; 32])), Say::Withdrawn, Say::Ended];
    for say in says {
        let item = Item { say, ..a };
        let b = seal_by(&item, 2, 1);
        assert_eq!(b.len(), SEALED);
        for known in [[1u8; 32], [2; 32], device(1).verifying_key().to_bytes()] {
            assert!(!b.windows(32).any(|w| w == known), "a name in the clear");
        }
        assert_ne!(b, seal_by(&item, 2, 1), "the same twice would show a repeat");
        assert_eq!(open(&b, 2), Ok(item));
        assert_eq!(open(&b, 1), Err(Refused::NotOurs));
    }
    // written with a key made for it, never the asker's own
    let With::Stamp(key) = ask().send.unwrap().with else { panic!() };
    assert_ne!(key.public(), device(1).verifying_key().to_bytes());
    let With::Stamp(again) = ask().send.unwrap().with else { panic!() };
    assert_ne!(key, again);
}

#[test]
fn nobody_asks_in_anothers_name() {
    let a = ask().send.unwrap().item;
    // signed by a device that is not the named account's
    assert_eq!(open(&seal_by(&a, 2, 3), 2), Err(Refused::BadSignature));
    // a real ask to one person sealed again to another
    let b = seal_by(&a, 3, 1);
    assert_eq!(Item::open(&b, &[mail(3).0], &[3; 32], &World, T), Err(Refused::ToAnother));
    // a guest, oneself, a date ahead
    assert_eq!(open(&seal_by(&Item { from: [9; 32], ..a }, 2, 9), 2), Err(Refused::NotPerson));
    assert_eq!(open(&seal_by(&Item { from: [2; 32], ..a }, 2, 2), 2), Err(Refused::FromSelf));
    assert_eq!(open(&seal_by(&Item { at: T + 1000, ..a }, 2, 1), 2), Err(Refused::Ahead));
    // a byte changed anywhere
    let b = seal_by(&a, 2, 1);
    for i in [0, 40, 300, SEALED - 1] {
        let mut c = b.clone();
        c[i] ^= 1;
        assert!(open(&c, 2).is_err());
    }
    assert_eq!(open(&b[1..], 2), Err(Refused::Malformed));
}

#[test]
fn an_ask_and_a_yes_make_two_friends_who_can_each_write_to_the_other() {
    let (a, b) = friends();
    assert_eq!((a.state, b.state), (State::Friend, State::Friend));
    assert_eq!((a.mine, a.theirs), (b.theirs, b.mine));
    assert_eq!(a.id, b.id);
}

#[test]
fn an_asker_cannot_tell_a_decline_a_block_or_a_closed_door() {
    let declined = wants().decline(T + 5).unwrap();
    assert!(declined.send.is_none());
    let blocked = wants().block(pair(2, 1), T + 5).unwrap();
    assert!(blocked.send.is_none());
    let item = ask().send.unwrap().item;
    let later = Item { at: T + 50, id: [8; 16], ..item };
    for r in [&declined.record, &blocked.record] {
        assert_eq!(r.receive(pair(2, 1), &later, Door::Stamp, Who::Anyone, T + 50), None);
    }
    for who in [Who::Link, Who::Nobody] {
        assert_eq!(Record::default().receive(pair(2, 1), &item, Door::Stamp, who, T), None);
    }
    // the asker goes on seeing "asked", until it runs out
    let a = ask().record;
    assert_eq!(a.state_at(T + ASK_LIFE - 1), State::Asked);
    assert_eq!(a.state_at(T + ASK_LIFE), State::Nothing);
    // after the quiet time an ask counts again; blocked, never
    let long = Item { at: T + 5 + QUIET, ..later };
    assert!(declined.record.receive(pair(2, 1), &long, Door::Stamp, Who::Anyone, long.at).is_some());
    assert!(blocked.record.receive(pair(2, 1), &long, Door::Stamp, Who::Anyone, long.at).is_none());
    assert!(!blocked.record.hears() && declined.record.hears());
    // blocking a friend sends what removing one sends
    let (_, b) = friends();
    let (x, y) = (b.block(pair(2, 1), T + 9).unwrap().send, b.remove(pair(2, 1), T + 9).unwrap().send);
    assert_eq!(x, y);
}

#[test]
fn what_was_sent_before_counts_once() {
    let first = ask().send.unwrap().item;
    let (a, b) = friends();
    // its own ask, and an older one, sent again to a friend
    let its = Item { id: b.id, say: Say::Ask(Pass(b.theirs.unwrap())), ..first };
    assert_eq!(b.receive(pair(2, 1), &its, Door::Stamp, Who::Anyone, T + 9), None);
    // sent again to someone who took it in, declined it, or ended it since
    assert_eq!(b.receive(pair(2, 1), &first, Door::Stamp, Who::Anyone, T + 9), None);
    for r in [wants().decline(T + 5).unwrap().record, b.remove(pair(2, 1), T + 5).unwrap().record, b.block(pair(2, 1), T + 5).unwrap().record.unblock(T + 6).unwrap().record] {
        assert_eq!(r.receive(pair(2, 1), &first, Door::Stamp, Who::Anyone, T + 9), None);
        // nor does an old ask count as an answer to a new one of theirs
        let asked = r.ask(pair(2, 1), T + 20).unwrap().record;
        assert_eq!(asked.receive(pair(2, 1), &first, Door::Stamp, Who::Anyone, T + 21), None);
    }
    // an old yes makes no friend of someone who took it back: they are told
    let gone = a.remove(pair(1, 2), T + 5).unwrap().record;
    let yes = Item { from: [2; 32], to: [1; 32], id: a.id, at: T + 1, say: Say::Yes(Pass(a.theirs.unwrap())) };
    let c = gone.receive(pair(1, 2), &yes, Door::Pass, Who::Anyone, T + 9).unwrap();
    assert_eq!((c.record, c.send.unwrap().item.say), (gone, Say::Ended));
    // and none of an ask never made
    let c = Record::default().receive(pair(1, 2), &yes, Door::Pass, Who::Anyone, T + 9).unwrap();
    assert_eq!(c.record.state, State::Nothing);
    // an item for two others changes nothing
    assert_eq!(Record::default().receive(pair(3, 1), &first, Door::Stamp, Who::Anyone, T), None);
}

#[test]
fn a_stamp_lets_anyone_ask_and_nothing_more() {
    let (a, b) = friends();
    let i = Item { from: [1; 32], to: [2; 32], id: a.id, at: T + 9, say: Say::Ended };
    assert_eq!(b.receive(pair(2, 1), &i, Door::Stamp, Who::Anyone, T + 9), None);
    let yes = Item { say: Say::Yes(Pass([4; 32])), ..i };
    assert_eq!(Record::default().receive(pair(2, 1), &yes, Door::Stamp, Who::Anyone, T + 9), None);
    let ask = Item { say: Say::Ask(Pass([4; 32])), ..i };
    assert_eq!(Record::default().receive(pair(2, 1), &ask, Door::Pass, Who::Anyone, T + 9), None);
}

#[test]
fn a_link_makes_two_friends_once_for_a_day() {
    let link = Link::new([1; 32], T).unwrap();
    let code = Code::parse(&link.address).unwrap();
    assert!(link.address.starts_with(ADDRESS));
    assert_eq!(Code::parse(link.address.strip_prefix(ADDRESS).unwrap()), Some(code.clone()));
    let opened = Record::default().open_link(pair(2, 1), &code, T + 5).unwrap();
    assert_eq!(opened.send.unwrap().with, With::Link);
    let item = opened.send.unwrap().item;
    let none = Record::default();
    let c = none.link_answered(pair(1, 2), &item, &link, Who::Link, T + 6).unwrap();
    let b = opened.record.receive(pair(2, 1), &c.send.unwrap().item, Door::Pass, Who::Anyone, T + 7).unwrap().record;
    assert_eq!((c.record.state, b.state), (State::Friend, State::Friend));
    assert_eq!((c.record.mine, c.record.theirs), (b.theirs, b.mine));
    // closed, past its day, or "nobody": told it is over, and no friend made
    let closed = Link { closed: true, ..link.clone() };
    for (l, who, t) in [(&closed, Who::Anyone, T + 6), (&link, Who::Anyone, T + LIFE), (&link, Who::Nobody, T + 6)] {
        let c = none.link_answered(pair(1, 2), &item, l, who, t).unwrap();
        assert_eq!((c.record.state, c.send.unwrap().item.say), (State::Nothing, Say::Ended));
    }
    // someone removed or blocked after the link was made does not come back by it
    let (a, _) = friends();
    for r in [a.remove(pair(1, 2), T + 5).unwrap().record, a.block(pair(1, 2), T + 5).unwrap().record] {
        let c = r.link_answered(pair(1, 2), &item, &link, Who::Anyone, T + 6).unwrap();
        assert_eq!((c.record, c.send.unwrap().item.say), (r, Say::Ended));
    }
    // another's link; a code that is none; the secret is not in what a box knows
    let other = Link::new([1; 32], T).unwrap();
    assert!(none.link_answered(pair(1, 2), &item, &other, Who::Anyone, T + 6).is_none());
    assert!(none.open_link(pair(1, 1), &code, T).is_err());
    for bad in ["", "abc", &link.address[..60], "https://example.org/friend#abc"] {
        assert_eq!(Code::parse(bad), None);
    }
    assert_ne!(code.slot().to_bytes()[..16], code.secret);
    assert!(link.merge(&closed).closed && closed.merge(&link).closed);
}

#[test]
fn a_block_on_one_device_is_not_undone_by_what_another_took_in() {
    let asked = ask().record;
    let blocked = asked.block(pair(1, 2), T + 5).unwrap().record;
    // the other device had not heard of the block when the yes came
    let yes = wants_of(&asked).accept(pair(2, 1), T + 60).unwrap().send.unwrap().item;
    let friend = asked.receive(pair(1, 2), &yes, Door::Pass, Who::Anyone, T + 60).unwrap().record;
    assert_eq!(friend.state, State::Friend);
    assert_eq!(blocked.merge(&friend).state, State::Blocked);
    assert_eq!(friend.merge(&blocked).state, State::Blocked);
}
fn wants_of(asked: &Record) -> Record {
    let item = Item { from: [1; 32], to: [2; 32], id: asked.id, at: asked.at, say: Say::Ask(Pass(asked.mine.unwrap())) };
    Record::default().receive(pair(2, 1), &item, Door::Stamp, Who::Anyone, T).unwrap().record
}

#[test]
fn two_devices_taking_in_one_ask_give_one_pass() {
    let w = wants();
    let (x, y) = (w.accept(pair(2, 1), T + 1).unwrap().record, w.accept(pair(2, 1), T + 1).unwrap().record);
    assert_eq!(x, y);
}

#[test]
fn the_list_of_passes_counts_nobody_and_a_removed_friends_is_off_it() {
    let (a, _) = friends();
    let secret = [3; 32];
    let none = passes([], &secret, T).unwrap();
    let one = passes([&a], &secret, T + 2).unwrap();
    assert_eq!((none.len(), one.len()), (64, 64));
    let theirs = Pass(a.mine.unwrap()).public();
    assert!(one.contains(&theirs) && !none.contains(&theirs));
    let removed = a.remove(pair(1, 2), T + 5).unwrap().record;
    assert!(!passes([&removed], &secret, T + 6).unwrap().contains(&theirs));
    // stable, but for the one that came
    assert_eq!(one.iter().filter(|k| !none.contains(k)).count(), 1);
    // an ask past its time takes no answer
    let asked = ask().record;
    assert!(passes([&asked], &secret, T).unwrap().contains(&Pass(asked.mine.unwrap()).public()));
    assert_eq!(passes([&asked], &secret, T + ASK_LIFE).unwrap(), none);
}

#[test]
fn records_and_settings_are_read_back_and_never_printed() {
    let (a, _) = friends();
    let text = serde_json::to_string(&a).unwrap();
    assert_eq!(serde_json::from_str::<Record>(&text).unwrap(), a);
    let mine = hex::encode(a.mine.unwrap());
    assert!(text.contains(&mine) && !format!("{a:?}").contains(&mine));
    let s = Settings::new().unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&serde_json::to_string(&s).unwrap()).unwrap(), s);
    assert!(!format!("{s:?}").contains(&hex::encode(s.secret)));
    assert_eq!(s.who, Who::Anyone);
    let (x, y) = (Settings { who: Who::Nobody, at: 5, ..s }, Settings { who: Who::Link, at: 5, secret: [0; 32] });
    assert_eq!(x.merge(y), y.merge(x));
    assert_eq!(x.merge(y).who, Who::Nobody);
}

#[test]
fn what_cannot_be_chosen_is_said() {
    let (a, _) = friends();
    let p = pair(1, 2);
    assert!(a.ask(p, T + 2).is_err());
    assert!(ask().record.ask(p, T + 2).is_err());
    assert!(ask().record.ask(p, T + ASK_LIFE).is_ok());
    assert!(Record::default().ask(pair(1, 1), T).is_err());
    let blocked = a.block(p, T + 2).unwrap().record;
    assert!(blocked.ask(p, T + 3).is_err());
    assert!(blocked.unblock(T + 3).unwrap().record.ask(p, T + 4).is_ok());
    assert!(Record::default().accept(p, T).is_err());
    assert!(wants().accept(pair(2, 1), T + ASK_LIFE).is_err());
    assert!(Record::default().withdraw(p, T).is_err());
    assert!(Record::default().remove(p, T).is_err());
}

// two clocks are never one: who was removed by somebody whose clock is ahead,
// or in this very second, and asks again, is heard
#[test]
fn an_ask_after_an_end_is_heard_whatever_the_clocks() {
    for ahead in [0, 200] {
        let (a, b) = friends();
        let end = b.remove(pair(2, 1), T + 10 + ahead).unwrap();
        let a = a.receive(pair(1, 2), &end.send.unwrap().item, Door::Pass, Who::Anyone, T + 10).unwrap().record;
        let again = a.ask(pair(1, 2), T + 10).unwrap().send.unwrap().item;
        let b = end.record.receive(pair(2, 1), &again, Door::Stamp, Who::Anyone, T + 10 + ahead).unwrap().record;
        assert_eq!(b.state, State::Wants, "{ahead} s");
    }
}

// Somebody who opened a link is a friend at once, and has no key from the other
// side until the answer: once none can come any more it is over, and what they
// gave opens nothing. One who did answer is a friend for good
#[test]
fn a_link_opened_and_never_answered_is_no_friendship_for_good() {
    let link = Link::new([1; 32], T).unwrap();
    let opened = Record::default().open_link(pair(2, 1), &Code::parse(&link.address).unwrap(), T).unwrap();
    let last = T + 2 * ASK_LIFE;
    let theirs = Record::default().link_answered(pair(1, 2), &opened.send.unwrap().item, &link, Who::Anyone, T + 1).unwrap();
    let answered = opened.record.receive(pair(2, 1), &theirs.send.unwrap().item, Door::Pass, Who::Anyone, T + 2).unwrap().record;
    let mine = Pass(opened.record.mine.unwrap()).public();
    let there = |r: &Record, t| passes([r], &[9; 32], t).unwrap().contains(&mine);
    assert!(opened.record.state_at(last) == State::Friend && there(&opened.record, last));
    let later = last + 2 * commonty_people::DAY;
    assert!(opened.record.state_at(later) == State::Nothing && !there(&opened.record, later));
    assert!(answered.state_at(later) == State::Friend && there(&answered, later));
}
