//! What a box answers strangers: each threat of docs/design/links.md that a
//! door meets, with a Worker and boxes in memory and a clock that is told.

use commonty_buckets::public::{Chunk, Chunks};
use commonty_links::door::*;
use commonty_links::inbox::*;
use commonty_links::index::{digest, Entry, Index, Parts, MOST_LINKS};
use commonty_links::link::{Key, Link};
use commonty_links::pieces::{Pieces, ASKS_A_DAY, SHARE};
use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const ANN: Key = [1; 32];
/// The Worker's clock is not the box's.
const EPOCH: u64 = 1_700_000_000;

#[derive(Default)]
struct Cloud {
    orders: Mutex<HashMap<Key, Order>>,
    asked: AtomicU64,
    away: AtomicBool,
    now: AtomicU64,
}

#[derive(Clone, Default)]
struct Users(Arc<Cloud>);

fn room(most: u64) -> Room {
    Room { most, spare: 0, free: Box::new(|| Ok(u64::MAX)) }
}

impl Worker for Users {
    fn orders(&self, accounts: &[Key]) -> Option<(Vec<Option<Order>>, u64)> {
        assert!(accounts.len() <= GROUP);
        self.0.asked.fetch_add(1, Ordering::SeqCst);
        if self.0.away.load(Ordering::SeqCst) {
            return None;
        }
        let orders = self.0.orders.lock().unwrap();
        Some((accounts.iter().map(|a| orders.get(a).copied()).collect(), EPOCH + self.0.now.load(Ordering::SeqCst)))
    }
}

struct World {
    users: Users,
    dir: tempfile::TempDir,
}

/// One link's parts: `packs` lengths, in chunks of a MiB as storage has them.
fn parts(tag: &str, packs: &[u64]) -> Parts {
    let mut n = 0;
    let mut pack = |mut len: u64| {
        let mut out = Vec::new();
        while len > 0 {
            let l = len.min(1 << 20);
            n += 1;
            let key = format!("{tag}/{n}/{l}");
            out.push(Chunk { hash: hex::encode(digest(&bytes(&key))), len: l, key });
            len -= l;
        }
        out
    };
    Parts { list: 0, next: packs.len() as u32, packs: (0..).zip(packs.iter().map(|l| pack(*l))).collect() }
}

/// A chunk's bytes, made from its key.
fn bytes(key: &str) -> Vec<u8> {
    let len: usize = key.rsplit('/').next().unwrap().parse().unwrap();
    key.bytes().cycle().take(len).collect()
}

struct Boxes {
    reads: Arc<AtomicU64>,
    altered: Arc<AtomicBool>,
}

impl Chunks for Boxes {
    fn chunk(&self, chunk: &Chunk) -> Option<Vec<u8>> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let mut b = bytes(&chunk.key);
        if self.altered.load(Ordering::SeqCst) {
            b[0] ^= 1;
        }
        Some(b)
    }
}

impl World {
    fn new() -> World {
        World { users: Users::default(), dir: tempfile::tempdir().unwrap() }
    }

    fn door(&self, name: &str) -> Door {
        Door::new(self.dir.path().join(name), room(20 << 30), Box::new(self.users.clone())).unwrap()
    }

    fn order(&self, account: Key, index: &Index) {
        let order = Order { number: index.number, digest: digest(&index.bytes()), public: !index.links.is_empty() };
        self.users.0.orders.lock().unwrap().insert(account, order);
    }

    /// Sent to the door, then ordered, as a device does.
    fn publish(&self, doors: &[&Door], account: Key, index: &Index, all: &[&Parts]) {
        for door in doors {
            door.stage(&account, &index.bytes()).unwrap();
            for p in all {
                door.take_parts(&account, &p.bytes()).unwrap();
            }
            assert_eq!(door.stage(&account, &index.bytes()), Ok(vec![]), "all of it is there");
        }
        self.order(account, index);
    }

    fn at(&self, now: u64) -> u64 {
        self.users.0.now.store(now, Ordering::SeqCst);
        now
    }

    fn asked(&self) -> u64 {
        self.users.0.asked.load(Ordering::SeqCst)
    }
}

fn index(number: u64, links: &[(Key, &Parts, u64, Option<Key>)]) -> Index {
    let links: BTreeMap<_, _> = links.iter().map(|(id, p, until, lock)| (hex::encode(id), p.entry(*until, *lock))).collect();
    Index { number, links }
}

fn from(n: u32) -> IpAddr {
    IpAddr::from(0x0a00_0000u32.wrapping_add(n).to_be_bytes())
}

fn ask(id: Key) -> Request<'static> {
    Request { id, pack: None, from: 0, to: 10, proof: None, opening: None, address: from(1) }
}

fn served(a: &Answer) -> bool {
    matches!(a, Answer::Bytes(..))
}

#[test]
fn a_link_serves_its_bytes_and_only_those() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[5000, (3 << 20) + 7]);
    w.publish(&[&door], ANN, &index(1, &[([9; 32], &p, 0, None)]), &[&p]);
    let now = w.at(100);
    let Answer::Bytes(given) = door.serve(&Request { pack: Some(1), from: (1 << 20) - 5, to: (2 << 20) + 3, ..ask([9; 32]) }, now) else { panic!() };
    assert_eq!((given.account, given.length), (ANN, (3 << 20) + 7), "how long the pack is comes with any part of it");
    let spans: Vec<_> = given.chunks.iter().map(|(_, a, b)| (*a, *b)).collect();
    assert_eq!(spans, [((1 << 20) - 5, 1 << 20), (0, 1 << 20), (0, 3)]);
    for bad in [
        Request { pack: Some(2), ..ask([9; 32]) },
        Request { pack: Some(0), from: 4999, to: 5001, ..ask([9; 32]) },
        Request { from: 5000, to: 5001, ..ask([9; 32]) },
        Request { from: 0, to: MOST_BYTES + 1, ..ask([9; 32]) },
        Request { from: 9, to: 9, ..ask([9; 32]) },
        Request { from: 9, to: 3, ..ask([9; 32]) },
        Request { from: u64::MAX, to: u64::MAX, ..ask([9; 32]) },
        Request { pack: Some(1), from: 0, to: MOST_BYTES + 1, ..ask([9; 32]) },
        ask([8; 32]),
    ] {
        assert!(matches!(door.serve(&bad, now), Answer::Nothing), "{bad:?}");
    }
    // how long the list is nobody was told: asked for past its end, it comes to there
    let Answer::Bytes(list) = door.serve(&Request { from: 10, to: 64 << 10, ..ask([9; 32]) }, now) else { panic!() };
    assert_eq!((list.length, list.chunks.iter().map(|(_, a, b)| (*a, *b)).collect::<Vec<_>>()), (5000, vec![(10, 5000)]));
}

