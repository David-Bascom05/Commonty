// A token bucket for repair traffic: `rate` bytes a second, up to `burst`
// saved up. Integer only; every sum saturates, so it is total for any input.

#[derive(Clone, Copy, Debug)]
pub struct Bucket {
    pub tokens: u64,
    pub last: u64,
}

fn add_capped(a: u64, b: u64, cap: u64) -> u64 {
    let s = match a.checked_add(b) {
        Some(x) => x,
        None => u64::MAX,
    };
    if s > cap {
        cap
    } else {
        s
    }
}

fn times(a: u64, b: u64) -> u64 {
    match a.checked_mul(b) {
        Some(x) => x,
        None => u64::MAX,
    }
}

// the bucket at time `now`: tokens for the seconds since `last`, at most `burst`
pub fn refill(b: Bucket, now: u64, rate: u64, burst: u64) -> Bucket {
    if now <= b.last {
        return Bucket {
            tokens: if b.tokens > burst { burst } else { b.tokens },
            last: b.last,
        };
    }
    Bucket {
        tokens: add_capped(b.tokens, times(now - b.last, rate), burst),
        last: now,
    }
}

// Takes `want` bytes if the bucket holds them; a rate of 0 means no limit.
// The budget is exact: over any stretch of time at most `burst` plus `rate`
// per second goes through, so a request larger than `burst` is refused and
// callers send big transfers in parts no larger than `burst`. Any request up
// to `burst` goes through once enough time has passed.
pub fn take(b: Bucket, now: u64, rate: u64, burst: u64, want: u64) -> (bool, Bucket) {
    if rate == 0 {
        return (true, b);
    }
    let r = refill(b, now, rate, burst);
    if r.tokens >= want {
        return (
            true,
            Bucket {
                tokens: r.tokens - want,
                last: r.last,
            },
        );
    }
    (false, r)
}
