//! What a box lets into a member's inbox (people.rs), asked as anyone would
//! ask it: signed frames, answered by the whole server.

use commonty_accounts_worker::allowance::{self as al, Token, STAMP};
use commonty_people::item::{Pass, SEALED};
use commonty_people::list::{passes, Record, State, ASK_LIFE};
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore};
use commonty_storage_net::allowance::BoxEntry;
use commonty_storage_net::copies::Reached;
use commonty_storage_net::people::{body, leave, leave_again, Door, Left, Inboxes, Named, INBOX, LINKS, MOST_ASKS, MOST_A_PASS, PASSES};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::wire::{hex, now, Answer, Key, Op, Request, Status};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

const SEED: [u8; 32] = [3; 32];

struct Box {
    dir: tempfile::TempDir,
    store: Arc<DirStore>,
    server: Arc<PieceServer>,
    people: Arc<Inboxes>,
    // the stand-in for the users Worker: the stamps spent, and by which box
    spent: BTreeMap<String, String>,
    asked: usize,
}

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}
// the member whose inbox it is: its root signs for it
fn owner() -> SigningKey {
    key(1)
}
fn me() -> Key {
    owner().verifying_key().to_bytes()
}
fn item(n: u8) -> Vec<u8> {
    vec![n; SEALED]
}

fn stamps(n: usize, month: u32) -> Vec<String> {
    let p = al::blind(month, n, &mut rand_core::OsRng).unwrap();
    let (ev, proof) = al::evaluate(&STAMP, &SEED, month, &p.blinded, &mut rand_core::OsRng).unwrap();
    al::finish(&p, &al::month_key(&STAMP, &SEED, month).unwrap(), &ev, &proof).unwrap().iter().map(Token::to_string).collect()
}

impl Box {
    fn new() -> Box {
        let dir = tempfile::tempdir().unwrap();
        Box::on(dir)
    }

    fn on(dir: tempfile::TempDir) -> Box {
        let disk = dir.path().join("disk");
        let store = Arc::new(DirStore::open(&disk).or_else(|_| DirStore::create(&disk)).unwrap());
        let server = PieceServer::new(store.clone(), key(9), &[me(), key(2).verifying_key().to_bytes()], &[key(8).verifying_key().to_bytes()], &[], 1 << 20);
        server.restarted_at(now() - 60);
        let people = Arc::new(Inboxes::at(dir.path(), store.clone()).unwrap());
        let _ = server.people.set(people.clone());
        Box { dir, store, server: Arc::new(server), people, spent: BTreeMap::new(), asked: 0 }
    }

    fn call(&self, by: &SigningKey, op: Op, name: &str, a: u64, body: Vec<u8>) -> Answer {
        let mut r = Request::new(op, name, a, 0, self.server.key(), body);
        let frame = r.seal(by, now()).unwrap();
        let (_, id) = Request::open(&frame).unwrap();
        Answer::open(&self.server.handle(&frame), &self.server.key(), &id).unwrap()
    }

    fn leave(&self, by: &SigningKey, door: Door, stamp: Option<&str>, item: &[u8]) -> Status {
        self.call(by, Op::People, &format!("{}{INBOX}", owner_prefix(&me())), 0, body(door, stamp, item)).status
    }

    fn holds(&self, by: &SigningKey) -> Vec<[u8; 32]> {
        let a = self.call(by, Op::People, &format!("{}{INBOX}", owner_prefix(&me())), 2, vec![]);
        assert_eq!(a.status, Status::Ok);
        a.body.chunks_exact(32).map(|h| h.try_into().unwrap()).collect()
    }

    // served to `leave` as a box is
    fn reached(&self, rt: &tokio::runtime::Runtime) -> Reached {
        use commonty_storage_net::remote::Route;
        let l = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        rt.spawn(commonty_storage_net::service::direct(l, self.server.clone(), key(9)));
        Reached { key: key(9).verifying_key().to_bytes(), routes: vec![Route::Direct(at)] }
    }

