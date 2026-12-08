// Where a hosted workload's VM may connect (docs/design/compute.md,
// Isolation and abuse): the open internet, minus the box's home network,
// the box itself, the fleet's private addresses, port 25 (465 and 587 stay
// open: sites send through mail services that way) and mining pools.
// The box's firewall is made from these lists (`nft`), so the rule and the
// firewall cannot drift apart. Modelled in proofs/model/Compute.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    // the box, its home network, the fleet's private network, or not a
    // public address at all
    NotPublic,
    // port 25: direct mail delivery from a home address is spam
    Mail,
    // a mining pool's address or port
    Mining,
}

// (network, prefix length): no public host lives here
pub const V4_PRIVATE: [([u8; 4], u8); 15] = [
    ([0, 0, 0, 0], 8),
    ([10, 0, 0, 0], 8),
    ([100, 64, 0, 0], 10), // carrier-grade NAT, and the fleet's tailnet
    ([127, 0, 0, 0], 8),
    ([169, 254, 0, 0], 16),
    ([172, 16, 0, 0], 12),
    ([192, 0, 0, 0], 24),
    ([192, 0, 2, 0], 24),
    ([192, 88, 99, 0], 24),
    ([192, 168, 0, 0], 16),
    ([198, 18, 0, 0], 15),
    ([198, 51, 100, 0], 24),
    ([203, 0, 113, 0], 24),
    ([224, 0, 0, 0], 4),
    ([240, 0, 0, 0], 4),
];

// (first 16-bit groups, prefix length)
pub const V6_PRIVATE: [([u16; 2], u8); 8] = [
    ([0x0000, 0x0000], 8),   // ::, ::1, v4-mapped and v4-compatible: checked as v4 below
    ([0x0100, 0x0000], 64),  // discard-only
    ([0x2001, 0x0db8], 32),  // documentation
    ([0x2001, 0x0000], 23),  // IETF protocol assignments (Teredo and the rest)
    ([0x2002, 0x0000], 16),  // 6to4: may carry a private v4 address
    ([0xfc00, 0x0000], 7),   // unique local
    ([0xfe80, 0x0000], 10),  // link local
    ([0xff00, 0x0000], 8),   // multicast
];

pub const MAIL_PORTS: [u16; 1] = [25];

// stratum's own ports, which little else uses (5555, 7777, 8888 and 9999 are
// pools' too, but also everyday services', so stay open); a pool elsewhere is
// caught by its address list or by detection
pub const MINING_PORTS: [u16; 9] = [3333, 3334, 3335, 3336, 4444, 14433, 14444, 45560, 45700];

fn in_v4(a: [u8; 4], net: [u8; 4], len: u8) -> bool {
    let a = u32::from_be_bytes(a);
    let n = u32::from_be_bytes(net);
    let mask = if len == 0 { 0 } else { u32::MAX << (32 - len as u32) };
    a & mask == n & mask
}

fn in_v6(a: Ipv6Addr, first: [u16; 2], len: u8) -> bool {
    let s = a.segments();
    let a = ((s[0] as u32) << 16) | s[1] as u32;
    let n = ((first[0] as u32) << 16) | first[1] as u32;
    let len = if len > 32 { 32 } else { len };
    let mask = if len == 0 { 0 } else { u32::MAX << (32 - len as u32) };
    a & mask == n & mask && (len < 32 || first != [0x0100, 0] || s[2] == 0 && s[3] == 0)
}

pub fn public_v4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    let mut i = 0;
    while i < V4_PRIVATE.len() {
        if in_v4(o, V4_PRIVATE[i].0, V4_PRIVATE[i].1) {
            return false;
        }
        i += 1;
    }
    true
}

pub fn public_v6(a: Ipv6Addr) -> bool {
    if let Some(v4) = a.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let mut i = 0;
    while i < V6_PRIVATE.len() {
        if in_v6(a, V6_PRIVATE[i].0, V6_PRIVATE[i].1) {
            return false;
        }
        i += 1;
    }
    true
}

pub fn public(a: IpAddr) -> bool {
    match a {
        IpAddr::V4(v) => public_v4(v),
        IpAddr::V6(v) => public_v6(v),
    }
}

/// May a hosted VM open a connection to `to`:`port`? `mining` says the
/// address is on the fleet's mining-pool list.
pub fn verdict(to: IpAddr, port: u16, mining: bool) -> Verdict {
    if !public(to) {
        return Verdict::NotPublic;
    }
    if MAIL_PORTS.contains(&port) {
        return Verdict::Mail;
    }
    if mining || MINING_PORTS.contains(&port) {
        return Verdict::Mining;
    }
    Verdict::Allowed
}

