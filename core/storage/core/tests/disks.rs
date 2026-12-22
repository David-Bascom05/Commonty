use commonty_storage_core::disks::{admit_disk, box_of_place, disk_of, disk_place, disks_or_one, DiskSpace, MAX_DISKS};
use proptest::prelude::*;

proptest! {
    #[test]
    fn disk_zero_is_the_box(base in any::<u64>()) {
        prop_assert_eq!(disk_place(base, 0), base);
    }

    #[test]
    fn a_boxs_disks_are_distinct(base in any::<u64>(), a in 0..MAX_DISKS, b in 0..MAX_DISKS) {
        prop_assert_eq!(disk_place(base, a) == disk_place(base, b), a == b);
        prop_assert_eq!(disk_of(base, disk_place(base, a)), Some(a));
    }

    #[test]
    fn back_to_its_box(bases in prop::collection::vec(any::<u64>(), 1..8), i in 0usize..8, d in 0..MAX_DISKS) {
        let i = i % bases.len();
        match box_of_place(&bases, disk_place(bases[i], d)) {
            Some((j, e)) => prop_assert_eq!(disk_place(bases[j], e), disk_place(bases[i], d)),
            None => prop_assert!(false),
        }
    }
}

proptest! {
    // a box saying any numbers it likes, some aimed at others' places: what is
    // taken is in range, once each, and never a place already in use
    #[test]
    fn a_box_cannot_spoof_a_place(
        bases in prop::collection::vec(any::<u64>(), 1..6),
        said in prop::collection::vec(any::<u64>(), 0..40),
        aim in prop::collection::vec(0usize..6, 0..6),
    ) {
        let mut taken: Vec<u64> = bases.clone();
        let base = bases[0];
        // numbers that land exactly on the other boxes' places
        let mut said = said;
        for a in aim {
            let other = bases[a % bases.len()];
            for d in 1..MAX_DISKS {
                if disk_place(base, d) == other {
                    said.push(d);
                }
            }
        }
        let before = taken.clone();
        for d in said {
            if let Some(id) = admit_disk(&taken, base, d) {
                prop_assert!((1..MAX_DISKS).contains(&d));
                prop_assert_eq!(id, disk_place(base, d));
                prop_assert!(!taken.contains(&id));
                taken.push(id);
            }
        }
        let new = &taken[before.len()..];
        let mut seen = new.to_vec();
        seen.sort();
        seen.dedup();
        prop_assert_eq!(seen.len(), new.len());
        prop_assert!(new.iter().all(|id| !before.contains(id)));
    }
}

#[test]
fn a_spoofed_disk_is_refused() {
    let (a, b) = (1000u64, 7u64);
    // a disk number that would land on box b's place
    let d = 3;
    let at = disk_place(a, d);
    assert_eq!(admit_disk(&[a, at], a, d), None);
    assert_eq!(admit_disk(&[a, b], a, 0), None);
    assert_eq!(admit_disk(&[a, b], a, MAX_DISKS), None);
    assert_eq!(admit_disk(&[a, b], a, u64::MAX), None);
    assert_eq!(admit_disk(&[a, b], a, d), Some(at));
}

#[test]
fn an_old_box_is_one_disk() {
    assert_eq!(
        disks_or_one(None, 5, 9),
        vec![DiskSpace { disk: 0, free: 5, total: 9, up: true }]
    );
}
