//! Each rule of the core that a writer who does not keep to it could break,
//! told directly: with the rule out of the code, its test fails.
use commonty_records::codec::{Reader, Writer};
use commonty_records::checkpoint::Head;
use commonty_records::replica::set;
use commonty_records::{hash, Access, Batch, Checkpoint, Hash, Kind, LogId, Op, PageStore as _, Replica, Seal};
use commonty_records_sim::io::{MemDisk, SimSeal};

type Device = Replica<MemDisk, SimSeal>;

const A: LogId = [1; 16];
const B: LogId = [2; 16];
const C: LogId = [3; 16];
/// writes what it likes
const H: LogId = [8; 16];
const R: [u8; 16] = [7; 16];

fn access(logs: &[LogId]) -> Access {
    let mut a = Access::default();
    for l in logs {
        a.admit(*l, Vec::new());
    }
    a
}
fn device(log: LogId, a: &Access) -> Device {
    Replica::open(log, MemDisk::default(), SimSeal, a.clone()).unwrap()
}
fn op(field: &str, value: &str) -> Op {
    set("t", R, field, Kind::Latest, b"", Some(value.as_bytes()))
}
fn put(d: &mut Device, field: &str, value: &str) {
    d.write(vec![op(field, value)], 0).unwrap();
}
fn give(from: &Device, to: &mut Device) {
    if let Some(head) = from.settled_head() {
        to.start_from_head(&head, |name| from.page(name));
    }
    let batches: Vec<_> = from.batches().map(|(l, n, b)| (l, n, b.to_vec())).collect();
    for (l, n, b) in batches {
        to.receive(l, n, &b);
    }
}
fn exchange(a: &mut Device, b: &mut Device) {
    give(a, b);
    give(b, a);
}
fn value(d: &Device, field: &str) -> Option<String> {
    let cells = d.cells().record("t", &R);
    let (key, values) = cells.iter().find(|(k, _)| &*k.field == field)?;
    commonty_records::state::shown(key.kind, values).map(|v| String::from_utf8_lossy(&v.bytes).into_owned())
}

/// A member with the keys and no rules: each batch says what it is told to
struct Liar {
    log: LogId,
    n: u64,
    prev: Hash,
}
impl Liar {
    fn new(log: LogId) -> Liar {
        Liar { log, n: 0, prev: [0; 32] }
    }
    fn say(&mut self, num: u64, seen: &[(LogId, u64)], ack: Option<Hash>, ops: Vec<Op>, to: &mut [&mut Device]) {
        let plain = Batch { log: self.log, n: self.n, num, prev: self.prev, seen: seen.to_vec(), ack, ops }.encode();
        for d in to {
            d.receive(self.log, self.n, &SimSeal.seal(&self.log, self.n, &plain));
        }
        self.n += 1;
        self.prev = hash(&plain);
    }
}

#[test]
fn a_batch_numbered_no_higher_than_the_last_is_not_taken() {
    let acc = access(&[A, H]);
    let mut a = device(A, &acc);
    let mut h = Liar::new(H);
    h.say(5, &[], None, vec![op("f", "first")], &mut [&mut a]);
    h.say(5, &[], None, vec![op("g", "as high")], &mut [&mut a]);
    assert_eq!((value(&a, "f").as_deref(), value(&a, "g")), (Some("first"), None));
}

#[test]
fn a_writer_never_unsees() {
    let acc = access(&[A, H]);
    let mut a = device(A, &acc);
    put(&mut a, "f", "v");
    let mut h = Liar::new(H);
    h.say(5, &[(A, 1)], None, vec![op("g", "having seen it")], &mut [&mut a]);
    h.say(6, &[], None, vec![op("g", "having not")], &mut [&mut a]);
    assert_eq!(value(&a, "g").as_deref(), Some("having seen it"));
}

#[test]
fn a_new_writer_has_seen_its_start() {
    let mut acc = access(&[A]);
    let mut a = device(A, &acc);
    put(&mut a, "f", "v");
    acc.admit(H, vec![(A, 1)]);
    a.set_access(acc);
    Liar::new(H).say(5, &[], None, vec![op("g", "blind")], &mut [&mut a]);
    assert_eq!(value(&a, "g"), None);
}

/// What a removed log is said to have written past its cut lifts no bound
#[test]
fn a_removed_log_seen_to_the_end_of_time_lifts_nothing() {
    let mut acc = access(&[A, B, H]);
    let mut a = device(A, &acc);
    let mut b = device(B, &acc);
    put(&mut b, "f", "v");
    give(&b, &mut a);
    let head = a.applied()[&B];
    acc.remove(B, head.count, head.last);
    a.set_access(acc);
    Liar::new(H).say(u64::MAX, &[(B, u64::MAX)], None, vec![op("g", "the last word")], &mut [&mut a]);
    assert_eq!(value(&a, "g"), None);
}

/// A liar, the number it agrees under and what it says it has seen
type Blind<'a> = (&'a mut Liar, u64, &'a [(LogId, u64)]);

/// Settles what `a` holds with everyone, `h` agreeing to what it is shown
fn settle(a: &mut Device, others: &mut [&mut Device], h: Option<Blind>) {
    let cp = a.make_checkpoint().unwrap();
    a.write(Vec::new(), 0).unwrap();
    for d in others.iter_mut() {
        give(a, d);
        assert!(d.verify(&cp));
        d.write(Vec::new(), 0).unwrap();
        give(d, a);
    }
    if let Some((h, num, seen)) = h {
        h.say(num, seen, Some(cp.id()), Vec::new(), &mut [a]);
    }
    assert_eq!(a.settled().map(|c| c.id()), Some(cp.id()));
    for d in others.iter_mut() {
        give(a, d);
    }
}

