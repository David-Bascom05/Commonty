// Sign-in attempts counted in memory (accounts.md, Passwords and PINs): per
// account name and per source address, before a guess is spent or anything
// is stored, so a flood costs no row writes (docs/internal/cloudflare-budget.md).
// The counts live in the users object and go when it is evicted: the guess
// lock (accounts-core guess.rs) is what holds for good.

use std::collections::HashMap;
use std::net::IpAddr;

fn hex(k: &[u8; 32]) -> String {
    k.iter().map(|b| format!("{b:02x}")).collect()
}

/// Password logins one account takes in a window
pub const ACCOUNT_TRIES: u32 = 10;
pub const ACCOUNT_WINDOW: u64 = 10 * 60;
/// Password logins one source takes in a window, whatever names it tries
pub const SOURCE_TRIES: u32 = 30;
pub const SOURCE_WINDOW: u64 = 60 * 60;
/// Sources counted at most. Past that the expired and those under their
/// limit go, oldest first; one at its limit in its window never does, and
/// with every count such a one, new sources share OVERFLOW_TRIES a window
pub const MOST_KEPT: usize = 10_000;
pub const OVERFLOW_TRIES: u32 = 30;
/// Guest sign-ups (a guest's claim of its name) one inviter's links take in
/// a window, and tries one source or one guest key makes: a pace against scripted squatting of
/// names, never a cap on how many guests a member has (games.md, Guests)
pub const INVITER_SIGNUPS: u32 = 10;
pub const SOURCE_SIGNUPS: u32 = 5;
pub const SIGNUP_WINDOW: u64 = 60 * 60;

#[derive(Default)]
pub struct Limits {
    // per account of the log: as many as there are accounts, never evicted
    accounts: HashMap<String, (u64, u32)>,
    sources: HashMap<String, (u64, u32)>,
    // what new sources share while every kept count is a live, limited one
    overflow: (u64, u32),
    // guest sign-ups per inviting member (as many as there are members) and
    // per source, the same way; the source's count goes with its window
    inviters: HashMap<[u8; 32], (u64, u32)>,
    signup_sources: HashMap<String, (u64, u32)>,
    signup_guests: HashMap<String, (u64, u32)>,
    signup_overflow: (u64, u32),
}

// one try in a fixed window that began at the first try
fn take(e: &mut (u64, u32), now: u64, window: u64, most: u32) -> bool {
    if now >= e.0.saturating_add(window) {
        *e = (now, 0);
    }
    if e.1 >= most {
        return false;
    }
    e.1 += 1;
    true
}

