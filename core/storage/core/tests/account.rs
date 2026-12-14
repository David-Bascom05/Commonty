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
        hands_over: false,
        new_root: [0; 32],
        witness: [0; 32],
        recovery: k(200),
        device_seals: vec![],
        sealed_to: vec![],
    }
}

// a hand-over by `signer` to `to`, at generation `gen`, with recovery half `rec`
fn hand(signer: u8, gen: u64, devices: &[u8], to: u8, rec: u8) -> Link {
    let mut l = link(signer, gen, devices);
    l.hands_over = true;
    l.new_root = k(to);
    // device 1, in every chain of these tests, witnesses
    l.witness = k(1);
    l.sealed_prev = true;
    l.recovery = k(rec);
    l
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
        if may_replace(stored, new, common, root, 0, false) {
            prop_assert!(new >= stored);
            if common < stored {
                prop_assert!(root && new > stored);
            }
        }
        // an extension is always taken
        prop_assert!(may_replace(stored, stored + new, stored, false, 0, false));
    }

    // a branch that leaves the held chain at or before its last hand-over is
    // never taken, whoever signed it and however long it is
    #[test]
    fn a_hand_over_is_never_undone(stored in 1u64..20, new in 0u64..40, common in 0u64..20, root: bool, pin in 1u64..20, wn: bool) {
        let pin = pin.min(stored);
        let common = common.min(stored).min(new);
        // past a pin, only the race (race_wins) replaces
        if may_replace(stored, new, common, root, pin, false) {
            prop_assert!(common >= pin);
        }
        let _ = wn;
    }
}

#[test]
fn the_root_hands_over_and_the_old_one_signs_nothing_more() {
    let first = k(0);
    let base = vec![link(0, 0, &[1])];
    // the root in force hands over to 50, at a new generation
    let mut c = base.clone_links();
    c.push(hand(0, 1, &[1], 50, 201));
    assert!(chain_ok(&first, &c));
    assert_eq!(root_at(&first, &c, c.len()), k(50));
    assert_eq!(pinned(&c), 2);
    // the new root signs on, at any generation above
    let mut ok = c.clone_links();
    let mut l = link(50, 5, &[1, 2]);
    l.recovery = k(201);
    ok.push(l);
    assert!(chain_ok(&first, &ok));
    // the old root signs nothing more, not even a link that changes nothing
    let mut bad = c.clone_links();
    let mut l = link(0, 5, &[1]);
    l.recovery = k(201);
    bad.push(l);
    assert!(!chain_ok(&first, &bad), "the old root signs nothing after");
    // nor hands over again
    let mut again = c.clone_links();
    again.push(hand(0, 2, &[1], 60, 202));
    assert!(!chain_ok(&first, &again));
    // the recovery half changes only at a hand-over
    let mut moved = c.clone_links();
    let mut l = link(1, 2, &[1]);
    l.recovery = k(202);
    moved.push(l);
    assert!(!chain_ok(&first, &moved));
}

