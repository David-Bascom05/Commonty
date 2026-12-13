use commonty_storage_core::{durable::{survives_home_loss, Holder}, place::Place};
use std::collections::BTreeSet;

fn place(id: u64, home: u64) -> Place {
    Place { id, home, region: 0, box_id: id, free: 100, up: true }
}

fn holder(piece: u64, place: u64) -> Holder {
    Holder { piece, place, gen: 0 }
}

#[test]
fn disk_or_member_diversity_is_not_home_diversity() {
    let holders = [holder(0, 1), holder(1, 2), holder(2, 3)];
    assert!(!survives_home_loss(&holders, &[place(1, 1), place(2, 1), place(3, 1)], 2, 1));
    assert!(!survives_home_loss(&holders, &[place(1, 1), place(2, 1), place(3, 2)], 2, 1));
    assert!(survives_home_loss(&holders, &[place(1, 1), place(2, 2), place(3, 3)], 2, 1));
}

#[test]
fn duplicated_piece_numbers_do_not_manufacture_redundancy() {
    let places = [place(1, 1), place(2, 2), place(3, 3)];
    assert!(!survives_home_loss(&[holder(0, 1), holder(0, 2), holder(1, 3)], &places, 2, 1));
    // A full mirror of both data pieces in another home really does suffice.
    assert!(survives_home_loss(
        &[holder(0, 1), holder(1, 1), holder(0, 2), holder(1, 2)], &places, 2, 1));
}

#[test]
fn unknown_down_and_ambiguous_places_cannot_certify_protection() {
    let holders = [holder(0, 1), holder(1, 2), holder(2, 3)];
    assert!(!survives_home_loss(&holders, &[place(1, 1), place(2, 2)], 2, 1));
    let mut places = vec![place(1, 1), place(2, 2), place(3, 3)];
    places[2].up = false;
    assert!(!survives_home_loss(&holders, &places, 2, 1));
    places[2].up = true;
    places.push(place(1, 7));
    assert!(!survives_home_loss(&holders, &places, 2, 1));
    assert!(!survives_home_loss(&holders, &[], 2, 1));
    assert!(!survives_home_loss(&holders, &places, 0, 1));
}

#[test]
fn exhaustive_small_topologies_match_an_independent_failure_oracle() {
    // Four holders, including duplicate piece numbers and unknown places.
    // Exhaust all mappings of four disks to three homes, then all mappings
    // of those holders to a disk or an unknown location.
    for topology in 0u64..81 {
        let places: Vec<_> = (0..4).map(|i| place(i, topology / 3u64.pow(i as u32) % 3)).collect();
        for layout in 0u64..625 {
            let holders: Vec<_> = (0..4).map(|i| holder(i % 3, layout / 5u64.pow(i as u32) % 5)).collect();
            let expected = (0..3).all(|home| {
                holders.iter().filter(|h| h.place < 4 && places[h.place as usize].home != home)
                    .map(|h| h.piece).collect::<BTreeSet<_>>().len() >= 2
            });
            assert_eq!(survives_home_loss(&holders, &places, 2, 1), expected,
                "topology {topology}, layout {layout}");
        }
    }
}