/// A writer let in as if there were nothing to see cannot write under what
/// was forgotten: a deleted record stays gone
#[test]
fn a_batch_under_the_floor_is_not_taken() {
    let mut acc = access(&[A]);
    let mut a = device(A, &acc);
    put(&mut a, "f", "v");
    put(&mut a, "deleted", "\u{1}");
    settle(&mut a, &mut [], None);
    settle(&mut a, &mut [], None);
    assert!(!a.settled().unwrap().floor.is_empty(), "nothing was forgotten");
    acc.admit(H, Vec::new());
    a.set_access(acc);
    Liar::new(H).say(30, &[], None, vec![op("g", "back")], &mut [&mut a]);
    assert_eq!(value(&a, "g"), None);
}

/// A settled checkpoint counts only with each writer's agreement to that one
#[test]
fn an_agreement_to_nothing_is_none() {
    let acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    put(&mut a, "f", "v");
    put(&mut b, "g", "only a change");
    exchange(&mut a, &mut b);
    let others = b.batches().find(|x| x.0 == B).map(|x| x.2.to_vec()).unwrap();
    settle(&mut a, &mut [&mut b], None);
    let head = a.settled_head().unwrap();
    // the same head with b's agreement swapped for a batch of its that agreed
    // to nothing
    let mut r = Reader(&head);
    let mut w = Writer::default();
    let count = r.varint().unwrap();
    w.varint(count);
    for _ in 0..count {
        let log: LogId = r.array().unwrap();
        let (n, sealed) = (r.varint().unwrap(), r.bytes().unwrap());
        w.raw(&log);
        w.varint(if log == B { 0 } else { n });
        w.bytes(if log == B { &others } else { sealed });
    }
    w.raw(r.0);
    let mut newcomer = device(C, &acc);
    assert!(!newcomer.start_from_head(&w.0, |name| a.page(name)));
    assert!(newcomer.start_from_head(&head, |name| a.page(name)));
}