fn limited(e: &(u64, u32), now: u64, window: u64, most: u32) -> bool {
    now < e.0.saturating_add(window) && e.1 >= most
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
    /// Whether a password login for the account named `name` (one the log
    /// holds: the caller answers no such account before counting) from
    /// `source` goes ahead now. A refused try is not counted
    pub fn sign_in(&mut self, name: &str, source: Option<&str>, now: u64) -> bool {
        let name = name.trim().to_lowercase();
        if self.accounts.get(&name).is_some_and(|e| limited(e, now, ACCOUNT_WINDOW, ACCOUNT_TRIES)) {
            return false;
        }
        if let Some(src) = source {
            if !self.source_try(source_key(src), now) {
                return false;
            }
        }
        take(self.accounts.entry(name).or_insert((now, 0)), now, ACCOUNT_WINDOW, ACCOUNT_TRIES)
    }

    /// Whether a guest's sign-up through `inviter`'s link, by the guest key
    /// `guest`, from `source`, may go ahead now, `pending` more of the
    /// inviter's being in the same batch. Every try is counted against the
    /// source and the guest key, taken or not; the inviter's count only once
    /// it is taken (`guest_signed_up`), so nobody spends a member's
    /// sign-ups with claims that fail
    pub fn guest_sign_up(&mut self, inviter: &[u8; 32], guest: &[u8; 32], source: Option<&str>, pending: u32, now: u64) -> bool {
        let mut ok = true;
        if let Some(src) = source {
            ok &= Self::kept_try(&mut self.signup_sources, &mut self.signup_overflow, source_key(src), now);
        }
        ok &= Self::kept_try(&mut self.signup_guests, &mut self.signup_overflow, hex(guest), now);
        let used = self.inviters.get(inviter).filter(|e| now < e.0.saturating_add(SIGNUP_WINDOW)).map_or(0, |e| e.1);
        ok && used + pending < INVITER_SIGNUPS
    }

    /// A guest's sign-up through `inviter`'s link was taken
    pub fn guest_signed_up(&mut self, inviter: &[u8; 32], now: u64) {
        let e = self.inviters.entry(*inviter).or_insert((now, 0));
        if now >= e.0.saturating_add(SIGNUP_WINDOW) {
            *e = (now, 0);
        }
        e.1 += 1;
    }

    fn kept_try(map: &mut HashMap<String, (u64, u32)>, overflow: &mut (u64, u32), key: String, now: u64) -> bool {
        if let Some(e) = map.get_mut(&key) {
            return take(e, now, SIGNUP_WINDOW, SOURCE_SIGNUPS);
        }
        if map.len() >= MOST_KEPT {
            map.retain(|_, e| now < e.0.saturating_add(SIGNUP_WINDOW));
        }
        if map.len() >= MOST_KEPT {
            return take(overflow, now, SIGNUP_WINDOW, SOURCE_SIGNUPS);
        }
        take(map.entry(key).or_insert((now, 0)), now, SIGNUP_WINDOW, SOURCE_SIGNUPS)
    }

    fn source_try(&mut self, key: String, now: u64) -> bool {
        if let Some(e) = self.sources.get_mut(&key) {
            return take(e, now, SOURCE_WINDOW, SOURCE_TRIES);
        }
        if self.sources.len() >= MOST_KEPT {
            self.sources.retain(|_, e| limited(e, now, SOURCE_WINDOW, SOURCE_TRIES));
        }
        if self.sources.len() >= MOST_KEPT {
            // every kept count is a live, limited one: new sources share one
            return take(&mut self.overflow, now, SOURCE_WINDOW, OVERFLOW_TRIES);
        }
        take(self.sources.entry(key).or_insert((now, 0)), now, SOURCE_WINDOW, SOURCE_TRIES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_of_guest_sign_ups_is_paced_per_inviter_and_per_source() {
        let mut l = Limits::default();
        let (ann, bob) = ([1; 32], [2; 32]);
        let g = |i: u32| { let mut k = [7; 32]; k[..4].copy_from_slice(&i.to_le_bytes()); k };
        // one inviter's links, from many sources: counted once taken
        for i in 0..INVITER_SIGNUPS {
            assert!(l.guest_sign_up(&ann, &g(i), Some(&format!("10.1.0.{i}")), 0, 100));
            l.guest_signed_up(&ann, 100);
        }
        assert!(!l.guest_sign_up(&ann, &g(99), Some("10.1.9.9"), 0, 100));
        // a window on, again: a pace, not a cap
        assert!(l.guest_sign_up(&ann, &g(98), Some("10.1.9.8"), 0, 100 + SIGNUP_WINDOW));
        // one source, through many inviters' links
        for i in 0..SOURCE_SIGNUPS {
            assert!(l.guest_sign_up(&[10 + i as u8; 32], &g(200 + i), Some("2001:db8:5:6::1"), 0, 100));
        }
        assert!(!l.guest_sign_up(&bob, &g(300), Some("2001:db8:5:6:ffff::2"), 0, 100));
        // a batch's pending sign-ups count against the inviter
        assert!(!l.guest_sign_up(&bob, &g(301), Some("10.3.0.1"), INVITER_SIGNUPS, 100));
    }

    // claims that fail spend nothing of the inviter's: they are paced by
    // their source and their guest key instead
    #[test]
    fn junk_claims_do_not_spend_a_members_sign_ups() {
        let mut l = Limits::default();
        let ann = [1; 32];
        let junk = [9; 32];
        for i in 0..SOURCE_SIGNUPS {
            assert!(l.guest_sign_up(&ann, &junk, Some(&format!("10.4.0.{i}")), 0, 100));
        }
        assert!(!l.guest_sign_up(&ann, &junk, Some("10.4.1.1"), 0, 100), "one guest key's tries are paced");
        for i in 0..SOURCE_SIGNUPS {
            let mut k = [8; 32];
            k[0] = i as u8;
            l.guest_sign_up(&ann, &k, Some("10.5.0.1"), 0, 100);
        }
        assert!(!l.guest_sign_up(&ann, &[6; 32], Some("10.5.0.1"), 0, 100), "one source's tries are paced");
        // ann's own guests still sign up: none of those tries was hers
        for i in 0..INVITER_SIGNUPS {
            let mut k = [5; 32];
            k[0] = i as u8;
            assert!(l.guest_sign_up(&ann, &k, Some(&format!("10.6.0.{i}")), 0, 100));
            l.guest_signed_up(&ann, 100);
        }
    }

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
    fn memory_stays_bounded_and_floods_reset_nothing_limited() {
        let mut l = Limits::default();
        // the account guessed at its limit, from one source at its limit too
        for i in 0..ACCOUNT_TRIES {
            assert!(l.sign_in("ann", Some(&format!("198.51.100.{i}")), 0));
        }
        for i in 0..SOURCE_TRIES {
            l.sign_in(&format!("x{i}"), Some("203.0.113.9"), 0);
        }
        // ten times as many new sources as are kept
        let mut let_in = 0;
        for i in 0..(MOST_KEPT as u32 * 10) {
            let src = format!("10.{}.{}.{}", i >> 16, (i >> 8) & 255, i & 255);
            if l.sign_in(&format!("n{}", i % 50), Some(&src), 1) {
                let_in += 1;
            }
        }
        assert!(l.sources.len() <= MOST_KEPT && l.accounts.len() <= 1 + SOURCE_TRIES as usize + 50);
        assert!(!l.sign_in("ann", Some("192.0.2.77"), 2), "the flood reset nothing of ann's");
        assert!(!l.sign_in("y", Some("203.0.113.9"), 2), "nor the limited source's");
        // the names flooded hit their own limits: 50 names, ACCOUNT_TRIES each
        assert!(let_in <= 50 * ACCOUNT_TRIES as usize, "{let_in}");
    }

    #[test]
    fn full_of_limited_sources_new_ones_share_the_overflow() {
        let mut l = Limits::default();
        for i in 0..MOST_KEPT as u32 {
            let src = format!("10.{}.{}.{}", i >> 16, (i >> 8) & 255, i & 255);
            l.sources.insert(src, (0, SOURCE_TRIES));
        }
        let mut n = 0;
        for i in 0..(OVERFLOW_TRIES * 3) {
            if l.sign_in(&format!("u{i}"), Some(&format!("172.16.0.{}", i % 250)), 1) {
                n += 1;
            }
        }
        assert_eq!(n, OVERFLOW_TRIES);
        // past the window the limited ones go and new sources are counted again
        assert!(l.sign_in("late", Some("172.16.1.1"), 1 + SOURCE_WINDOW));
    }

    #[test]
    fn the_windows_are_ten_minutes_and_an_hour() {
        assert_eq!((ACCOUNT_WINDOW, SOURCE_WINDOW, SIGNUP_WINDOW), (600, 3600, 3600));
    }

    // a second source coming by takes nothing from the first one's count
    #[test]
    fn a_new_source_resets_no_other() {
        let mut l = Limits::default();
        for _ in 0..SOURCE_TRIES {
            assert!(l.source_try("a".into(), 5));
            l.source_try("b".into(), 5);
        }
        assert!(!l.source_try("a".into(), 5));
    }

    #[test]
    fn full_of_guest_keys_new_ones_share_a_count_until_the_old_expire() {
        let mut l = Limits::default();
        for i in 0..MOST_KEPT {
            l.signup_guests.insert(format!("{i}"), (0, 1));
        }
        let try_new = |l: &mut Limits, k: u32, at| Limits::kept_try(&mut l.signup_guests, &mut l.signup_overflow, format!("new{k}"), at);
        let mut n = 0;
        for k in 0..SOURCE_SIGNUPS * 3 {
            n += u32::from(try_new(&mut l, k, 1));
        }
        assert_eq!((n, l.signup_guests.len()), (SOURCE_SIGNUPS, MOST_KEPT));
        assert!(try_new(&mut l, 99, SIGNUP_WINDOW));
        assert_eq!(l.signup_guests.len(), 1);
    }
}