    // the owner's device: puts its lists, reads what is there
    fn put(&self, name: &str, body: Vec<u8>) {
        assert_eq!(self.call(&owner(), Op::Put, &format!("{}{name}", owner_prefix(&me())), 0, body).status, Status::Ok);
    }

    fn inbox(&self) -> Vec<(Named, Vec<u8>)> {
        let a = self.call(&owner(), Op::List, &format!("{}{INBOX}/", owner_prefix(&me())), 0, vec![]);
        assert_eq!(a.status, Status::Ok);
        let names = self.store.list(&format!("{}{INBOX}/", owner_prefix(&me()))).unwrap();
        names.iter().map(|n| (Named::parse(n).unwrap(), self.call(&owner(), Op::Get, n, 0, vec![]).body)).collect()
    }

    fn check(&mut self, t: u64) -> Result<(), String> {
        let entry = BoxEntry { name: "home1".into(), key: self.server.key(), at: 1, sig: [0; 64] };
        let (spent, asked) = (&mut self.spent, &mut self.asked);
        self.people.clone().check_with(t, &key(9), &entry, &mut |b| {
            *asked += 1;
            let v: Value = serde_json::from_slice(&b).unwrap();
            let entries = v["entries"].as_array().unwrap();
            assert_eq!(entries.len(), al::BATCH, "a check says how many asks came");
            let by = v["box"]["key"].as_str().unwrap().to_string();
            let verdicts: Vec<bool> = entries
                .iter()
                .map(|e| {
                    let e = e.as_str().unwrap().to_string();
                    al::valid(&STAMP, &SEED, &Token::parse(&e).unwrap()) && *spent.entry(e).or_insert(by.clone()) == by
                })
                .collect();
            Ok((200, json!({ "verdicts": verdicts }).to_string()))
        })
    }
}

#[test]
fn an_ask_is_in_the_inbox_once_its_stamp_is_good_and_no_stamp_buys_two() {
    let mut b = Box::new();
    let t = now();
    let s = stamps(3, al::month_of(t));
    assert_eq!(b.leave(&key(20), Door::Stamp, Some(&s[0]), &item(1)), Status::Ok);
    // a stamp nobody gave, and one of another month or none
    let forged = Token::dummy(al::month_of(t), &mut rand_core::OsRng).to_string();
    assert_eq!(b.leave(&key(21), Door::Stamp, Some(&forged), &item(2)), Status::Ok);
    assert_eq!(b.leave(&key(22), Door::Stamp, Some(&stamps(1, 202001)[0]), &item(2)), Status::NotFound);
    assert_eq!(b.leave(&key(22), Door::Stamp, None, &item(2)), Status::NotFound);
    // the same stamp under another key
    assert_eq!(b.leave(&key(23), Door::Stamp, Some(&s[0]), &item(3)), Status::NotFound);
    assert!(b.inbox().is_empty(), "read before its stamp was checked");
    b.check(t).unwrap();
    let got = b.inbox();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].0.door, got[0].1.clone()), (Door::Stamp, item(1)));
    // sent again, the answer having been lost: taken once
    assert_eq!(b.leave(&key(20), Door::Stamp, Some(&s[0]), &item(1)), Status::Ok);
    assert_eq!(b.inbox().len(), 1);
    // not after a restart either
    let mut b = Box { spent: b.spent.clone(), ..Box::on(b.dir) };
    assert_eq!(b.leave(&key(23), Door::Stamp, Some(&s[0]), &item(3)), Status::NotFound);
    // nor when what it noted cannot be read: that is no empty list
    let kept = std::fs::read(b.dir.path().join("stamps.json")).unwrap();
    std::fs::write(b.dir.path().join("stamps.json"), &kept[..kept.len() / 2]).unwrap();
    assert!(Inboxes::at(b.dir.path(), b.store.clone()).is_err());
    std::fs::write(b.dir.path().join("stamps.json"), kept).unwrap();
    // spent at another box
    b.spent.insert(s[1].clone(), "elsewhere".into());
    assert_eq!(b.leave(&key(24), Door::Stamp, Some(&s[1]), &item(4)), Status::Ok);
    b.check(t + 60).unwrap();
    assert_eq!(b.inbox().len(), 1);
}