#[test]
fn an_ended_link_stops_on_every_box_also_one_that_was_away() {
    let w = World::new();
    let (here, away) = (w.door("here"), w.door("away"));
    let (p, q) = (parts("p", &[5000]), parts("q", &[5000]));
    let both = index(1, &[([9; 32], &p, 0, None), ([8; 32], &q, 0, None)]);
    w.publish(&[&here, &away], ANN, &both, &[&p, &q]);
    assert!(served(&here.serve(&ask([9; 32]), w.at(100))) && served(&away.serve(&ask([9; 32]), 100)));
    // ended while one box cannot be told
    let one = index(2, &[([8; 32], &q, 0, None)]);
    w.publish(&[&here], ANN, &one, &[&q]);
    let now = w.at(100 + FRESH);
    assert!(matches!(here.serve(&ask([9; 32]), now), Answer::Nothing));
    assert!(served(&here.serve(&ask([8; 32]), now)), "the other link goes on");
    // the box that was away still has it all on its disk, and serves none of it
    assert!(matches!(away.serve(&ask([9; 32]), now), Answer::Later(_)));
    drop(away);
    let back = w.door("away");
    assert!(matches!(back.serve(&ask([9; 32]), w.at(5000)), Answer::Later(_)), "after a restart too");
    // told at last
    back.stage(&ANN, &one.bytes()).unwrap();
    assert!(matches!(back.serve(&ask([9; 32]), w.at(5000 + ASK)), Answer::Nothing));
    assert!(served(&back.serve(&ask([8; 32]), 5000 + ASK)));
    assert!(!back.chunks().contains(&p.packs[&0][0].hash), "and it lets go of the ended link's bytes");
    // the last one ended: nothing of the member's stays
    w.order(ANN, &index(3, &[]));
    assert!(matches!(back.serve(&ask([8; 32]), w.at(6000)), Answer::Nothing));
    assert!(back.chunks().is_empty());
}

#[test]
fn a_box_cut_off_from_the_worker_stops_within_ten_seconds() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[5000]);
    w.publish(&[&door], ANN, &index(1, &[([9; 32], &p, 0, None)]), &[&p]);
    assert!(served(&door.serve(&ask([9; 32]), w.at(100))));
    w.users.0.away.store(true, Ordering::SeqCst);
    assert!(served(&door.serve(&ask([9; 32]), 100 + FRESH)));
    assert!(matches!(door.serve(&ask([9; 32]), 100 + FRESH + 1), Answer::Later(_)));
    // and does not hammer it
    let before = w.asked();
    (0..100).for_each(|s| drop(door.serve(&ask([9; 32]), 200 + s)));
    assert!(w.asked() - before <= 100 / ASK + 1);
    w.users.0.away.store(false, Ordering::SeqCst);
    assert!(served(&door.serve(&ask([9; 32]), w.at(400))));
}

#[test]
fn a_member_who_is_none_for_a_while_is_not_served_and_loses_nothing() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[5000]);
    let i = index(1, &[([9; 32], &p, 0, None)]);
    w.publish(&[&door], ANN, &i, &[&p]);
    assert!(served(&door.serve(&ask([9; 32]), w.at(100))));
    w.users.0.orders.lock().unwrap().clear();
    assert!(!served(&door.serve(&ask([9; 32]), w.at(100 + ASK))));
    w.order(ANN, &i);
    assert!(served(&door.serve(&ask([9; 32]), w.at(100 + 2 * ASK))));
}

#[test]
fn a_door_that_cannot_read_an_index_does_not_start_without_it() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[5000]);
    w.publish(&[&door], ANN, &index(1, &[([9; 32], &p, 0, None)]), &[&p]);
    drop(door);
    let (dir, name) = (w.dir.path().join("a"), format!("{}.next", hex::encode(ANN)));
    // there, and not to be read as a file now
    std::fs::rename(dir.join(&name), w.dir.path().join("aside")).unwrap();
    std::fs::create_dir(dir.join(&name)).unwrap();
    assert!(Door::new(dir.clone(), room(20 << 30), Box::new(w.users.clone())).is_err());
    std::fs::remove_dir(dir.join(&name)).unwrap();
    std::fs::rename(w.dir.path().join("aside"), dir.join(&name)).unwrap();
    assert!(served(&w.door("a").serve(&ask([9; 32]), w.at(100))), "and none of its parts went meanwhile");
}

#[test]
fn an_end_date_goes_by_the_workers_clock() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[5000]);
    w.publish(&[&door], ANN, &index(1, &[([9; 32], &p, EPOCH + 105, None)]), &[&p]);
    assert!(served(&door.serve(&ask([9; 32]), w.at(100))));
    assert!(served(&door.serve(&ask([9; 32]), 104)));
    assert!(matches!(door.serve(&ask([9; 32]), 105), Answer::Nothing), "to the second, with no new answer");
}

