// Storage limits (docs/design/accounts.md, Storage limits). Usage counts every
// piece stored, spares included: a file of `len` bytes at k+m costs its k data
// pieces plus m spares. A limit is never below what the account's own boxes
// give. All arithmetic is checked; `None` means the numbers do not fit.

pub fn ceil_div(a: u64, b: u64) -> Option<u64> {
    if b == 0 {
        return None;
    }
    let q = a / b;
    if a % b == 0 {
        Some(q)
    } else {
        Some(q + 1)
    }
}

// what storing `len` bytes at k+m uses: k+m pieces of ceil(len / k) bytes
pub fn stored(len: u64, k: u64, m: u64) -> Option<u64> {
    let n = match k.checked_add(m) {
        Some(n) => n,
        None => return None,
    };
    let piece = match ceil_div(len, k) {
        Some(p) => p,
        None => return None,
    };
    piece.checked_mul(n)
}

// the account's limit: what it was granted, and never below what its boxes give
pub fn limit(granted: u64, contributed: u64) -> u64 {
    if granted > contributed {
        granted
    } else {
        contributed
    }
}

// the most file bytes that fit in `limit` at k+m: what the account page shows
// beside the limit (4 TB at 2+1 keeps about 2.7 TB of files)
pub fn capacity(limit: u64, k: u64, m: u64) -> Option<u64> {
    let n = match k.checked_add(m) {
        Some(n) => n,
        None => return None,
    };
    if k == 0 {
        return None;
    }
    (limit / n).checked_mul(k)
}

// usage after storing `add` more, if it stays within the limit
pub fn charge(used: u64, limit: u64, add: u64) -> Option<u64> {
    match used.checked_add(add) {
        Some(t) => {
            if t <= limit {
                Some(t)
            } else {
                None
            }
        }
        None => None,
    }
}

// usage after freeing `freed`
pub fn release(used: u64, freed: u64) -> u64 {
    if freed > used {
        0
    } else {
        used - freed
    }
}

fn all_fit(used: &[u64], limits: &[u64], share: u64) -> bool {
    let mut i = 0;
    while i < used.len() {
        if i >= limits.len() {
            return false;
        }
        match charge(used[i], limits[i], share) {
            Some(_) => {}
            None => return false,
        }
        i += 1;
    }
    true
}

fn add_each(used: &[u64], share: u64) -> Vec<u64> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < used.len() {
        v.push(match used[i].checked_add(share) {
            Some(t) => t,
            None => u64::MAX,
        });
        i += 1;
    }
    v
}

// A shared organisation stores `add` more: each member who counts (guests do
// not) takes an equal share, rounded up. If any one of them is full, nothing
// is stored and nothing is charged.
pub fn charge_shared(used: &[u64], limits: &[u64], add: u64) -> Option<Vec<u64>> {
    if used.len() != limits.len() {
        return None;
    }
    let share = match ceil_div(add, used.len() as u64) {
        Some(s) => s,
        None => return None,
    };
    if !all_fit(used, limits, share) {
        return None;
    }
    Some(add_each(used, share))
}
