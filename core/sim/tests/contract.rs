//! The unit's promises.
use commonty_sim::{run_seed, shrink, Clock, Disk, Fail, Model, Net, Rng, Run, Schedule};

struct Sum;
impl Model for Sum {
    type Step = u64;
    type Kind = ();
    fn script(&self, seed: u64) -> Vec<u64> {
        let mut r = Rng(seed);
        (0..50).map(|_| r.below(10)).collect()
    }
    fn run(&self, _seed: u64, steps: &[u64], run: &mut Run) -> Result<(), Fail<()>> {
        let mut sevens = 0;
        for (i, s) in steps.iter().enumerate() {
            run.step(i);
            run.op();
            run.say(|| format!("{s}"));
            sevens += (*s == 7) as u64;
            if sevens == 2 {
                return Err(Fail { kind: (), detail: "two sevens".into() });
            }
        }
        Ok(())
    }
}

#[test]
fn a_seed_runs_to_the_same_end_every_time() {
    assert_eq!(run_seed(&Sum, 4, true), run_seed(&Sum, 4, true));
}

#[test]
fn a_failing_script_shrinks_to_what_it_needs() {
    let seed = (0..100).find(|s| run_seed(&Sum, *s, false).failure.is_some()).unwrap();
    let (steps, o) = shrink(&Sum, seed).unwrap();
    assert_eq!(steps, [7, 7]);
    assert_eq!(o.story, ["7", "7", "FAILS (()): two sevens"]);
}

#[test]
fn events_come_in_time_order_and_ties_in_the_order_pushed() {
    let mut s = Schedule::new();
    s.at(20, 'c');
    s.at(10, 'a');
    s.at(10, 'b');
    assert_eq!((s.next_until(9), s.next_event(), s.next_event(), s.now()), (None, Some('a'), Some('b'), 10));
    s.advance(100);
    assert_eq!((s.now(), s.next_event(), s.now()), (20, Some('c'), 20));
}

#[test]
fn a_cut_link_carries_nothing_until_healed() {
    let mut net = Net::new((5, 5));
    let mut r = Rng(1);
    net.cut(2, 1);
    assert_eq!(net.send(&mut r, 0, 1, 2), [None, None]);
    net.heal(1, 2);
    assert_eq!(net.send(&mut r, 0, 1, 2), [Some(5), None]);
    assert_eq!(Clock { offset_ms: -3, drift_ppm: 0 }.wall(1), 0);
}

#[test]
fn what_was_synced_with_its_name_survives_every_crash() {
    for seed in 0..2000 {
        let mut r = Rng(seed);
        let mut d = Disk::new(1000);
        d.append("log", b"one").unwrap();
        d.sync("log");
        d.sync_names();
        d.append("log", b"two").unwrap();
        d.write("new", b"checkpoint").unwrap();
        d.crash(&mut r);
        let log = d.read("log").unwrap();
        assert!(log.starts_with(b"one") && log.len() <= 6, "seed {seed}: {log:?}");
        assert!(log[3..].iter().zip(b"two").all(|(a, b)| *a == 0 || a == b));
        assert!(d.read("new").is_none_or(|n| b"checkpoint".starts_with(n) || n.iter().all(|b| b"checkpoint\0".contains(b))));
        assert_eq!(d.used(), d.names().map(|n| d.read(n).unwrap().len() as u64).sum::<u64>());
    }
}

// the threats: a replace that skips a sync loses something in some seed
#[test]
fn a_replace_without_its_syncs_is_caught_and_with_them_never_loses() {
    let run = |file_sync: bool| {
        (0..2000).all(|seed| {
            let mut d = Disk::new(1000);
            d.write("head", b"old").unwrap();
            d.sync("head");
            d.sync_names();
            d.write("tmp", b"new").unwrap();
            if file_sync {
                d.sync("tmp");
            }
            d.rename("tmp", "head");
            d.sync_names();
            d.crash(&mut Rng(seed));
            d.read("head") == Some(b"new".as_slice())
        })
    };
    assert!(run(true));
    assert!(!run(false));
}

#[test]
fn a_full_disk_takes_nothing_more_and_rot_changes_one_bit() {
    let mut d = Disk::new(4);
    d.append("a", b"abcd").unwrap();
    assert!(d.append("a", b"e").is_err());
    d.sync("a");
    assert_eq!(d.rot(&mut Rng(2)).as_deref(), Some("a"));
    let changed: u32 = d.read("a").unwrap().iter().zip(b"abcd").map(|(a, b)| (a ^ b).count_ones()).sum();
    assert_eq!(changed, 1);
}
