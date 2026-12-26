//! Not some histories but every one: all that up to three devices can do in so
//! many steps on one record, and one history's batches in every order.
//! `EVERY_STEPS` goes further than the gate.
use commonty_records::{Access, Batch, LogId, Replica, Seal};
use commonty_records_sim::io::{MemDisk, SimSeal};
use commonty_records_sim::{model, run, Config, Script, Step, World};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

const DEVICES: u64 = 3;
const KINDS: u64 = 7;

fn step(kind: u64, device: u64) -> Step {
    let (record, box_) = (0, 0);
    match kind {
        0 => Step::Write { device, record, field: 0, value: device },
        1 => Step::Delete { device, record },
        2 => Step::Restore { device, record },
        3 => Step::Count { device, record, by: 1 },
        4 => Step::Sync { device, box_ },
        // a field that keeps both of two values written apart
        5 => Step::Write { device, record, field: 2, value: device },
        _ => Step::Checkpoint { device, box_ },
    }
}

/// The `n`th history of `len` steps, or none where it is another one with the
/// devices named otherwise: they first come up in order
fn history(mut n: u64, len: u32) -> Option<Vec<Step>> {
    let mut known = 0;
    let mut steps = Vec::new();
    for _ in 0..len {
        let (kind, device) = (n % KINDS, n / KINDS % DEVICES);
        n /= KINDS * DEVICES;
        if device > known {
            return None;
        }
        known = known.max(device + 1);
        steps.push(step(kind, device));
    }
    Some(steps)
}

fn every(before: &[Step], len: u32) {
    let cfg = Config { devices: DEVICES, records: 1, faults: false, removals: false, restores: true, ..Config::default() };
    let all = (KINDS * DEVICES).pow(len);
    let (next, tried) = (AtomicU64::new(0), AtomicU64::new(0));
    let wrong: Mutex<Option<(Vec<Step>, String)>> = Mutex::new(None);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| loop {
                let from = next.fetch_add(4096, Ordering::Relaxed);
                if from >= all || wrong.lock().unwrap().is_some() {
                    break;
                }
                for steps in (from..all.min(from + 4096)).filter_map(|n| history(n, len)) {
                    tried.fetch_add(1, Ordering::Relaxed);
                    let script = Script { seed: 0, steps: [&[Step::NewDevice, Step::NewDevice, Step::NewDevice], before, &steps].concat() };
                    if let Some(failure) = run(&script, &cfg).failure {
                        wrong.lock().unwrap().get_or_insert((script.steps, failure));
                        break;
                    }
                }
            });
        }
    });
    println!("{} histories of {len} steps", tried.into_inner());
    if let Some((steps, failure)) = wrong.into_inner().unwrap() {
        panic!("{failure}\n{steps:#?}");
    }
}