#[test]
fn a_link_changes_without_a_moment_of_nothing() {
    let w = World::new();
    let door = w.door("a");
    let (p, q) = (parts("p", &[5000]), parts("q", &[5000]));
    w.publish(&[&door], ANN, &index(1, &[([9; 32], &p, 0, None)]), &[&p]);
    assert!(served(&door.serve(&ask([9; 32]), w.at(100))));
    let next = index(2, &[([9; 32], &p, 0, None), ([8; 32], &q, 0, None)]);
    assert_eq!(door.stage(&ANN, &next.bytes()).unwrap(), [hex::encode(digest(&q.bytes()))]);
    door.take_parts(&ANN, &q.bytes()).unwrap();
    // sent and not ordered: the old one serves, the new one not yet
    assert!(served(&door.serve(&ask([9; 32]), w.at(120))));
    assert!(matches!(door.serve(&ask([8; 32]), 120), Answer::Later(_)));
    w.order(ANN, &next);
    assert!(served(&door.serve(&ask([9; 32]), w.at(121))));
    let now = w.at(120 + ASK);
    assert!(served(&door.serve(&ask([9; 32]), now)) && served(&door.serve(&ask([8; 32]), now)));
    assert_eq!(door.stage(&ANN, &index(1, &[]).bytes()), Err(Refused::Old), "an old one is not taken back");
}

#[test]
fn guessing_finds_nothing_and_ends_soon() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[5000]);
    w.publish(&[&door], ANN, &index(1, &[([9; 32], &p, 0, None)]), &[&p]);
    let mut nothing = 0;
    for n in 0..5000u32 {
        let mut id = [0; 32];
        id[..4].copy_from_slice(&n.to_be_bytes());
        match door.serve(&ask(id), w.at(3600 + u64::from(n) / 4)) {
            Answer::Nothing => nothing += 1,
            Answer::Later(_) => {}
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(nothing, MISSES);
    assert!(w.asked() <= 1250 / ASK + 1, "guesses cost the Worker nothing more");
    // others are not in the way, and one who guesses cannot change the last half of a home's address
    let now = w.at(3600 + 1300);
    assert!(served(&door.serve(&Request { address: from(2), ..ask([9; 32]) }, now)));
    let home = |n: u128| IpAddr::from((0x2001_0db8u128 << 96 | n).to_be_bytes());
    let answers = (0..u128::from(MISSES) + 1).map(|n| door.serve(&Request { address: home(n), ..ask([7; 32]) }, now + n as u64 / 100));
    assert!(matches!(answers.last(), Some(Answer::Later(_))));
}

#[test]
fn a_password_is_asked_for_and_guesses_are_few_whoever_tries() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[5000]);
    let keys = Link::new().unwrap().keys(Some("correct horse"));
    let right = keys.proof.unwrap();
    w.publish(&[&door], ANN, &index(1, &[(keys.id, &p, 0, keys.lock())]), &[&p]);
    let guesses: Vec<Key> = (0..WRONG).map(|n| [n as u8; 32]).collect();
    let with = |proof, who| Request { proof, address: from(who), ..ask(keys.id) };
    assert!(matches!(door.serve(&with(None, 1), w.at(0)), Answer::Password));
    assert!(served(&door.serve(&with(Some(&right), 1), 0)));
    // from many addresses
    for n in 0..WRONG {
        assert!(matches!(door.serve(&with(Some(&guesses[n as usize]), 100 + n), 1), Answer::Password));
    }
    assert!(matches!(door.serve(&with(Some(&[99; 32]), 500), 1), Answer::Later(_)));
    assert!(matches!(door.serve(&with(Some(&right), 501), 1), Answer::Later(_)), "a right guess is not told either");
    assert!(served(&door.serve(&with(Some(&right), 1), 1)), "who gave it before goes on");
    assert!(matches!(door.serve(&with(Some(&[99; 32]), 1), 1), Answer::Later(_)), "but does not guess");
    assert!(served(&door.serve(&with(Some(&right), 501), w.at(3600))));
}

#[test]
fn very_many_readers_at_once_leave_room_for_others() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[5000]);
    let links = [([9; 32], &p, 0, None), ([8; 32], &p, 0, None), ([7; 32], &p, 0, None)];
    w.publish(&[&door], ANN, &index(1, &links), &[&p]);
    w.at(0);
    let mut seats = Vec::new();
    // one address, then many
    for _ in 0..50 {
        if let Answer::Bytes(given) = door.serve(&ask([9; 32]), 0) {
            let s = given.seat;
            seats.push(s);
        }
    }
    assert_eq!(seats.len(), ADDRESS_SEATS);
    for n in 0..1000 {
        if let Answer::Bytes(given) = door.serve(&Request { address: from(10 + n), ..ask([9; 32]) }, 0) {
            let s = given.seat;
            seats.push(s);
        }
    }
    assert_eq!(seats.len(), LINK_SEATS);
    assert!(served(&door.serve(&Request { address: from(2), ..ask([8; 32]) }, 0)), "another link has room");
    for n in 0..1000 {
        if let Answer::Bytes(given) = door.serve(&Request { address: from(2000 + n), ..ask([[8; 32], [7; 32]][n as usize % 2]) }, 0) {
            let s = given.seat;
            seats.push(s);
        }
    }
    assert_eq!(seats.len(), SEATS);
    drop(seats);
    assert!(served(&door.serve(&Request { address: from(5000), ..ask([9; 32]) }, 0)), "a seat given up is free");
    // and one address that only asks and asks
    let answered = (0..5000).filter(|_| served(&door.serve(&Request { address: from(9000), ..ask([9; 32]) }, 20))).count();
    assert_eq!(answered as u32, WINDOW_REQUESTS);
}

// taken by its reader to the last byte
fn all_sent(a: Answer) -> bool {
    let Answer::Bytes(mut given) = a else { return false };
    given.seat.sent(given.chunks.iter().map(|(_, a, b)| b - a).sum());
    true
}

#[test]
fn what_was_asked_for_and_not_sent_is_not_counted() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[MOST_BYTES]);
    w.publish(&[&door], ANN, &index(1, &[([9; 32], &p, 0, None)]), &[&p]);
    let ask = |n: u32| door.serve(&Request { to: MOST_BYTES, address: from(n), ..ask([9; 32]) }, w.at(100 + u64::from(n) / 2));
    let times = (LINK_DAY / MOST_BYTES) as u32;
    // someone who asks and hangs up, more often than the day has room for
    assert!((0..2 * times).all(|n| served(&ask(n))));
    // half of an answer sent is half of it counted
    for n in 2 * times..4 * times - 1 {
        let Answer::Bytes(mut given) = ask(n) else { panic!("{n}") };
        given.seat.sent(MOST_BYTES / 2);
    }
    assert!(matches!(ask(4 * times), Answer::Later(_)), "no room for a whole one");
}

