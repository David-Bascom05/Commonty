//! The pure storage rules commonty-storage builds on: ratios and piece sizes,
//! padding, placement on distinct disks, index merging and conflicts, history
//! thinning, cleanup, the repair throttle and who repairs. Total for any input:
//! bad input gives None or a refusal, never a panic.

use commonty_storage_core::durable::Holder;
use commonty_storage_core::gc::{bundle_fate, deletable, BundleFate};
use commonty_storage_core::history::{thin, Policy, DAY, DEFAULT_THIN};
use commonty_storage_core::index::{conflict_name, insert, listing, merge, Index, Version, VersionId};
use commonty_storage_core::order::Hash;
use commonty_storage_core::pad::padme;
use commonty_storage_core::place::{choose, Place};
use commonty_storage_core::ratio::{
    effective_ratio, piece_len, ratio_for, valid_ratio, Rule, DEFAULT_K, DEFAULT_M, MAX_PIECES,
};
use commonty_storage_core::repair::{give_way_to, repairer};
use commonty_storage_core::throttle::{take, Bucket};

fn rule(folder: &str, k: u64, m: u64) -> Rule {
    Rule { folder: folder.as_bytes().to_vec(), k, m }
}

#[test]
fn the_deepest_valid_folder_rule_sets_the_ratio_else_the_default() {
    let rules = [rule("photos", 4, 2), rule("photos/raw", 6, 3), rule("docs", 0, 1)];
    assert_eq!(ratio_for(&rules, b"notes.txt"), (DEFAULT_K, DEFAULT_M));
    assert_eq!(ratio_for(&rules, b"photos/a.jpg"), (4, 2));
    assert_eq!(ratio_for(&rules, b"photos/raw/b.dng"), (6, 3));
    // a folder is matched whole, not as a name prefix
    assert_eq!(ratio_for(&rules, b"photosx/a.jpg"), (DEFAULT_K, DEFAULT_M));
    // an invalid rule is ignored
    assert_eq!(ratio_for(&rules, b"docs/a.pdf"), (DEFAULT_K, DEFAULT_M));
}

#[test]
fn a_ratio_on_few_disks_keeps_as_many_spares_as_fit_and_never_fewer_with_more_disks() {
    assert!(!valid_ratio(0, 1));
    assert!(!valid_ratio(MAX_PIECES, 1));
    assert_eq!(effective_ratio(2, 1, 0), None);
    assert_eq!(effective_ratio(0, 1, 3), None);
    assert_eq!(effective_ratio(2, 1, 1), Some((1, 0)));
    assert_eq!(effective_ratio(2, 1, 2), Some((1, 1)));
    assert_eq!(effective_ratio(2, 1, 9), Some((2, 1)));
    for (k, m) in [(2, 1), (4, 2), (6, 3), (1, 4)] {
        let mut spare = 0;
        for disks in 1..12 {
            let (ek, em) = effective_ratio(k, m, disks).unwrap();
            assert!(em >= spare && em <= m && ek + em <= disks);
            spare = em;
        }
    }
}

#[test]
fn pieces_are_whole_64_byte_blocks_that_together_hold_the_bundle() {
    for len in [0, 1, 63, 64, 65, 1000, 1 << 20, u64::MAX - 63] {
        for k in [1, 2, 3, 7, MAX_PIECES] {
            let p = piece_len(len, k).unwrap();
            assert!(p > 0 && p % 64 == 0);
            assert!(p as u128 * k as u128 >= len as u128);
        }
    }
    assert_eq!(piece_len(100, 0), None);
    assert_eq!(piece_len(100, MAX_PIECES + 1), None);
    // a length that cannot round up within u64 is refused
    assert_eq!(piece_len(u64::MAX, 1), None);
}

#[test]
fn padding_never_shrinks_and_padding_twice_changes_nothing() {
    for len in [0, 1, 2, 9, 100, 4097, 1_000_005, u64::MAX - 1, u64::MAX] {
        let p = padme(len);
        assert!(p >= len);
        assert_eq!(padme(p), p);
    }
}

fn place(id: u64, region: u64, up: bool) -> Place {
    Place { id, region, home: id, box_id: id, free: 1 << 30, up }
}

#[test]
fn pieces_go_on_distinct_up_disks_never_ones_the_stripe_already_uses() {
    let places: Vec<Place> = (1..=6).map(|i| place(i, i % 3, i != 6)).collect();
    let got = choose(&places, &[1], 4, 1024).unwrap();
    assert_eq!(got.len(), 4);
    let mut seen = got.clone();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 4);
    assert!(!got.contains(&1) && !got.contains(&6));
    // four up disks besides 1 exist, five do not
    assert_eq!(choose(&places, &[1], 5, 1024), None);
    assert_eq!(choose(&places, &[], MAX_PIECES + 1, 1), None);
}