/// Nothing settles, so nothing of its is let go, before the last has agreed
#[test]
fn nothing_settles_with_one_agreement_lacking() {
    let acc = access(&[A, B, C]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    put(&mut a, "f", "v");
    exchange(&mut a, &mut b);
    let cp = a.make_checkpoint().unwrap();
    assert!(b.verify(&cp));
    a.write(Vec::new(), 0).unwrap();
    b.write(Vec::new(), 0).unwrap();
    exchange(&mut a, &mut b);
    assert!(a.settled().is_none() && b.settled().is_none());
}

/// An agreement in the middle of what is joined is still given
#[test]
fn joining_keeps_an_agreement() {
    let acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    put(&mut a, "f", "v");
    exchange(&mut a, &mut b);
    let cp = a.make_checkpoint().unwrap();
    a.write(Vec::new(), 0).unwrap();
    assert!(b.verify(&cp));
    for i in 0..4 {
        put(&mut b, "g", &i.to_string());
    }
    assert!(b.gather(0));
    exchange(&mut a, &mut b);
    assert_eq!(a.settled().map(|c| c.id()), Some(cp.id()));
}

/// Joined, a change made after another device's was read still says so: whoever
/// has the later first shows neither twice
#[test]
fn joining_keeps_what_was_seen_apart() {
    let acc = access(&[A, B, C]);
    let (mut a, mut b, mut c) = (device(A, &acc), device(B, &acc), device(C, &acc));
    let both = |v: &str| vec![set("t", R, "f", Kind::Both, b"", Some(v.as_bytes()))];
    a.write(both("a"), 0).unwrap();
    b.write(vec![op("g", "before")], 0).unwrap();
    give(&a, &mut b);
    b.write(both("b, over a"), 0).unwrap();
    b.write(vec![op("g", "after")], 0).unwrap();
    b.gather(0);
    // c gets b's first
    let theirs: Vec<_> = b.batches().filter(|x| x.0 == B).map(|(l, n, s)| (l, n, s.to_vec())).collect();
    for (l, n, s) in theirs {
        c.receive(l, n, &s);
    }
    give(&a, &mut c);
    assert_eq!(c.cells(), b.cells());
    let f = c.cells().record("t", &R).iter().find(|(k, _)| &*k.field == "f").map(|(_, v)| v.len());
    assert_eq!(f, Some(1));
}

/// "Where I was" shows what was written last by the clock, whatever its number
#[test]
fn newest_is_by_the_clock() {
    let acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    let at = |v: &str| vec![set("t", R, "f", Kind::Newest, b"", Some(v.as_bytes()))];
    a.write(at("later"), 200).unwrap();
    for i in 0..5 {
        b.write(at("earlier, with a higher number"), 100 + i).unwrap();
    }
    exchange(&mut a, &mut b);
    assert_eq!(value(&a, "f").as_deref(), Some("later"));
    assert_eq!(value(&b, "f").as_deref(), Some("later"));
}

/// A page that is not the one asked for is not taken, and does no harm
#[test]
fn a_wrong_page_is_not_taken() {
    let acc = access(&[A]);
    let mut a = device(A, &acc);
    for i in 0..200u8 {
        a.write(vec![set("t", [i; 16], "f", Kind::Latest, b"", Some(&[i; 90]))], 0).unwrap();
    }
    settle(&mut a, &mut [], None);
    let head = a.settled_head().unwrap();
    let mut b = device(B, &acc);
    let wrong = |name: &Hash| a.page(name).map(|mut p| {
        let at = p.len() / 2;
        p[at] ^= 1;
        p
    });
    let mut asked = 0;
    let took = b.start_from_head(&head, |name| {
        asked += 1;
        wrong(name)
    });
    assert!(asked > 0 && !took);
    assert_eq!(b.disk.pages.len(), 0, "kept a page that is not what its name says");
    assert!(b.start_from_head(&head, |name| a.page(name)));
    assert_eq!(a.cells(), b.cells());
}

/// A member agrees without having looked, so that agreement itself lies under
/// what is forgotten next. An honest device that had read it, and wrote: its
/// confirmed change stays, and it can go on writing
#[test]
fn a_member_who_agrees_blind_takes_no_ones_changes() {
    let (shown, written) = after_an_agreement(&[(A, 3), (B, 1)]);
    assert_eq!((shown, written), ([true; 2], Ok(())), "with every member honest");
    let (shown, written) = after_an_agreement(&[]);
    assert_eq!((shown, written), ([true; 2], Ok(())), "with one that agrees blind");
}

/// Whether a and b show what b wrote after h agreed having `seen`, and
/// whether b can write again
fn after_an_agreement(seen: &[(LogId, u64)]) -> ([bool; 2], Result<(), commonty_records::Refused>) {
    let acc = access(&[A, B, H]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    let mut h = Liar::new(H);
    put(&mut a, "f", "v");
    put(&mut a, "deleted", "\u{1}");
    settle(&mut a, &mut [&mut b], Some((&mut h, 10, &[(A, 2)])));
    let cp = a.make_checkpoint().unwrap();
    assert!(!cp.floor.is_empty(), "nothing is forgotten");
    a.write(Vec::new(), 0).unwrap();
    give(&a, &mut b);
    let other = |v: &str| vec![set("t", [9; 16], "f", Kind::Latest, b"", Some(v.as_bytes()))];
    h.say(20, seen, Some(cp.id()), vec![], &mut [&mut a, &mut b]);
    b.write(other("b's own"), 0).unwrap();
    assert!(b.verify(&cp));
    b.write(Vec::new(), 0).unwrap();
    exchange(&mut a, &mut b);
    // who has not seen what it agrees to has not agreed
    let blind = seen.is_empty();
    assert_eq!(a.settled().map(|c| c.id()) == Some(cp.id()), !blind);
    let shows = |d: &Device| d.cells().record("t", &[9; 16]).iter().any(|(_, v)| v.iter().any(|v| v.bytes == b"b's own"));
    ([shows(&a), shows(&b)], b.write(other("again"), 0).map(|_| ()))
}

/// A member replaces a value without saying it had seen it. Whichever of the
/// two reaches a device first, all show the same and agree to a checkpoint
#[test]
fn what_replaces_a_value_unseen_reads_the_same_in_any_order() {
    let acc = access(&[A, B, C, H]);
    let (mut a, mut b, mut c) = (device(A, &acc), device(B, &acc), device(C, &acc));
    let both = |v: &str| set("t", R, "f", Kind::Both, b"", Some(v.as_bytes()));
    a.write(vec![both("a's own")], 0).unwrap();
    let replacing = Op { replaces: vec![commonty_records::OpRef { log: A, n: 0, index: 0 }], ..both("h's") };
    let mut h = Liar::new(H);
    give(&a, &mut b);
    h.say(5, &[], None, vec![replacing], &mut [&mut a, &mut b, &mut c]);
    give(&a, &mut c);
    assert_eq!(a.applied(), c.applied());
    assert_eq!(b.cells(), c.cells(), "the same batches, in another order");
    let cp = a.make_checkpoint().unwrap();
    assert!(b.verify(&cp) && c.verify(&cp));
}

/// A member says it has seen more of a device's log than was ever sent. The
/// device joins its unsent batches into fewer: what it confirmed still shows,
/// and it goes on writing
#[test]
fn a_member_who_claims_what_was_never_sent_takes_no_ones_changes() {
    let acc = access(&[B, H]);
    let mut b = device(B, &acc);
    put(&mut b, "f", "one");
    put(&mut b, "f", "two");
    Liar::new(H).say(5, &[(B, 2)], None, vec![op("g", "h's")], &mut [&mut b]);
    put(&mut b, "f", "three");
    assert_eq!(value(&b, "f").as_deref(), Some("three"));
    b.gather(0);
    assert_eq!(value(&b, "f").as_deref(), Some("three"), "joined, it shows less than it had confirmed");
    put(&mut b, "f", "four");
}

/// Enough records that a checkpoint has pages of its own
fn many(d: &mut Device, value: u8) {
    for i in 0..60u8 {
        d.write(vec![set("t", [i; 16], "f", Kind::Latest, b"", Some(&[value; 200]))], 0).unwrap();
    }
}

/// What `from` wrote itself, without what it settled: with that go the pages
fn give_batches(from: &Device, to: &mut Device) {
    let own: Vec<_> = from.batches().filter(|x| x.0 == from.log).map(|(l, n, s)| (l, n, s.to_vec())).collect();
    for (l, n, s) in own {
        to.receive(l, n, &s);
    }
}

/// The power goes, and none of what was not synced is left
fn power_cut(d: Device, acc: &Access) -> Device {
    let (log, mut disk) = (d.log, d.disk);
    disk.crash(0);
    Replica::open(log, disk, SimSeal, acc.clone()).unwrap()
}

/// What a journal stands on is on disk before the journal says so
#[test]
fn a_newcomers_pages_outlive_a_power_cut() {
    let acc = access(&[A]);
    let mut a = device(A, &acc);
    many(&mut a, 1);
    settle(&mut a, &mut [], None);
    let mut b = device(B, &acc);
    assert!(b.start_from_head(&a.settled_head().unwrap(), |name| a.page(name)));
    let b = power_cut(b, &acc);
    assert!(b.cells() == a.cells() && !b.broken());
}

/// A checkpoint is offered, the power goes, and the others agree to it
#[test]
fn an_offered_checkpoint_outlives_a_power_cut() {
    let acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    many(&mut a, 1);
    exchange(&mut a, &mut b);
    let cp = a.make_checkpoint().unwrap();
    a.write(Vec::new(), 0).unwrap();
    let mut a = power_cut(a, &acc);
    assert!(b.verify(&cp));
    b.write(Vec::new(), 0).unwrap();
    // whether it still knows what it offered or not, it reads what it has
    give_batches(&b, &mut a);
    assert!(a.cells() == b.cells() && !a.broken());
    let a = power_cut(a, &acc);
    assert!(a.cells() == b.cells() && !a.broken());
}

/// Pages out of use are cleared while a checkpoint waits to be agreed to
#[test]
fn an_offered_checkpoint_outlives_a_clean_up() {
    let acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    (a.flush_at, a.spare_pages) = (3, 0);
    many(&mut a, 1);
    exchange(&mut a, &mut b);
    let cp = a.make_checkpoint().unwrap();
    many(&mut a, 2);
    a.compact();
    many(&mut a, 3);
    a.compact();
    assert!(b.verify(&cp));
    b.write(Vec::new(), 0).unwrap();
    give_batches(&b, &mut a);
    assert_eq!(a.settled().map(|c| c.id()), Some(cp.id()));
    assert!(!a.broken());
    let a = power_cut(a, &acc);
    give(&a, &mut b);
    assert!(a.cells() == b.cells() && !a.broken());
}

/// A sync fails as old pages are cleared out, at each of its steps in turn, and
/// the disk then says it is well: what is confirmed after that is on it, and so
/// are the pages of what settled
#[test]
fn a_clean_up_that_fails_is_not_passed_over() {
    let acc = access(&[A]);
    let mut stopped = 0;
    for step in 0..40 {
        let mut a = device(A, &acc);
        (a.flush_at, a.spare_pages) = (3, 0);
        many(&mut a, 1);
        a.next_checkpoint().unwrap();
        a.disk.fails_after(step, false);
        a.compact();
        let agreed = a.make_checkpoint();
        let done = a.write(Vec::new(), 0);
        stopped += u32::from(done.is_err());
        let settled = a.settled().map(|c| c.id());
        assert_eq!(settled.is_some(), done.is_ok());
        let a = power_cut(a, &acc);
        if done.is_ok() {
            assert_eq!(a.settled().map(|c| c.id()), agreed.map(|c| c.id()));
        }
        assert_eq!(a.cells().record("t", &[7; 16]).len(), 1);
    }
    assert!(stopped > 0);
}

/// A page fails to read: nothing is confirmed on top of what was not read
#[test]
fn nothing_is_written_over_a_page_that_fails() {
    let acc = access(&[A]);
    let mut a = device(A, &acc);
    many(&mut a, 1);
    settle(&mut a, &mut [], None);
    let mut a = power_cut(a, &acc);
    // the one read, and the disk is well again
    a.disk.fails_after(0, false);
    assert_eq!(a.write(vec![set("t", [5; 16], "g", Kind::Both, b"", Some(b"x"))], 0), Err(commonty_records::Refused::Disk));
    assert!(a.broken());
}

/// Of a removed log anyone may claim to have seen more than counts. Whoever
/// reads that claim cannot repeat it, and goes on writing all the same
#[test]
fn a_claim_past_a_cut_stops_no_reader() {
    let mut acc = access(&[A, B, H]);
    acc.remove(B, 0, [0; 32]);
    // as high as that claim may allow
    for num in [2 << 20, 3 << 20, 4 << 20, 1 << 40] {
        let mut a = device(A, &acc);
        put(&mut a, "f", "one");
        Liar::new(H).say(num, &[(A, 1), (B, u64::MAX)], None, vec![op("g", "h's")], &mut [&mut a]);
        put(&mut a, "f", "two");
        put(&mut a, "f", "three");
        assert_eq!(value(&a, "f").as_deref(), Some("three"), "after {num}");
    }
}

/// The same of a log that forked, which nobody has removed yet
#[test]
fn a_claim_past_a_fork_stops_no_reader() {
    let acc = access(&[A, B, H]);
    for num in [2 << 20, 3 << 20, 4 << 20, 1 << 40] {
        let mut a = device(A, &acc);
        for text in ["one", "another"] {
            Liar::new(B).say(1, &[], None, vec![op("x", text)], &mut [&mut a]);
        }
        Liar::new(H).say(num, &[(B, u64::MAX)], None, vec![op("g", "h's")], &mut [&mut a]);
        put(&mut a, "f", "two");
        put(&mut a, "f", "three");
        assert_eq!(value(&a, "f").as_deref(), Some("three"), "after {num}");
    }
}

/// What a device has counted is its own to write: another that writes there
/// takes none of it away
#[test]
fn nobody_writes_another_ones_count() {
    let acc = access(&[A, H]);
    let mut a = device(A, &acc);
    let count = |n: u64| set("t", R, "plays", Kind::Counter, &A, Some(&n.to_le_bytes()));
    a.write(vec![count(7)], 0).unwrap();
    Liar::new(H).say(9, &[(A, 1)], None, vec![count(0)], &mut [&mut a]);
    let (_, held) = a.cells().record("t", &R).into_iter().find(|(k, _)| k.member == A).unwrap();
    assert_eq!(held.last().unwrap().bytes, 7u64.to_le_bytes());
}

/// Two devices offer a checkpoint apart, and each agrees to its own first: all
/// settle one of them, and no device ever the other
#[test]
fn two_checkpoints_agreed_apart_settle_as_one() {
    /// the batches alone, not what is settled
    fn hand(from: &Device, to: &mut Device) {
        let batches: Vec<_> = from.batches().map(|(l, n, b)| (l, n, b.to_vec())).collect();
        batches.iter().for_each(|(l, n, b)| {
                let _ = to.receive(*l, *n, b);
            });
    }
    let mut firsts = std::collections::BTreeSet::new();
    for more in 0..16 {
        let acc = access(&[A, B, C]);
        let (mut a, mut b, mut c) = (device(A, &acc), device(B, &acc), device(C, &acc));
        put(&mut a, "f", &format!("a{more}"));
        put(&mut b, "g", &format!("b{more}"));
        let of_a = a.make_checkpoint().unwrap();
        let of_b = b.make_checkpoint().unwrap();
        a.write(Vec::new(), 0).unwrap();
        b.write(Vec::new(), 0).unwrap();
        // a third hears of both, in either order
        let mut both = [&of_a, &of_b];
        both.rotate_left(more % 2);
        hand(&a, &mut c);
        hand(&b, &mut c);
        for cp in both {
            if c.verify(cp) {
                c.write(Vec::new(), 0).unwrap();
            }
        }
        // each hears of the other's agreement before either goes over
        hand(&a, &mut b);
        hand(&b, &mut a);
        for (d, cp) in [(&mut a, &of_b), (&mut b, &of_a)] {
            if d.verify(cp) {
                d.write(Vec::new(), 0).unwrap();
            }
        }
        let mut settled = std::collections::BTreeSet::new();
        for _ in 0..6 {
            // all hear of all at once, before any hands on what it settled
            let said: Vec<_> = [&a, &b, &c].iter().flat_map(|d| d.batches().map(|(l, n, b)| (l, n, b.to_vec())).collect::<Vec<_>>()).collect();
            for d in [&mut a, &mut b, &mut c] {
                said.iter().for_each(|(l, n, b)| {
                let _ = d.receive(*l, *n, b);
            });
            }
            for d in [&mut a, &mut b, &mut c] {
                settled.extend(d.settled().map(|c| c.id()));
                for cp in [&of_a, &of_b] {
                    if d.settled().is_none() && !d.owes_ack() {
                        d.verify(cp);
                    }
                }
                if d.owes_ack() {
                    d.write(Vec::new(), 0).unwrap();
                }
            }
        }
        assert_eq!(settled.len(), 1, "with {more}");
        firsts.insert(settled.contains(&of_a.id()));
    }
    assert_eq!(firsts.len(), 2, "either is the lower at times");
}

/// A writer who joined unseen by a store that had cleaned up: what it wrote
/// can never count there, and that is said
#[test]
fn what_had_not_seen_the_forgotten_is_shut_out() {
    let mut acc = access(&[A]);
    let mut a = device(A, &acc);
    put(&mut a, "f", "x");
    a.write(vec![set("t", R, "deleted", Kind::Latest, b"", Some(&[1]))], 0).unwrap();
    for _ in 0..2 {
        a.make_checkpoint().unwrap();
        a.write(Vec::new(), 0).unwrap();
    }
    assert!(!a.settled().unwrap().floor.is_empty());
    acc.admit(B, Vec::new());
    let mut b = device(B, &acc);
    put(&mut b, "g", "y");
    a.set_access(acc);
    assert_eq!(a.shut_out(&B), None);
    for (l, n, bytes) in b.batches() {
        a.receive(l, n, bytes);
    }
    assert!(a.shut_out(&B) == Some(0) && value(&a, "g").is_none());
}

/// What the list of writers says a new one is to see first is not joined into
/// fewer: it would wait for a batch that never comes
#[test]
fn what_a_new_writer_waits_for_is_not_joined() {
    let mut acc = access(&[A]);
    let mut a = device(A, &acc);
    put(&mut a, "f", "x");
    put(&mut a, "g", "y");
    acc.admit(B, vec![(A, 2)]);
    a.set_access(acc.clone());
    a.gather(0);
    let mut b = device(B, &acc);
    give(&a, &mut b);
    put(&mut b, "h", "z");
}

/// What a device counted under a log it has left is kept as a part of its own,
/// under a name that begins with its new log's (store/src/rejoin.rs, `part`):
/// another that writes there takes none of it away either
#[test]
fn nobody_writes_what_another_counted_before_it_joined_again() {
    let acc = access(&[A, H]);
    let mut a = device(A, &acc);
    let part = [A, [77; 16]].concat();
    let count = |n: u64| set("t", R, "plays", Kind::Counter, &part, Some(&n.to_le_bytes()));
    a.write(vec![count(7)], 0).unwrap();
    Liar::new(H).say(9, &[(A, 1)], None, vec![count(0)], &mut [&mut a]);
    let (_, held) = a.cells().record("t", &R).into_iter().find(|(k, _)| k.member[..] == part).unwrap();
    assert_eq!(held.last().unwrap().bytes, 7u64.to_le_bytes());
}

/// What a device made again of a count, in a later log, adds nothing where the
/// log it was counted in counts after all: its last change is the same. But a
/// part of anything else, or of what is not here, does
#[test]
fn a_count_made_again_counts_once_beside_the_first() {
    let shows = |ops: Vec<(LogId, Vec<u8>, u64, u64)>| {
        let acc = access(&[A, B, C]);
        let mut to = device(C, &acc);
        for log in [A, B] {
            let mut d = device(log, &acc);
            for (_, member, n, time) in ops.iter().filter(|o| o.0 == log) {
                let mut op = set("t", R, "plays", Kind::Counter, member, Some(&n.to_le_bytes()));
                op.time = *time;
                d.write_again(vec![op]).unwrap();
            }
            give(&d, &mut to);
        }
        let record = commonty_records::view::record(to.cells(), "t", &R).unwrap();
        u64::from_le_bytes(record["plays"][..].try_into().unwrap())
    };
    let part = |was: &[u8], from: u64| [&B[..], &commonty_records::view::origin(was, from)].concat();
    let first = (A, A.to_vec(), 5, 1000);
    assert_eq!(shows(vec![first.clone(), (B, part(&A, 0), 5, 1000)]), 5, "all of it");
    assert_eq!(shows(vec![(A, A.to_vec(), 3, 900), first.clone(), (B, part(&A, 1), 2, 1000)]), 5, "from its second batch on");
    assert_eq!(shows(vec![(B, part(&A, 0), 5, 1000)]), 5, "the first is not here");
    assert_eq!(shows(vec![first.clone(), (B, part(&A, 1), 2, 1100)]), 7, "counted later than what is here");
    assert_eq!(shows(vec![first.clone(), (B, part(&H, 0), 5, 1000)]), 10, "of another, in the same moment");
    assert_eq!(shows(vec![first, (B, B.to_vec(), 5, 1000)]), 10, "counted by another, in the same moment");
}

/// A device agreed to a checkpoint, and then a log under it forked: until the
/// fork is dealt with it cannot say so again, and does not write for that at
/// every sync
#[test]
fn an_agreement_a_fork_undid_is_not_said_for_ever() {
    let acc = access(&[A, B, C]);
    let (mut a, mut c) = (device(A, &acc), device(C, &acc));
    Liar::new(B).say(1, &[], None, vec![op("x", "one")], &mut [&mut a, &mut c]);
    put(&mut c, "g", "c");
    give(&c, &mut a);
    let cp = c.make_checkpoint().unwrap();
    assert!(a.verify(&cp));
    Liar::new(B).say(1, &[], None, vec![op("x", "other")], &mut [&mut a]);
    let before = a.batches().count();
    for _ in 0..20 {
        // as each sync does
        if a.owes_ack() {
            a.write(Vec::new(), 0).unwrap();
        }
    }
    assert!(a.batches().count() <= before + 1, "{} empty batches in 20 syncs", a.batches().count() - before);
}

/// A device writes on while a log it had read is forked, and then the list
/// names the very chain it had read: what it wrote meanwhile counts, on a
/// device that hears of all this only then too
#[test]
fn what_was_written_during_a_fork_counts_after_it() {
    let mut acc = access(&[A, B, C]);
    let (mut a, mut c) = (device(A, &acc), device(C, &acc));
    let mut b = Liar::new(B);
    b.say(1, &[], None, vec![op("x", "0")], &mut [&mut a, &mut c]);
    let mut copy = Liar { n: b.n, prev: b.prev, log: B };
    b.say(2, &[], None, vec![op("x", "1")], &mut [&mut a, &mut c]);
    b.say(3, &[], None, vec![op("x", "2")], &mut [&mut a, &mut c]);
    put(&mut a, "f", "before");
    copy.say(2, &[], None, vec![op("y", "of the copy")], &mut [&mut a, &mut c]);
    put(&mut a, "f", "during");
    acc.remove(B, b.n, b.prev);
    a.set_access(acc.clone());
    c.set_access(acc.clone());
    exchange(&mut a, &mut c);
    let mut new = device(A, &acc);
    give(&a, &mut new);
    assert_eq!([&a, &c, &new].map(|d| value(d, "f")), [(); 3].map(|()| Some("during".to_string())));
    put(&mut a, "f", "after");
}

/// A checkpoint of A and B under a list the first box lost, and C, which knows
/// only the list that took its place
fn vouched_for(names: Option<&[LogId]>, now: &[LogId], more: impl Fn(&mut Device)) -> (bool, Option<String>) {
    let acc = access(&[A, B, H]);
    let (mut a, mut b, mut h) = (device(A, &acc), device(B, &acc), device(H, &acc));
    put(&mut a, "f", "old");
    put(&mut h, "g", "of h");
    exchange(&mut a, &mut b);
    exchange(&mut a, &mut h);
    exchange(&mut a, &mut b);
    let cp = a.make_checkpoint().unwrap();
    for d in [&mut a, &mut b, &mut h] {
        d.verify(&cp);
        d.write(Vec::new(), 0).unwrap();
    }
    for _ in 0..2 {
        exchange(&mut a, &mut b);
        exchange(&mut a, &mut h);
    }
    let head = a.settled_head().unwrap();
    // begun again: none of the logs could write when it settled, by this list
    let mut list = Access::default();
    (0..40).for_each(|_| list.pass());
    now.iter().for_each(|log| list.admit(*log, Vec::new()));
    if let Some(names) = names {
        list.vouch(a.settled().unwrap().id(), names.to_vec());
    }
    let mut c = device(C, &list);
    more(&mut c);
    let taken = c.start_from_head(&head, |name| a.page(name));
    (taken, value(&c, "f"))
}

#[test]
fn a_checkpoint_is_vouched_for_by_all_who_could_write() {
    let took = |names: Option<&[LogId]>, now: &[LogId]| {
        let (taken, shown) = vouched_for(names, now, |_| {});
        assert_eq!(taken, shown.is_some());
        taken
    };
    assert!(took(Some(&[A, B, H]), &[A, B, H, C]));
    // some have not come back yet, or were removed
    assert!(took(Some(&[A, B, H]), &[A, C]));
    // nobody vouched
    assert!(!took(None, &[A, B, H, C]));
    // names one who never agreed
    assert!(!took(Some(&[A, B, H, C]), &[A, B, H, C]));
    // leaves out one who wrote under it and still writes
    assert!(!took(Some(&[A, B]), &[A, B, H, C]));
    // nobody who agreed writes now
    assert!(!took(Some(&[A, B, H]), &[C]));
    assert!(!took(Some(&[]), &[A, C]));
}

/// What A shows of its own and of B's, and whether it still writes, after the
/// listed member H vouches for a checkpoint of its own making, which names H
/// alone and covers nothing of anyone else
fn after_a_word_of_ones_own(floor: &[(LogId, u64)], num: u64) -> (bool, [Option<String>; 3], bool) {
    let mut acc = access(&[A, B, H]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    put(&mut a, "f", "of a");
    put(&mut b, "g", "of b");
    exchange(&mut a, &mut b);
    let mut h = Liar::new(H);
    h.say(1, &[], None, Vec::new(), &mut [&mut a, &mut b]);
    let frontier = [(H, Head { count: 1, last: h.prev, num })].into();
    let cp = Checkpoint { access: 0, after: None, frontier, floor: floor.iter().copied().collect(), root: Vec::new() };
    let plain = Batch { log: H, n: 1, num: 2, prev: h.prev, seen: Vec::new(), ack: Some(cp.id()), ops: Vec::new() }.encode();
    let mut head = Writer::default();
    head.varint(1);
    head.raw(&H);
    head.varint(1);
    head.bytes(&SimSeal.seal(&H, 1, &plain));
    head.raw(&cp.manifest());
    acc.vouch(cp.id(), vec![H]);
    a.set_access(acc.clone());
    b.set_access(acc);
    let taken = a.start_from_head(&head.0, |_| None);
    let wrote = a.write(vec![op("h", "later")], 0).is_ok();
    exchange(&mut a, &mut b);
    (taken, ["f", "g", "h"].map(|f| value(&a, f)), wrote)
}

/// One listed member's word takes nothing another confirmed, and stops nobody
#[test]
fn a_member_who_vouches_for_its_own_making_takes_no_ones_changes() {
    let mut wrong = Vec::new();
    for (what, floor, num) in [("only itself", vec![], 1), ("a floor over others", vec![(A, 1000), (B, 1000)], 1), ("the highest number", vec![], u64::MAX)] {
        let (taken, shown, wrote) = after_a_word_of_ones_own(&floor, num);
        if shown != ["of a", "of b", "later"].map(|v| Some(v.to_string())) || !wrote {
            wrong.push(format!("{what}: taken {taken}, shown {shown:?}, writes {wrote}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What the checkpoint says stands under the changes of others: a listed member
/// who vouches for its own making gives nobody a count they never made, nor a
/// value in their place
#[test]
fn a_member_who_vouches_writes_no_ones_count() {
    let count = |n: u64| set("t", R, "plays", Kind::Counter, &A, Some(&n.to_le_bytes()));
    let mut acc = access(&[A, B, H]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    a.write(vec![count(1)], 0).unwrap();
    exchange(&mut a, &mut b);
    // at home the member plays both itself and A, up to a number of its choice
    let alone = access(&[A]);
    let mut played = device(A, &alone);
    for _ in 0..20 {
        played.write(vec![count(1000)], 0).unwrap();
    }
    let made = played.make_checkpoint().unwrap();
    let mut h = Liar::new(H);
    h.say(1, &[], None, Vec::new(), &mut [&mut a, &mut b]);
    let cp = Checkpoint { access: 0, after: None, frontier: [(H, Head { count: 1, last: h.prev, num: 1 })].into(), floor: Default::default(), root: made.root.clone() };
    let plain = Batch { log: H, n: 1, num: 2, prev: h.prev, seen: Vec::new(), ack: Some(cp.id()), ops: Vec::new() }.encode();
    let mut head = Writer::default();
    head.varint(1);
    head.raw(&H);
    head.varint(1);
    head.bytes(&SimSeal.seal(&H, 1, &plain));
    head.raw(&cp.manifest());
    acc.vouch(cp.id(), vec![H]);
    acc.admit(C, Vec::new());
    a.set_access(acc.clone());
    b.set_access(acc.clone());
    let mut new = device(C, &acc);
    let taken = [&mut a, &mut b, &mut new].map(|d| d.start_from_head(&head.0, |name| played.page(name)));
    exchange(&mut a, &mut b);
    exchange(&mut a, &mut new);
    let shows = |d: &Device| d.cells().record("t", &R).iter().filter(|(k, _)| k.kind == Kind::Counter).filter_map(|(_, v)| v.last()).map(|v| u64::from_le_bytes(v.bytes[..].try_into().unwrap())).sum::<u64>();
    assert_eq!([&a, &b, &new].map(shows), [1; 3], "taken {taken:?}");
}

/// A checkpoint vouched for is not taken where it would hide what a writer
/// since removed wrote: that one is not here to make it again. Nor is one that
/// is listed still but was silent for long. One that writes on under another
/// log is: refused, those on the checkpoint and this device would stay apart
#[test]
fn a_vouched_checkpoint_hides_nothing_of_a_removed_one() {
    let took = |wrote: bool, silent: bool, back: bool| {
        let mut acc = access(&[A, B, H]);
        let mut a = device(A, &acc);
        let mut gone = Liar::new(B);
        if wrote {
            gone.say(1, &[], None, vec![op("g", "of one since removed")], &mut [&mut a]);
            assert_eq!(value(&a, "g").as_deref(), Some("of one since removed"));
        }
        acc.remove(B, gone.n, gone.prev);
        let mut h = Liar::new(H);
        h.say(1, &[], None, Vec::new(), &mut [&mut a]);
        // what was forgotten under it, only its writer had seen
        let cp = Checkpoint { access: 0, after: None, frontier: [(H, Head { count: 1, last: h.prev, num: 1 })].into(), floor: [(H, 1)].into(), root: Vec::new() };
        let plain = Batch { log: H, n: 1, num: 2, prev: h.prev, seen: Vec::new(), ack: Some(cp.id()), ops: Vec::new() }.encode();
        let mut head = Writer::default();
        head.varint(1);
        head.raw(&H);
        head.varint(1);
        head.bytes(&SimSeal.seal(&H, 1, &plain));
        head.raw(&cp.manifest());
        acc.vouch(cp.id(), vec![H]);
        a.set_access(acc);
        a.still_here(silent.then_some(B).into_iter().collect());
        a.writes_on(back.then_some(B).into_iter().collect());
        a.start_from_head(&head.0, |_| None)
    };
    assert!(took(false, false, false), "the history does not say what it should");
    assert!(!took(true, false, false), "taken, and what the removed one wrote is hidden");
    assert!(!took(true, true, false), "taken, and what one silent for long wrote is hidden");
    assert!(took(true, true, true), "refused, though that one writes on");
}

/// The first box's list lacks a writer for a while, and is taken as it is. What
/// a device writes meanwhile, on top of a batch that had seen that writer,
/// counts once the list names it again, and so does all it writes later
#[test]
fn what_is_written_while_the_list_lacks_a_writer_counts_after_it() {
    let (whole, lacks) = (access(&[A, B]), access(&[A]));
    let (mut a, mut b) = (device(A, &whole), device(B, &whole));
    put(&mut b, "g", "of b");
    give(&b, &mut a);
    put(&mut a, "f", "having seen b");
    a.replace_access(lacks);
    put(&mut a, "f", "meanwhile");
    assert_eq!(value(&a, "f").as_deref(), Some("meanwhile"));
    a.replace_access(whole);
    exchange(&mut a, &mut b);
    assert_eq!([&a, &b].map(|d| value(d, "f")), [(); 2].map(|()| Some("meanwhile".to_string())), "a may write on: {:?}", a.write(vec![op("f", "later")], 0));
}

/// A member says it saw a batch of another's log, under a number no higher than
/// that one's. What an honest device writes having read it still shows to all
#[test]
fn a_member_who_numbers_low_hides_no_ones_changes() {
    let (one, two, liar) = ([1; 16], [2; 16], [3; 16]);
    let acc = access(&[one, two, liar]);
    let (mut a, mut b, mut l) = (device(one, &acc), device(two, &acc), Liar::new(liar));
    put(&mut a, "first", "of a");
    exchange(&mut a, &mut b);
    l.say(1, &[(one, 1)], None, vec![op("lie", "x")], &mut [&mut a, &mut b]);
    put(&mut b, "honest", "of b");
    for _ in 0..3 {
        exchange(&mut a, &mut b);
    }
    assert_eq!(value(&b, "honest").as_deref(), Some("of b"));
    assert_eq!(value(&a, "honest"), value(&b, "honest"), "b's change never shows to a");
    assert_eq!(value(&a, "lie"), value(&b, "lie"), "the member's own differs");
}

/// Two selves of a folder wrote under the same numbers, and the list says which
/// one counts. In whatever order their batches come, a device shows what it does
/// once it is opened again: not the first of the other self's for good, because
/// it stood alone for a while
#[test]
fn of_two_selves_the_same_counts_in_any_order() {
    let (mut one, mut two) = (Liar::new(B), Liar::new(B));
    let batch = |self_: &mut Liar, field: &str, num: u64| {
        let plain = Batch { log: B, n: self_.n, num, prev: self_.prev, seen: Vec::new(), ack: None, ops: vec![op(field, field)] }.encode();
        self_.prev = hash(&plain);
        self_.n += 1;
        (self_.n - 1, SimSeal.seal(&B, self_.n - 1, &plain))
    };
    let all = [batch(&mut one, "one", 1), batch(&mut one, "one after", 2), batch(&mut two, "two", 1), batch(&mut one, "one last", 3)];
    let mut acc = access(&[A, B]);
    acc.remove(B, one.n, one.prev);
    let shows = |d: &Device| ["one", "one after", "one last", "two"].map(|f| value(d, f).is_some());
    for order in 0..256usize {
        let at: Vec<usize> = (0..4).map(|i| order >> (2 * i) & 3).collect();
        let mut some = device(A, &acc);
        for i in &at {
            some.receive(B, all[*i].0, &all[*i].1);
            // as on opening: all of it is here before any of it is folded
            let mut now = device(A, &acc);
            for (l, n, b) in some.batches().map(|(l, n, b)| (l, n, b.to_vec())).collect::<Vec<_>>() {
                now.receive(l, n, &b);
            }
            now.replace_access(acc.clone());
            assert_eq!(shows(&some), shows(&now), "in the order {at:?}, after {i}");
        }
    }
}

/// A device wrote on what another did, and that one stood on the self of a
/// folder that does not count. Its writer makes it again once it comes back.
/// Until then this device shows what it wrote and goes on writing, and once the
/// other's log is closed everybody shows it
#[test]
fn what_stands_on_a_batch_that_never_counts_shows_and_stops_nobody() {
    let mut acc = access(&[A, B, H]);
    let mut a = device(A, &acc);
    let (mut one, mut two, mut h) = (Liar::new(B), Liar::new(B), Liar::new(H));
    one.say(1, &[], None, vec![op("one", "one")], &mut [&mut a]);
    h.say(2, &[(B, 1)], None, vec![op("h", "on one")], &mut [&mut a]);
    a.raise(9);
    put(&mut a, "a", "own");
    assert_eq!(value(&a, "a").as_deref(), Some("own"));
    // the self that counts numbered higher than what H wrote
    let mut unread = device(C, &acc);
    two.say(3, &[], None, vec![op("two", "two")], &mut [&mut unread]);
    acc.remove(B, two.n, two.prev);
    a.set_access(acc.clone());
    give(&unread, &mut a);
    assert_eq!(value(&a, "a").as_deref(), Some("own"), "its own is not shown");
    a.write(vec![op("more", "more")], 0).expect("it may write");
    assert_eq!(value(&a, "more").as_deref(), Some("more"));
    // H comes back and ends its log before what never counts
    acc.remove(H, 0, [0; 32]);
    a.set_access(acc.clone());
    let mut c = device(C, &acc);
    give(&a, &mut c);
    for d in [&a, &c] {
        assert_eq!(["a", "more", "two", "one", "h"].map(|f| value(d, f).is_some()), [true, true, true, false, false]);
    }
}
