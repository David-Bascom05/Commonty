//! That something in Git or CI changed, for a program that waits instead of
//! asking again and again (git.md, Programs). A count only: what changed is
//! read as ever.

use std::sync::{Condvar, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static CHANGES: LazyLock<Changes> = LazyLock::new(Changes::new);

struct Changes {
    all: Count,
    /// Jobs queued here, for the app's sender (docs/design/ci.md)
    queued: Count,
}

struct Count {
    count: Mutex<u64>,
    woken: Condvar,
}

impl Changes {
    fn new() -> Changes {
        Changes { all: Count::new(), queued: Count::new() }
    }
}

impl Count {
    // begun from the clock: a count from before a restart is behind this one,
    // so its holder is told to look
    fn new() -> Count {
        let began = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        Count { count: Mutex::new(began << 16), woken: Condvar::new() }
    }

    fn tell(&self) {
        *self.count.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.woken.notify_all();
    }

    fn wait(&self, since: Option<u64>, most: Duration) -> u64 {
        let count = self.count.lock().unwrap_or_else(|e| e.into_inner());
        let Some(since) = since else { return *count };
        // any other count ends it, one from the future too: that is another run's
        *self.woken.wait_timeout_while(count, most, |n| *n == since).unwrap_or_else(|e| e.into_inner()).0
    }
}

/// Something changed: whoever waits is woken.
pub fn tell() {
    CHANGES.all.tell();
}

/// The count once it is past `since`, or as it stands after `most`. Without
/// `since`, the count now, at once.
pub fn wait(since: Option<u64>, most: Duration) -> u64 {
    CHANGES.all.wait(since, most)
}

/// Jobs were queued: the sender is woken.
pub fn tell_queued() {
    CHANGES.queued.tell();
}

/// `wait`, for jobs queued.
pub fn wait_queued(since: Option<u64>, most: Duration) -> u64 {
    CHANGES.queued.wait(since, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    // on a count of its own: the process's is told by other tests too
    #[test]
    fn a_wait_ends_at_a_change_or_at_its_time() {
        let changes = std::sync::Arc::new(Count::new());
        let at = changes.wait(None, Duration::from_secs(60));
        assert_eq!(changes.wait(Some(at), Duration::from_millis(20)), at);
        let waiter = changes.clone();
        let waiting = std::thread::spawn(move || waiter.wait(Some(at), Duration::from_secs(60)));
        std::thread::sleep(Duration::from_millis(20));
        changes.tell();
        assert_eq!(waiting.join().unwrap(), at + 1);
        // a change before the wait is not missed, nor is another run's count
        assert_eq!(changes.wait(Some(at), Duration::from_secs(60)), at + 1);
        assert_eq!(changes.wait(Some(at + 1000), Duration::from_secs(60)), at + 1);
    }
}
