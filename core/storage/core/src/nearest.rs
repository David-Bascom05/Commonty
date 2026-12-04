// Which k pieces of a stripe to read: the nearest first. `distance[i]` is how
// far the nearest holder of piece i is (lower is nearer; u64::MAX for a piece
// nobody holds). Ties go to the lower index, so data pieces, which need no
// decoding, win when they are as near as parity.

fn nearer(distance: &[u64], a: u64, b: u64) -> bool {
    let da = distance[a as usize];
    let db = distance[b as usize];
    if da != db {
        return da < db;
    }
    a < b
}

// every piece index, nearest first (insertion sort; a stripe is short)
pub fn by_distance(distance: &[u64]) -> Vec<u64> {
    let mut order: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < distance.len() {
        order.push(i as u64);
        i += 1;
    }
    let mut j = 1;
    while j < order.len() {
        let mut h = j;
        while h > 0 && nearer(distance, order[h], order[h - 1]) {
            order.swap(h - 1, h);
            h -= 1;
        }
        j += 1;
    }
    order
}

// the k nearest pieces anyone holds; fewer when fewer are held
pub fn nearest(distance: &[u64], k: u64) -> Vec<u64> {
    let order = by_distance(distance);
    let mut out: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < order.len() && (out.len() as u64) < k {
        if distance[order[i] as usize] != u64::MAX {
            out.push(order[i]);
        }
        i += 1;
    }
    out
}
