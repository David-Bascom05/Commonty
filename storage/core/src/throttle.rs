// A token bucket for repair traffic: `rate` bytes a second, up to `burst`
// saved up. Integer only; every sum saturates, so it is total for any input.

#[derive(Clone, Copy, Debug)]
pub struct Bucket {
    pub tokens: u64,
    pub last: u64,
}

fn add_capped(a: u64, b: u64, cap: u64) -> u64 {
    let s = a.saturating_add(b);
    if s > cap {
        cap
    } else {
        s
    }
}

fn times(a: u64, b: u64) -> u64 {
    a.saturating_mul(b)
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

// Takes `want` bytes if the bucket holds them. A rate of 0 means no limit. A
// request larger than the burst is let through when the bucket is full, so a
// big piece is slowed, never stuck.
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
    if want > burst && r.tokens == burst {
        return (
            true,
            Bucket {
                tokens: 0,
                last: r.last,
            },
        );
    }
    (false, r)
}