#[test]
fn a_link_is_the_members_who_sent_it_first() {
    let w = World::new();
    let door = w.door("a");
    let (p, q) = (parts("p", &[5000]), parts("q", &[5000]));
    w.publish(&[&door], ANN, &index(1, &[([9; 32], &p, 0, None)]), &[&p]);
    // a member who was given the link, and would answer for it
    w.publish(&[&door], [2; 32], &index(1, &[([9; 32], &q, 0, None)]), &[&q]);
    let whose = |door: &Door, id, now| {
        let Answer::Bytes(given) = door.serve(&ask(id), w.at(now)) else { panic!() };
        (given.account, given.chunks[0].0.clone())
    };
    assert_eq!(whose(&door, [9; 32], 100), (ANN, p.packs[&0][0].clone()));
    // also after a restart, and with a newer index of either
    drop(door);
    let door = w.door("a");
    assert_eq!(whose(&door, [9; 32], 200).0, ANN);
    w.publish(&[&door], [2; 32], &index(2, &[([9; 32], &q, 0, None), ([8; 32], &q, 0, None)]), &[&q]);
    w.publish(&[&door], ANN, &index(2, &[([9; 32], &p, 0, None)]), &[&p]);
    assert_eq!((whose(&door, [9; 32], 300).0, whose(&door, [8; 32], 300).0), (ANN, [2; 32]));
}

#[test]
fn a_link_sent_to_a_new_box_by_someone_else_costs_its_owner_that_one_alone() {
    let w = World::new();
    let door = w.door("a");
    let (p, q) = (parts("p", &[5000]), parts("q", &[5000]));
    // who was given the link sends its id before its owner knows of the box
    w.publish(&[&door], [2; 32], &index(1, &[([9; 32], &q, 0, None)]), &[&q]);
    w.publish(&[&door], ANN, &index(1, &[([9; 32], &p, 0, None), ([7; 32], &p, 0, None), ([6; 32], &p, 0, None)]), &[&p]);
    for now in [100, 200] {
        for id in [[7; 32], [6; 32]] {
            let Answer::Bytes(given) = door.serve(&ask(id), w.at(now)) else { panic!("the owner's others are served") };
            assert_eq!(given.account, ANN);
        }
    }
    // and it is the owner's once the other names it no more
    w.publish(&[&door], [2; 32], &index(2, &[]), &[]);
    // (the read that has the door ask finds it still the other's)
    let _ = door.serve(&ask([9; 32]), w.at(300));
    let Answer::Bytes(given) = door.serve(&ask([9; 32]), w.at(301)) else { panic!() };
    assert_eq!(given.account, ANN);
}

#[test]
fn a_link_lets_go_of_a_pack_and_the_others_keep_their_numbers() {
    let w = World::new();
    let door = w.door("a");
    let mut p = parts("p", &[5000, 6000, 7000]);
    w.publish(&[&door], ANN, &index(1, &[([9; 32], &p, 0, None)]), &[&p]);
    let get = |pack, now| door.serve(&Request { pack, ..ask([9; 32]) }, w.at(now));
    assert!(served(&get(Some(1), 100)));
    // a file goes out of the folder: a new list in a pack of its own, and a gap
    let gone = p.packs.remove(&1).unwrap();
    p.packs.remove(&0);
    p.packs.insert(3, parts("list", &[4096]).packs[&0].clone());
    (p.list, p.next) = (3, 4);
    w.publish(&[&door], ANN, &index(2, &[([9; 32], &p, 0, None)]), &[&p]);
    let now = 100 + ASK;
    assert!(served(&get(Some(2), now)) && matches!(get(Some(1), now), Answer::Nothing) && matches!(get(Some(0), now), Answer::Nothing));
    let Answer::Bytes(list) = get(None, now) else { panic!() };
    assert_eq!(list.length, 4096);
    assert!(!door.chunks().contains(&gone[0].hash));
}

#[test]
fn a_link_is_no_free_hosting() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[MOST_BYTES]);
    let links: Vec<_> = (1..=4u8).map(|n| ([n; 32], &p, 0, None)).collect();
    w.publish(&[&door], ANN, &index(1, &links), &[&p]);
    let mut sent = [0u64; 5];
    let day = 24 * 3600;
    for n in 0..80_000u32 {
        let link = (n % 4 + 1) as u8;
        let address = from(n % 50_000);
        let now = w.at(day + u64::from(n) / 2);
        if all_sent(door.serve(&Request { to: MOST_BYTES, address, ..ask([link; 32]) }, now)) {
            sent[usize::from(link)] += MOST_BYTES;
        }
    }
    assert_eq!(sent.iter().sum::<u64>(), ACCOUNT_DAY, "all of a member's together");
    let other = World::new();
    let door = other.door("a");
    other.publish(&[&door], ANN, &index(1, &links[..1]), &[&p]);
    let one = |n: u32| all_sent(door.serve(&Request { to: MOST_BYTES, address: from(n), ..ask([1; 32]) }, other.at(day + u64::from(n) / 2)));
    assert_eq!((0..40_000).filter(|n| one(*n)).count() as u64 * MOST_BYTES, LINK_DAY);
    assert!(served(&door.serve(&ask([1; 32]), other.at(2 * day))), "and the next day again");
}

