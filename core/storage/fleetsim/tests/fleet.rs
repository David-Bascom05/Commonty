//! What must hold of a fleet repairing (docs/design/storage-fleet-sim.md).
//! SIM_SEED=<n> replays one schedule; SIM_SEEDS=<n> runs more; the large
//! fleets are ignored tests, run by hand.
use commonty_storage_fleetsim::{Config, Fault, Fleet, How, Violation, ROUND, WAITING};
use commonty_sim::Rng;
use std::collections::BTreeMap;

const HOUR: u64 = 3600;
const DAY: u64 = 86_400;
/// "About ten minutes past the waiting time", and one round to notice the loss.
const PROMISE: u64 = WAITING + 600 + ROUND;

fn pct(t: &[u64], p: usize) -> u64 {
    if t.is_empty() {
        0
    } else {
        t[(t.len() - 1) * p / 100]
    }
}

// ---- 1. Time to safety ----

/// Box 4 of 4 is lost after an hour: how long each of its pieces was missing.
fn loses_a_box(stripes: usize, relay: bool, old: bool) -> (Vec<u64>, usize, usize) {
    let mut cfg = Config::new(4, stripes);
    cfg.relay = relay;
    if old {
        cfg.old = vec![Some(u64::MAX / 2); 4];
    }
    let mut f = Fleet::new(1, cfg);
    f.run(HOUR);
    let lost = f.lose(3);
    let mut h = 1;
    while h < 48 && f.safety().1 > 0 {
        h += 1;
        f.run(h * HOUR);
    }
    let (t, left) = f.safety();
    (t, left, lost)
}

fn time_to_safety(sizes: &[usize], relay: bool) {
    let mut late = Vec::new();
    for &stripes in sizes {
        for old in [true, false] {
            let (t, left, lost) = loses_a_box(stripes, relay, old);
            let line = format!(
                "{} boxes, {stripes} stripes, {}: {lost} pieces lost, {left} never rebuilt, seconds to safety p50 {} p90 {} p99 {} worst {}",
                if old { "0.46" } else { "these" },
                if relay { "relay" } else { "direct" },
                pct(&t, 50), pct(&t, 90), pct(&t, 99), pct(&t, 100)
            );
            println!("{line}");
            if !old && (left > 0 || pct(&t, 100) > PROMISE) {
                late.push(line);
            }
        }
    }
    assert!(late.is_empty(), "past the {PROMISE} s promised:\n{}", late.join("\n"));
}

#[test]
fn a_lost_box_is_made_good_in_time_directly() {
    time_to_safety(&[100, 1000, 10_000], false);
}

#[test]
fn a_lost_box_is_made_good_in_time_over_the_relay() {
    time_to_safety(&[100], true);
}

// ---- 6. Quiet means quiet ----

/// A healthy fleet for `seconds`: nothing waiting, no mail, few requests.
fn quiet(boxes: usize, stripes: usize, relay: bool, seconds: u64) -> Result<(), String> {
    let mut cfg = Config::new(boxes, stripes);
    cfg.relay = relay;
    let mut f = Fleet::new(2, cfg);
    f.run(seconds);
    let r = f.requests();
    let per_day = |x: u64| x * DAY / seconds;
    let peers: Vec<u64> = r[..boxes].iter().map(|r| per_day(r.peers)).collect();
    let cloudflare = per_day(r.iter().map(|r| r.relayed + r.worker).sum());
    let line = format!(
        "{boxes} boxes, {stripes} stripes, {}: a box asks the others {} to {} times a day; the fleet makes {cloudflare} Cloudflare requests a day; most waiting {}, mails {}",
        if relay { "relay" } else { "direct" },
        peers.iter().min().unwrap(), peers.iter().max().unwrap(), f.waiting(), f.mails.len()
    );
    println!("{line}");
    // the free plan's requests a day (docs/internal/cloudflare-budget.md)
    if f.waiting() > 0 || !f.mails.is_empty() || cloudflare > 100_000 || !f.violations().is_empty() {
        return Err(line);
    }
    Ok(())
}

fn all_quiet(fleets: &[(usize, usize, bool, u64)]) {
    let loud: Vec<String> = fleets.iter().filter_map(|&(b, s, r, t)| quiet(b, s, r, t).err()).collect();
    assert!(loud.is_empty(), "not quiet:\n{}", loud.join("\n"));
}

