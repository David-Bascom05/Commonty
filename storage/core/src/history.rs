pub const DAY: u64 = 86_400;
pub const MONTH: u64 = 30 * DAY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Forever,
    // every version for `all_for` seconds, one a day until `daily_for`, then one a month
    Thin { all_for: u64, daily_for: u64 },
    // every version for `secs` seconds, then only the newest
    KeepFor { secs: u64 },
}

pub const DEFAULT_THIN: Policy = Policy::Thin {
    all_for: 30 * DAY,
    daily_for: 365 * DAY,
};

fn age(now: u64, t: u64) -> u64 {
    if now > t {
        now - t
    } else {
        0
    }
}

// the newest by time, ties to the later position
fn newest(times: &[u64]) -> Option<usize> {
    let mut best: Option<usize> = None;
    let mut i = 0;
    while i < times.len() {
        best = match best {
            None => Some(i),
            Some(b) => {
                if times[i] >= times[b] {
                    Some(i)
                } else {
                    Some(b)
                }
            }
        };
        i += 1;
    }
    best
}

// 0: inside the window, 1: daily, 2: monthly
fn tier(a: u64, all_for: u64, daily_for: u64) -> u8 {
    if a < all_for {
        0
    } else if a < daily_for {
        1
    } else {
        2
    }
}

fn bucket(t: u64, tier: u8) -> u64 {
    if tier == 1 {
        t / DAY
    } else {
        t / MONTH
    }
}

// is version i the newest in its day or month among versions of its tier
fn newest_in_bucket(times: &[u64], now: u64, i: usize, all_for: u64, daily_for: u64) -> bool {
    let ti = tier(age(now, times[i]), all_for, daily_for);
    let bi = bucket(times[i], ti);
    let mut j = 0;
    while j < times.len() {
        if j != i {
            let tj = tier(age(now, times[j]), all_for, daily_for);
            if tj == ti && bucket(times[j], tj) == bi {
                let later = times[j] > times[i] || (times[j] == times[i] && j > i);
                if later {
                    return false;
                }
            }
        }
        j += 1;
    }
    true
}

// Which versions of one file to keep. `must_keep` marks versions that stay
// whatever the policy says (current heads, uploads still in flight).
pub fn thin(times: &[u64], must_keep: &[bool], now: u64, policy: &Policy) -> Vec<bool> {
    let top = newest(times);
    let mut keep: Vec<bool> = Vec::new();
    let mut i = 0;
    while i < times.len() {
        let is_top = match top {
            Some(t) => t == i,
            None => false,
        };
        let forced = (i < must_keep.len() && must_keep[i]) || is_top;
        let a = age(now, times[i]);
        let k = match *policy {
            Policy::Forever => true,
            Policy::KeepFor { secs } => forced || a < secs,
            Policy::Thin { all_for, daily_for } => {
                forced || a < all_for || newest_in_bucket(times, now, i, all_for, daily_for)
            }
        };
        keep.push(k);
        i += 1;
    }
    keep
}