#[test]
fn a_box_takes_only_so_much_and_only_what_an_index_names() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[5000]);
    assert_eq!(door.take_parts(&ANN, &p.bytes()), Err(Refused::Unknown));
    let i = index(1, &[([9; 32], &p, 0, None)]);
    door.stage(&ANN, &i.bytes()).unwrap();
    assert_eq!(door.take_parts(&ANN, &parts("q", &[5000]).bytes()), Err(Refused::Unknown));
    assert_eq!(door.take_parts(&[2; 32], &p.bytes()), Err(Refused::Unknown), "nor another member's");
    door.take_parts(&ANN, &p.bytes()).unwrap();
    // too much, or not an index at all
    let mut large = i.clone();
    large.links.values_mut().for_each(|e| e.parts_len = 33 << 20);
    let entry = p.entry(0, None);
    let many = Index { number: 2, links: (0..=MOST_LINKS).map(|n| (hex::encode(digest(&n.to_be_bytes())), entry.clone())).collect() };
    let mut all = Index { number: 2, links: many.links.iter().take(5).map(|(k, e)| (k.clone(), e.clone())).collect() };
    all.links.values_mut().for_each(|e| e.parts_len = 32 << 20);
    let mut path = i.clone();
    path.links.values_mut().for_each(|e| e.parts = "../".repeat(21) + "x");
    for bad in [large.bytes(), many.bytes(), all.bytes(), path.bytes(), b"{}".to_vec(), vec![b' '; 2 << 20]] {
        assert_eq!(door.stage(&ANN, &bad), Err(Refused::Malformed));
    }
    // members: as many as it serves, and those never ordered make room
    for n in 1..MOST_ACCOUNTS {
        let who = digest(&n.to_be_bytes());
        door.stage(&who, &index(1, &[(who, &p, 0, None)]).bytes()).unwrap();
    }
    let one_more = index(1, &[([3; 32], &p, 0, None)]).bytes();
    assert_eq!(door.stage(&[3; 32], &one_more), Err(Refused::Full));
    w.order(ANN, &i);
    assert!(served(&door.serve(&ask([9; 32]), w.at(100))));
    assert!(door.stage(&[3; 32], &one_more).is_ok());
}

#[test]
fn the_cache_is_bounded_checks_what_it_keeps_and_spares_the_boxes() {
    let dir = tempfile::tempdir().unwrap();
    let (reads, altered) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
    let new = |most| Pieces::new(dir.path().join("c"), most, 3, Box::new(Boxes { reads: reads.clone(), altered: altered.clone() })).unwrap();
    let pieces = new(3 << 20);
    let p = parts("p", &[6 << 20]);
    let c = &p.packs[&0];
    assert_eq!(pieces.read(&ANN, &c[0], 5, 20, 0).unwrap(), bytes(&c[0].key)[5..20]);
    // many at once are one read of the boxes
    std::thread::scope(|s| (0..16).for_each(|_| drop(s.spawn(|| pieces.read(&ANN, &c[1], 0, 9, 0).unwrap()))));
    assert_eq!(reads.load(Ordering::SeqCst), 2);
    for chunk in c {
        pieces.read(&ANN, chunk, 0, 1, 0).unwrap();
        assert!(pieces.cached() <= 3 << 20);
    }
    let on_disk: u64 = std::fs::read_dir(dir.path().join("c")).unwrap().map(|f| f.unwrap().metadata().unwrap().len()).sum();
    assert_eq!((on_disk, pieces.cached()), (3 << 20, 3 << 20));
    // kept through a restart; damaged on the disk, it is read again
    drop(pieces);
    let pieces = new(3 << 20);
    let before = reads.load(Ordering::SeqCst);
    pieces.read(&ANN, &c[5], 0, 1, 0).unwrap();
    assert_eq!(reads.load(Ordering::SeqCst), before);
    std::fs::write(dir.path().join("c").join(&c[5].hash), b"other").unwrap();
    assert_eq!(pieces.read(&ANN, &c[5], 0, 9, 0).unwrap(), bytes(&c[5].key)[..9]);
    assert_eq!(reads.load(Ordering::SeqCst), before + 1);
    // a box that alters is not passed on, nor kept
    altered.store(true, Ordering::SeqCst);
    assert!(pieces.read(&ANN, &c[0], 0, 9, 0).is_none());
    altered.store(false, Ordering::SeqCst);
    assert!(pieces.read(&ANN, &c[0], 0, 9, 0).is_some());
    pieces.keep_only(&Default::default());
    assert_eq!((pieces.cached(), std::fs::read_dir(dir.path().join("c")).unwrap().count()), (0, 0));
    // the day's questions to the Worker by way of the boxes are bounded
    let mut read = 0;
    for n in 0..100_000u64 {
        let key = format!("s/{n}/9");
        let chunk = Chunk { hash: hex::encode(digest(&bytes(&key))), len: 9, key };
        read += u64::from(pieces.read(&digest(&n.to_be_bytes()), &chunk, 0, 9, 50).is_some());
    }
    // the first of them was for the reads above
    assert_eq!((read, pieces.asks()), (ASKS_A_DAY / 3 - 1, ASKS_A_DAY));
}

#[test]
fn one_members_readers_leave_the_boxes_to_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let boxes = Boxes { reads: Arc::default(), altered: Arc::default() };
    let pieces = Pieces::new(dir.path().join("c"), 1 << 20, 3, Box::new(boxes)).unwrap();
    let mut n = 0;
    let mut read = |account: &Key, now| {
        n += 1;
        let key = format!("s/{n}/9");
        let chunk = Chunk { hash: hex::encode(digest(&bytes(&key))), len: 9, key };
        pieces.read(account, &chunk, 0, 9, now).is_some()
    };
    // more new bytes than the boxes may be asked for, all day long
    let greedy = (0..8000).filter(|i| read(&ANN, i * 10)).count() as u64;
    assert_eq!(greedy * 3, ASKS_A_DAY / 2);
    // five others still have all of their share
    for other in 2..=6u8 {
        let had = (0..1000).filter(|i| read(&[other; 32], i * 10)).count() as u64;
        assert_eq!(had * 3, SHARE);
    }
}

