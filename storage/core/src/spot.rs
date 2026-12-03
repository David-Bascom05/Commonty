// Spot checks: a box is asked to prove it holds randomly chosen pieces. A box
// holding `held` of its `total` pieces passes one check drawn uniformly with
// chance held/total; N independent checks, (held/total)^N. Chances here are
// fixed point with ONE meaning certainty, always rounded up, so they are upper
// bounds on how likely a cheating box is to get through.

pub const ONE: u64 = 1 << 32;

fn ceil_div(a: u128, b: u128) -> u128 {
    a / b + if a % b == 0 { 0 } else { 1 }
}

// an upper bound on the chance of passing `checks` checks, out of ONE
pub fn pass_chance(held: u64, total: u64, checks: u64) -> u64 {
    if total == 0 || held >= total {
        return ONE;
    }
    let mut p: u128 = ONE as u128;
    let mut i = 0;
    while i < checks && p > 0 {
        p = ceil_div(p * held as u128, total as u128);
        i += 1;
    }
    p as u64
}

// Fewest checks so a box missing any of its pieces passes with chance at most
// `target` (out of ONE). The worst cheat is missing just one piece. None when
// the bound cannot be reached within `limit` checks.
pub fn checks_needed(total: u64, target: u64, limit: u64) -> Option<u64> {
    if total == 0 {
        return Some(0);
    }
    let held = total - 1;
    let mut p: u128 = ONE as u128;
    let mut n = 0;
    while n <= limit {
        if p <= target as u128 {
            return Some(n);
        }
        p = ceil_div(p * held as u128, total as u128);
        n += 1;
    }
    None
}

// Without replacement the chance is lower still: the product of
// (held - i) / (total - i) for each check. Exact, as a fraction num/den,
// for small counts the Worker uses.
pub fn pass_chance_distinct(held: u64, total: u64, checks: u64) -> (u128, u128) {
    let mut num: u128 = 1;
    let mut den: u128 = 1;
    let mut i: u64 = 0;
    while i < checks {
        if i >= total {
            return (0, 1);
        }
        if held <= i {
            return (0, 1);
        }
        num *= (held - i) as u128;
        den *= (total - i) as u128;
        let g = gcd(num, den);
        num /= g;
        den /= g;
        i += 1;
    }
    (num, den)
}

pub fn gcd(a: u128, b: u128) -> u128 {
    let mut x = a;
    let mut y = b;
    while y != 0 {
        let t = x % y;
        x = y;
        y = t;
    }
    if x == 0 {
        1
    } else {
        x
    }
}
