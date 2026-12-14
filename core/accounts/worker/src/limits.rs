// Sign-in attempts counted in memory (accounts.md, Passwords and PINs): per
// account name and per source address, before a guess is spent or anything
// is stored, so a flood costs no row writes (docs/internal/cloudflare-budget.md).
// The counts live in the users object and go when it is evicted: the guess
// lock (accounts-core guess.rs) is what holds for good.

use std::collections::HashMap;
use std::net::IpAddr;

/// Password logins one account name takes in a window
pub const ACCOUNT_TRIES: u32 = 10;
pub const ACCOUNT_WINDOW: u64 = 10 * 60;
/// Password logins one source takes in a window, whatever names it tries
pub const SOURCE_TRIES: u32 = 30;
pub const SOURCE_WINDOW: u64 = 60 * 60;
/// Counts kept at most, each kind; past that the expired go, then all
pub const MOST_KEPT: usize = 10_000;

#[derive(Default)]
pub struct Limits {
    accounts: HashMap<String, (u64, u32)>,
    sources: HashMap<String, (u64, u32)>,
}

// one try in a fixed window that began at the first try
fn take(m: &mut HashMap<String, (u64, u32)>, key: String, now: u64, window: u64, most: u32) -> bool {
    if !m.contains_key(&key) && m.len() >= MOST_KEPT {
        m.retain(|_, (since, _)| now < since.saturating_add(window));
        if m.len() >= MOST_KEPT {
            m.clear();
        }
    }
    let e = m.entry(key).or_insert((now, 0));
    if now >= e.0.saturating_add(window) {
        *e = (now, 0);
    }
    if e.1 >= most {
        return false;
    }
    e.1 += 1;
    true
}

/// A source as counted: an IPv6 address by its /64, which one machine
/// usually has whole; anything unreadable as itself
pub fn source_key(source: &str) -> String {
    match source.trim().parse::<IpAddr>() {
        Ok(IpAddr::V6(a)) => {
            let s = a.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
        Ok(IpAddr::V4(a)) => a.to_string(),
        Err(_) => source.trim().to_string(),
    }
}

impl Limits {
    /// Whether a password login for `name` from `source` goes ahead now. A
    /// refused try is not counted
    pub fn sign_in(&mut self, name: &str, source: Option<&str>, now: u64) -> bool {
        let name = name.trim().to_lowercase();
        if let Some(src) = source {
            let key = source_key(src);
            if self.sources.get(&key).is_some_and(|(since, n)| now < since.saturating_add(SOURCE_WINDOW) && *n >= SOURCE_TRIES) {
                return false;
            }
            if !take(&mut self.accounts, name, now, ACCOUNT_WINDOW, ACCOUNT_TRIES) {
                return false;
            }
            return take(&mut self.sources, key, now, SOURCE_WINDOW, SOURCE_TRIES);
        }
        take(&mut self.accounts, name, now, ACCOUNT_WINDOW, ACCOUNT_TRIES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_takes_so_many_tries_a_window() {
        let mut l = Limits::default();
        for i in 0..ACCOUNT_TRIES {
            assert!(l.sign_in("ann", Some(&format!("10.0.0.{i}")), 100));
        }
        assert!(!l.sign_in("Ann", Some("10.0.1.1"), 100), "names count as the log keeps them");
        assert!(l.sign_in("bob", Some("10.0.1.1"), 100));
        assert!(l.sign_in("ann", None, 100 + ACCOUNT_WINDOW));
    }

    #[test]
    fn a_source_takes_so_many_tries_whatever_the_names() {
        let mut l = Limits::default();
        for i in 0..SOURCE_TRIES {
            assert!(l.sign_in(&format!("user{i}"), Some("2001:db8:1:2:aaaa::1"), 5));
        }
        // the same /64, another address
        assert!(!l.sign_in("other", Some("2001:db8:1:2:bbbb::9"), 5));
        // a refused try spent nothing of the account's
        for _ in 0..ACCOUNT_TRIES {
            assert!(l.sign_in("other", Some("192.0.2.1"), 5));
        }
        assert!(l.sign_in("other2", Some("2001:db8:1:3::1"), 5));
        assert!(l.sign_in("again", Some("2001:db8:1:2::1"), 5 + SOURCE_WINDOW));
    }

    #[test]
    fn memory_stays_bounded() {
        let mut l = Limits::default();
        for i in 0..(MOST_KEPT as u64 * 3) {
            l.sign_in(&format!("n{i}"), Some(&format!("src{i}")), i);
        }
        assert!(l.accounts.len() <= MOST_KEPT && l.sources.len() <= MOST_KEPT);
    }
}