#[test]
fn an_ask_is_taken_back_once_under_its_own_key_before_and_after_its_check() {
    let mut b = Box::new();
    let t = now();
    let s = stamps(2, al::month_of(t));
    // before
    assert_eq!(b.leave(&key(20), Door::Stamp, Some(&s[0]), &item(1)), Status::Ok);
    assert_eq!(b.leave(&key(20), Door::Stamp, None, &item(2)), Status::Ok);
    b.leave(&key(21), Door::Stamp, Some(&s[1]), &item(3));
    b.check(t).unwrap();
    // after
    assert_eq!(b.leave(&key(21), Door::Stamp, None, &item(4)), Status::Ok);
    let got: Vec<_> = b.inbox().into_iter().map(|(n, i)| (n.which, i)).collect();
    assert_eq!(got.len(), 2);
    assert!(got.contains(&("1".into(), item(2))) && got.contains(&("1".into(), item(4))), "the name shows it changed");
    // once: a key is no way to write on and on
    for k in [20, 21] {
        assert_eq!(b.leave(&key(k), Door::Stamp, None, &item(9)), Status::NotFound);
    }
}

#[test]
fn a_flood_of_asks_fills_the_asks_and_never_keeps_an_answer_out() {
    let mut b = Box::new();
    let t = now();
    let pass = Pass([40; 32]);
    let rec = Record { state: State::Friend, at: t, mine: Some(pass.0), ..Record::default() };
    b.put(PASSES, passes([&rec], &[5; 32], t).unwrap().concat());
    let month = al::month_of(t);
    for i in 0..MOST_ASKS {
        let mut k = [60; 32];
        k[..8].copy_from_slice(&(i as u64).to_be_bytes());
        let forged = Token::dummy(month, &mut rand_core::OsRng).to_string();
        assert_eq!(b.leave(&SigningKey::from_bytes(&k), Door::Stamp, Some(&forged), &item(1)), Status::Ok);
    }
    let s = stamps(1, month);
    assert_eq!(b.leave(&key(20), Door::Stamp, Some(&s[0]), &item(2)), Status::Refused, "later, not never");
    assert_eq!(b.leave(&pass.key(), Door::Pass, None, &item(3)), Status::Ok);
    // the forged ones are gone at the next checks, and the real one gets in;
    // checks that find nothing but forged ones come less and less often
    let mut checks = 0;
    for minute in 0..15 {
        let before = b.asked;
        b.check(t + 60 * minute).unwrap();
        checks += b.asked - before;
    }
    assert_eq!(checks, 4, "one at 0, 2, 6 and 14 minutes");
    assert_eq!(b.inbox().len(), 1);
    assert_eq!(b.leave(&key(20), Door::Stamp, Some(&s[0]), &item(2)), Status::Ok);
}

