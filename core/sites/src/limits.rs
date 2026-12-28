//! What one visitor and one site may take of a box in a moment, so that
//! neither leaves nothing for the others (docs/design/sites.md, Serving).
//! Counted in memory only: who visits is written nowhere.

use std::collections::HashMap;
use std::hash::Hash;
use std::net::IpAddr;

/// Seconds counted together.
pub const WINDOW: u64 = 10;
/// A page of a hundred files opened five times over.
pub const VISITOR_REQUESTS: u32 = 500;
/// What one visitor is sent, about 100 Mbit/s all the time.
pub const VISITOR_BYTES: u64 = 128 << 20;
/// More than a home's line carries; a site past it is a flood.
pub const SITE_REQUESTS: u32 = 10_000;
pub const SITE_BYTES: u64 = 1 << 30;
/// Visitors counted at once, more than one flooded site can bring. Past it new ones share one count.
const VISITORS: usize = 16_384;

#[derive(Default)]
pub struct Counts {
    window: u64,
    visitors: HashMap<(String, IpAddr), (u32, u64)>,
    others: HashMap<String, (u32, u64)>,
    sites: HashMap<String, (u32, u64)>,
}

/// One home has a whole /64 of IPv6 addresses.
fn home(a: IpAddr) -> IpAddr {
    match a.to_canonical() {
        IpAddr::V6(v) => IpAddr::V6((u128::from(v) >> 64 << 64).into()),
        v4 => v4,
    }
}

fn add<K: Hash + Eq>(to: &mut HashMap<K, (u32, u64)>, k: K, bytes: u64, most: (u32, u64)) -> bool {
    let used = to.entry(k).or_default();
    // what is asked first is sent whatever its size
    if used.0 >= most.0 || used.1 >= most.1 {
        return false;
    }
    *used = (used.0 + 1, used.1.saturating_add(bytes));
    true
}

impl Counts {
    /// Counts an answer of `bytes` at `time`; false once the visitor or the
    /// site has had its share. A visitor past theirs uses none of the site's.
    pub fn take(&mut self, site: &str, visitor: IpAddr, bytes: u64, time: u64) -> bool {
        if self.window != time / WINDOW {
            *self = Counts { window: time / WINDOW, ..Counts::default() };
        }
        let site_most = (SITE_REQUESTS, SITE_BYTES);
        if self.sites.get(site).is_some_and(|s| s.0 >= site_most.0 || s.1 >= site_most.1) {
            return false;
        }
        let most = (VISITOR_REQUESTS, VISITOR_BYTES);
        let who = (site.to_string(), home(visitor));
        let one = if self.visitors.len() < VISITORS || self.visitors.contains_key(&who) {
            add(&mut self.visitors, who, bytes, most)
        } else {
            add(&mut self.others, site.into(), bytes, most)
        };
        one && add(&mut self.sites, site.into(), bytes, site_most)
    }

    /// Adds what was sent of an answer whose size nobody knew when it began.
    pub fn sent(&mut self, site: &str, visitor: IpAddr, bytes: u64) {
        let who = self.visitors.get_mut(&(site.to_string(), home(visitor)));
        for used in [who, self.sites.get_mut(site)].into_iter().flatten() {
            used.1 = used.1.saturating_add(bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn a_visitor_has_a_share_and_takes_nobody_elses() {
        let mut c = Counts::default();
        let n = (0..VISITOR_REQUESTS + 50).filter(|_| c.take("a", ip("2001:db8::1"), 1, 100)).count();
        assert_eq!(n, VISITOR_REQUESTS as usize);
        assert!(!c.take("a", ip("2001:db8::ffff"), 1, 101), "the same home");
        assert!(c.take("a", ip("2001:db8:0:1::1"), 1, 101) && c.take("b", ip("2001:db8::1"), 1, 101));
        assert!(c.take("a", ip("2001:db8::1"), 1, 110), "the next window");
        assert!(c.take("c", ip("192.0.2.1"), VISITOR_BYTES, 110) && !c.take("c", ip("::ffff:192.0.2.1"), 1, 110));
    }

    #[test]
    fn a_flooded_site_leaves_the_others_theirs_and_memory_is_bounded() {
        let mut c = Counts::default();
        for n in 0..SITE_REQUESTS + 10 {
            c.take("a", IpAddr::from(n.to_be_bytes()), 1, 0);
        }
        assert!(!c.take("a", ip("198.51.100.7"), 1, 0));
        assert!(c.take("b", ip("198.51.100.7"), 1, 0));
        assert!(c.visitors.len() <= SITE_REQUESTS as usize + 1 && c.others.is_empty());
    }
}
