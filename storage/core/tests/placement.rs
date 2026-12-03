use commonty_storage_core::durable::{rebuildable, surviving, Holder};
use commonty_storage_core::place::{choose, roomy_disks, spread, Place};
use commonty_storage_core::ratio::effective_ratio;
use proptest::prelude::*;

fn places_strategy(max: usize) -> impl Strategy<Value = Vec<Place>> {
    prop::collection::vec((0u64..4, 0u64..3, 0u64..3, 0u64..10, any::<bool>()), 1..max).prop_map(
        |raw| {
            raw.into_iter()
                .enumerate()
                .map(|(i, (region, home, bx, free, down))| Place {
                    id: i as u64,
                    region,
                    // homes sit inside regions, boxes inside homes
                    home: region * 10 + home,
                    box_id: (region * 10 + home) * 10 + bx,
                    free: free * 100,
                    up: !down || i == 0,
                })
                .collect()
        },
    )
}

fn holders(chosen: &[u64]) -> Vec<Holder> {
    chosen
        .iter()
        .enumerate()
        .map(|(i, &p)| Holder {
            piece: i as u64,
            place: p,
            gen: 0,
        })
        .collect()
}

// every subset of `items` with at most `max` members
fn subsets(items: &[u64], max: usize) -> Vec<Vec<u64>> {
    let mut out = vec![vec![]];
    for &x in items {
        let mut more = vec![];
        for s in &out {
            if s.len() < max {
                let mut t = s.clone();
                t.push(x);
                more.push(t);
            }
        }
        out.extend(more);
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn chosen_places_are_up_and_have_room(places in places_strategy(12), k in 1u64..4, m in 0u64..3, size in 1u64..200) {
        if let Some(chosen) = choose(&places, &[], k + m, size) {
            prop_assert_eq!(chosen.len() as u64, k + m);
            for p in &places {
                let taken = chosen.iter().filter(|&&c| c == p.id).count() as u64;
                if taken > 0 {
                    prop_assert!(p.up);
                    prop_assert!(taken * size <= p.free);
                }
            }
        } else {
            // refusing means there are not that many disks with room
            prop_assert!(roomy_disks(&places, size) < k + m);
        }
    }

    // never two pieces of a stripe on one disk, whatever the places
    #[test]
    fn never_two_pieces_on_one_disk(places in places_strategy(12), existing in prop::collection::vec(0u64..12, 0..3), n in 1u64..8, size in 1u64..200) {
        match choose(&places, &existing, n, size) {
            Some(chosen) => {
                let mut all = chosen.clone();
                all.sort();
                all.dedup();
                prop_assert_eq!(all.len() as u64, n);
                for c in &chosen {
                    prop_assert!(!existing.contains(c));
                }
            }
            None => {
                let usable = places.iter().filter(|p| p.up && p.free >= size && !existing.contains(&p.id)).count() as u64;
                prop_assert!(usable < n);
            }
        }
    }

    // what fits on fewer disks: one piece per disk, never more space than the
    // target costs, the data share proportional (the model effectiveProp)
    #[test]
    fn effective_ratio_fits_the_disks(k in 1u64..10, m in 0u64..6, disks in 0u64..20) {
        let n = k + m;
        match effective_ratio(k, m, disks) {
            None => prop_assert_eq!(disks, 0),
            Some((ek, em)) => {
                prop_assert!(ek >= 1 && ek <= k);
                prop_assert_eq!(ek + em, disks.min(n));
                if disks >= n {
                    prop_assert_eq!((ek, em), (k, m));
                } else {
                    let want = std::cmp::max(1, (disks * k).div_ceil(n));
                    prop_assert_eq!(ek, want);
                    prop_assert!(disks * k <= n * ek);
                }
            }
        }
    }

    // adding a disk never takes a spare piece away, from one disk to n and past
    #[test]
    fn spare_never_drops_as_disks_are_added(k in 1u64..20, m in 0u64..20) {
        let mut last = 0;
        for d in 1..=(k + m + 2) {
            let (_, spare) = effective_ratio(k, m, d).unwrap();
            prop_assert!(spare >= last, "{k}+{m}: {d} disks give {spare} spare, {} gave {last}", d - 1);
            last = spare;
        }
    }

    #[test]
    fn regions_spread_as_far_as_room_allows(places in places_strategy(12), n in 1u64..6, size in 1u64..200) {
        if let Some(chosen) = choose(&places, &[], n, size) {
            let mut regions: Vec<u64> = places.iter().filter(|p| p.up && p.free >= size).map(|p| p.region).collect();
            regions.sort();
            regions.dedup();
            let s = spread(&places, &chosen, 0);
            prop_assert_eq!(s.regions, n.min(regions.len() as u64));
        }
    }

    // property 1: losing any m places leaves every file rebuildable
    #[test]
    fn durability_any_m_places(places in places_strategy(10), k in 1u64..4, m in 0u64..3) {
        let n = k + m;
        if let Some(chosen) = choose(&places, &[], n, 1) {
            let hs = holders(&chosen);
            let ids: Vec<u64> = places.iter().map(|p| p.id).collect();
            // one piece per disk: always, once placed
            {
                for failed in subsets(&ids, m as usize) {
                    prop_assert!(rebuildable(&hs, k, m, &failed));
                }
            }
            // whatever the room, the reported spread is honest at every level
            let s = spread(&places, &chosen, m);
            let level = |f: &dyn Fn(&Place) -> u64, t: u64| {
                let mut groups: Vec<u64> = chosen.iter().map(|c| f(&places[*c as usize])).collect();
                groups.sort();
                groups.dedup();
                for lost in subsets(&groups, t as usize) {
                    let failed: Vec<u64> = places.iter().filter(|p| lost.contains(&f(p))).map(|p| p.id).collect();
                    if !rebuildable(&hs, k, m, &failed) {
                        return false;
                    }
                }
                true
            };
            prop_assert!(level(&|p| p.region, s.region_failures));
            prop_assert!(level(&|p| p.home, s.home_failures));
            prop_assert!(level(&|p| p.box_id, s.box_failures));
            prop_assert!(level(&|p| p.id, s.disk_failures));
        }
    }

    #[test]
    fn surviving_counts_distinct_pieces(raw in prop::collection::vec((0u64..6, 0u64..6), 0..20), failed in prop::collection::vec(0u64..6, 0..4)) {
        let hs: Vec<Holder> = raw.iter().map(|&(piece, place)| Holder { piece, place, gen: 0 }).collect();
        let mut expect: Vec<u64> = hs.iter().filter(|h| h.piece < 4 && !failed.contains(&h.place)).map(|h| h.piece).collect();
        expect.sort();
        expect.dedup();
        prop_assert_eq!(surviving(&hs, 4, &failed), expect.len() as u64);
    }
}

#[test]
fn one_disk_holds_one_whole_copy() {
    let places = vec![Place {
        id: 1,
        region: 1,
        home: 1,
        box_id: 1,
        free: 1000,
        up: true,
    }];
    assert_eq!(choose(&places, &[], 3, 10), None);
    assert_eq!(effective_ratio(2, 1, 1), Some((1, 0)));
    assert_eq!(choose(&places, &[], 1, 10), Some(vec![1]));
    assert_eq!(effective_ratio(4, 2, 3), Some((2, 1)));
    assert_eq!(effective_ratio(4, 2, 2), Some((2, 0)));
    assert_eq!(effective_ratio(2, 1, 2), Some((2, 0)));
    assert_eq!(effective_ratio(2, 1, 9), Some((2, 1)));
    // the proofs' case: 4+4 on 3 disks is 2+1, and on 4 disks 2+2, not 4+0
    assert_eq!(effective_ratio(4, 4, 3), Some((2, 1)));
    assert_eq!(effective_ratio(4, 4, 4), Some((2, 2)));
    assert_eq!(effective_ratio(4, 4, 7), Some((4, 3)));
}

#[test]
fn three_disks_in_one_box_survive_a_disk() {
    let places: Vec<Place> = (0..3)
        .map(|i| Place {
            id: i,
            region: 1,
            home: 1,
            box_id: 1,
            free: 1000,
            up: true,
        })
        .collect();
    let chosen = choose(&places, &[], 3, 10).unwrap();
    let s = spread(&places, &chosen, 1);
    assert_eq!((s.disks, s.disk_failures, s.box_failures), (3, 1, 0));
}

#[test]
fn regions_before_homes_before_boxes() {
    // two regions; region 1 has two homes, region 2 one home with two boxes
    let p = |id, region, home, box_id| Place {
        id,
        region,
        home,
        box_id,
        free: 1000,
        up: true,
    };
    let places = vec![p(1, 1, 1, 1), p(2, 1, 2, 2), p(3, 2, 3, 3), p(4, 2, 3, 4)];
    let chosen = choose(&places, &[], 3, 10).unwrap();
    let s = spread(&places, &chosen, 1);
    assert_eq!((s.regions, s.homes, s.boxes), (2, 3, 3));
    assert_eq!(s.region_failures, 0);
    assert_eq!(s.home_failures, 1);
}

#[test]
fn more_free_space_wins_a_tie() {
    let p = |id, free| Place {
        id,
        region: id,
        home: id,
        box_id: id,
        free,
        up: true,
    };
    let places = vec![p(1, 100), p(2, 900), p(3, 500)];
    assert_eq!(choose(&places, &[], 2, 10).unwrap(), vec![2, 3]);
}

// The proofs' counterexample for regions first: one region with one disk,
// another with three. Pieces never share the lone disk: four distinct disks.
#[test]
fn a_lone_disk_in_a_region_gets_one_piece() {
    let p = |id, region, box_id| Place {
        id,
        region,
        home: region,
        box_id,
        free: 1000,
        up: true,
    };
    let places = vec![p(1, 1, 1), p(2, 2, 2), p(3, 2, 2), p(4, 2, 2)];
    let chosen = choose(&places, &[], 4, 10).unwrap();
    let s = spread(&places, &chosen, 2);
    assert_eq!((s.regions, s.disks), (2, 4));
    assert_eq!(s.disk_failures, 2);
    assert_eq!(s.region_failures, 0);
}
