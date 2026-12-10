// Addresses on a private network (docs/design/compute.md, Networking): every
// network its own IPv6 ULA /48, and an IPv4 /16 of 100.64/10 where it does
// not clash on a node. A node's addresses come from the network and its name,
// so they stay put when a computer moves to another box.

use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NetId(pub [u8; 32]);

/// What a datagram names its network by: the id's first 8 bytes.
pub type Tag = [u8; 8];

impl NetId {
    /// `kind` is "member", "org" or "game"; `id` the account key or the server's thing
    pub fn of(kind: &str, id: &[u8]) -> NetId {
        let mut h = Sha256::new();
        h.update(b"commonty network v1\0");
        h.update(kind.as_bytes());
        h.update([0]);
        h.update(id);
        NetId(h.finalize().into())
    }

    pub fn tag(&self) -> Tag {
        let mut t = [0; 8];
        t.copy_from_slice(&self.0[..8]);
        t
    }

    /// fdXX:XXXX:XXXX::/48
    pub fn prefix6(&self) -> [u8; 6] {
        let mut p = [0xfd, 0, 0, 0, 0, 0];
        p[1..].copy_from_slice(&self.0[8..13]);
        p
    }

    /// 100.B.0.0/16, B in 64..=127
    pub fn block4(&self) -> u8 {
        64 + (self.0[13] & 63)
    }

    pub fn dns6(&self) -> Ipv6Addr {
        in_prefix(self, [0, 0, 0, 0, 0, 0, 0, 0x53])
    }

    pub fn dns4(&self) -> Ipv4Addr {
        Ipv4Addr::new(100, self.block4(), 0, 53)
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        match ip {
            IpAddr::V6(a) => a.octets()[..6] == self.prefix6(),
            IpAddr::V4(a) => a.octets()[..2] == [100, self.block4()],
        }
    }
}

fn in_prefix(net: &NetId, iid: [u8; 8]) -> Ipv6Addr {
    let mut o = [0u8; 16];
    o[..6].copy_from_slice(&net.prefix6());
    o[8..].copy_from_slice(&iid);
    Ipv6Addr::from(o)
}

fn node_hash(net: &NetId, name: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"commonty network node v1\0");
    h.update(net.0);
    h.update(name.as_bytes());
    h.finalize().into()
}

/// A node's IPv6 address: the network's /48, subnet 0, an interface id from its name.
pub fn node6(net: &NetId, name: &str) -> Ipv6Addr {
    let h = node_hash(net, name);
    let mut iid = [0u8; 8];
    iid.copy_from_slice(&h[..8]);
    // never one of the network's own (::53 and the low ones)
    iid[0] |= 0x02;
    in_prefix(net, iid)
}

/// The IPv4 address a node's name asks for: 100.B.x.y, never 100.B.0.x.
pub fn node4(net: &NetId, name: &str) -> Ipv4Addr {
    let h = node_hash(net, name);
    let hi = 1 + h[8] % 255;
    Ipv4Addr::new(100, net.block4(), hi, h[9])
}

/// A VM's MAC on the network: locally administered, unicast.
pub fn mac(net: &NetId, name: &str) -> [u8; 6] {
    let h = node_hash(net, name);
    [0x02, h[10], h[11], h[12], h[13], h[14]]
}

/// The router's own MAC on a VM's link: every address there answers to it.
pub const ROUTER_MAC: [u8; 6] = [0x02, 0x43, 0x4d, 0x4e, 0x54, 0x01];

/// A name as a DNS label: lowercase letters, digits and inner hyphens, at most 63.
pub fn label(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out.truncate(63);
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// A dotted name of labels, as a hosted thing's name may be (db.blog).
pub fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 200 && s.split('.').all(|l| !l.is_empty() && label(l) == l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_stay_in_their_network() {
        let a = NetId::of("member", &[1; 32]);
        let b = NetId::of("member", &[2; 32]);
        assert_ne!(a.prefix6(), b.prefix6());
        for name in ["mybox", "db.blog", "phone"] {
            assert!(a.contains(IpAddr::V6(node6(&a, name))));
            assert!(a.contains(IpAddr::V4(node4(&a, name))));
            assert!(!b.contains(IpAddr::V6(node6(&a, name))));
            assert_eq!(node4(&a, name).octets()[0], 100);
            assert_ne!(node4(&a, name).octets()[2], 0);
            assert_ne!(node6(&a, name), a.dns6());
        }
        assert!((64..128).contains(&a.block4()));
        assert_eq!(a.prefix6()[0], 0xfd);
    }

    #[test]
    fn labels() {
        assert_eq!(label("David's Phone"), "david-s-phone");
        assert_eq!(label("--x--"), "x");
        assert!(valid_name("db.blog"));
        assert!(!valid_name("Db.blog"));
        assert!(!valid_name("db..blog"));
        assert!(!valid_name(""));
    }
}