// docs/design/links.md, What it costs at Cloudflare: 100 links, each opened
// 100 times a day, each opening reading for two minutes. Every link is another
// member's, which is the most it can cost
#[test]
fn a_hundred_links_opened_a_hundred_times_a_day_stay_within_the_free_limit() {
    let w = World::new();
    let door = w.door("a");
    let reads = Arc::new(AtomicU64::new(0));
    let boxes = Boxes { reads: reads.clone(), altered: Arc::default() };
    let pieces = Pieces::new(w.dir.path().join("c"), 1 << 30, 3, Box::new(boxes)).unwrap();
    let accounts: Vec<Key> = (0..100u8).map(|n| [n + 1; 32]).collect();
    for (n, account) in accounts.iter().enumerate() {
        let p = parts(&n.to_string(), &[60_000]);
        w.publish(&[&door], *account, &index(1, &[(*account, &p, 0, None)]), &[&p]);
    }
    // openings spread over the day by a fixed rule, twelve reads in each
    let mut reading: Vec<(u64, usize, u32)> = (0..10_000u64)
        .flat_map(|open| {
            let start = open * 7919 % 86_280;
            (0..12).map(move |r| (start + r * 10, (open % 100) as usize, open as u32))
        })
        .collect();
    reading.sort();
    let mut seen = 0;
    for (now, link, who) in &reading {
        let req = Request { address: from(*who), ..ask(accounts[*link]) };
        w.at(*now);
        let Answer::Bytes(given) = door.serve(&req, *now) else { panic!("refused at {now}") };
        for (c, a, b) in &given.chunks {
            assert!(pieces.read(&given.account, c, *a, *b, *now).is_some());
        }
        seen += 1;
    }
    let (door_asks, box_asks) = (w.asked(), pieces.asks());
    println!("{seen} reads: {door_asks} questions of the door, {box_asks} of the boxes");
    assert_eq!(seen, 120_000);
    assert!(door_asks <= 86_400 / ASK, "{door_asks}");
    assert_eq!(box_asks, 300, "each link's bytes are read from the boxes once");
}

// ---- adding

const LINK: Key = [9; 32];
/// The shortest sealed file, and one of `n` pieces of 4 MiB with it.
const LEAST: u64 = commonty_links::added::HEAD as u64 + 16;

impl World {
    /// A door with a link that takes files, and one that does not.
    fn takes(&self, name: &str, lock: Option<Key>) -> Door {
        let door = self.door(name);
        self.order_takes(&door, 1, true, lock);
        door
    }

    fn order_takes(&self, door: &Door, number: u64, adds: bool, lock: Option<Key>) {
        let p = parts("p", &[5000]);
        let mut i = index(number, &[(LINK, &p, 0, lock), ([8; 32], &p, 0, None)]);
        i.links.get_mut(&hex::encode(LINK)).unwrap().adds = adds;
        self.publish(&[door], ANN, &i, &[&p]);
    }
}

fn adder(n: u32) -> Adding<'static> {
    Adding { id: LINK, proof: None, address: from(n) }
}

fn add(door: &Door, id: Key, at: u64, of: u64, bytes: &[u8], now: u64) -> Took {
    door.added(door.adding(&adder(1), now).unwrap(), &id, (at, of), bytes, now).unwrap()
}

#[test]
fn a_visitor_adds_a_file_and_only_its_owner_has_it() {
    let w = World::new();
    let door = w.takes("a", None);
    let now = w.at(100);
    let (me, phone) = ([1; 32], [2; 32]);
    let file: Vec<u8> = (0..LEAST + 50).map(|i| i as u8).collect();
    let of = file.len() as u64;
    assert_eq!(add(&door, [5; 32], 0, of, &file[..40], now), Took::Have(40));
    assert!(door.inbox.waiting(&ANN, &me, now).files.is_empty(), "not whole yet");
    // an answer that was lost, a piece that is missing, another file's length
    assert_eq!(add(&door, [5; 32], 0, of, &file[..40], now), Took::Have(40));
    assert_eq!(add(&door, [5; 32], 60, of, &file[60..], now), Took::From(40));
    assert_eq!(add(&door, [5; 32], 40, of + 1, &file[40..], now), Took::From(40));
    assert_eq!(add(&door, [5; 32], 40, of, &file[40..], now), Took::Have(of));
    let waits = door.inbox.waiting(&ANN, &me, now);
    assert!(!waits.more);
    assert_eq!(waits.files, [Waiting { link: hex::encode(LINK), id: hex::encode([5; 32]), size: of }]);
    // whole, nobody changes it: not even who sent it
    assert_eq!(add(&door, [5; 32], 0, of, &vec![0; of as usize], now), Took::Have(of));
    assert_eq!(add(&door, [5; 32], of, of + 5, &[0; 5], now), Took::From(of));
    assert_eq!(door.inbox.read(&ANN, &LINK, &[5; 32], &me, (0, of), now), Ok(file.clone()));
    // no other member's, nor under another link
    assert!(door.inbox.waiting(&[3; 32], &me, now) == Waits::default());
    assert_eq!(door.inbox.read(&[3; 32], &LINK, &[5; 32], &me, (0, of), now), Err(Refused::Unknown));
    assert_eq!(door.inbox.read(&ANN, &[8; 32], &[5; 32], &me, (0, of), now), Err(Refused::Unknown));
    for bad in [(0, of + 1), (5, 5), (9, 3), (0, MOST_BYTES + 1)] {
        assert_eq!(door.inbox.read(&ANN, &LINK, &[5; 32], &me, bad, now), Err(Refused::Malformed));
    }
    // while one device fetches it, the member's others leave it, and not for ever
    assert_eq!(door.inbox.read(&ANN, &LINK, &[5; 32], &phone, (0, of), now), Err(Refused::Old));
    // and are told that there is more: the link's key must stay for it
    assert_eq!(door.inbox.waiting(&ANN, &phone, now), Waits { files: vec![], more: true });
    assert_eq!(door.inbox.waiting(&ANN, &phone, now + FETCHING), waits);
    // a restart loses nothing of it
    drop(door);
    let door = w.door("a");
    let now = w.at(20);
    assert_eq!(door.inbox.waiting(&ANN, &phone, now), waits);
    assert_eq!(door.inbox.read(&ANN, &LINK, &[5; 32], &phone, (0, of), now), Ok(file.clone()));
    door.inbox.collected(&ANN, &LINK, &[5; 32]).unwrap();
    assert_eq!(door.inbox.waiting(&ANN, &phone, now), Waits::default());
    assert_eq!(add(&door, [5; 32], 0, of, &file[..40], now), Took::Have(of), "sent twice, it is added once");
    assert_eq!(std::fs::read_dir(w.dir.path().join("a/added")).unwrap().count(), 0);
}

