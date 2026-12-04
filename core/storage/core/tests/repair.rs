use commonty_storage_core::durable::{spare, surviving, Holder};
use commonty_storage_core::place::Place;
use commonty_storage_core::repair::{
    apply_remove, apply_task, give_way_to, plan, tasks_for, Report, LOST, RELAXED_AFTER,
    URGENT_AFTER,
};
use proptest::prelude::*;

fn places(count: u64, down: &[u64]) -> Vec<Place> {
    (0..count)
        .map(|i| Place {
            id: i,
            // a region per place: regions-first spreading then never shares a disk
            region: i,
            home: i % 5,
            box_id: i,
            free: 1 << 30,
            up: !down.contains(&i),
        })
        .collect()
}

fn reports(holders: &[Holder], down: &[u64], silence: u64) -> Vec<Report> {
    holders
        .iter()
        .map(|h| {
            let alive = !down.contains(&h.place);
            Report {
                holder: *h,
                alive,
                silent_for: if alive { 0 } else { silence },
            }
        })
        .collect()
}

#[derive(Clone, Debug)]
enum Action {
    Task(usize),
    Remove(usize),
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    // property 2: no step of a repair lowers the spare count, in any order,
    // stopped anywhere
    #[test]
    fn repair_never_lowers_spare(
        k in 1u64..4, m in 0u64..3,
        extra in prop::collection::vec((0u64..6, 0u64..10, 0u64..3), 0..6),
        down in prop::collection::vec(0u64..10, 0..4),
        silence in prop_oneof![Just(0u64), Just(URGENT_AFTER), Just(RELAXED_AFTER), Just(LOST)],
        order in prop::collection::vec(any::<prop::sample::Index>(), 0..12),
    ) {
        let n = k + m;
        let mut holders: Vec<Holder> = (0..n).map(|i| Holder { piece: i, place: i, gen: 0 }).collect();
        for (piece, place, gen) in extra {
            if piece < n {
                holders.push(Holder { piece, place, gen });
            }
        }
        let ps = places(10, &down);
        let p = plan(k, m, &reports(&holders, &down, silence), &ps, 1, &[]).unwrap();
        let mut actions: Vec<Action> = (0..p.tasks.len()).map(Action::Task).collect();
        actions.extend((0..p.remove.len()).map(Action::Remove));
        let mut done = vec![false; actions.len()];
        let mut state = holders.clone();
        let mut before = spare(&state, k, m, &down);
        let start = surviving(&state, n, &down);
        for pick in order {
            if actions.is_empty() { break; }
            let i = pick.index(actions.len());
            if done[i] { continue; }
            done[i] = true;
            state = match actions[i] {
                Action::Task(t) => apply_task(&state, &p.tasks[t]),
                Action::Remove(r) => apply_remove(&state, &p.remove[r]),
            };
            let after = spare(&state, k, m, &down);
            prop_assert!(after >= before);
            prop_assert!(surviving(&state, n, &down) >= start);
            before = after;
        }
    }

    // property 3's half that a plan can show: each missing piece is rebuilt by
    // exactly one live holder, and the boxes agree on who
    #[test]
    fn one_repairer_per_missing_piece(
        k in 1u64..5, m in 1u64..4,
        down in prop::collection::vec(0u64..12, 0..4),
    ) {
        let n = k + m;
        let holders: Vec<Holder> = (0..n).map(|i| Holder { piece: i, place: i, gen: 0 }).collect();
        let ps = places(12, &down);
        let rs = reports(&holders, &down, LOST);
        let p = plan(k, m, &rs, &ps, 1, &[]).unwrap();
        let alive: Vec<u64> = holders.iter().filter(|h| !down.contains(&h.place)).map(|h| h.place).collect();
        let mut pieces: Vec<u64> = p.tasks.iter().map(|t| t.piece).collect();
        pieces.sort();
        pieces.dedup();
        prop_assert_eq!(pieces.len(), p.tasks.len());
        let mut covered = 0;
        for place in &alive {
            // every box works out the plan alone, from the same reports
            let mine = tasks_for(&plan(k, m, &rs, &ps, 1, &[]).unwrap(), *place);
            covered += mine.len();
        }
        prop_assert_eq!(covered, p.tasks.len());
        for t in &p.tasks {
            prop_assert!(alive.contains(&t.repairer));
            prop_assert!(down.contains(&t.piece));
            // rebuilt pieces go to a live place holding nothing of this stripe
            prop_assert!(!down.contains(&t.target));
            prop_assert!(!alive.contains(&t.target));
        }
        if alive.len() as u64 >= k {
            let missing = (0..n).filter(|i| down.contains(i)).count();
            prop_assert_eq!(p.tasks.len(), missing);
        } else {
            prop_assert!(p.stuck);
            prop_assert!(p.tasks.is_empty());
        }
    }
}