fn version(device: u64, seq: u64, path: &str, parent: Option<VersionId>, time: u64) -> Version {
    Version {
        id: VersionId { device, seq },
        path: path.as_bytes().to_vec(),
        parent,
        content: [seq as u8; 32],
        size: 1,
        time,
        deleted: false,
    }
}

#[test]
fn merging_indexes_is_order_free_and_repeat_safe() {
    let base = insert(&Index::default(), &version(1, 1, "a.txt", None, 10));
    let a = insert(&base, &version(1, 2, "a.txt", Some(VersionId { device: 1, seq: 1 }), 20));
    let b = insert(&base, &version(2, 1, "b.txt", None, 15));
    assert_eq!(merge(&a, &b), merge(&b, &a));
    assert_eq!(merge(&a, &a), a);
    assert_eq!(merge(&merge(&a, &b), &b), merge(&a, &b));
}

#[test]
fn two_edits_of_one_version_both_stay_listed_with_the_later_save_winning() {
    let first = VersionId { device: 1, seq: 1 };
    let mut idx = insert(&Index::default(), &version(1, 1, "r.pdf", None, 10));
    idx = insert(&idx, &version(1, 2, "r.pdf", Some(first), 30));
    idx = insert(&idx, &version(2, 1, "r.pdf", Some(first), 20));
    let rows = listing(&idx);
    assert_eq!(rows.len(), 2);
    assert!(!rows[0].conflict && rows[1].conflict);
    assert_eq!(idx.versions[rows[0].at as usize].time, 30);
    assert_eq!(conflict_name(b"dir/report.pdf", b"laptop"), b"dir/report (conflict from laptop).pdf");
}

#[test]
fn history_keeps_the_newest_and_every_must_keep_version() {
    let now = 1000 * DAY;
    let times: Vec<u64> = (0..400).map(|d| now - d * DAY).collect();
    let mut must = vec![false; times.len()];
    must[399] = true;
    assert!(thin(&times, &must, now, &Policy::Forever).iter().all(|k| *k));
    for policy in [DEFAULT_THIN, Policy::KeepFor { secs: DAY }] {
        let keep = thin(&times, &must, now, &policy);
        assert_eq!(keep.len(), times.len());
        assert!(keep[0] && keep[399]);
        assert!(keep.iter().any(|k| !*k));
    }
}

fn h(b: u8) -> Hash {
    [b; 32]
}

#[test]
fn cleanup_never_deletes_what_is_referenced_or_pinned() {
    let stored = [h(1), h(2), h(3), h(4)];
    assert_eq!(deletable(&stored, &[h(2)], &[h(4)]), vec![h(1), h(3)]);
    assert_eq!(bundle_fate(&[h(1), h(3)], &[10, 10], &[h(2)]), BundleFate::Delete);
    assert_eq!(bundle_fate(&[h(1), h(2)], &[1, 100], &[h(1)]), BundleFate::Repack);
    assert_eq!(bundle_fate(&[h(1), h(2)], &[100, 1], &[h(1)]), BundleFate::Keep);
    // more chunks than sizes, huge sizes: an answer, not a panic
    assert_eq!(bundle_fate(&[h(1), h(2)], &[u64::MAX], &[h(1)]), BundleFate::Keep);
}

#[test]
fn the_throttle_refuses_more_than_the_burst_and_rate_zero_means_no_limit() {
    let empty = Bucket { tokens: 0, last: 0 };
    assert!(!take(empty, 1_000_000, 10, 100, 101).0);
    let (ok, after) = take(empty, 10, 10, 100, 100);
    assert!(ok && after.tokens == 0);
    assert!(!take(after, 10, 10, 100, 1).0);
    assert!(take(empty, 0, 0, 0, u64::MAX).0);
    assert!(take(Bucket { tokens: u64::MAX, last: u64::MAX }, 0, u64::MAX, u64::MAX, 1).0);
}

#[test]
fn every_box_picks_the_same_repairer_and_copies_never_give_way_to_each_other() {
    let alive = [3, 5, 9];
    for piece in 0..10 {
        let r = repairer(&alive, piece).unwrap();
        assert_eq!(repairer(&alive, piece), Some(r));
        assert!(alive.contains(&r));
    }
    assert_eq!(repairer(&[], 1), None);
    let kept = [Holder { piece: 0, place: 7, gen: 1 }];
    assert_eq!(give_way_to(&kept, 0, 4), Some(7));
    assert_eq!(give_way_to(&kept, 0, 7), None);
    assert_eq!(give_way_to(&kept, 0, 9), None);
}
