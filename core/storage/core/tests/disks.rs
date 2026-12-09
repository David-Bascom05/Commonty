use commonty_storage_core::disks::{box_of_place, disk_of, disk_place, disks_or_one, DiskSpace, MAX_DISKS};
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

#[test]
fn an_old_box_is_one_disk() {
    assert_eq!(
        disks_or_one(None, 5, 9),
        vec![DiskSpace { disk: 0, free: 5, total: 9, up: true }]
    );
}
