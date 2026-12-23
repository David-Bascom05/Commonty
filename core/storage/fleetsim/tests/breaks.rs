//! Schedules meant to break what a fix claims: the hold when most boxes are
//! silent, boxes coming back one at a time, a home without power, and how fast
//! a rebuild really goes. Each prints what happened.
use commonty_storage_fleetsim::{Config, Fault, Fleet, How, Violation};

const HOUR: u64 = 3600;
const DAY: u64 = 86_400;

fn said(f: &Fleet, boxes: &[usize]) -> String {
    boxes
        .iter()
        .map(|&b| {
            let s = f.said(b);
            format!("box {b}: rebuilt {} waiting {} stuck {} no_room {} unhoused {} held {}", s.rebuilt, s.waiting, s.stuck, s.no_room, s.unhoused, s.held)
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// `boxes` boxes lose `lose` of them, `apart` seconds after one another.
fn lose(seed: u64, boxes: usize, lose: usize, apart: u64) -> usize {
    let mut f = Fleet::new(seed, Config::new(boxes, 300));
    f.run(HOUR);
    for i in 0..lose {
        f.lose(boxes - 1 - i);
        f.run(HOUR + (i as u64 + 1) * apart);
    }
    let start = (f.exposed(), f.rebuilt_urgently);
    f.run(3 * DAY);
    let (bare, homeless, lost) = f.exposed();
    let up: Vec<usize> = (0..boxes - lose).collect();
    println!(
        "seed {seed}: {boxes} boxes lose {lose}, {apart} s apart: after 3 days {bare} stripes have no spare though a box could take the piece, {homeless} none and nowhere to go, {lost} unreadable (just after the loss {:?}); mails {}; {}",
        start.0, f.mails.len(), said(&f, &up)
    );
    bare
}

#[test]
fn real_losses() {
    let mut frozen = Vec::new();
    for (boxes, n, apart) in [(3, 1, 0), (4, 1, 0), (4, 2, 0), (4, 2, HOUR), (4, 2, 600), (5, 2, 0), (6, 2, 0), (6, 3, 0), (6, 3, HOUR), (8, 4, 0)] {
        let bare = lose(1, boxes, n, apart);
        if bare > 0 {
            frozen.push((boxes, n, apart, bare));
        }
    }
    assert!(frozen.is_empty(), "(boxes, lost, s apart, stripes left without a spare after 3 days): {frozen:?}");
}

/// Every box but 0 is without power for an hour, then they come back one after
/// another, `gap` seconds apart: what is rebuilt that need not have been?
#[test]
fn power_returns_one_box_at_a_time() {
    for gap in [60, 300, 900] {
        for boxes in [4, 6] {
            let mut f = Fleet::new(3, Config::new(boxes, 200));
            f.run(HOUR);
            for b in 1..boxes {
                f.down(b, HOUR, 2 * HOUR + gap * b as u64);
            }
            f.run(4 * HOUR);
            println!("power out 1 h, {boxes} boxes, one back each {gap} s: {} rebuilt between rounds, {} stripes on two boxes afterwards; {:?}", f.rebuilt_urgently, f.doubles(), f.violations().first());
        }
    }
}

/// Box 0's own line is down for an hour: every other box is up and reaches
/// every other. Its links come back one at a time, the last `last` s later.
#[test]
fn own_link_comes_back_one_box_at_a_time() {
    for last in [0, 60, 600, 1800] {
        for seed in 0..10 {
            let mut f = Fleet::new(seed, Config::new(4, 200));
            for to in 1..4 {
                let until = 2 * HOUR + if to == 3 { last } else { 0 };
                f.fault(Fault { from: 0, to, at: HOUR, until, how: How::Silent, calls: u32::MAX });
                f.fault(Fault { from: to, to: 0, at: HOUR, until: 2 * HOUR, how: How::Silent, calls: u32::MAX });
            }
            f.run(4 * HOUR);
            let by_0 = f.violations().iter().filter(|v| matches!(v, Violation::FalseRebuild { by: 0, .. })).count();
            if f.doubles() > 0 || seed == 9 {
                println!("seed {seed}: box 0's line down 1 h, the last link back {last} s after the rest: {} stripes on two boxes afterwards, {} urgent rebuilds, {by_0} flagged by box 0", f.doubles(), f.rebuilt_urgently);
                break;
            }
        }
    }
}

/// Two boxes of one home lose power for `for_` seconds.
#[test]
fn a_home_without_power() {
    for for_ in [300, 900, 3600] {
        let mut cfg = Config::new(6, 300);
        cfg.home = vec![0, 1, 2, 3, 4, 4];
        let mut f = Fleet::new(5, cfg);
        f.run(HOUR);
        f.down(4, HOUR, HOUR + for_);
        f.down(5, HOUR, HOUR + for_);
        f.run(6 * HOUR);
        let (bare, homeless, lost) = f.exposed();
        println!("a home of two boxes dark for {for_} s: {} urgent rebuilds, {} on two boxes afterwards, exposed {bare}/{homeless}/{lost}", f.rebuilt_urgently, f.doubles());
    }
}

/// How fast a lost box is made good when a piece takes real time to move:
/// 8 MiB at 5 MB/s is 1.7 s, on one house's network 0.08 s.
fn rate(stripes: usize, transfer_ms: u64) {
    let mut cfg = Config::new(4, stripes);
    cfg.piece = 4096;
    cfg.transfer_ms = transfer_ms;
    let mut f = Fleet::new(1, cfg);
    f.run(HOUR);
    let lost = f.lose(3);
    let mut h = 1;
    while h < 72 && f.safety().1 > 0 {
        h += 1;
        f.run(h * HOUR);
    }
    let (t, left) = f.safety();
    let (first, last) = (t.first().copied().unwrap_or(0), t.last().copied().unwrap_or(0));
    println!(
        "{stripes} stripes ({} a box), {transfer_ms} ms a piece: {lost} to rebuild, {left} left; first after {first} s, all after {last} s; {:.1} a simulated minute; median {} s; false {}",
        stripes * 3 / 4,
        t.len() as f64 * 60.0 / (last - first).max(1) as f64,
        t.get(t.len() / 2).copied().unwrap_or(0),
        f.violations().len()
    );
}

#[test]
fn rebuild_rate() {
    for stripes in [133, 1333] {
        for ms in [84, 1700] {
            rate(stripes, ms);
        }
    }
}

#[test]
#[ignore = "by hand: minutes"]
fn rebuild_rate_of_a_full_box() {
    rate(13_333, 1700);
}
