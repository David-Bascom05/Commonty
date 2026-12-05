// The owner's account as a chain of links (Keybase-style): each link names the
// devices after it and the owner key generation they share. The first link is
// signed by the owner's first root key (the recovery key's), whose public key
// names the account for good; each later one by the root in force or by a
// device of the link before. A revoke is a link without the device, at a new
// generation, so what is written next uses keys it never had. A hand-over is a
// link the root in force signs naming a new root (a new recovery key): from it
// on the old root signs nothing that counts (docs/design/storage.md,
// Replacing the recovery key).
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
    // whether it hands the root over, to which key, and which device of the
    // link before witnessed it (co-signed)
    pub hands_over: bool,
    pub new_root: Hash,
    pub witness: Hash,
    // the recovery half its generation is sealed to, its devices' seal keys,
    // and every key its generation is sealed to
    pub recovery: Hash,
    pub device_seals: Vec<Hash>,
    pub sealed_to: Vec<Hash>,
}

// every key a link seals its generation to is its recovery half or one of
// its devices
pub fn seals_ok(recovery: &Hash, device_seals: &[Hash], sealed_to: &[Hash]) -> bool {
    let mut i = 0;
    while i < sealed_to.len() {
        if !same_hash(&sealed_to[i], recovery) && !contains_key(device_seals, &sealed_to[i]) {
            return false;
        }
        i += 1;
    }
    true
}

fn link_seals_ok(l: &Link) -> bool {
    seals_ok(&l.recovery, &l.device_seals, &l.sealed_to)
}

// whether link `i` names `k` as the new root
fn hands_to(links: &[Link], i: usize, k: &Hash) -> bool {
    links[i].hands_over && same_hash(&links[i].new_root, k)
}

// whether `k` was the account's root before link `upto`: its first root, or
// one a link before `upto` handed over to
pub fn was_root(first: &Hash, links: &[Link], upto: usize, k: &Hash) -> bool {
    if same_hash(first, k) {
        return true;
    }
    let mut i = 0;
    while i < upto && i < links.len() {
        if hands_to(links, i, k) {
            return true;
        }
        i += 1;
    }
    false
}

// no key of `devices` is or was a root up to link `upto`
pub fn no_root_device(first: &Hash, links: &[Link], upto: usize, devices: &[Hash]) -> bool {
    let mut i = 0;
    while i < devices.len() {
        if was_root(first, links, upto, &devices[i]) {
            return false;
        }
        i += 1;
    }
    true
}

// the root in force after the links before `upto`: the last one handed over
// to, or the first
pub fn root_at(first: &Hash, links: &[Link], upto: usize) -> Hash {
    let mut root = *first;
    let mut i = 0;
    while i < upto && i < links.len() {
        if links[i].hands_over {
            root = links[i].new_root;
        }
        i += 1;
    }
    root
}

// how many links up to and including the last hand-over (0 with none): a box
// never takes a branch that leaves its chain before this
pub fn pinned(links: &[Link]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < links.len() {
        if links[i].hands_over {
            n = i + 1;
        }
        i += 1;
    }
    n
}

// A hand-over at link `i`: by the root in force, witnessed by a device of the
// link before, moving the generation and sealing the one before, to a key
// that was never a root nor a device of the link before
fn hand_over_ok(first: &Hash, links: &[Link], i: usize, by_root: bool) -> bool {
    let prev = &links[i - 1];
    let next = &links[i];
    by_root
        && next.gen > prev.gen
        && next.sealed_prev
        && contains_key(&prev.devices, &next.witness)
        && !was_root(first, links, i, &next.new_root)
        && !contains_key(&prev.devices, &next.new_root)
}

// how many links from `from` on hand the root over
pub fn hand_overs_after(links: &[Link], from: usize) -> u64 {
    let mut n = 0;
    let mut i = from;
    while i < links.len() {
        if links[i].hands_over {
            n += 1;
        }
        i += 1;
    }
    n
}

// whether a link from `from` on hands over witnessed by one of `devices`
pub fn witnessed_after(links: &[Link], from: usize, devices: &[Hash]) -> bool {
    let mut i = from;
    while i < links.len() {
        if links[i].hands_over && contains_key(devices, &links[i].witness) {
            return true;
        }
        i += 1;
    }
    false
}