fn len(or: u32) -> u32 {
    std::env::var("EVERY_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(or)
}

/// From nothing
#[test]
fn every_short_history() {
    every(&[], len(3));
}

/// From a record all three have, deleted by one and settled so
#[test]
fn every_short_history_after_a_deletion_settled() {
    let all = |kind| (0..DEVICES).map(move |d| step(kind, d));
    let before: Vec<Step> = [step(0, 0)].into_iter().chain(all(4)).chain([step(1, 0), step(6, 0)]).chain(all(4)).chain(all(4)).collect();
    let cfg = Config { devices: DEVICES, records: 1, ..Config::default() };
    let there = run(&Script { seed: 0, steps: [&[Step::NewDevice, Step::NewDevice, Step::NewDevice], &before[..]].concat() }, &cfg).coverage;
    assert!(there.settled > 0 && there.forgot > 0, "nothing settled or nothing was forgotten");
    every(&before, len(3));
}

/// From a record all three have settled, with a field that keeps both values
#[test]
fn every_short_history_after_a_write_settled() {
    let all = |kind| (0..DEVICES).map(move |d| step(kind, d));
    let before: Vec<Step> = [step(0, 0), step(5, 0)].into_iter().chain(all(4)).chain([step(6, 0)]).chain(all(4)).chain(all(4)).collect();
    let cfg = Config { devices: DEVICES, records: 1, ..Config::default() };
    let there = run(&Script { seed: 0, steps: [&[Step::NewDevice, Step::NewDevice, Step::NewDevice], &before[..]].concat() }, &cfg).coverage;
    assert!(there.settled > 0, "nothing settled");
    every(&before, len(3));
}

/// Every order these can stand in
fn orders(n: usize, each: &mut dyn FnMut(&[usize])) {
    fn from(at: usize, order: &mut Vec<usize>, each: &mut dyn FnMut(&[usize])) {
        if at == order.len() {
            return each(order);
        }
        for i in at..order.len() {
            order.swap(at, i);
            from(at + 1, order, each);
            order.swap(at, i);
        }
    }
    from(0, &mut (0..n).collect(), each);
}

/// Eight batches of three devices: written over each other apart and together,
/// counted, labelled, deleted and put back. A newcomer given them in any order,
/// one twice, shows after each what those it counts make, and in the end the same
#[test]
fn one_history_in_every_order() {
    let mut w = World::new(DEVICES);
    let (a, b, c) = (0, 1, 2);
    let write = |device, field, value| Step::Write { device, record: 0, field, value };
    let sync = |device| Step::Hear { device, box_: 0 };
    // each sends what it has with its own sync; the others' come by `Hear`,
    // or unsent batches would be joined
    let mut steps = vec![Step::NewDevice, Step::NewDevice, Step::NewDevice];
    let send = |device| Step::Sync { device, box_: 0 };
    steps.extend([write(a, 2, 1), send(a), sync(b), sync(c)]);
    steps.extend([write(b, 2, 2), write(c, 2, 3), send(b), send(c), sync(a)]);
    steps.extend([write(a, 2, 4), Step::Count { device: a, record: 0, by: 2 }, send(a)]);
    steps.extend([Step::Delete { device: b, record: 0 }, send(b)]);
    steps.extend([Step::Member { device: c, record: 0, member: 1, add: true }, send(c), sync(b)]);
    steps.extend([Step::Restore { device: b, record: 0 }, send(b), sync(c), write(c, 3, 5), send(c)]);
    steps.iter().for_each(|s| w.step(s));
    assert_eq!(w.failure, None);
    let sent: Vec<(LogId, u64, Vec<u8>)> = w.boxes[0].batches.iter().map(|((l, n), s)| (*l, *n, s.clone())).collect();
    let plain: Vec<Batch> = sent.iter().map(|(l, n, s)| Batch::decode(&SimSeal.open(l, *n, s).unwrap()).unwrap()).collect();
    assert_eq!(sent.len(), 8, "{plain:#?}");
    let mut access: Access = w.access.clone();
    access.admit([99; 16], Vec::new());
    let mut last = None;
    let mut tried = 0;
    orders(sent.len(), &mut |order| {
        let mut r = Replica::open([99; 16], MemDisk::default(), SimSeal, access.clone()).unwrap();
        for (i, &at) in order.iter().enumerate() {
            let (log, n, sealed) = &sent[at];
            r.receive(*log, *n, sealed);
            if i == 3 {
                r.receive(*log, *n, sealed);
            }
            let applied = |b: &&Batch| b.n < r.applied().get(&b.log).map_or(0, |h| h.count);
            let should = model::visible(model::all(plain.iter().filter(applied), r.access()));
            assert!(model::of(r.cells()) == should, "after {:?}", &order[..=i]);
        }
        assert_eq!(r.applied().values().map(|h| h.count).sum::<u64>(), sent.len() as u64, "{order:?}");
        let end = model::of(r.cells());
        assert!(*last.get_or_insert_with(|| end.clone()) == end, "{order:?}");
        tried += 1;
    });
    assert_eq!(tried, 40320);
}
