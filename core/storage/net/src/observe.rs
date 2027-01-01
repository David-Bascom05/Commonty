//! What this box sees of the fleet's other boxes, for homes
//! (docs/design/addresses.md, Homes): the address each box's connection came
//! from, kept in memory only and for a day, never written. Out of it come
//! signed statements with no address in them (commonty_storage::homes): that
//! a box was seen, that two came from one address, that one reached this
//! box from its own house network. They go into the reach book.
use crate::wire::Key;
use commonty_storage::homes::{Kind, Statement};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

// how long an address seen counts for pairing boxes
pub const SEEN_FOR: u64 = 24 * 60 * 60;
// boxes paired at one address, at most: a carrier's NAT can put many there
const MOST_AT_ONE: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum From {
    // the house part of a public address: an IPv4 address, an IPv6 /56
    House(String),
    // this box's own house network
    Inside,
}

fn from(ip: IpAddr) -> Option<From> {
    match ip {
        IpAddr::V4(v) if v.is_loopback() || v.is_unspecified() || v.is_multicast() || v.is_broadcast() => None,
        IpAddr::V4(v) if v.is_private() || v.is_link_local() => Some(From::Inside),
        IpAddr::V4(v) => Some(From::House(v.to_string())),
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() {
                return from(IpAddr::V4(m));
            }
            let g = v.segments();
            if v.is_loopback() || v.is_unspecified() || (g[0] & 0xff00) == 0xff00 {
                None
            } else if (g[0] & 0xfe00) == 0xfc00 || (g[0] & 0xffc0) == 0xfe80 {
                Some(From::Inside)
            } else {
                // the /56 a provider gives a house
                Some(From::House(format!("{:04x}:{:04x}:{:04x}:{:02x}", g[0], g[1], g[2], g[3] >> 8)))
            }
        }
    }
}

pub struct Observer {
    me: Key,
    seen: Mutex<HashMap<Key, (From, u64)>>,
    // something new to sign: a box not seen before, or seen from elsewhere
    news: AtomicBool,
}

impl Observer {
    pub fn new(me: Key) -> Observer {
        Observer { me, seen: Mutex::new(HashMap::new()), news: AtomicBool::new(false) }
    }

    // box `key` reached this box from `addr`, as the connection's path says
    pub fn note(&self, key: Key, addr: SocketAddr, t: u64) {
        if key == self.me {
            return;
        }
        if let Some(f) = from(addr.ip()) {
            let before = self.seen.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (f.clone(), t));
            if before.is_none_or(|(old, _)| old != f) {
                self.news.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Whether there is something new to sign since this was last asked
    pub fn news(&self) -> bool {
        self.news.swap(false, Ordering::SeqCst)
    }

    // what this box can say now, signed: each box seen, each pair at one
    // address, each box from its own house network. The addresses stay here.
    pub fn statements(&self, t: u64, sign: &dyn Fn(&[u8]) -> [u8; 64]) -> Vec<Statement> {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.retain(|_, (_, at)| t.saturating_sub(*at) < SEEN_FOR);
        let mut out = Vec::new();
        let mut at_house: HashMap<&str, Vec<Key>> = HashMap::new();
        for (k, (f, _)) in seen.iter() {
            out.push(Statement::signed(Kind::Saw, &self.me, *k, None, t, sign));
            match f {
                From::Inside => out.push(Statement::signed(Kind::With, &self.me, *k, None, t, sign)),
                From::House(h) => at_house.entry(h.as_str()).or_default().push(*k),
            }
        }
        for keys in at_house.values_mut() {
            keys.sort();
            keys.truncate(MOST_AT_ONE);
            for (i, a) in keys.iter().enumerate() {
                for b in &keys[i + 1..] {
                    out.push(Statement::signed(Kind::Same, &self.me, *a, Some(*b), t, sign));
                }
            }
        }
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use std::collections::BTreeSet;

    #[test]
    fn a_peer_newly_seen_is_news_once() {
        let o = Observer::new([0; 32]);
        assert!(!o.news(), "nothing seen at the start");
        o.note([1; 32], "81.2.69.142:7481".parse().unwrap(), 10);
        assert!(o.news());
        o.note([1; 32], "81.2.69.142:9000".parse().unwrap(), 11);
        assert!(!o.news(), "the same box from the same house");
        o.note([1; 32], "81.2.69.143:7481".parse().unwrap(), 12);
        assert!(o.news(), "it moved");
    }

    // three boxes reach box 9: 1 and 2 from one house (2 on another IPv6
    // address of the same /56), 3 from elsewhere, 4 on box 9's own network;
    // the statements carry no address, and give the homes every node computes
    #[test]
    fn what_a_box_sees_becomes_homes_without_an_address() {
        let k = |n: u8| SigningKey::from_bytes(&[n; 32]);
        let pk = |n: u8| k(n).verifying_key().to_bytes();
        let me = k(9);
        let o = Observer::new(pk(9));
        let t = 10_000_000;
        o.note(pk(1), "[2a02:1234:5678:9a00::1]:7481".parse().unwrap(), t);
        o.note(pk(2), "[2a02:1234:5678:9aff::2]:7481".parse().unwrap(), t);
        o.note(pk(3), "81.2.69.142:7481".parse().unwrap(), t);
        o.note(pk(4), "192.168.1.21:7481".parse().unwrap(), t);
        o.note(pk(9), "81.2.69.143:7481".parse().unwrap(), t);
        o.note(pk(5), "127.0.0.1:7481".parse().unwrap(), t);
        let s = o.statements(t, &|m| me.sign(m).to_bytes());
        let text = serde_json::to_string(&s.iter().map(Statement::to_json).collect::<Vec<_>>()).unwrap();
        for spelled in ["2a02", "81.2.69", "192.168", "9a00"] {
            assert!(!text.contains(spelled), "{spelled} in a statement");
        }
        let listed: BTreeSet<_> = [1, 2, 3, 4, 9].map(pk).into_iter().collect();
        let h = commonty_storage::homes::compute(&s, &listed, &listed, t);
        assert_eq!(h[&pk(1)], h[&pk(2)]);
        assert_ne!(h[&pk(1)], h[&pk(3)]);
        assert_eq!(h[&pk(4)], h[&pk(9)], "on this box's own network: its home");
        assert_ne!(h[&pk(3)], h[&pk(9)]);
        // a day later what was seen no longer pairs anyone
        assert!(o.statements(t + SEEN_FOR, &|m| me.sign(m).to_bytes()).is_empty());
    }
}
