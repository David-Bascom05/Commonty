// Pipeline check for Charon + Aeneas: a loop over a Vec<u64>, a count, a struct, an enum.

pub fn sum(xs: &Vec<u64>) -> u64 {
    let mut total: u64 = 0;
    let mut i: usize = 0;
    while i < xs.len() {
        total = total.saturating_add(xs[i]);
        i += 1;
    }
    total
}

pub fn count_at_least(xs: &[u64], k: u64) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < xs.len() {
        if xs[i] >= k {
            n += 1;
        }
        i += 1;
    }
    n
}

pub struct Piece {
    pub disk: u32,
    pub alive: bool,
}

pub enum Health {
    Safe,
    Degraded(u32),
    Lost,
}

pub fn alive_count(ps: &Vec<Piece>) -> u32 {
    let mut n: u32 = 0;
    let mut i = 0;
    while i < ps.len() {
        if ps[i].alive {
            n = n.saturating_add(1);
        }
        i += 1;
    }
    n
}

pub fn health(ps: &Vec<Piece>, k: u32) -> Health {
    let n = alive_count(ps);
    if n < k {
        Health::Lost
    } else if n == k {
        Health::Degraded(0)
    } else {
        Health::Degraded(n - k)
    }
}

pub fn push_unique(v: &mut Vec<u32>, x: u32) {
    let mut i = 0;
    while i < v.len() {
        if v[i] == x {
            return;
        }
        i += 1;
    }
    v.push(x);
}