#[test]
fn urgency_follows_the_spare_count() {
    let holders: Vec<Holder> = (0..4)
        .map(|i| Holder {
            piece: i,
            place: i,
            gen: 0,
        })
        .collect();
    let ps = places(8, &[3]);
    // 2+2 with one silent: a spare is left, so wait about a day
    let p = plan(
        2,
        2,
        &reports(&holders, &[3], URGENT_AFTER + 1),
        &ps,
        1,
        &[],
    )
    .unwrap();
    assert!(p.tasks.is_empty());
    assert_eq!(p.waiting, vec![3]);
    let p = plan(2, 2, &reports(&holders, &[3], RELAXED_AFTER), &ps, 1, &[]).unwrap();
    assert_eq!(p.tasks.len(), 1);
    // 2+1 with one silent: no spare left, ten minutes
    let holders: Vec<Holder> = (0..3)
        .map(|i| Holder {
            piece: i,
            place: i,
            gen: 0,
        })
        .collect();
    let p = plan(
        2,
        1,
        &reports(&holders, &[2], URGENT_AFTER - 1),
        &ps,
        1,
        &[],
    )
    .unwrap();
    assert!(p.tasks.is_empty());
    let p = plan(2, 1, &reports(&holders, &[2], URGENT_AFTER), &ps, 1, &[]).unwrap();
    assert_eq!(p.tasks.len(), 1);
    assert_eq!(p.spare, 0);
}

#[test]
fn a_returning_box_drops_what_was_rebuilt() {
    // piece 2 was at place 2, rebuilt at place 7 with gen 1; place 2 is back
    let holders = vec![
        Holder {
            piece: 0,
            place: 0,
            gen: 0,
        },
        Holder {
            piece: 1,
            place: 1,
            gen: 0,
        },
        Holder {
            piece: 2,
            place: 2,
            gen: 0,
        },
        Holder {
            piece: 2,
            place: 7,
            gen: 1,
        },
    ];
    let ps = places(8, &[]);
    let p = plan(2, 1, &reports(&holders, &[], 0), &ps, 1, &[]).unwrap();
    assert!(p.tasks.is_empty());
    assert_eq!(
        p.remove,
        vec![Holder {
            piece: 2,
            place: 2,
            gen: 0
        }]
    );
}

#[test]
fn no_room_is_reported_not_hidden() {
    let holders: Vec<Holder> = (0..3)
        .map(|i| Holder {
            piece: i,
            place: i,
            gen: 0,
        })
        .collect();
    let mut ps = places(3, &[2]);
    for p in &mut ps {
        p.free = 0;
    }
    let p = plan(2, 1, &reports(&holders, &[2], LOST), &ps, 1, &[]).unwrap();
    assert_eq!(p.no_room, 1);
    assert_eq!(p.waiting, vec![2]);
}

// Property 3 in a loop: boxes fail, fall silent and return, at most m at a
// time; repair keeps every stripe whole and converges once things settle.
#[test]
fn repair_converges_while_boxes_come_and_go() {
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for round in 0..200 {
        let k = 1 + next() % 4;
        let m = 1 + next() % 3;
        let n = k + m;
        let count = n + 4 + next() % 6;
        let mut holders: Vec<Holder> = (0..n)
            .map(|i| Holder {
                piece: i,
                place: i,
                gen: 0,
            })
            .collect();
        let mut silent_since: Vec<Option<u64>> = vec![None; count as usize];
        let mut wiped: Vec<bool> = vec![false; count as usize];
        let mut now = 0u64;
        for step in 0..400 {
            now += 300;
            let settling = step >= 300;
            let down: Vec<u64> = (0..count)
                .filter(|&p| silent_since[p as usize].is_some())
                .collect();
            if !settling && down.len() < m as usize && next() % 4 == 0 {
                let p = next() % count;
                silent_since[p as usize] = Some(now);
                // some silences are for good: the disk comes back empty
                wiped[p as usize] = next() % 2 == 0;
            } else if let Some(&p) = down.first() {
                if settling || next() % 6 == 0 {
                    silent_since[p as usize] = None;
                    if wiped[p as usize] {
                        holders.retain(|h| h.place != p);
                        wiped[p as usize] = false;
                    }
                }
            }
            let down: Vec<u64> = (0..count)
                .filter(|&p| silent_since[p as usize].is_some())
                .collect();
            assert!(spare(&holders, k, m, &down) + k <= n);
            assert!(
                surviving(&holders, n, &down) >= k,
                "round {round} step {step}: stripe lost"
            );
            let ps = places(count, &down);
            let rs: Vec<Report> = holders
                .iter()
                .map(|h| match silent_since[h.place as usize] {
                    None => Report {
                        holder: *h,
                        alive: true,
                        silent_for: 0,
                    },
                    Some(t) => Report {
                        holder: *h,
                        alive: false,
                        silent_for: now - t,
                    },
                })
                .collect();
            let p = plan(k, m, &rs, &ps, 1, &[]).unwrap();
            for t in &p.tasks {
                holders = apply_task(&holders, t);
            }
            for r in &p.remove {
                holders = apply_remove(&holders, r);
            }
        }
        let mut places_used: Vec<u64> = holders.iter().map(|h| h.place).collect();
        places_used.sort();
        places_used.dedup();
        assert_eq!(
            surviving(&holders, n, &[]),
            n,
            "round {round}: not converged"
        );
        assert_eq!(holders.len() as u64, n, "round {round}: duplicates left");
        assert_eq!(
            places_used.len() as u64,
            n,
            "round {round}: pieces share a place"
        );
    }
}