/// The nftables table a box loads for its hosted VMs. A VM's network is
/// QEMU's user-mode stack, as CI's jobs (ci.md, Job isolation): every
/// connection it makes is a socket of the compute service's own user,
/// `uid`, so the rules match that user's outgoing traffic. Nothing is
/// forwarded into a VM; the box reaches a computer's SSH over vsock.
/// `mining4` and `mining6` are the sets the box keeps filled from the fleet's
/// mining-pool list.
pub fn nft(table: &str, uid: u32) -> String {
    let mut v4 = Vec::new();
    for (n, l) in V4_PRIVATE {
        v4.push(format!("{}.{}.{}.{}/{}", n[0], n[1], n[2], n[3], l));
    }
    let mut v6 = vec!["::/8".to_string(), "::ffff:0:0/96".to_string()];
    for (n, l) in V6_PRIVATE.iter().skip(1) {
        v6.push(format!("{}/{}", Ipv6Addr::new(n[0], n[1], 0, 0, 0, 0, 0, 0), l));
    }
    let ports: Vec<String> = MAIL_PORTS.iter().chain(MINING_PORTS.iter()).map(|p| p.to_string()).collect();
    format!(
        "table inet {table} {{
  set mining4 {{ type ipv4_addr; flags interval; }}
  set mining6 {{ type ipv6_addr; flags interval; }}
  chain output {{
    type filter hook output priority filter - 1; policy accept;
    meta skuid {uid} fib daddr type local reject with icmpx admin-prohibited
    meta skuid {uid} ip daddr {{ {v4} }} reject with icmpx admin-prohibited
    meta skuid {uid} ip6 daddr {{ {v6} }} reject with icmpx admin-prohibited
    meta skuid {uid} ip daddr @mining4 reject with icmpx admin-prohibited
    meta skuid {uid} ip6 daddr @mining6 reject with icmpx admin-prohibited
    meta skuid {uid} tcp dport {{ {ports} }} reject with icmpx admin-prohibited
    meta skuid {uid} udp dport {{ {ports} }} reject with icmpx admin-prohibited
  }}
}}
",
        v4 = v4.join(", "),
        v6 = v6.join(", "),
        ports = ports.join(", "),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn the_home_the_box_and_the_fleet_are_never_reached() {
        for a in [
            "192.168.1.20", "10.10.10.1", "172.16.5.5", "172.31.255.255", "127.0.0.1", "169.254.169.254",
            "100.64.0.2", "100.127.255.255", "0.0.0.0", "224.0.0.1", "255.255.255.255", "::1", "::",
            "fe80::1", "fd7a:115c:a1e0::1", "fc00::1", "ff02::1", "::ffff:192.168.1.1", "2001:db8::1",
            "64:ff9b::0a00:0001", "2002:c0a8:0101::1",
        ] {
            assert_eq!(verdict(v(a), 443, false), Verdict::NotPublic, "{a}");
        }
    }

    #[test]
    fn the_internet_is_reached() {
        for a in ["1.1.1.1", "8.8.8.8", "172.32.0.1", "100.128.0.1", "2606:4700::1111", "2a00:1450::1", "::ffff:1.1.1.1"] {
            assert_eq!(verdict(v(a), 443, false), Verdict::Allowed, "{a}");
        }
    }

    #[test]
    fn mail_and_mining_are_refused() {
        assert_eq!(verdict(v("1.1.1.1"), 25, false), Verdict::Mail);
        assert_eq!(verdict(v("1.1.1.1"), 587, false), Verdict::Allowed, "submission to a mail service");
        assert_eq!(verdict(v("1.1.1.1"), 3333, false), Verdict::Mining);
        assert_eq!(verdict(v("1.1.1.1"), 443, true), Verdict::Mining);
    }

    #[test]
    fn the_firewall_names_every_range_and_port() {
        let t = nft("commonty-compute", 62402);
        for (n, l) in V4_PRIVATE {
            assert!(t.contains(&format!("{}.{}.{}.{}/{}", n[0], n[1], n[2], n[3], l)));
        }
        for p in MAIL_PORTS.iter().chain(MINING_PORTS.iter()) {
            assert!(t.contains(&p.to_string()));
        }
        assert!(t.contains("fc00::/7") && t.contains("fe80::/10") && t.contains("::ffff:0:0/96"));
        assert!(t.contains("meta skuid 62402 fib daddr type local reject"), "never the box itself");
        assert_eq!(t.matches("meta skuid 62402").count(), 7, "every rule is the service's user's");
    }
}
