// How long a box leaves a Worker alone after it failed to answer (a 5xx, a
// 429, no answer, or an answer that does not check out): BASE after the first
// failure, doubling to CAP, each wait stretched by up to half again at random
// so the boxes do not ask together, and never shorter than the Retry-After
// the Worker gave (within CAP). A good answer starts again from nothing.
// Times are seconds (wire::now), so a test can give its own clock.

use std::sync::Mutex;
use std::time::Duration;

pub const BASE: u64 = 30;
pub const CAP: u64 = 30 * 60;

#[derive(Default)]
struct State {
    fails: u32,
    until: u64,
}

#[derive(Default)]
pub struct Backoff {
    st: Mutex<State>,
}

impl Backoff {
    pub fn new() -> Backoff {
        Backoff::default()
    }

    pub const fn new_const() -> Backoff {
        Backoff { st: Mutex::new(State { fails: 0, until: 0 }) }
    }

    // seconds still to wait at `now`, if any
    pub fn waiting(&self, now: u64) -> Option<u64> {
        let st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        (now < st.until).then(|| st.until - now)
    }

    pub fn ok(&self) {
        *self.st.lock().unwrap_or_else(|e| e.into_inner()) = State::default();
    }

    // a failure at `now`: the seconds until the next try
    pub fn failed(&self, now: u64, retry_after: Option<u64>) -> u64 {
        Self::fail(&mut self.st.lock().unwrap_or_else(|e| e.into_inner()), now, retry_after)
    }

    // the same for requests that failed together: one failure, None for the
    // rest of them
    pub fn failed_together(&self, now: u64) -> Option<u64> {
        let mut st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        (now >= st.until).then(|| Self::fail(&mut st, now, None))
    }

    fn fail(st: &mut State, now: u64, retry_after: Option<u64>) -> u64 {
        st.fails = st.fails.saturating_add(1);
        let doubled = BASE.saturating_mul(1u64 << (st.fails - 1).min(20)).min(CAP);
        let mut r = [0u8; 8];
        let _ = getrandom::getrandom(&mut r);
        let stretch = u64::from_le_bytes(r) % (doubled / 2 + 1);
        let wait = (doubled + stretch).min(CAP).max(retry_after.unwrap_or(0).min(CAP));
        st.until = now.saturating_add(wait);
        wait
    }

    pub fn sleep_for(&self, now: u64) -> Duration {
        Duration::from_secs(self.waiting(now).unwrap_or(0))
    }
}

// a Retry-After in seconds (the HTTP date form is not used by Cloudflare)
pub fn retry_after<B>(r: &ureq::http::Response<B>) -> Option<u64> {
    r.headers().get("retry-after")?.to_str().ok()?.trim().parse().ok()
}

// what earns a wait: a server failure, too many requests
pub fn backs_off(status: u16) -> bool {
    status == 429 || status >= 500
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_double_to_the_cap_and_a_good_answer_resets() {
        let b = Backoff::new();
        let mut last = 0;
        for _ in 0..12 {
            let w = b.failed(1000, None);
            assert!(w >= last.min(CAP) && w <= CAP, "{w}");
            last = w;
        }
        assert_eq!(last, CAP);
        assert!(b.waiting(1000).is_some());
        b.ok();
        assert!(b.waiting(1000).is_none());
        let w = b.failed(0, Some(600));
        assert!(w >= 600, "Retry-After honoured: {w}");
        assert!(b.failed(0, Some(1 << 30)) <= CAP);
    }
}