// The proofs' counterexample for removals: piece 2 rebuilt away from place 2
// and later back onto it. The remembered stale copy has the same name as the
// live one, so removing it would delete the live piece.
#[test]
fn a_piece_rebuilt_back_onto_its_old_place_is_not_removed() {
    let holders = vec![
        Holder {
            piece: 0,
            place: 0,
            gen: 0,
        },
        Holder {
            piece: 1,
            place: 1,
            gen: 0,
        },
        Holder {
            piece: 2,
            place: 2,
            gen: 0,
        },
        Holder {
            piece: 2,
            place: 5,
            gen: 1,
        },
        Holder {
            piece: 2,
            place: 2,
            gen: 2,
        },
    ];
    let ps = places(8, &[]);
    let p = plan(2, 1, &reports(&holders, &[], 0), &ps, 1, &[]).unwrap();
    // place 5's copy is the duplicate now; nothing at place 2 may go
    assert_eq!(
        p.remove,
        vec![Holder {
            piece: 2,
            place: 5,
            gen: 1
        }]
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    // no removal names a place where the piece's kept copy lives
    #[test]
    fn removals_never_hit_the_kept_place(raw in prop::collection::vec((0u64..3, 0u64..5, 0u64..4), 1..12)) {
        let holders: Vec<Holder> = raw.iter().map(|&(piece, place, gen)| Holder { piece, place, gen }).collect();
        let ps = places(6, &[]);
        let p = plan(2, 1, &reports(&holders, &[], 0), &ps, 1, &[]).unwrap();
        for r in &p.remove {
            let kept = holders.iter().filter(|h| h.piece == r.piece).max_by_key(|h| (h.gen, h.place)).unwrap();
            prop_assert!(kept.place != r.place);
        }
    }

    // rebuilds in flight are not landed on again
    #[test]
    fn reserved_places_get_no_second_piece(k in 1u64..4, m in 1u64..3, down in prop::collection::vec(0u64..12, 0..3), reserved in prop::collection::vec(0u64..12, 0..3)) {
        let n = k + m;
        let holders: Vec<Holder> = (0..n).map(|i| Holder { piece: i, place: i, gen: 0 }).collect();
        let ps = places(12, &down);
        let p = plan(k, m, &reports(&holders, &down, LOST), &ps, 1, &reserved).unwrap();
        let free = ps.iter().filter(|p| p.up && p.id >= n && !reserved.contains(&p.id)).count();
        if free >= p.tasks.len() {
            for t in &p.tasks {
                prop_assert!(!reserved.contains(&t.target));
            }
        }
    }
}

// Whatever two records two boxes read, they never both give way to each other
// for the same piece: a copy only gives way to a higher place.
proptest! {
    #[test]
    fn two_boxes_never_give_way_to_each_other(
        a in 0u64..6, b in 0u64..6, piece in 0u64..3,
        ra in proptest::collection::vec((0u64..3, 0u64..6), 0..6),
        rb in proptest::collection::vec((0u64..3, 0u64..6), 0..6),
    ) {
        let rec = |v: &[(u64, u64)]| -> Vec<Holder> {
            v.iter().map(|&(piece, place)| Holder { piece, place, gen: 0 }).collect()
        };
        let (ka, kb) = (rec(&ra), rec(&rb));
        let ya = give_way_to(&ka, piece, a);
        let yb = give_way_to(&kb, piece, b);
        prop_assert!(!(ya == Some(b) && yb == Some(a)));
        if let Some(y) = ya {
            prop_assert!(y > a);
            prop_assert!(ka.iter().any(|h| h.piece == piece && h.place == y));
            prop_assert!(!ka.iter().any(|h| h.piece == piece && h.place == a));
        }
    }
}
