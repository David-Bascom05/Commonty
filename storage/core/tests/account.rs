use commonty_storage_core::account::*;
use proptest::prelude::*;

fn k(n: u8) -> [u8; 32] {
    [n; 32]
}

fn link(signer: u8, gen: u64, devices: &[u8]) -> Link {
    Link {
        signer: k(signer),
        gen,
        devices: devices.iter().map(|d| k(*d)).collect(),
    }
}

#[test]
fn the_root_starts_and_devices_continue() {
    let root = k(0);
    assert!(chain_ok(&root, &[link(0, 0, &[1])]));
    assert!(
        !chain_ok(&root, &[link(1, 0, &[1])]),
        "a device cannot start a chain"
    );
    assert!(!chain_ok(&root, &[]));
    // device 1 adds 2, keeping the generation
    let added = [link(0, 0, &[1]), link(1, 0, &[1, 2])];
    assert!(chain_ok(&root, &added));
    // device 2 revokes 1: the generation must move on
    let mut revoked = added.to_vec();
    revoked.push(link(2, 1, &[2]));
    assert!(chain_ok(&root, &revoked));
    let mut same_gen = added.to_vec();
    same_gen.push(link(2, 0, &[2]));
    assert!(!chain_ok(&root, &same_gen));
    // the revoked device signs nothing more; the root always may
    let mut after = revoked.clone();
    after.push(link(1, 1, &[1, 2]));
    assert!(!chain_ok(&root, &after));
    let mut rooted = revoked;
    rooted.push(link(0, 2, &[3]));
    assert!(chain_ok(&root, &rooted));
    // a stranger signs nothing
    assert!(!chain_ok(&root, &[link(0, 0, &[1]), link(9, 0, &[1, 9])]));
}

#[test]
fn rewriting_after_a_revoke() {
    assert_eq!(next_rewrite(&[2, 2, 1, 0], 2), Some(2));
    assert_eq!(next_rewrite(&[2, 3], 2), None);
    assert!(opens(3, 1) && !opens(1, 3));
}

proptest! {
    #[test]
    fn a_removal_always_moves_the_generation(
        prev in proptest::collection::vec(0u8..6, 0..5),
        next in proptest::collection::vec(0u8..6, 0..5),
        g in 0u64..10, h in 0u64..10,
    ) {
        let p: Vec<[u8; 32]> = prev.iter().map(|d| k(*d)).collect();
        let n: Vec<[u8; 32]> = next.iter().map(|d| k(*d)).collect();
        let removed = prev.iter().any(|d| !next.contains(d));
        if step_ok(g, &p, h, &n) {
            prop_assert!(h == g || h == g + 1);
            if removed {
                prop_assert_eq!(h, g + 1);
            }
        }
    }
}

proptest! {
    // what a box holds never gets shorter, and changes branch only for the root
    #[test]
    fn replacing_never_goes_back(stored in 0u64..20, new in 0u64..20, common in 0u64..20, root: bool) {
        let common = common.min(stored).min(new);
        if may_replace(stored, new, common, root) {
            prop_assert!(new >= stored);
            if common < stored {
                prop_assert!(root && new > stored);
            }
        }
        // an extension is always taken
        prop_assert!(may_replace(stored, stored + new, stored, false));
    }
}
