//! One test for each threat in docs/design/records.md, and one for each hole
//! the simulator found, told directly.
use commonty_records::Disk as _;
use commonty_records::batch::MOST_STEP;
use commonty_records::replica::set;
use commonty_records::{Access, Batch, Kind, LogId, Op, Refused, Replica, Seal};
use commonty_records_sim::io::{MemDisk, SimSeal};

type Device = Replica<MemDisk, SimSeal>;

const A: LogId = [1; 16];
const B: LogId = [2; 16];
const C: LogId = [3; 16];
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
fn put(d: &mut Device, field: &str, value: &str) {
    d.write(vec![set("t", R, field, Kind::Latest, b"", Some(value.as_bytes()))], 0).unwrap();
}
fn delete(d: &mut Device) {
    d.write(vec![set("t", R, "deleted", Kind::Latest, b"", Some(&[1]))], 0).unwrap();
}
/// Everything `from` holds, to `to`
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
    let cells = d.cells();
    let of_it = cells.record("t", &R);
    let (key, values) = of_it.iter().find(|(k, _)| &*k.field == field)?;
    commonty_records::state::shown(key.kind, values).map(|v| String::from_utf8_lossy(&v.bytes).into_owned())
}
fn remove(access: &mut Access, remover: &Device, log: LogId) {
    let head = remover.applied().get(&log).copied().unwrap_or_default();
    access.remove(log, head.count, head.last);
}

#[test]
fn removed_writer() {
    let mut acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    put(&mut b, "seen", "stays");
    exchange(&mut a, &mut b);
    put(&mut b, "unseen", "does not count");
    remove(&mut acc, &a, B);
    a.set_access(acc.clone());
    give(&b, &mut a);
    assert_eq!(value(&a, "seen").as_deref(), Some("stays"));
    assert_eq!(value(&a, "unseen"), None);
    b.set_access(acc);
    assert_eq!(b.write(vec![set("t", R, "seen", Kind::Latest, b"", Some(b"x"))], 0), Err(Refused::NotAWriter));
    assert_eq!(a.cells(), b.cells());
}

#[test]
fn inflated_order() {
    // a batch numbered as high as allowed pins nothing: seeing it, one writes over it
    let acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    let op: Op = set("t", R, "f", Kind::Latest, b"", Some(b"high"));
    let high = Batch { log: B, n: 0, num: MOST_STEP, prev: [0; 32], seen: Vec::new(), ack: None, ops: vec![op.clone()] };
    assert!(a.receive(B, 0, &SimSeal.seal(&B, 0, &high.encode())));
    assert_eq!(value(&a, "f").as_deref(), Some("high"));
    put(&mut a, "f", "after");
    assert_eq!(value(&a, "f").as_deref(), Some("after"));
    // and past the bound it is not taken at all
    let past = Batch { num: MOST_STEP + 1, ..high };
    b.receive(B, 0, &SimSeal.seal(&B, 0, &past.encode()));
    assert_eq!(value(&b, "f"), None);
}

/// A writer numbers its first batch as high as it may, one device sees that and
/// writes on, and another removes the writer having seen nothing of it
#[test]
fn a_high_number_since_cut_off_takes_no_one_with_it() {
    let mut acc = access(&[A, B]);
    let (mut a, remover) = (device(A, &acc), device(A, &acc));
    let op: Op = set("t", R, "f", Kind::Latest, b"", Some(b"high"));
    let high = Batch { log: B, n: 0, num: MOST_STEP, prev: [0; 32], seen: Vec::new(), ack: None, ops: vec![op] };
    assert!(a.receive(B, 0, &SimSeal.seal(&B, 0, &high.encode())));
    put(&mut a, "mine", "confirmed");
    remove(&mut acc, &remover, B);
    a.set_access(acc.clone());
    assert_eq!(value(&a, "mine").as_deref(), Some("confirmed"));
    put(&mut a, "mine", "and on");
    assert_eq!(value(&a, "mine").as_deref(), Some("and on"));
}

#[test]
fn forked_log() {
    let acc = access(&[A, B]);
    let mut a = device(A, &acc);
    let (mut b1, mut b2) = (device(B, &acc), device(B, &acc));
    put(&mut b1, "f", "one");
    put(&mut b2, "f", "two");
    give(&b1, &mut a);
    assert_eq!(value(&a, "f").as_deref(), Some("one"));
    give(&b2, &mut a);
    // the log stops at the fork, whichever arrived first
    assert_eq!(value(&a, "f"), None);
    // until a removal names one
    let mut named = acc.clone();
    let mut witness = device(A, &acc);
    give(&b2, &mut witness);
    remove(&mut named, &witness, B);
    a.set_access(named);
    assert_eq!(value(&a, "f").as_deref(), Some("two"));
}