#[test]
fn a_hand_over_needs_the_root_in_force_a_new_generation_and_a_fresh_key() {
    let first = k(0);
    let ok = |c: Vec<Link>| chain_ok(&first, &c);
    // a device hands over only witnessing it itself, vouched for at the link
    // before (a lost recovery key replaced; boxes take it only where the users
    // log holds the new root): never another's witness, nor one the root alone added
    assert!(ok(vec![link(0, 0, &[1]), hand(1, 1, &[1], 50, 201)]));
    let mut other = hand(1, 1, &[1, 2], 50, 201);
    other.witness = k(2);
    assert!(!ok(vec![link(0, 0, &[1, 2]), other]));
    let mut unvouched = hand(3, 1, &[1, 3], 50, 201);
    unvouched.witness = k(3);
    assert!(!ok(vec![link(0, 0, &[1]), link(0, 0, &[1, 3]), unvouched]));
    // the generation must move, and the one before be sealed under it
    assert!(!ok(vec![link(0, 0, &[1]), hand(0, 0, &[1], 50, 201)]));
    let mut unsealed = hand(0, 1, &[1], 50, 201);
    unsealed.sealed_prev = false;
    assert!(!ok(vec![link(0, 0, &[1]), unsealed]));
    // never back to a root it had, nor to a device
    assert!(!ok(vec![link(0, 0, &[1]), hand(0, 1, &[1], 0, 201)]));
    assert!(!ok(vec![
        link(0, 0, &[1]),
        hand(0, 1, &[1], 50, 201),
        hand(50, 2, &[1], 0, 202)
    ]));
    assert!(!ok(vec![link(0, 0, &[1]), hand(0, 1, &[2], 1, 201)]));
    // a chain cannot start with one
    assert!(!ok(vec![hand(0, 0, &[1], 50, 201)]));
    // a device of the link before witnesses it
    let mut unwitnessed = hand(0, 1, &[1], 50, 201);
    unwitnessed.witness = k(9);
    assert!(!ok(vec![link(0, 0, &[1]), unwitnessed]));
    // no root, old or new, is ever a device
    assert!(!ok(vec![link(0, 0, &[0])]));
    assert!(!ok(vec![link(0, 0, &[1]), hand(0, 1, &[1, 50], 50, 201)]));
    let mut c = vec![link(0, 0, &[1]), hand(0, 1, &[1], 50, 201)];
    let mut l = link(50, 2, &[1, 0]);
    l.recovery = k(201);
    c.push(l);
    assert!(!ok(c));
    // and it seals only to its recovery half and its devices
    let mut sealed = hand(0, 1, &[1], 50, 201);
    sealed.device_seals = vec![k(101)];
    sealed.sealed_to = vec![k(101), k(201)];
    assert!(ok(vec![link(0, 0, &[1]), sealed]));
    let mut leak = hand(0, 1, &[1], 50, 201);
    leak.sealed_to = vec![k(200)];
    assert!(
        !ok(vec![link(0, 0, &[1]), leak]),
        "never to the old recovery half"
    );
}

// The review's rollback: a held branch where a device vouched at the fork
// took part (it approved another, which witnessed the hand-over) is never
// rolled back, not by the old key alone, not by a stolen device with it
#[test]
fn a_backed_hand_over_is_never_rolled_back() {
    let first = k(0);
    let base = vec![link(0, 0, &[1, 2])];
    let mut owner = base.clone_links();
    owner.push(signed(1, 0, &[1, 2, 3]));
    owner.push(with_witness(hand(0, 1, &[1, 2, 3], 50, 201), 3));
    assert!(chain_ok(&first, &owner));
    // the old key alone
    let mut thief = base.clone_links();
    thief.push(link(0, 1, &[7]));
    thief.push(with_witness(hand(0, 2, &[7], 60, 202), 7));
    assert!(!race_wins(&first, &owner, &thief, 1));
    // the old key and stolen device 2
    let stolen = vec![link(0, 0, &[1, 2]), with_witness(hand(0, 1, &[1, 2], 61, 203), 2)];
    assert!(!race_wins(&first, &owner, &stolen, 1));
}

// The recovery path's hand-over (every device lost, none vouched when it was
// made) is kept against the old key alone; against a lost device of the
// fork in a thief's hands with the old key it is not (the documented limit)
#[test]
fn the_recovery_paths_hand_over_against_the_old_key_and_a_lost_device() {
    let first = k(0);
    let base = vec![link(0, 0, &[1])];
    let mut recovered = base.clone_links();
    recovered.push(link(0, 1, &[9]));
    recovered.push(with_witness(hand(0, 2, &[9], 50, 201), 9));
    assert!(chain_ok(&first, &recovered));
    let mut thief = base.clone_links();
    thief.push(link(0, 1, &[7]));
    thief.push(with_witness(hand(0, 2, &[7], 60, 202), 7));
    assert!(!race_wins(&first, &recovered, &thief, 1), "the old key alone never rolls it back");
    let lost = vec![link(0, 0, &[1]), with_witness(hand(0, 1, &[1], 61, 203), 1)];
    assert!(race_wins(&first, &recovered, &lost, 1), "a lost device of the fork with the old key does");
}