#[test]
fn a_pass_writes_and_reads_nothing_and_ends_with_the_list() {
    let b = Box::new();
    let t = now();
    let pass = Pass([40; 32]);
    let rec = Record { state: State::Friend, at: t, mine: Some(pass.0), ..Record::default() };
    // their devices put no inbox here: it may be on a box the sender does not
    // know, so that is no answer for good
    assert_eq!(b.leave(&pass.key(), Door::Pass, None, &item(1)), Status::Refused);
    b.put(PASSES, passes([&rec], &[5; 32], t).unwrap().concat());
    assert_eq!(b.leave(&pass.key(), Door::Pass, None, &item(1)), Status::Ok);
    assert_eq!(b.leave(&pass.key(), Door::Pass, None, &item(1)), Status::Ok, "the same again");
    assert_eq!(b.inbox().len(), 1);
    // a friend is no more than that: nothing of the owner's is read, listed,
    // changed or removed with a pass
    let o = owner_prefix(&me());
    b.put("index/x", b"a secret".to_vec());
    let inside = b.store.list(&format!("{o}{INBOX}/")).unwrap().remove(0);
    for name in [format!("{o}index/x"), inside, format!("{o}{PASSES}")] {
        for op in [Op::Get, Op::Range, Op::Exists, Op::Put, Op::Delete, Op::Spot] {
            assert_eq!(b.call(&pass.key(), op, &name, 0, vec![]).status, Status::Refused, "{op:?} {name}");
        }
    }
    for op in [Op::List, Op::Free, Op::Reach, Op::Disks] {
        assert_ne!(b.call(&pass.key(), op, "", 0, vec![]).status, Status::Ok);
    }
    // nor does another person's box space open, or any other name
    let other = owner_prefix(&key(2).verifying_key().to_bytes());
    for name in [format!("{other}{INBOX}"), format!("{o}index/x"), format!("{o}people/passes"), INBOX.to_string()] {
        assert_ne!(b.call(&pass.key(), Op::People, &name, 0, body(Door::Pass, None, &item(7))).status, Status::Ok, "{name}");
    }
    // too much waiting from one
    for i in 2..=MOST_A_PASS as u8 {
        assert_eq!(b.leave(&pass.key(), Door::Pass, None, &item(i)), Status::Ok);
    }
    assert_eq!(b.leave(&pass.key(), Door::Pass, None, &item(99)), Status::Refused);
    // removed: the list no longer has it
    b.put(PASSES, passes([], &[5; 32], t).unwrap().concat());
    assert_eq!(b.leave(&pass.key(), Door::Pass, None, &item(100)), Status::Refused);
    // which is no answer for good: a pass made since looks the same to a box
    // that their device has not reached yet
    let new = Pass([41; 32]);
    assert_eq!(b.leave(&new.key(), Door::Pass, None, &item(1)), Status::Refused);
    let rec = Record { mine: Some(new.0), ..rec };
    b.put(PASSES, passes([&rec], &[5; 32], t).unwrap().concat());
    assert_eq!(b.leave(&new.key(), Door::Pass, None, &item(1)), Status::Ok);
}

#[test]
fn a_link_takes_one_answer_until_its_time() {
    let b = Box::new();
    let link = key(30);
    let slot = format!("{LINKS}{}", hex(&link.verifying_key().to_bytes()));
    // no inbox of theirs here, as with a pass; then one that has yet to hear of
    // the link, or never will: neither is an answer for good
    assert_eq!(b.leave(&link, Door::Link, None, &item(1)), Status::Refused);
    b.put(PASSES, passes([], &[5; 32], now()).unwrap().concat());
    assert_eq!(b.leave(&link, Door::Link, None, &item(1)), Status::Refused);
    b.put(&slot, (now() + 60).to_be_bytes().to_vec());
    assert_eq!(b.leave(&link, Door::Link, None, &item(1)), Status::Ok);
    assert_eq!(b.leave(&link, Door::Link, None, &item(1)), Status::Ok, "the same again");
    assert_eq!(b.leave(&link, Door::Link, None, &item(2)), Status::NotFound, "opened by another");
    // what the key wrote is told to that key, as a hash, and to no other
    assert_eq!(b.holds(&link), [*blake3::hash(&item(1)).as_bytes()]);
    assert!(b.holds(&key(32)).is_empty());
    // a device that had not heard put the slot back: still answered
    b.put(&slot, (now() + 60).to_be_bytes().to_vec());
    assert_eq!(b.leave(&link, Door::Link, None, &item(2)), Status::NotFound);
    assert_eq!(b.inbox().len(), 1);
    let old = key(31);
    b.put(&format!("{LINKS}{}", hex(&old.verifying_key().to_bytes())), now().to_be_bytes().to_vec());
    assert_eq!(b.leave(&old, Door::Link, None, &item(1)), Status::NotFound);
}