// whether a link from `from` on is signed by one of `devices`
pub fn signed_after(links: &[Link], from: usize, devices: &[Hash]) -> bool {
    let mut i = from;
    while i < links.len() {
        if contains_key(devices, &links[i].signer) {
            return true;
        }
        i += 1;
    }
    false
}

// Two hand-overs racing from one old root (docs/design/storage.md, Replacing
// the recovery key): a box holding `held` takes `new`, which shares its first
// `common` links, only when
// - `new`'s link at `common` is a hand-over by the root in force there,
//   witnessed by a device of the last shared link (the owner's devices then);
// - `held` hands over exactly once from `common` on, and that hand-over no
//   device of the last shared link witnessed (so it is the last hand-over the
//   box holds, every earlier one stays in the shared part);
// - and no device of the last shared link signed anything in `held` from
//   `common` on (so no device the owner kept, revoked or added since counts
//   for a branch the owner's devices moved on).
// A holder of the old key alone never meets the first condition; the owner's
// devices meet it against such a holder's rival.
pub fn race_wins(first: &Hash, held: &[Link], new: &[Link], common: usize) -> bool {
    if common == 0 || common >= held.len() || common >= new.len() {
        return false;
    }
    let shared = &held[common - 1].devices;
    let n = &new[common];
    let root = root_at(first, held, common);
    n.hands_over
        && same_hash(&n.signer, &root)
        && contains_key(shared, &n.witness)
        && hand_overs_after(held, common) == 1
        && !witnessed_after(held, common, shared)
        && !signed_after(held, common, shared)
}

// the recovery half stays, but at a hand-over
fn recovery_ok(first: &Hash, links: &[Link], i: usize, by_root: bool) -> bool {
    if links[i].hands_over {
        hand_over_ok(first, links, i, by_root)
    } else {
        same_hash(&links[i].recovery, &links[i - 1].recovery)
    }
}

fn links_ok(first: &Hash, root: &Hash, links: &[Link], i: usize) -> bool {
    if i >= links.len() {
        return true;
    }
    let prev = &links[i - 1];
    let next = &links[i];
    let by_root = same_hash(&next.signer, root);
    if !may_sign(root, &prev.devices, &next.signer)
        || !step_ok(
            prev.gen,
            &prev.devices,
            next.gen,
            &next.devices,
            by_root,
            next.sealed_prev,
        )
        || !link_seals_ok(next)
        || !recovery_ok(first, links, i, by_root)
        || !no_root_device(first, links, i + 1, &next.devices)
    {
        return false;
    }
    if next.hands_over {
        links_ok(first, &next.new_root, links, i + 1)
    } else {
        links_ok(first, root, links, i + 1)
    }
}

// the chain is the owner's: the first link signed by its first root, handing
// nothing over, every later one by someone the root in force and the link
// before allow, each step a valid one; seals only to a link's recovery half
// and devices, and no root ever listed as a device
pub fn chain_ok(first: &Hash, links: &[Link]) -> bool {
    if links.is_empty() {
        return false;
    }
    let l = &links[0];
    if !same_hash(&l.signer, first)
        || l.hands_over
        || !link_seals_ok(l)
        || !no_root_device(first, links, 1, &l.devices)
    {
        return false;
    }
    links_ok(first, first, links, 1)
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
// same chain with links added) always; another branch when it is longer, its
// first link off the held one is signed by the root in force there (the
// owner taking the account back with the recovery key), and it leaves the
// held chain after the last hand-over the box holds (`pinned` links up to and
// including it). The one exception to the pin is `race` (race_wins): the
// owner's witnessed hand-over displacing a rival hand-over of the same old
// root at the one fork where they part. So a device a held chain has
// revoked cannot come back by a branch of its own, a hand-over a box took is
// never undone but by that race, and nothing older replaces anything newer,
// in whatever order chains arrive.
pub fn may_replace(stored: u64, new: u64, common: u64, fork_by_root: bool, pinned: u64, race: bool) -> bool {
    if common >= stored {
        return new >= stored;
    }
    if race {
        return true;
    }
    fork_by_root && common >= pinned && common < new && new > stored
}
