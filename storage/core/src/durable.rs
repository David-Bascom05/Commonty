use crate::order::contains_u64;
use crate::ratio::valid_ratio;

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