#[test]
fn what_is_no_item_is_not_stored_and_old_ones_go() {
    let b = Box::new();
    let s = stamps(1, al::month_of(now()));
    for bad in [vec![], item(1)[1..].to_vec(), vec![1; SEALED + 1]] {
        assert_eq!(b.leave(&key(20), Door::Stamp, Some(&s[0]), &bad), Status::Bad);
    }
    // another key may not leave one with no door it knows
    assert_eq!(b.call(&key(20), Op::People, &format!("{}{INBOX}", owner_prefix(&me())), 0, vec![7; SEALED + 3]).status, Status::Bad);
    let o = owner_prefix(&me());
    let old = Named { door: Door::Pass, from: "a".repeat(64), which: "0".into(), at: now() - ASK_LIFE };
    b.store.put(&format!("{o}{INBOX}/{}", old.file()), &item(1)).unwrap();
    b.put(PASSES, Pass([40; 32]).public().to_vec());
    b.leave(&Pass([40; 32]).key(), Door::Pass, None, &item(2));
    assert_eq!(b.inbox().len(), 1);
}

#[test]
fn stamps_wait_while_the_worker_is_away_and_its_key_is_kept_as_first_read() {
    let mut b = Box::new();
    let t = now();
    let month = al::month_of(t);
    let s = stamps(2, month);
    b.leave(&key(20), Door::Stamp, Some(&s[0]), &item(1));
    let entry = BoxEntry { name: "home1".into(), key: b.server.key(), at: 1, sig: [0; 64] };
    assert!(b.people.check_with(t, &key(9), &entry, &mut |_| Err("away".into())).is_err());
    // not asked again at once, nor each minute
    let mut asked = 0;
    let _ = b.people.check_with(t + 60, &key(9), &entry, &mut |_| { asked += 1; Err("away".into()) });
    assert_eq!(asked, 0);
    b.check(t + 120).unwrap();
    assert_eq!(b.inbox().len(), 1);
    // never answered for a day: dropped, not kept for ever
    b.leave(&key(21), Door::Stamp, Some(&s[1]), &item(2));
    let _ = b.people.check_with(t + 3 * 86_400, &key(9), &entry, &mut |_| Err("away".into()));
    assert!(b.store.list(&format!("{}people/new/", owner_prefix(&me()))).unwrap().is_empty());
    assert!(b.people.month_key(month).is_none());
    assert_eq!(b.call(&key(20), Op::People, &format!("{}{INBOX}", owner_prefix(&me())), 1, vec![]).status, Status::Refused);
    // a key that could not be read is not asked for each minute
    assert!(b.people.may_ask_key(t) && !b.people.may_ask_key(t + 60) && b.people.may_ask_key(t + 3600));
    b.people.take_key(month, [7; 32], t).unwrap();
    assert!(b.people.take_key(month, [8; 32], t).is_err());
    assert_eq!(b.call(&key(20), Op::People, &format!("{}{INBOX}", owner_prefix(&me())), 1, vec![]).body, [7; 32]);
}

// a relay that is there and would hear of it: nothing is sent to it
#[test]
fn an_item_never_goes_by_the_cloudflare_relay() {
    use commonty_storage_net::remote::Route;
    let relay = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    relay.set_nonblocking(true).unwrap();
    let to = Reached { key: key(9).verifying_key().to_bytes(), routes: vec![Route::Relay(format!("http://{}", relay.local_addr().unwrap()))] };
    let left = leave(&[to], None, &key(20), &me(), &body(Door::Pass, None, &item(1)));
    assert!(matches!(left, Left::Later(_)), "{left:?}");
    assert!(relay.accept().is_err(), "the relay was asked");
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap()
}
fn hash(n: u8) -> Key {
    *blake3::hash(&item(n)).as_bytes()
}