trait CloneLinks {
    fn clone_links(&self) -> Vec<Link>;
}

impl CloneLinks for Vec<Link> {
    fn clone_links(&self) -> Vec<Link> {
        self.iter()
            .map(|l| Link {
                signer: l.signer,
                gen: l.gen,
                devices: l.devices.clone(),
                sealed_prev: l.sealed_prev,
                hands_over: l.hands_over,
                new_root: l.new_root,
                witness: l.witness,
                recovery: l.recovery,
                device_seals: l.device_seals.clone(),
                sealed_to: l.sealed_to.clone(),
            })
            .collect()
    }
}

fn signed(signer: u8, gen: u64, devices: &[u8]) -> Link {
    link(signer, gen, devices)
}

fn with_witness(mut l: Link, w: u8) -> Link {
    l.witness = k(w);
    l
}

#[test]
fn only_vouched_devices_vouch() {
    let first = k(0);
    // device 1 adds 2: vouched; the root adds 3: not; 3 adds 4: not
    let c = vec![link(0, 0, &[1]), signed(1, 0, &[1, 2]), link(0, 1, &[1, 2, 3]), signed(3, 1, &[1, 2, 3, 4])];
    assert!(chain_ok(&first, &c));
    assert_eq!(vouched(&first, &c, 4), vec![k(1), k(2)]);
    // the root takes 1 and 2 away: nothing vouched
    let mut d = c.clone_links();
    d.push(link(0, 2, &[3, 4]));
    assert!(vouched(&first, &d, 5).is_empty());
}

// The owner's hand-over, witnessed by a vouched device, against a thief with
// the old key alone, who takes every device away with the root, adds its own
// and hands over (allowed: nothing is vouched in its branch): the owner's
// wins wherever it arrives, the thief's never displaces the owner's.
#[test]
fn the_witnessed_hand_over_wins_the_race() {
    let first = k(0);
    let base = vec![link(0, 0, &[1])];
    let mut owner = base.clone_links();
    owner.push(hand(0, 1, &[1], 50, 201));
    let mut thief = base.clone_links();
    thief.push(link(0, 1, &[7]));
    thief.push(with_witness(hand(0, 2, &[7], 60, 202), 7));
    assert!(chain_ok(&first, &owner) && chain_ok(&first, &thief));
    assert!(race_wins(&first, &thief, &owner, 1), "the owner wins a box the thief reached first");
    assert!(!race_wins(&first, &owner, &thief, 1), "never the reverse");
    assert!(may_replace(3, 2, 1, true, pinned(&thief) as u64, true));
    assert!(!may_replace(2, 3, 1, true, pinned(&owner) as u64, false));
    // a box that took the thief's as an extension of the base: still the owner's
    assert!(race_wins(&first, &thief, &owner, 1));
}

// The review's H1: the thief forks earlier than the owner's hand-over and
// hands over twice; the owner still wins, since no device vouched at the fork
// took part in the thief's branch
#[test]
fn an_earlier_fork_or_two_hand_overs_do_not_keep_a_box() {
    let first = k(0);
    let base = vec![link(0, 0, &[1]), signed(1, 0, &[1, 2])];
    let mut owner = base.clone_links();
    owner.push(hand(0, 1, &[1, 2], 50, 201));
    let mut thief = vec![link(0, 0, &[1])];
    thief.push(link(0, 1, &[7]));
    thief.push(link(0, 2, &[7]));
    thief.push(with_witness(hand(0, 3, &[7], 60, 202), 7));
    thief.push(with_witness(hand(60, 4, &[7], 61, 203), 7));
    assert!(chain_ok(&first, &thief));
    assert!(race_wins(&first, &thief, &owner, 1));
    assert!(!race_wins(&first, &owner, &thief, 1));
}

