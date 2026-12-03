// Padmé (Nikitin et al., PURBs, PETS 2019): a length rounded up so that only
// its top bits stay, leaking O(log log L) bits of L for at most 12% more.

// bits needed to write x: 0 for 0
pub fn bit_len(x: u64) -> u64 {
    let mut n = 0u64;
    let mut v = x;
    while v > 0 {
        v /= 2;
        n += 1;
    }
    n
}

// 2^n, for n below 64
pub fn pow2(n: u64) -> u64 {
    let mut p = 1u64;
    let mut i = 0u64;
    while i < n && i < 63 {
        p *= 2;
        i += 1;
    }
    p
}

// the Padmé length of `len`: the next multiple of 2^(E - S) at or above it,
// E = floor(log2 len), S = bits of E; lengths 0 and 1 stay
pub fn padme(len: u64) -> u64 {
    if len < 2 {
        return len;
    }
    let e = bit_len(len) - 1;
    let s = bit_len(e);
    let step = pow2(e - s);
    let r = len % step;
    if r == 0 {
        len
    } else {
        match len.checked_add(step - r) {
            Some(p) => p,
            None => len,
        }
    }
}