#[test]
fn lying_checkpoint() {
    let acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    put(&mut a, "f", "true");
    exchange(&mut a, &mut b);
    let mut lie = a.make_checkpoint().unwrap();
    // the same cells but for one byte of one value
    let keys = commonty_records::ListKeys { seal: [3; 32], cut: [4; 32] };
    let mut cells = lie.cells(&keys, &a.disk.pages()).unwrap();
    let (mut key, mut at) = (None, None);
    cells.each(|k, v| {
        if let Some(v) = v.iter().find(|v| v.bytes == b"true") {
            (key, at) = (Some(k.clone()), Some(v.at));
        }
    });
    let (key, at) = (key.unwrap(), at.unwrap());
    let op = Op { table: key.table.to_string(), record: key.record, field: key.field.to_string(), member: key.member.clone(), kind: key.kind, time: 0, creates: false, value: Some(b"True".to_vec()), replaces: vec![at], extra: None };
    cells.apply(&op, 1_000, at);
    lie.root = commonty_records::checkpoint::tree(&cells, &keys, &*a.disk.pages()).unwrap();
    assert!(!b.verify(&lie));
    assert!(!b.owes_ack() && b.settled().is_none());
}

/// Makes a checkpoint on `a`, has `b` agree, and settles it on both
fn settle(a: &mut Device, b: &mut Device) {
    let cp = a.make_checkpoint().unwrap();
    assert!(b.verify(&cp));
    a.write(Vec::new(), 0).unwrap();
    b.write(Vec::new(), 0).unwrap();
    exchange(a, b);
    assert_eq!(a.settled().map(|c| c.id()), Some(cp.id()));
}

#[test]
fn a_newcomer_takes_only_what_every_writer_agreed_to() {
    // a and c settle something between themselves, as if b had never been
    let without_b = access(&[A, C]);
    let (mut a, mut c) = (device(A, &without_b), device(C, &without_b));
    put(&mut a, "f", "v");
    exchange(&mut a, &mut c);
    settle(&mut a, &mut c);
    let settled = a.settled_head().unwrap();
    let take = |d: &mut Device| d.start_from_head(&settled, |name| a.page(name));
    assert!(!take(&mut device([4; 16], &access(&[A, B]))));
    assert!(!take(&mut device([4; 16], &access(&[B]))));
    let mut newcomer = device([4; 16], &without_b);
    assert!(take(&mut newcomer));
    assert_eq!(value(&newcomer, "f").as_deref(), Some("v"));
    // found: every writer that agreed was removed since, cut below where it
    // said so: the newcomer still reads what they settled
    let mut both_lost = without_b.clone();
    remove(&mut both_lost, &a, A);
    remove(&mut both_lost, &a, C);
    let take = |d: &mut Device| d.start_from_head(&settled, |name| a.page(name));
    both_lost.admit([4; 16], Vec::new());
    let mut newcomer = device([4; 16], &both_lost);
    assert!(take(&mut newcomer));
    assert_eq!(value(&newcomer, "f").as_deref(), Some("v"));
}

#[test]
fn clean_up_forgets_deleted_records_and_shrinks() {
    let acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    put(&mut a, "f", "v");
    delete(&mut a);
    exchange(&mut a, &mut b);
    settle(&mut a, &mut b);
    assert!(a.cells().is_deleted("t", &R));
    exchange(&mut a, &mut b);
    settle(&mut b, &mut a);
    assert!(a.cells() == &Default::default() && b.cells() == &Default::default());
    assert_eq!(a.cells(), b.cells());
}

/// Found: a removed device wrote again an unsent edit to a record since
/// deleted and forgotten, which came back as a fragment
#[test]
fn found_replay_does_not_bring_back_a_forgotten_record() {
    let mut acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    put(&mut a, "f", "v");
    exchange(&mut a, &mut b);
    put(&mut b, "g", "offline edit");
    // a new record the same device made offline is still safe to write again
    b.write(vec![set("t", [9; 16], "f", Kind::Latest, b"", Some(b"new"))], 0).unwrap();
    delete(&mut a);
    remove(&mut acc, &a, B);
    a.set_access(acc.clone());
    b.set_access(acc.clone());
    let gone = device(C, &acc);
    let (safe, unsure) = b.unsent(0, &gone).unwrap();
    assert_eq!(safe.iter().map(|o| o.record).collect::<Vec<_>>(), [[9; 16]]);
    assert_eq!(unsure.iter().map(|o| o.record).collect::<Vec<_>>(), [R]);
    // still there but deleted, unseen: for the person to choose
    let (_, unsure) = b.unsent(0, &a).unwrap();
    assert!(unsure.iter().any(|o| o.record == R));
}