// The review's H2, where a vouched device acted: a revoke by a vouched device
// shields the owner's branch from the revoked device and the old key
#[test]
fn a_revoked_device_never_wins_against_a_vouched_revoke() {
    let first = k(0);
    let base = vec![link(0, 0, &[1, 2])];
    let mut owner = base.clone_links();
    owner.push(signed(1, 1, &[1]));
    owner.push(hand(0, 2, &[1], 50, 201));
    let stolen = vec![link(0, 0, &[1, 2]), with_witness(hand(0, 1, &[1, 2], 60, 202), 2)];
    assert!(chain_ok(&first, &owner) && chain_ok(&first, &stolen));
    assert!(!race_wins(&first, &owner, &stolen, 1));
}

// Every device lost: the recovery key alone recovers, adds devices, and
// hands over (nothing vouched any more); the hand-over vouches for its
// witness alone, which approves the others again; the next one needs them
#[test]
fn the_recovery_key_alone_recovers_and_hands_over() {
    let first = k(0);
    let mut c = vec![link(0, 0, &[1])];
    // the root takes the lost device away and adds the new one; it approves another
    c.push(link(0, 1, &[9]));
    c.push(signed(9, 1, &[9, 10]));
    assert!(vouched(&first, &c, 3).is_empty());
    // listing 10 still, it vouches for the witness alone (an old key holder
    // could have listed 10); the client keeps the witness alone
    let mut both = c.clone_links();
    both.push(with_witness(hand(0, 2, &[9, 10], 50, 201), 9));
    assert!(chain_ok(&first, &both));
    assert_eq!(vouched(&first, &both, 4), vec![k(9)]);
    c.push(with_witness(hand(0, 2, &[9], 50, 201), 9));
    assert!(chain_ok(&first, &c));
    assert_eq!(vouched(&first, &c, 4), vec![k(9)]);
    // the witness approves 10 again, and vouches for it
    let mut again = signed(9, 2, &[9, 10]);
    again.recovery = k(201);
    c.push(again);
    assert!(chain_ok(&first, &c));
    assert_eq!(vouched(&first, &c, 5), vec![k(9), k(10)]);
    // the next hand-over: a vouched device witnesses it, nobody else
    let mut next = c.clone_links();
    let mut h = with_witness(hand(50, 3, &[9, 10], 51, 202), 10);
    h.recovery = k(202);
    next.push(h);
    assert!(chain_ok(&first, &next));
    let mut bad = c.clone_links();
    bad.push(link(50, 3, &[9, 10, 11]));
    bad.push(with_witness(hand(50, 4, &[9, 10, 11], 51, 202), 11));
    assert!(!chain_ok(&first, &bad), "a device the root added does not witness while others are vouched");
}

// The root-only removal attack: the old key alone takes every vouched device
// away and hands over. A box that took it as an extension still takes the
// owner's witnessed hand-over; the thief's never displaces the owner's.
#[test]
fn removing_every_vouched_device_with_the_root_wins_nothing() {
    let first = k(0);
    let base = vec![link(0, 0, &[1]), signed(1, 0, &[1, 2])];
    let mut thief = base.clone_links();
    thief.push(link(0, 1, &[]));
    thief.push(link(0, 2, &[7]));
    thief.push(with_witness(hand(0, 3, &[7], 60, 202), 7));
    assert!(chain_ok(&first, &thief));
    let mut owner = base.clone_links();
    owner.push(with_witness(hand(0, 1, &[1, 2], 50, 201), 2));
    assert!(race_wins(&first, &thief, &owner, 2));
    assert!(!race_wins(&first, &owner, &thief, 2));
}