#[test]
fn only_a_link_that_says_so_takes_files_and_only_while_it_holds() {
    let w = World::new();
    let proof = [4; 32];
    let door = w.takes("a", Some(commonty_links::link::locks(&proof)));
    let now = w.at(100);
    assert!(matches!(door.adding(&Adding { id: [8; 32], ..adder(1) }, now), Err(Answer::Nothing)));
    assert!(matches!(door.adding(&Adding { id: [7; 32], ..adder(1) }, now), Err(Answer::Nothing)));
    assert!(matches!(door.adding(&adder(1), now), Err(Answer::Password)));
    assert!(matches!(door.adding(&Adding { proof: Some(&[5; 32]), ..adder(1) }, now), Err(Answer::Password)));
    let right = Adding { proof: Some(&proof), ..adder(1) };
    let leave = door.adding(&right, now).unwrap();
    // turned off while a piece was on its way: it is not taken
    w.order_takes(&door, 2, false, None);
    let now = w.at(100 + FRESH + 1);
    assert!(matches!(door.added(leave, &[5; 32], (0, LEAST), &[0; 40], now), Err(Answer::Nothing)));
    assert!(matches!(door.adding(&right, now), Err(Answer::Nothing)));
    assert!(served(&door.serve(&ask(LINK), now)), "it still shows what it shows");
    // what came before the link ended is still its owner's
    w.order_takes(&door, 3, true, None);
    let now = w.at(200);
    assert_eq!(add(&door, [5; 32], 0, LEAST, &vec![0; LEAST as usize], now), Took::Have(LEAST));
    w.order(ANN, &index(4, &[]));
    let now = w.at(300);
    assert!(matches!(door.adding(&adder(1), now), Err(Answer::Nothing)));
    assert_eq!(door.inbox.waiting(&ANN, &[1; 32], now).files.len(), 1);
}

#[test]
fn a_box_whose_disk_is_nearly_full_takes_nothing_more_whatever_filled_it() {
    let dir = tempfile::tempdir().unwrap();
    let free = Arc::new(Mutex::new(Some(SPARE + 2 * MOST_BYTES)));
    let said = free.clone();
    let room = Room { most: u64::MAX, spare: SPARE, free: Box::new(move || said.lock().unwrap().ok_or_else(|| std::io::Error::other("not read"))) };
    let inbox = Inbox::new(dir.path().join("in"), room).unwrap();
    let (piece, of) = (vec![0; MOST_BYTES as usize], 3 * MOST_BYTES);
    let take = |id: u8, at: u64| inbox.take(&ANN, &LINK, &[id; 32], (at, of), &piece, 0);
    assert_eq!(take(1, 0), Took::Have(MOST_BYTES));
    // something else filled the disk: neither a new one nor one that began
    for now in [Some(SPARE + MOST_BYTES), Some(SPARE), Some(0), None] {
        *free.lock().unwrap() = now;
        assert_eq!((take(2, 0), take(1, MOST_BYTES)), (Took::Full, Took::Full), "{now:?}");
        // what is here is still known, and its owner still gets what waits
        assert_eq!(take(1, 0), Took::Have(MOST_BYTES));
    }
    // there is room again: it goes on from where it was
    *free.lock().unwrap() = Some(SPARE + 2 * MOST_BYTES);
    assert_eq!((take(1, MOST_BYTES), take(1, 2 * MOST_BYTES)), (Took::Have(2 * MOST_BYTES), Took::Have(of)));
}

#[test]
fn nobody_fills_a_boxs_disk_through_a_link() {
    let w = World::new();
    let dir = w.dir.path().join("in");
    let piece = vec![0; MOST_BYTES as usize];
    let whole = vec![0; LEAST as usize];
    let id = |n: u32| { let mut k = [0; 32]; k[..4].copy_from_slice(&n.to_be_bytes()); k };
    // for all: three pieces, whoever they are for
    let small = Inbox::new(dir.clone(), room(3 * (MOST_BYTES + 4096))).unwrap();
    let of = 10 * MOST_BYTES;
    for n in 0..3u32 {
        assert_eq!(small.take(&id(n), &LINK, &id(n), (0, of), &piece, 0), Took::Have(MOST_BYTES));
    }
    assert_eq!(small.take(&id(3), &LINK, &id(3), (0, of), &piece, 0), Took::Full);
    assert_eq!(small.take(&id(0), &LINK, &id(0), (MOST_BYTES, of), &piece, 0), Took::Full, "nor does one that began go on");
    // the room is counted again after a restart, less a piece that may be half
    drop(small);
    let small = Inbox::new(dir, room(3 * (MOST_BYTES + 4096))).unwrap();
    assert_eq!(small.take(&id(0), &LINK, &id(0), (MOST_BYTES, of), &piece, 0), Took::From(0));
    for n in 0..3u32 {
        assert_eq!(small.take(&id(n), &LINK, &id(n), (0, of), &piece, 0), Took::Have(MOST_BYTES));
    }
    assert_eq!(small.take(&id(3), &LINK, &id(3), (0, of), &piece, 0), Took::Full);
    // what did not go on leaves, and what does stays
    small.tidy(UNFINISHED - 1);
    assert_eq!(small.take(&id(3), &LINK, &id(3), (0, of), &piece, 0), Took::Full);
    small.tidy(UNFINISHED);
    assert_eq!(small.take(&id(3), &LINK, &id(3), (0, LEAST), &whole, UNFINISHED), Took::Have(LEAST));
    small.tidy(u64::MAX);
    assert_eq!(small.waiting(&id(3), &[1; 32], 0).files.len(), 1, "a whole one waits for its owner, however long");

    // more than a device is told of at once: it is told that there is more
    let many = Inbox::new(w.dir.path().join("many"), room(u64::MAX)).unwrap();
    for n in 0..=TOLD as u32 {
        assert_eq!(many.take(&ANN, &LINK, &id(n), (0, LEAST), &whole, 0), Took::Have(LEAST));
    }
    let told = many.waiting(&ANN, &[1; 32], 0);
    assert_eq!((told.files.len(), told.more), (TOLD, true));
    many.collected(&ANN, &LINK, &id(0)).unwrap();
    assert!(!many.waiting(&ANN, &[1; 32], 0).more);

    // too large, or not a sealed file at all: nothing of it is kept
    let door = w.takes("a", None);
    let now = w.at(100);
    for (of, bytes) in [(MOST_SEALED + 1, &piece), (LEAST - 1, &whole), (0, &whole), (LEAST, &piece)] {
        assert_eq!(add(&door, [5; 32], 0, of, bytes, now), Took::TooLarge, "{of}");
    }
    assert_eq!(door.added(door.adding(&adder(1), now).unwrap(), &[5; 32], (u64::MAX, of), &whole, now).unwrap(), Took::TooLarge);
    // so many files for one link, and then others of the member's still take some
    for n in 0..LINK_FILES as u32 {
        assert_eq!(door.inbox.take(&ANN, &LINK, &id(n), (0, of), &[0], 0), Took::Have(1));
    }
    assert_eq!(door.inbox.take(&ANN, &LINK, &id(u32::MAX), (0, of), &[0], 0), Took::Full);
    assert_eq!(door.inbox.take(&ANN, &[8; 32], &id(u32::MAX), (0, of), &[0], 0), Took::Have(1));
    // the bytes for one link and one member are bounded too
    const { assert!(LINK_WAITS < ACCOUNT_WAITS && MOST_SEALED <= LINK_WAITS) };
}

