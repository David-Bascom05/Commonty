//! One limit on how long a person waits for an answer (accounts.md, Signing
//! in: No answer). Set on the thread that signs in, it bounds the waiting
//! for every call that thread makes: each at most `each`, all of them
//! together at most `total`. Time the device spends working (stretching a
//! password) does not count. Threads with no budget set wait as long as the
//! call itself does.

use std::cell::Cell;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
struct Budget {
    left: Duration,
    each: Duration,
}

thread_local!(static BUDGET: Cell<Option<Budget>> = const { Cell::new(None) });

// puts back what was set before, also past a panic
struct Before(Option<Budget>);
impl Drop for Before {
    fn drop(&mut self) {
        BUDGET.set(self.0);
    }
}

/// `f`, with its calls' waiting bounded
pub fn within<T>(total: Duration, each: Duration, f: impl FnOnce() -> T) -> T {
    let _before = Before(BUDGET.replace(Some(Budget { left: total, each })));
    f()
}

/// Whether this thread's waiting is bounded
pub fn bounded() -> bool {
    BUDGET.get().is_some()
}

/// `job`'s answer, or None once this thread has waited long enough. A job
/// given up on goes on by itself and its answer is dropped, as a request
/// that timed out may still arrive
pub fn wait<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let Some(b) = BUDGET.get() else {
        return Some(job());
    };
    let limit = b.left.min(b.each);
    if limit.is_zero() {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    let asked = Instant::now();
    std::thread::Builder::new().name("bounded-call".into()).spawn(move || tx.send(job())).ok()?;
    let answer = rx.recv_timeout(limit).ok();
    let waited = if answer.is_some() { asked.elapsed() } else { limit };
    BUDGET.set(Some(Budget { left: b.left.saturating_sub(waited), ..b }));
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn every_call_together_waits_no_longer_than_the_total() {
        let hang = || std::thread::sleep(Duration::from_secs(5));
        let began = Instant::now();
        within(300 * MS, 200 * MS, || {
            assert!(wait(hang).is_none());
            // what is left of the total, then nothing at all
            assert!(wait(hang).is_none());
            assert!(wait(|| 1).is_none());
        });
        assert!(began.elapsed() < Duration::from_secs(2));
        // past it, as before
        assert_eq!(wait(|| 1), Some(1));
        assert!(!bounded());
    }
}
