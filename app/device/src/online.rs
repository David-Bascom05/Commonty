//! Whether the services this device talks to answer: the users Worker, the
//! storage Worker and the mail Worker. Asked while unlocked, every hour
//! and every 30 seconds while one does not answer, and soon after an unlock
//! the users service did not answer (account.rs, confirm_standing); any HTTP
//! answer counts. While the window is in front the device's own network is
//! looked at every `LOOK` (no request: only which route it would use), and
//! a change, or none at all, is asked about at once.
//! The page is told when that changes (`commonty-reach`, an event put on
//! the window, so it needs no permission to listen) and asks again with
//! `try_now`
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub const USERS: &str = "users";
pub const STORAGE: &str = "storage";
pub const MAIL: &str = "mail";

// each ask is a request to each service's Worker (docs/internal/cloudflare-budget.md)
const EVERY: u64 = 60 * 60;
const WHILE_DOWN: u64 = 30;
/// how often the window's thread looks at the network (`watch_online`)
pub const LOOK: Duration = Duration::from_secs(2);
// a send that failed asks again, but no sooner than this after the last ask
const AFTER_A_FAILURE: u64 = 60;

#[derive(Default)]
pub struct Online {
    down: Mutex<Vec<&'static str>>,
    // when last asked, seconds since 1970
    asked: Mutex<Option<u64>>,
    // the network at the last look (net::network_now); not looked yet: None
    network: Mutex<Option<Option<String>>>,
    // a sitting's look is running
    watching: AtomicBool,
}

/// Any HTTP answer from `base` within 5 seconds
pub fn answers(base: &str) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        .build()
        .into();
    agent.get(&format!("{}/", base.trim_end_matches('/'))).call().is_ok()
}

impl Online {
    pub fn down(&self) -> Vec<&'static str> {
        self.down.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn offline(&self) -> bool {
        !self.down().is_empty()
    }

    pub fn due(&self, now: u64) -> bool {
        let gap = if self.offline() { WHILE_DOWN } else { EVERY };
        // a clock set back since the last ask: that time says nothing
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).is_none_or(|t| now < t || now >= t.saturating_add(gap))
    }

    /// `network` as it is now: true when that is not what the last look saw
    pub fn network_changed(&self, network: Option<String>) -> bool {
        let mut seen = self.network.lock().unwrap_or_else(|e| e.into_inner());
        let changed = seen.as_ref().is_some_and(|s| *s != network);
        *seen = Some(network);
        changed
    }

    /// A call that went out was not answered: ask at the next look, unless
    /// asked in the last minute
    pub fn ask_soon(&self, now: u64) {
        let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        if asked.is_some_and(|t| now >= t.saturating_add(AFTER_A_FAILURE)) {
            *asked = None;
        }
    }

    // locked: nothing is known, and the next sitting asks afresh
    fn rest(&self) {
        self.clear();
        *self.asked.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.network.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Each service asked at once, `ask` saying whether one answers; true
    /// when what is down changed
    pub fn check(&self, services: &[(&'static str, String)], now: u64, ask: impl Fn(&str) -> bool + Sync) -> bool {
        let mut down: Vec<&'static str> = std::thread::scope(|s| {
            let tries: Vec<_> = services.iter().map(|(name, base)| (name, s.spawn(|| ask(base)))).collect();
            tries
                .into_iter()
                .filter_map(|(name, t)| (!t.join().unwrap_or(false)).then_some(*name))
                .collect()
        });
        down.sort_unstable();
        *self.asked.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
        let mut was = self.down.lock().unwrap_or_else(|e| e.into_inner());
        let changed = *was != down;
        *was = down;
        changed
    }

    /// Nothing known to be down (locked: nothing is asked)
    pub fn clear(&self) -> bool {
        let mut was = self.down.lock().unwrap_or_else(|e| e.into_inner());
        let changed = !was.is_empty();
        was.clear();
        changed
    }
}

impl crate::device::Device {
    /// One look, `network` being what it is now: the services asked when the
    /// network changed or their time came. Some(offline) when that changed
    pub fn watch_online(&self, network: Option<String>) -> Option<bool> {
        let changed = self.online.network_changed(network);
        (changed || self.online.due(crate::device::now())).then(|| self.check_online()).flatten()
    }

    /// The network looked at every `LOOK` while this sitting lasts and the
    /// window is in front, `tell` hearing of each change; one at a time
    pub fn look_at_network(&self, tell: impl Fn(bool) + Send + 'static) {
        if self.online.watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let began = self.behind("online", move |sitting| {
            let device = sitting.device();
            while sitting.now() {
                if device.in_front.load(Ordering::SeqCst) {
                    if let Some(offline) = device.watch_online(crate::net::network_now()) {
                        tell(offline);
                    }
                }
                std::thread::sleep(LOOK);
            }
            device.online.rest();
            device.online.watching.store(false, Ordering::SeqCst);
        });
        if !began {
            self.online.watching.store(false, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn down_while_one_does_not_answer_and_told_only_on_a_change() {
        let o = Online::default();
        let services = vec![(USERS, "u".to_string()), (STORAGE, "s".to_string()), (MAIL, "m".to_string())];
        assert!(o.due(0));
        assert!(!o.check(&services, 100, |_| true), "all up from the start is no change");
        assert!(!o.offline());
        assert!(!o.due(100 + EVERY - 1) && o.due(100 + EVERY));
        // the clock set back: asked at once
        assert!(o.due(99));
        assert!(o.check(&services, 200, |b| b != "m"));
        assert_eq!(o.down(), vec![MAIL]);
        // asked more often while down
        assert!(!o.due(200 + WHILE_DOWN - 1) && o.due(200 + WHILE_DOWN));
        assert!(!o.check(&services, 230, |b| b != "m"), "still down: no change");
        assert!(o.check(&services, 260, |b| b == "u"));
        assert_eq!(o.down(), vec![MAIL, STORAGE]);
        assert!(o.check(&services, 290, |_| true));
        assert!(!o.offline());
        assert!(!o.clear());
    }

    #[test]
    fn a_changed_network_and_a_failed_send_ask_again() {
        let o = Online::default();
        assert!(!o.network_changed(Some("home".into())), "the first look is not a change");
        assert!(!o.network_changed(Some("home".into())));
        assert!(o.network_changed(None), "the network lost");
        assert!(!o.network_changed(None));
        assert!(o.network_changed(Some("cafe".into())));
        o.check(&[], 100, |_| true);
        o.ask_soon(100 + AFTER_A_FAILURE - 1);
        assert!(!o.due(101), "asked just now: left alone");
        o.ask_soon(100 + AFTER_A_FAILURE);
        assert!(o.due(101));
    }

    #[test]
    fn a_service_that_is_not_there_does_not_answer() {
        // a port nothing listens on, on this machine
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        assert!(!answers(&format!("http://127.0.0.1:{port}")));
        // any HTTP answer counts, an error status too
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            s.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").unwrap();
        });
        assert!(answers(&format!("http://127.0.0.1:{port}")));
        t.join().unwrap();
    }
}
