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
    // a device cannot hand over
    assert!(!ok(vec![link(0, 0, &[1]), hand(1, 1, &[1], 50, 201)]));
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

// Two hand-overs from one old root: the owner's, witnessed by a device of the
// last link both chains share, replaces a thief's that only a device the thief
// added witnessed, wherever it arrives first; never the other way round.
#[test]
fn the_witnessed_hand_over_wins_the_race() {
    let first = k(0);
    let base = vec![link(0, 0, &[1])];
    let mut owner = base.clone_links();
    owner.push(hand(0, 1, &[1], 50, 201));
    // the thief: a root link adding its own device 7, then a hand-over it witnesses
    let mut thief = base.clone_links();
    thief.push(link(0, 1, &[7]));
    let mut h = hand(0, 2, &[7], 60, 202);
    h.witness = k(7);
    thief.push(h);
    assert!(chain_ok(&first, &owner) && chain_ok(&first, &thief));
    assert!(race_wins(&first, &thief, &owner, 1), "the owner wins a box the thief reached first");
    assert!(!race_wins(&first, &owner, &thief, 1), "never the reverse");
    assert!(may_replace(3, 2, 1, true, pinned(&thief) as u64, true));
    assert!(!may_replace(2, 3, 1, true, pinned(&owner) as u64, false));
    // only at the one fork where they part
    assert!(!race_wins(&first, &thief, &owner, 0) && !race_wins(&first, &thief, &owner, 2));
}

// An old fork from before an earlier hand-over is never raced back: the held
// chain hands over twice after it, or its hand-over was witnessed.
#[test]
fn an_old_fork_never_undoes_an_earlier_hand_over() {
    let first = k(0);
    let base = vec![link(0, 0, &[1, 2])];
    // held: the owner hands over to 50, then 50 hands over to 51
    let mut held = base.clone_links();
    held.push(hand(0, 1, &[1, 2], 50, 201));
    let mut h2 = hand(50, 2, &[1, 2], 51, 202);
    h2.witness = k(1);
    held.push(h2);
    assert!(chain_ok(&first, &held));
    // an old-root hand-over off the base, witnessed by device 2
    let mut old = base.clone_links();
    let mut h = hand(0, 1, &[1, 2], 60, 203);
    h.witness = k(2);
    old.push(h);
    assert!(chain_ok(&first, &old));
    assert!(!race_wins(&first, &held, &old, 1), "two hand-overs past the fork");
    // and with one: the owner's, witnessed by a device of the shared link
    let mut one = base.clone_links();
    one.push(hand(0, 1, &[1, 2], 50, 201));
    assert!(!race_wins(&first, &one, &old, 1), "a witnessed hand-over is never raced");
}

// A device removed after the fork never witnesses a win: the held branch has
// a link a device of the shared link signed (the revoke).
#[test]
fn a_removed_device_never_witnesses_a_win() {
    let first = k(0);
    let base = vec![link(0, 0, &[1, 2])];
    // held: device 1 revokes device 2; then a thief's hand-over witnessed by its own device 7
    let mut held = base.clone_links();
    held.push(signed(1, 1, &[1]));
    held.push(link(0, 2, &[1, 7]));
    let mut t = hand(0, 3, &[1, 7], 60, 202);
    t.witness = k(7);
    held.push(t);
    assert!(chain_ok(&first, &held));
    // the stolen device 2 and the old key: a hand-over off the base witnessed by 2
    let mut stolen = base.clone_links();
    let mut h = hand(0, 1, &[2], 61, 203);
    h.witness = k(2);
    stolen.push(h);
    assert!(chain_ok(&first, &stolen));
    assert!(!race_wins(&first, &held, &stolen, 1));
}

// A fork deeper than it needs to be, past links the owner's devices signed,
// is refused: only the fork right where the branches part counts.
#[test]
fn a_deeper_fork_is_refused() {
    let first = k(0);
    // the owner's devices moved on: device 1 added device 2
    let base = vec![link(0, 0, &[1]), signed(1, 0, &[1, 2])];
    let mut held = base.clone_links();
    held.push(link(0, 1, &[7]));
    let mut t = hand(0, 2, &[7], 60, 202);
    t.witness = k(7);
    held.push(t);
    assert!(chain_ok(&first, &held));
    // a hand-over forking before device 2 was added, witnessed by 1
    let mut deep = vec![link(0, 0, &[1])];
    deep.push(hand(0, 1, &[1], 50, 201));
    assert!(!race_wins(&first, &held, &deep, 1), "the held branch has the owner's own link");
    // at the true fork the owner wins
    let mut owner = base.clone_links();
    owner.push(hand(0, 1, &[1, 2], 50, 201));
    assert!(race_wins(&first, &held, &owner, 2));
}
