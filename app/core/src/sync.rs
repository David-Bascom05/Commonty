//! Syncing while unlocked: how often, and how long a box that did not answer
//! is left alone, so a box that is away costs one short try, not one per call

/// seconds between syncs while unlocked and in front, at the least: an idle
/// device reads storage at most this often (2026-12-09: a 30-second loop of
/// one idle desktop made about 23,000 Cloudflare requests a day)
pub const SYNC_EVERY: u64 = 600;
/// and up to this much more, different each time, so devices do not sync
/// together
pub const SYNC_JITTER: u64 = 300;
/// a box that did not answer is not asked again for this long at first,
/// twice as long each time it stays away, up to the most
pub const AWAY_FIRST: u64 = 30;
pub const AWAY_MOST: u64 = 300;

/// A sync is due when the last is older than SYNC_EVERY and this time's
/// `jitter` (below SYNC_JITTER), or the network changed
pub fn sync_due(last: u64, now: u64, network_changed: bool, jitter: u64) -> bool {
    network_changed || now < last || now - last >= SYNC_EVERY + jitter % SYNC_JITTER
}

/// What the loop behind the window does on one of its turns: storage is
/// read only while the app is unlocked and in front, by a sync when one is
/// due; the repositories' pull requests are looked at with that sync, never
/// on their own
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    pub sync: bool,
}

pub fn turn(last: u64, now: u64, unlocked: bool, in_front: bool, network_changed: bool, jitter: u64) -> Turn {
    Turn { sync: unlocked && in_front && sync_due(last, now, network_changed, jitter) }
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
        assert!(!sync_due(1000, 1000 + SYNC_EVERY - 1, false, 0));
        assert!(sync_due(1000, 1000 + SYNC_EVERY, false, 0));
        assert!(!sync_due(1000, 1000 + SYNC_EVERY, false, 7));
        assert!(sync_due(1000, 1000 + SYNC_EVERY + 7, false, 7));
        assert!(sync_due(1000, 1001, true, 0));
        // a clock set back does not stop syncing until it catches up
        assert!(sync_due(5000, 10, false, 0));
    }

    // An idle unlocked app, its loop turning every 15 seconds for a day:
    // at most one storage request in any five minutes, none while the
    // window is behind others or the app locked
    #[test]
    fn an_idle_app_reads_storage_at_most_once_in_five_minutes() {
        let mut last = 0;
        let mut syncs = Vec::new();
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        for i in 0..(24 * 3600 / 15) {
            let now = 1_000_000 + i * 15;
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            if turn(last, now, true, true, false, seed).sync {
                syncs.push(now);
                last = now;
            }
        }
        assert!(syncs.windows(2).all(|w| w[1] - w[0] >= 300), "{syncs:?}");
        assert!(syncs.len() <= 24 * 3600 / SYNC_EVERY as usize + 1);
        assert!(!turn(0, 10_000_000, true, false, false, 0).sync, "behind other windows");
        assert!(!turn(0, 10_000_000, false, true, true, 0).sync, "locked");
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