/// Found: two devices made the same record id apart (an import does); one
/// deleted it and it was forgotten, then the other's creation was written again
#[test]
fn found_replay_of_a_creation_does_not_undo_a_forgotten_deletion() {
    let mut acc = access(&[A, B, C]);
    let (mut a, mut b, mut c) = (device(A, &acc), device(B, &acc), device(C, &acc));
    put(&mut b, "g", "made offline");
    put(&mut a, "f", "v");
    delete(&mut a);
    remove(&mut acc, &a, B);
    for d in [&mut a, &mut b, &mut c] {
        d.set_access(acc.clone());
    }
    exchange(&mut a, &mut c);
    settle(&mut a, &mut c);
    exchange(&mut a, &mut c);
    settle(&mut c, &mut a);
    assert!(a.cells() == &Default::default(), "not forgotten");
    let (safe, unsure) = b.unsent(0, &a).unwrap();
    assert!(safe.is_empty(), "{safe:?}");
    assert_eq!(unsure.len(), 1);
}

/// Found: a log admitted while the boxes were empty wrote before it could
/// know what had been forgotten, and what it wrote would never count
#[test]
fn found_a_new_log_waits_for_its_start() {
    let mut acc = access(&[A]);
    let mut a = device(A, &acc);
    put(&mut a, "f", "v");
    acc.admit(C, vec![(A, 1)]);
    let mut c = device(C, &acc);
    // it writes all the same, sees what it wrote, and is told to say it again
    put(&mut c, "g", "early");
    assert_eq!(value(&c, "g").as_deref(), Some("early"));
    assert!(c.stuck() && c.shut_out(&C) == Some(0) && c.next_checkpoint().is_none());
    assert_eq!(c.rewrite_own(), Err(Refused::Behind));
    give(&a, &mut c);
    c.rewrite_own().unwrap();
    assert!(!c.stuck());
    put(&mut c, "f", "after");
    a.set_access(acc);
    give(&c, &mut a);
    assert_eq!(value(&a, "f").as_deref(), Some("after"));
    assert_eq!(value(&a, "g").as_deref(), Some("early"));
}

/// Found: a checkpoint forgot things while a removed writer's accepted batch
/// was missing, which then could never be taken
#[test]
fn found_nothing_is_forgotten_before_removed_logs_are_covered() {
    let mut acc = access(&[A, B, C]);
    let (mut a, mut b, mut c) = (device(A, &acc), device(B, &acc), device(C, &acc));
    put(&mut c, "kept", "from the removed");
    give(&c, &mut a);
    put(&mut a, "f", "v");
    delete(&mut a);
    // b never got c's batch
    for (l, n, batch) in a.batches().filter(|x| x.0 == A) {
        b.receive(l, n, batch);
    }
    remove(&mut acc, &a, C);
    a.set_access(acc.clone());
    b.set_access(acc.clone());
    // the remover settles with b, and again: nothing may be forgotten yet
    let cp = b.make_checkpoint().unwrap();
    give(&b, &mut a);
    let agreed = a.verify(&cp);
    if agreed {
        a.write(Vec::new(), 0).unwrap();
    }
    b.write(Vec::new(), 0).unwrap();
    exchange(&mut a, &mut b);
    let next = b.make_checkpoint().unwrap();
    assert!(next.floor.is_empty(), "forgot while a counted batch was uncovered");
    // once it arrives it counts
    give(&c, &mut b);
    assert_eq!(value(&b, "deleted").as_deref(), Some("\u{1}"));
    assert!(b.cells().record("t", &R).iter().any(|(k, _)| &*k.field == "kept"));
}

/// A write is on disk when it returns, whatever a crash does after
#[test]
fn a_crash_loses_nothing_confirmed() {
    let acc = access(&[A]);
    let mut a = device(A, &acc);
    put(&mut a, "f", "confirmed");
    for torn in 0..200 {
        let mut disk = a.disk.clone();
        // the start of another entry, as a write that did not finish leaves it
        disk.data.extend_from_slice(&commonty_records::disk::frame(1, &[7; 40])[..30]);
        disk.crash(torn);
        let again = Replica::open(A, disk, SimSeal, acc.clone()).unwrap();
        assert_eq!(value(&again, "f").as_deref(), Some("confirmed"));
    }
}

/// Levels off with what is live: many writes to a few records, with clean-up
#[test]
fn growth_levels_off() {
    let acc = access(&[A, B]);
    let (mut a, mut b) = (device(A, &acc), device(B, &acc));
    let mut sizes = Vec::new();
    for round in 0..40 {
        for i in 0..50 {
            put(&mut a, &format!("f{}", i % 5), &format!("{round:04}-{i:04}"));
        }
        exchange(&mut a, &mut b);
        settle(&mut a, &mut b);
        sizes.push(a.disk.data.len());
    }
    assert!(sizes[39] <= sizes[2] + 256, "journal grew with history: {sizes:?}");
}