#[test]
fn a_healthy_fleet_is_quiet() {
    all_quiet(&[(3, 20, false, DAY), (3, 100, false, DAY), (10, 200, false, DAY), (3, 100, true, DAY), (3, 20_000, false, 3 * DAY)]);
}

#[test]
#[ignore = "by hand: minutes"]
fn a_large_healthy_fleet_is_quiet() {
    all_quiet(&[(100, 2000, false, DAY), (100, 20_000, false, 3 * DAY), (10, 20_000, false, 3 * DAY)]);
}

// ---- 2, 3, 4, 5. Random schedules ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// short faults between boxes of this tree
    Unanswered,
    /// short faults of a box's own store
    OwnStore,
    /// rounds longer than the waiting time, or half an hour apart
    SlowRounds,
    /// boxes that use up their relay budget
    Relay,
    /// boxes of 0.46 beside this tree's, updated in any order
    Mixed,
    /// a box away long enough to be rebuilt, then back; the owner syncs
    BackAgain,
}

const HOWS: [How; 5] = [How::Silent, How::Busy, How::Refused, How::Late(120), How::Stale];

struct Found {
    false_rebuild: usize,
    last_copy: usize,
    doubles: usize,
    by_046: usize,
    known: usize,
    first: BTreeMap<&'static str, u64>,
    runs: usize,
    least: (u64, u32),
}

impl Default for Found {
    fn default() -> Found {
        Found { false_rebuild: 0, last_copy: 0, doubles: 0, by_046: 0, known: 0, first: BTreeMap::new(), runs: 0, least: (u64::MAX, u32::MAX) }
    }
}

/// One schedule. Every fault is shorter than the waiting time, so but for
/// `BackAgain` no piece is ever rebuilt by right.
fn schedule(seed: u64, class: Class, found: &mut Found) {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ class as u64);
    let boxes = 4 + r.below(4) as usize;
    let mut cfg = Config::new(boxes, 4 + r.below(24) as usize);
    match class {
        Class::SlowRounds => {
            if r.chance(50) {
                cfg.every = 1800;
            } else {
                cfg.latency = 2 + r.below(20);
            }
        }
        Class::Relay => {
            cfg.relay = true;
            cfg.capped_worker = r.chance(50);
        }
        Class::Mixed => {
            cfg.capped_worker = r.chance(50);
            for b in 0..boxes {
                if r.chance(60) {
                    cfg.old[b] = Some(r.below(2 * HOUR));
                }
            }
        }
        _ => {}
    }
    let back = class == Class::BackAgain;
    let mut f = if back { Fleet::saved_by_the_client(seed, cfg) } else { Fleet::new(seed, cfg) };
    let faults = if back { r.below(3) } else { 4 + r.below(24) };
    for _ in 0..faults {
        let from = r.below(boxes as u64) as usize;
        let to = if class == Class::OwnStore { from } else { r.below(boxes as u64) as usize };
        let at = 600 + r.below(HOUR);
        let how = HOWS[r.below(HOWS.len() as u64) as usize];
        let calls = if r.chance(30) { 1 } else { u32::MAX };
        let long = 1 + r.below(WAITING - 1);
        // everyone to one box at once, or one pair alone
        if from != to && r.chance(30) {
            for x in (0..boxes).filter(|&x| x != to) {
                f.fault(Fault { from: x, to, at, until: at + long, how, calls });
            }
        } else {
            f.fault(Fault { from, to, at, until: at + long, how, calls });
        }
    }
    // a box away for less than the waiting time, back perhaps just as
    // another decides
    if !back && r.chance(40) {
        let b = r.below(boxes as u64) as usize;
        let at = 900 + r.below(HOUR);
        f.down(b, at, at + 1 + r.below(WAITING - 1));
    }
    if back {
        let b = r.below(boxes as u64) as usize;
        let at = 600 + r.below(HOUR / 2);
        f.down(b, at, at + 1200 + r.below(HOUR / 2));
    }
    for quarter in 1..=8 {
        // the owner's device syncs now and then, the box away or not
        if back && quarter > 2 {
            f.owner_syncs();
        }
        f.run(quarter * HOUR / 4);
    }
    // the faults are over: rounds, and the owner's device syncing now and then
    for quarter in 9..=12 {
        if back {
            f.owner_syncs();
        }
        f.run(quarter * HOUR / 4);
    }
    found.runs += 1;
    let v = f.violations();
    // (the first of a run: what follows from it is not news)
    if let Some(x) = v.iter().find(|v| matches!(v, Violation::FalseRebuild { old: false, .. })) {
        if let Violation::FalseRebuild { unheard, asked_in_vain, .. } = *x {
            // the worst: the shortest silence anything was rebuilt after
            found.least.0 = found.least.0.min(unheard);
            found.least.1 = found.least.1.min(asked_in_vain);
        }
    }
    // a box that was away for the waiting time is rebuilt by right
    let false_rebuild = v.iter().any(|v| matches!(v, Violation::FalseRebuild { old: false, .. }));
    found.by_046 += v.iter().any(|v| matches!(v, Violation::FalseRebuild { old: true, .. })) as usize;
    let last_copy = v.iter().any(|v| matches!(v, Violation::LastCopy { .. }));
    let doubles = back && f.bad_doubles() > 0;
    found.known += if back { f.doubles() - f.bad_doubles() } else { 0 };
    for (hit, name, n) in [
        (false_rebuild, "rebuilt while its holder answered", &mut found.false_rebuild),
        (last_copy, "the last copy deleted", &mut found.last_copy),
        (doubles, "doubles that stay", &mut found.doubles),
    ] {
        if hit {
            *n += 1;
            found.first.entry(name).or_insert(seed);
        }
    }
    if std::env::var_os("SIM_SEED").is_some() {
        println!("seed {seed}: {v:?} doubles {} bad {}", f.doubles(), f.bad_doubles());
    }
}