// An answer whose own answer was lost, sealed anew: the box that has it is enough,
// and where that one is silent another box's "old" ends nothing
#[test]
fn an_answer_sealed_anew_is_not_refused_by_the_box_that_has_it() {
    let (rt, a, b) = (rt(), Box::new(), Box::new());
    let link = key(30);
    let slot = format!("{LINKS}{}", hex(&link.verifying_key().to_bytes()));
    a.put(&slot, (now() + 60).to_be_bytes().to_vec());
    assert_eq!(a.leave(&link, Door::Link, None, &item(1)), Status::Ok);
    b.put(&slot, now().to_be_bytes().to_vec());
    let (at_a, at_b) = (a.reached(&rt), b.reached(&rt));
    let gone = Reached { key: at_a.key, routes: vec![commonty_storage_net::remote::Route::Direct("http://127.0.0.1:1".into())] };
    let anew = body(Door::Link, None, &item(2));
    let had = [hash(1)].into();
    let of = |r: &Reached| Reached { key: r.key, routes: r.routes.clone() };
    let both = [of(&at_b), of(&at_a)];
    assert_eq!(leave(&both, None, &link, &me(), &anew), Left::Gone, "as it was refused");
    assert_eq!(leave_again(&both, None, &link, &me(), &anew, &had, false), Left::Taken);
    let left = leave_again(&[of(&at_b), gone], None, &link, &me(), &anew, &had, false);
    assert!(matches!(left, Left::Later(_)), "{left:?}");
    // somebody else's
    assert_eq!(leave_again(&both, None, &link, &me(), &anew, &[hash(3)].into(), false), Left::Gone);
    assert_eq!(a.inbox().len(), 1);
}

// Two boxes took one ask, each answer lost: it is taken back at both, whichever of
// them its stamp counts at
#[test]
fn an_ask_two_boxes_have_is_taken_back_at_both() {
    let (rt, a, b) = (rt(), Box::new(), Box::new());
    let stamp = stamps(1, al::month_of(now())).remove(0);
    let by = key(20);
    for x in [&a, &b] {
        assert_eq!(x.leave(&by, Door::Stamp, Some(&stamp), &item(1)), Status::Ok);
    }
    let boxes = [a.reached(&rt), b.reached(&rt)];
    let back = body(Door::Stamp, None, &item(2));
    for _ in 0..2 {
        assert_eq!(leave_again(&boxes, None, &by, &me(), &back, &[hash(2)].into(), true), Left::Taken);
    }
    for x in [&a, &b] {
        assert_eq!(x.holds(&by), [hash(2)]);
    }
}

// An ask taken back on two devices of one person: the second one's is refused for
// good where the first one's came before it, and holds up nothing after it
#[test]
fn an_ask_taken_back_on_another_device_already_is_done_with() {
    let (rt, a) = (rt(), Box::new());
    let stamp = stamps(1, al::month_of(now())).remove(0);
    let by = key(20);
    assert_eq!(a.leave(&by, Door::Stamp, Some(&stamp), &item(1)), Status::Ok);
    assert_eq!(a.leave(&by, Door::Stamp, None, &item(2)), Status::Ok);
    let back = body(Door::Stamp, None, &item(3));
    assert_eq!(leave(&[a.reached(&rt)], None, &by, &me(), &back), Left::Gone);
    let again = |boxes: &[Reached]| leave_again(boxes, None, &by, &me(), &back, &[hash(3)].into(), true);
    assert_eq!(again(&[a.reached(&rt)]), Left::Gone);
    // a silent box may have the ask unchanged: that one waits
    let silent = Reached { key: key(9).verifying_key().to_bytes(), routes: vec![commonty_storage_net::remote::Route::Direct("http://127.0.0.1:1".into())] };
    let left = again(&[a.reached(&rt), silent]);
    assert!(matches!(left, Left::Later(_)), "{left:?}");
    // a box that never had the ask holds nothing up
    let b = Box::new();
    assert_eq!(again(&[a.reached(&rt), b.reached(&rt)]), Left::Gone);
    assert!(b.holds(&by).is_empty());
    assert_eq!(a.holds(&by), [hash(2)]);
}