#[test]
fn a_link_made_for_one_opening_gives_what_it_holds_to_one_browser_and_no_more() {
    let w = World::new();
    let door = w.door("a");
    let p = parts("p", &[4096, 3000]);
    let once = |opens| Index { number: 1, links: BTreeMap::from([(hex::encode([9; 32]), Entry { opens, ..p.entry(0, None) })]) };
    w.publish(&[&door], ANN, &once(1), &[&p]);
    let now = w.at(1000);
    let list = ask([9; 32]);
    let held = |opening| Request { pack: Some(1), opening, ..ask([9; 32]) };
    // to look at the list costs nothing, and without a number nothing is given
    assert!((0..3).all(|_| served(&door.serve(&list, now))));
    assert!(matches!(door.serve(&held(None), now), Answer::Nothing));
    assert!(door.opened(&ANN).is_empty());
    // many at once: it is one's
    let numbers: Vec<Key> = (1..=12).map(|n| [n; 32]).collect();
    let got: Vec<bool> = std::thread::scope(|s| numbers.iter().map(|n| s.spawn(|| served(&door.serve(&held(Some(n)), now)))).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect());
    assert_eq!(got.iter().filter(|g| **g).count(), 1, "{got:?}");
    let who = &numbers[got.iter().position(|g| *g).unwrap()];
    assert_eq!(door.opened(&ANN), BTreeMap::from([(hex::encode([9; 32]), (1, now))]));
    // an answer cut short: that one gets it again, for a while; and nobody else
    let soon = w.at(now + 60);
    assert!(served(&door.serve(&held(Some(who)), soon)) && served(&door.serve(&list, soon)));
    assert!(matches!(door.serve(&held(Some(&[77; 32])), soon), Answer::Nothing));
    let after = w.at(now + commonty_links::opens::LASTS);
    let gone = |door: &Door, now| [ask([9; 32]), held(Some(who)), held(Some(&[78; 32]))].iter().all(|r| matches!(door.serve(r, now), Answer::Nothing));
    assert!(gone(&door, after), "gone, for whoever opened it too");
    drop(door);

    // the same on a door that is started again: its clock begins anew, so it
    // cannot tell how long ago it was, and gives it to nobody
    let door = w.door("a");
    for now in [0, 60, 1000] {
        w.at(now);
        assert!(gone(&door, now), "{now}");
        assert_eq!(door.opened(&ANN).get(&hex::encode([9; 32])).map(|o| o.0), Some(1), "its owner is told");
    }
    drop(door);
    assert!(gone(&w.door("a"), w.at(5)), "and again");
}

#[test]
fn a_link_that_was_opened_stays_so_when_a_full_door_dropped_its_member() {
    let w = World::new();
    let mut door = w.door("a");
    let p = parts("p", &[4096, 3000]);
    let once = |number| Index { number, links: BTreeMap::from([(hex::encode([9; 32]), Entry { opens: 1, ..p.entry(0, None) })]) };
    w.publish(&[&door], ANN, &once(1), &[&p]);
    let who = [5; 32];
    let held = |opening| Request { pack: Some(1), opening: Some(opening), ..ask([9; 32]) };
    assert!(served(&door.serve(&held(&who), w.at(1000))));
    // twice, and the door is started again while the member is away, and after
    for round in 1..=2 {
        // a newer index holds that this door was not sent, and it is full
        w.order(ANN, &once(2 * round));
        for n in 1..MOST_ACCOUNTS {
            let one = digest(&n.to_be_bytes());
            door.stage(&one, &index(1, &[(one, &p, 0, None)]).bytes()).unwrap();
        }
        door.tidy(w.at(1000 * round + ASK));
        assert!(door.index_with(&ANN, &digest(&once(2 * round - 1).bytes())).is_none(), "dropped");
        drop(door);
        door = w.door("a");
        w.publish(&[&door], ANN, &once(2 * round + 1), &[&p]);
        let now = w.at(1000 * (round + 1));
        assert!([&who, &[6; 32]].iter().all(|n| matches!(door.serve(&held(n), now), Answer::Nothing)), "opened once more");
        assert_eq!(door.opened(&ANN).get(&hex::encode([9; 32])).map(|o| o.0), Some(1), "its owner is still told");
    }
    // it cannot be written down: the member stays
    let list = w.dir.path().join("a/opens-away");
    std::fs::remove_file(&list).unwrap();
    std::fs::create_dir(&list).unwrap();
    w.order(ANN, &once(6));
    for n in 1..MOST_ACCOUNTS {
        let one = digest(&n.to_be_bytes());
        door.stage(&one, &index(1, &[(one, &p, 0, None)]).bytes()).unwrap();
    }
    door.tidy(w.at(4000));
    assert!(door.index_with(&ANN, &digest(&once(5).bytes())).is_some(), "not dropped");
    assert!(door.stage(&[3; 32], &index(1, &[([3; 32], &p, 0, None)]).bytes()).is_ok(), "the others made room");
}
