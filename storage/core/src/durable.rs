use crate::order::contains_u64;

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
    let mut seen: Vec<bool> = Vec::new();
    let mut i = 0;
    while i < n {
        seen.push(false);
        i += 1;
    }
    let mut count = 0;
    let mut j = 0;
    while j < holders.len() {
        let h = &holders[j];
        if h.piece < n && !contains_u64(failed, h.place) && !seen[h.piece as usize] {
            seen[h.piece as usize] = true;
            count += 1;
        }
        j += 1;
    }
    count
}

pub fn rebuildable(holders: &[Holder], k: u64, m: u64, failed: &[u64]) -> bool {
    surviving(holders, k + m, failed) >= k
}

// Pieces beyond the k needed: how many more can go before the stripe is lost.
// Negative spare (fewer than k) is reported as 0 with `rebuildable` false.
pub fn spare(holders: &[Holder], k: u64, m: u64, failed: &[u64]) -> u64 {
    let s = surviving(holders, k + m, failed);
    if s >= k {
        s - k
    } else {
        0
    }
}
