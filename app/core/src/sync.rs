//! Syncing while unlocked: how often, and how long a box that did not answer
//! is left alone, so a box that is away costs one short try, not one per call

/// seconds between syncs while unlocked
pub const SYNC_EVERY: u64 = 300;
/// a box that did not answer is not asked again for this long at first,
/// twice as long each time it stays away, up to the most
pub const AWAY_FIRST: u64 = 30;
pub const AWAY_MOST: u64 = 300;

/// A sync is due when the last is old enough, or the network changed
pub fn sync_due(last: u64, now: u64, network_changed: bool) -> bool {
    network_changed || now < last || now - last >= SYNC_EVERY
}

/// How long to leave a box alone after it did not answer, given the last wait
pub fn next_wait(last: u64) -> u64 {
    if last == 0 {
        AWAY_FIRST
    } else {
        last.saturating_mul(2).clamp(AWAY_FIRST, AWAY_MOST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_every_few_minutes_and_at_once_on_a_new_network() {
        assert!(!sync_due(1000, 1000 + SYNC_EVERY - 1, false));
        assert!(sync_due(1000, 1000 + SYNC_EVERY, false));
        assert!(sync_due(1000, 1001, true));
        // a clock set back does not stop syncing until it catches up
        assert!(sync_due(5000, 10, false));
    }

    #[test]
    fn waits_grow_and_stop_growing() {
        let mut w = 0;
        let mut seen = vec![];
        for _ in 0..8 {
            w = next_wait(w);
            seen.push(w);
        }
        assert_eq!(seen, vec![30, 60, 120, 240, 300, 300, 300, 300]);
        for last in [0, 1, 29, 31, 299, 300, u64::MAX] {
            let n = next_wait(last);
            assert!((AWAY_FIRST..=AWAY_MOST).contains(&n));
        }
    }
}
