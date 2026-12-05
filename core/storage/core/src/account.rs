// The owner's account as a chain of links (Keybase-style): each link names the
// devices after it and the owner key generation they share. The first link is
// signed by the owner's root key (the recovery key's); each later one by the
// root or by a device of the link before. A revoke is a link without the
// device, at a new generation, so what is written next uses keys it never had.
use crate::order::{compare_hash, Hash};
use core::cmp::Ordering;

pub fn same_hash(a: &Hash, b: &Hash) -> bool {
    matches!(compare_hash(a, b), Ordering::Equal)
}

pub fn contains_key(keys: &[Hash], k: &Hash) -> bool {
    let mut i = 0;
    while i < keys.len() {
        if same_hash(&keys[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

// every key of `a` is in `b`
pub fn subset(a: &[Hash], b: &[Hash]) -> bool {
    let mut i = 0;
    while i < a.len() {
        if !contains_key(b, &a[i]) {
            return false;
        }
        i += 1;
    }
    true
}

// who may sign for an owner whose devices are `devices`: its root, or one of them
pub fn may_sign(root: &Hash, devices: &[Hash], signer: &Hash) -> bool {
    same_hash(signer, root) || contains_key(devices, signer)
}

// A link may follow another: a device leaving moves to a new generation;
// otherwise the generation stays or moves on. A device moves it to the next
// one; the root may move it past any (taking the account back, it goes above
// every generation a branch made, so no two keys share a number). Only a
// link that moves it seals the one before (`sealed_prev`), so following
// those seals always goes down.
pub fn step_ok(
    prev_gen: u64,
    prev: &[Hash],
    next_gen: u64,
    next: &[Hash],
    by_root: bool,
    sealed_prev: bool,
) -> bool {
    let up = if by_root {
        next_gen > prev_gen
    } else {
        prev_gen < u64::MAX && next_gen == prev_gen + 1
    };
    if subset(prev, next) && next_gen == prev_gen {
        !sealed_prev
    } else {
        up
    }
}

// one link as the rules see it (no derives: nothing here copies or prints one)
pub struct Link {
    pub signer: Hash,
    pub gen: u64,
    pub devices: Vec<Hash>,
    // whether it seals the generation before
    pub sealed_prev: bool,
}

fn links_ok(root: &Hash, links: &[Link], i: usize) -> bool {
    if i >= links.len() {
        return true;
    }
    let prev = &links[i - 1];
    let next = &links[i];
    if !may_sign(root, &prev.devices, &next.signer)
        || !step_ok(
            prev.gen,
            &prev.devices,
            next.gen,
            &next.devices,
            same_hash(&next.signer, root),
            next.sealed_prev,
        )
    {
        return false;
    }
    links_ok(root, links, i + 1)
}

// the chain is the owner's: the first link signed by the root, every later
// one by someone the link before allows, each step a valid one
pub fn chain_ok(root: &Hash, links: &[Link]) -> bool {
    if links.is_empty() || !same_hash(&links[0].signer, root) {
        return false;
    }
    links_ok(root, links, 1)
}

// A bundle sealed under generation `bundle_gen` opens with the keys of any
// generation at or above it (each generation seals the one before).
pub fn opens(held: u64, bundle_gen: u64) -> bool {
    bundle_gen <= held
}

// after a revoke, a bundle older than the current generation is rewritten
pub fn needs_rewrite(bundle_gen: u64, current: u64) -> bool {
    bundle_gen < current
}

// The re-encryption after a revoke, one bundle at a time: the next bundle to
// rewrite (the first older than the current generation), or none when done.
pub fn next_rewrite(gens: &[u64], current: u64) -> Option<usize> {
    let mut i = 0;
    while i < gens.len() {
        if needs_rewrite(gens[i], current) {
            return Some(i);
        }
        i += 1;
    }
    None
}

// Whether a box that holds a chain of `stored` links takes a valid chain of
// `new` links whose first `common` links are the same: an extension (the
// same chain with links added) always; another branch only when it is longer
// and its first link off the held one is signed by the root, the owner
// taking the account back with the recovery key. So a device a held chain
// has revoked cannot come back by a branch of its own, and nothing older
// replaces anything newer, in whatever order chains arrive.
pub fn may_replace(stored: u64, new: u64, common: u64, fork_by_root: bool) -> bool {
    if common >= stored {
        return new >= stored;
    }
    fork_by_root && common < new && new > stored
}
