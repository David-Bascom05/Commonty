// Every core function returns for every input: empty lists, k = 0, ratios past
// the limit and sizes near u64::MAX give an answer, never a panic.
use commonty_storage_core::durable::{rebuildable, spare, surviving, Holder};
use commonty_storage_core::gc::{bundle_fate, deletable, live_set};
use commonty_storage_core::history::{thin, Policy, DEFAULT_THIN};
use commonty_storage_core::index::{conflict_name, listing, merge, Index};
use commonty_storage_core::place::{choose, spread, survivable, Place};
use commonty_storage_core::ratio::{
    apply, piece_len, ratio_for, start, valid_ratio, Rule, Step, MAX_PIECES,
};
use commonty_storage_core::repair::{plan, repairer, Report, LOST};
use commonty_storage_core::spot::{checks_needed, pass_chance, pass_chance_distinct, ONE};
use proptest::prelude::*;

fn big() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(0u64),
        Just(1u64),
        Just(u64::MAX),
        Just(u64::MAX - 1),
        Just(MAX_PIECES),
        Just(MAX_PIECES + 1),
        any::<u64>(),
        0u64..8,
    ]
}

fn place() -> impl Strategy<Value = Place> {
    (big(), big(), big(), big(), big(), any::<bool>()).prop_map(
        |(id, region, home, box_id, free, up)| Place {
            id,
            region,
            home,
            box_id,
            free,
            up,
        },
    )
}

fn holder() -> impl Strategy<Value = Holder> {
    (big(), big(), big()).prop_map(|(piece, place, gen)| Holder { piece, place, gen })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn placement_is_total(places in prop::collection::vec(place(), 0..6), existing in prop::collection::vec(big(), 0..4), count in big(), size in big(), m in big()) {
        if let Some(c) = choose(&places, &existing, count, size) {
            prop_assert_eq!(c.len() as u64, count);
            let _ = spread(&places, &c, m);
        }
        let _ = spread(&places, &existing, m);
        let _ = survivable(&[u64::MAX, u64::MAX], m);
    }

    #[test]
    fn durability_and_repair_are_total(holders in prop::collection::vec(holder(), 0..6), places in prop::collection::vec(place(), 0..6), k in big(), m in big(), n in big(), failed in prop::collection::vec(big(), 0..3), alive in prop::collection::vec(any::<bool>(), 0..6), silence in big(), size in big()) {
        let _ = surviving(&holders, n, &failed);
        let r = rebuildable(&holders, k, m, &failed);
        let s = spare(&holders, k, m, &failed);
        if !valid_ratio(k, m) {
            prop_assert!(!r);
            prop_assert_eq!(s, 0);
        }
        let reports: Vec<Report> = holders.iter().enumerate().map(|(i, h)| Report {
            holder: *h,
            alive: alive.get(i).copied().unwrap_or(false),
            silent_for: if i % 2 == 0 { silence } else { LOST },
        }).collect();
        match plan(k, m, &reports, &places, size, &[]) {
            None => prop_assert!(!valid_ratio(k, m)),
            Some(p) => {
                prop_assert!(valid_ratio(k, m));
                for t in &p.tasks {
                    prop_assert!(reports.iter().any(|r| r.alive && r.holder.place == t.repairer));
                }
            }
        }
        prop_assert_eq!(repairer(&[], n), None);
        let _ = plan(k, m, &[], &[], size, &[]);
    }

    #[test]
    fn ratios_are_total(len in big(), k in big(), m in big(), k2 in big(), m2 in big(), i in big()) {
        match piece_len(len, k) {
            Some(p) => prop_assert!(k >= 1 && p as u128 * k as u128 >= len as u128),
            None => prop_assert!(k == 0 || k > MAX_PIECES || len > u64::MAX - 64 * MAX_PIECES),
        }
        let rules = vec![Rule { folder: vec![], k, m }, Rule { folder: b"a".to_vec(), k: k2, m: m2 }];
        let (rk, rm) = ratio_for(&rules, b"a/b");
        prop_assert!(valid_ratio(rk, rm));
        if let Some(s) = start(k, m, k2, m2) {
            let s = apply(&s, Step::WriteNew(i));
            let _ = apply(&s, Step::DropOld(i));
        } else {
            prop_assert!(!valid_ratio(k, m) || !valid_ratio(k2, m2));
        }
    }

    #[test]
    fn cleanup_history_and_spot_are_total(times in prop::collection::vec(big(), 0..6), now in big(), secs in big(), held in big(), total in big(), checks in 0u64..100_000, sizes in prop::collection::vec(big(), 0..4)) {
        for policy in [Policy::Forever, DEFAULT_THIN, Policy::KeepFor { secs }, Policy::Thin { all_for: secs, daily_for: secs / 2 }] {
            let keep = thin(&times, &[], now, &policy);
            prop_assert_eq!(keep.len(), times.len());
        }
        let chunks = vec![[1u8; 32], [2u8; 32], [3u8; 32]];
        let _ = bundle_fate(&chunks, &sizes, &[[2u8; 32]]);
        let _ = bundle_fate(&[], &[], &[]);
        let _ = deletable(&[], &[], &[]);
        let _ = live_set(&[], &[]);
        prop_assert!(pass_chance(held, total, checks) <= ONE);
        let _ = pass_chance_distinct(held, total, checks.min(64));
        let _ = checks_needed(total, held % ONE, checks);
        let _ = checks_needed(total, 0, u64::MAX);
    }
}

#[test]
fn empty_and_extreme_inputs() {
    let empty = Index::default();
    assert!(listing(&empty).is_empty());
    assert_eq!(merge(&empty, &empty), empty);
    assert_eq!(conflict_name(b"", b""), b" (conflict from )".to_vec());
    assert_eq!(
        conflict_name(b"dir/", b"x"),
        b"dir/ (conflict from x)".to_vec()
    );
    assert_eq!(choose(&[], &[], 0, 0), Some(vec![]));
    assert_eq!(choose(&[], &[], 1, 0), None);
    assert_eq!(piece_len(u64::MAX, 1), None);
    assert_eq!(piece_len(10, 0), None);
    assert!(plan(0, 0, &[], &[], 1, &[]).is_none());
    assert!(plan(1, u64::MAX, &[], &[], 1, &[]).is_none());
    assert!(start(0, 1, 2, 1).is_none());
    // a huge total stalls the rounding: the answer is "cannot reach", not a hang
    assert_eq!(checks_needed(u64::MAX, 0, u64::MAX), None);
}