fn run_class(class: Class, runs: u64) {
    let one = std::env::var("SIM_SEED").ok().and_then(|s| s.parse::<u64>().ok());
    let runs = std::env::var("SIM_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(runs);
    let seeds: Vec<u64> = one.map_or_else(|| (0..runs).collect(), |s| vec![s]);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let started = std::time::Instant::now();
    let found = std::thread::scope(|scope| {
        let parts: Vec<_> = (0..threads)
            .map(|t| {
                let seeds = &seeds;
                scope.spawn(move || {
                    let mut found = Found::default();
                    for &s in seeds.iter().skip(t).step_by(threads) {
                        schedule(s, class, &mut found);
                    }
                    found
                })
            })
            .collect();
        let mut all = Found::default();
        for p in parts {
            let p = p.join().unwrap();
            all.false_rebuild += p.false_rebuild;
            all.last_copy += p.last_copy;
            all.doubles += p.doubles;
            all.by_046 += p.by_046;
            all.known += p.known;
            all.runs += p.runs;
            all.least = (all.least.0.min(p.least.0), all.least.1.min(p.least.1));
            for (k, s) in p.first {
                let at = all.first.entry(k).or_insert(s);
                *at = (*at).min(s);
            }
        }
        all
    });
    let line = format!(
        "{class:?}: {} runs in {:?}: rebuilt while its holder answered {}, last copy deleted {}, doubles that stay {} (the known kind, not counted: {}) (and boxes of 0.46 rebuilt so in {}); first seeds {:?}; shortest silence rebuilt after {:?} (s, questions in vain)",
        found.runs, started.elapsed(), found.false_rebuild, found.last_copy, found.doubles, found.known, found.by_046, found.first, found.least
    );
    println!("{line}");
    assert!(found.false_rebuild + found.last_copy + found.doubles == 0, "{line}");
}

#[test]
fn unanswered_questions_between_boxes_are_no_facts() {
    run_class(Class::Unanswered, 600);
}

#[test]
fn a_boxs_own_store_not_answering_is_no_fact() {
    run_class(Class::OwnStore, 600);
}

#[test]
fn long_rounds_make_no_false_loss() {
    run_class(Class::SlowRounds, 400);
}

#[test]
fn a_spent_relay_budget_makes_no_false_loss() {
    run_class(Class::Relay, 400);
}

#[test]
fn boxes_of_046_beside_these_lose_nothing() {
    run_class(Class::Mixed, 600);
}

#[test]
fn a_box_that_comes_back_leaves_no_double() {
    run_class(Class::BackAgain, 100);
}
