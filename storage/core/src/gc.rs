use crate::order::{compare_hash, contains_hash, Hash};
use core::cmp::Ordering;

// Stored ids that neither a kept version references nor an upload in flight
// has pinned. All three lists sorted ascending without repeats.
pub fn deletable(stored: &[Hash], referenced: &[Hash], pinned: &[Hash]) -> Vec<Hash> {
    let mut out: Vec<Hash> = Vec::new();
    let mut i = 0;
    while i < stored.len() {
        if !contains_hash(referenced, &stored[i]) && !contains_hash(pinned, &stored[i]) {
            out.push(stored[i]);
        }
        i += 1;
    }
    out
}

// A bundle goes only when none of its chunks is still used; a bundle whose
// live part is small is worth rewriting so the rest can go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BundleFate {
    Keep,
    Repack,
    Delete,
}

// `chunks` and `sizes` describe one bundle; `live` is sorted
pub fn bundle_fate(chunks: &[Hash], sizes: &[u64], live: &[Hash]) -> BundleFate {
    let mut live_bytes: u128 = 0;
    let mut total: u128 = 0;
    let mut i = 0;
    while i < chunks.len() {
        let size = if i < sizes.len() { sizes[i] as u128 } else { 0 };
        total += size;
        if contains_hash(live, &chunks[i]) {
            live_bytes += size;
        }
        i += 1;
    }
    let mut any_live = false;
    let mut j = 0;
    while j < chunks.len() {
        if contains_hash(live, &chunks[j]) {
            any_live = true;
        }
        j += 1;
    }
    if !any_live {
        BundleFate::Delete
    } else if live_bytes * 2 < total {
        BundleFate::Repack
    } else {
        BundleFate::Keep
    }
}

// sorted union of referenced and pinned, the set nothing may delete
pub fn live_set(referenced: &[Hash], pinned: &[Hash]) -> Vec<Hash> {
    let mut out: Vec<Hash> = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while i < referenced.len() && j < pinned.len() {
        match compare_hash(&referenced[i], &pinned[j]) {
            Ordering::Less => {
                out.push(referenced[i]);
                i += 1;
            }
            Ordering::Greater => {
                out.push(pinned[j]);
                j += 1;
            }
            Ordering::Equal => {
                out.push(referenced[i]);
                i += 1;
                j += 1;
            }
        }
    }
    while i < referenced.len() {
        out.push(referenced[i]);
        i += 1;
    }
    while j < pinned.len() {
        out.push(pinned[j]);
        j += 1;
    }
    out
}
