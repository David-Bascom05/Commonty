use crate::order::contains_u64;
use crate::ratio::valid_ratio;
use crate::place::{find_place, Place};

// Piece `piece` of a stripe is stored at `place`; `gen` grows each time a
// piece is rebuilt, so the newest copy of a piece is the one with highest gen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Holder {
    pub piece: u64,
    pub place: u64,
    pub gen: u64,
}

// distinct pieces (index below n) with at least one holder outside `failed`
pub fn surviving(holders: &[Holder], n: u64, failed: &[u64]) -> u64 {
    let mut seen: Vec<u64> = Vec::new();
    let mut j = 0;
    while j < holders.len() {
        let h = &holders[j];
        if h.piece < n && !contains_u64(failed, h.place) && !contains_u64(&seen, h.piece) {
            seen.push(h.piece);
        }
        j += 1;
    }
    seen.len() as u64
}

// false for an invalid ratio: nothing can be rebuilt from it
pub fn rebuildable(holders: &[Holder], k: u64, m: u64, failed: &[u64]) -> bool {
    valid_ratio(k, m) && surviving(holders, k + m, failed) >= k
}

// Pieces beyond the k needed: how many more can go before the stripe is lost.
// Negative spare (fewer than k) is reported as 0 with `rebuildable` false.
pub fn spare(holders: &[Holder], k: u64, m: u64, failed: &[u64]) -> u64 {
    if !valid_ratio(k, m) {
        return 0;
    }
    let s = surviving(holders, k + m, failed);
    if s >= k {
        s - k
    } else {
        0
    }
}

fn unique_places(places: &[Place]) -> bool {
    let mut known: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < places.len() {
        if contains_u64(&known, places[i].id) {
            return false;
        }
        known.push(places[i].id);
        i += 1;
    }
    true
}

fn unavailable_places(holders: &[Holder], places: &[Place]) -> Vec<u64> {
    let mut unavailable: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < places.len() {
        if !places[i].up {
            unavailable.push(places[i].id);
        }
        i += 1;
    }
    i = 0;
    while i < holders.len() {
        if let None = find_place(places, holders[i].place) {
            unavailable.push(holders[i].place);
        }
        i += 1;
    }
    unavailable
}

fn failed_home(places: &[Place], unavailable: &[u64], home: u64) -> Vec<u64> {
    let mut failed: Vec<u64> = Vec::new();
    let mut j = 0;
    while j < unavailable.len() {
        failed.push(unavailable[j]);
        j += 1;
    }
    j = 0;
    while j < places.len() {
        if places[j].home == home {
            failed.push(places[j].id);
        }
        j += 1;
    }
    failed
}

// Whether the known, currently available holders suffice after losing any
// one complete home. Unlike spread(), this counts distinct piece numbers,
// permits redundant holders of a piece, and never invents a home for an
// unknown place. Down and unknown places are unavailable in every scenario.
// Ambiguous topology is rejected rather than trusting the first matching id.
//
// This is evidence about one stripe's placement only. The caller must supply
// authenticated home identities and verified holders. It does not establish
// that catalogs, keys or retained versions have the same protection.
pub fn survives_home_loss(holders: &[Holder], places: &[Place], k: u64, m: u64) -> bool {
    if !valid_ratio(k, m) || places.len() == 0 || !unique_places(places) {
        return false;
    }
    let unavailable = unavailable_places(holders, places);
    let mut i = 0;
    while i < places.len() {
        let failed = failed_home(places, &unavailable, places[i].home);
        if !rebuildable(holders, k, m, &failed) {
            return false;
        }
        i += 1;
    }
    true
}
