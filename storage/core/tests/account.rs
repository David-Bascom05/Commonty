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
        sealed_prev: false,
    }
}

fn chain(links: &[(u8, u64, &[u8])]) -> Vec<Link> {
    links.iter().map(|(s, g, d)| link(*s, *g, d)).collect()
}

#[test]
fn the_root_starts_and_devices_continue() {
    let root = k(0);
    assert!(chain_ok(&root, &chain(&[(0, 0, &[1])])));
    assert!(
        !chain_ok(&root, &chain(&[(1, 0, &[1])])),
        "a device cannot start a chain"
    );
    assert!(!chain_ok(&root, &[]));
    // device 1 adds 2, keeping the generation
    let added: &[(u8, u64, &[u8])] = &[(0, 0, &[1]), (1, 0, &[1, 2])];
    assert!(chain_ok(&root, &chain(added)));
    // device 2 revokes 1: the generation must move on
    let revoked = [added, &[(2, 1, &[2])]].concat();
    assert!(chain_ok(&root, &chain(&revoked)));
    assert!(!chain_ok(&root, &chain(&[added, &[(2, 0, &[2])]].concat())));
    // the revoked device signs nothing more; the root always may
    assert!(!chain_ok(
        &root,
        &chain(&[&revoked[..], &[(1, 1, &[1, 2])]].concat())
    ));
    assert!(chain_ok(
        &root,
        &chain(&[&revoked[..], &[(0, 2, &[3])]].concat())
    ));
    // a stranger signs nothing
    assert!(!chain_ok(&root, &chain(&[(0, 0, &[1]), (9, 0, &[1, 9])])));
}

// a link that keeps the generation may not seal the one before: following
// those seals always goes down
#[test]
fn only_a_link_that_moves_seals_the_generation_before() {
    let root = k(0);
    let mut c = chain(&[(0, 3, &[1]), (1, 3, &[1, 2])]);
    assert!(chain_ok(&root, &c));
    c[1].sealed_prev = true;
    assert!(!chain_ok(&root, &c));
    let mut moved = chain(&[(0, 3, &[1]), (1, 4, &[1])]);
    moved[1].sealed_prev = true;
    assert!(chain_ok(&root, &moved));
    assert!(!step_ok(3, &[k(1)], 3, &[k(1)], true, true));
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
        if step_ok(g, &p, h, &n, false, false) {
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
