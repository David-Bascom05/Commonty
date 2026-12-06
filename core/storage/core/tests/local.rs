// Large files keep a data piece in the owner's home (place::local_first), and
// history thins large files that change often (history::default_policy).
use commonty_storage_core::history::{
    default_policy, Policy, DAY, DEFAULT_THIN, LARGE_FILE, RATE_WINDOW, WEEK,
};
use commonty_storage_core::place::{
    choose, local_first, may_take_local, no_worse, spread, Place, FILL_LIMIT_PERCENT,
};
use proptest::prelude::*;

fn places_strategy(max: usize) -> impl Strategy<Value = Vec<Place>> {
    prop::collection::vec((0u64..3, 0u64..3, 0u64..2, 0u64..10, any::<bool>()), 1..max).prop_map(
        |raw| {
            raw.into_iter()
                .enumerate()
                .map(|(i, (region, home, bx, free, down))| Place {
                    id: i as u64,
                    region,
                    home: region * 10 + home,
                    box_id: (region * 10 + home) * 10 + bx,
                    free: free * 100,
                    up: !down || i == 0,
                })
                .collect()
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(800))]

    // the spread rules come first: the result is as spread as `choose` made
    // it, at every level, uses no disk twice, and moves pieces only onto
    // local places that are up and have room
    #[test]
    fn local_first_never_spreads_less(places in places_strategy(12), k in 1u64..4, m in 0u64..3, size in 1u64..200, mask in any::<u16>()) {
        let local: Vec<u64> = places.iter().filter(|p| mask & (1 << p.id) != 0).map(|p| p.id).collect();
        if let Some(chosen) = choose(&places, &[], k + m, size) {
            let r = local_first(&places, &[], &chosen, k, m, size, &local);
            prop_assert_eq!(r.len(), chosen.len());
            prop_assert!(no_worse(&spread(&places, &r, m), &spread(&places, &chosen, m)));
            let mut sorted = r.clone();
            sorted.sort();
            sorted.dedup();
            prop_assert_eq!(sorted.len(), r.len());
            for id in &r {
                if !chosen.contains(id) {
                    let p = places.iter().find(|p| p.id == *id).unwrap();
                    prop_assert!(p.up && p.free >= size && local.contains(id));
                }
            }
            // a local place the stripe already uses holds a data piece
            if chosen.iter().any(|c| local.contains(c)) {
                prop_assert!(r[..k as usize].iter().any(|c| local.contains(c)));
            }
        }
    }

    // exact: under the fill limit and no fuller than the fleet on average
    #[test]
    fn may_take_local_is_exact(used in 0u64..1_000_000, total in 0u64..1_000_000, fu in 0u64..10_000_000, ft in 1u64..10_000_000) {
        let want = total > 0
            && (used as f64) * 100.0 <= (total as f64) * FILL_LIMIT_PERCENT as f64
            && (used as f64) * (ft as f64) <= (fu as f64) * (total as f64);
        prop_assert_eq!(may_take_local(used, total, fu, ft), want);
    }

    #[test]
    fn default_thins_only_large_files_that_change_often(largest in 0u64..(4 * LARGE_FILE), n in 0u64..40, gap in 1u64..(30 * DAY)) {
        // late enough that the oldest version (39 gaps back) is after time 0
        let now = 40 * 30 * DAY;
        let times: Vec<u64> = (0..n).map(|i| now - i * gap).collect();
        let recent = times.iter().filter(|&&t| t >= now - RATE_WINDOW).count() as u64;
        let p = default_policy(largest, &times, now);
        let often = recent * WEEK >= RATE_WINDOW;
        prop_assert_eq!(p == DEFAULT_THIN, largest >= LARGE_FILE && often);
        prop_assert!(p == DEFAULT_THIN || p == Policy::Forever);
    }
}

#[test]
fn a_home_box_takes_a_data_piece_when_the_spread_allows() {
    let p = |id, region, home| Place {
        id,
        region,
        home,
        box_id: id,
        free: 1000,
        up: true,
    };
    // three regions; the owner's home box (3) shares region 0 with box 0
    let places = vec![p(0, 0, 0), p(1, 1, 1), p(2, 2, 2), p(3, 0, 3)];
    let chosen = choose(&places, &[], 3, 10).unwrap();
    let r = local_first(&places, &[], &chosen, 2, 1, 10, &[3]);
    assert!(r[..2].contains(&3), "{chosen:?} -> {r:?}");
    // a home box with no room, or down, takes nothing
    let mut places = vec![p(0, 0, 0), p(1, 1, 1), p(2, 2, 2), p(3, 0, 3)];
    places[3].free = 5;
    let chosen = vec![0, 1, 2];
    assert_eq!(local_first(&places, &[], &chosen, 2, 1, 10, &[3]), chosen);
    places[3].free = 1000;
    places[3].up = false;
    assert_eq!(local_first(&places, &[], &chosen, 2, 1, 10, &[3]), chosen);
    // a home box already holding the spare piece trades with data piece 0
    let places = vec![p(0, 0, 0), p(1, 1, 1), p(2, 2, 2)];
    assert_eq!(
        local_first(&places, &[], &[0, 1, 2], 2, 1, 10, &[2]),
        vec![2, 1, 0]
    );
    // with one region, a home box replaces any box: homes stay three
    let places = vec![p(0, 0, 0), p(1, 0, 1), p(2, 0, 2), p(3, 0, 3)];
    let r = local_first(&places, &[], &[0, 1, 2], 2, 1, 10, &[3]);
    assert!(r[..2].contains(&3));
}
