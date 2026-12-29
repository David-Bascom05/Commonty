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

/// The home's own networks, whatever addresses they use (a LAN on a public
/// range, an IPv6 prefix the ISP delegated): every destination the box
/// reaches without a gateway, read from `ip -j route` and `ip -j -6 route`.
/// Those are what a home network is, so a VM is refused them even when the
/// fixed lists above call them public. Returns (IPv4, IPv6) prefixes.
pub fn on_link(routes4: &str, routes6: &str) -> Result<(Vec<String>, Vec<String>), String> {
    fn read(json: &str, v6: bool) -> Result<Vec<String>, String> {
        let routes: Vec<serde_json::Value> = serde_json::from_str(json).map_err(|e| format!("ip -j route: {e}"))?;
        let mut out = Vec::new();
        for r in routes {
            let dst = r["dst"].as_str().unwrap_or("default");
            // the box's own addresses (the local table) are refused apart, by
            // `fib daddr type local`; unreachable and the like go nowhere
            let kind = r["type"].as_str().unwrap_or("unicast");
            if dst == "default" || r.get("gateway").is_some() || r.get("via").is_some() || kind != "unicast" || r["table"] == "local" {
                continue;
            }
            let (addr, len) = match dst.split_once('/') {
                Some((a, l)) => (a, l.parse::<u8>().map_err(|_| format!("an odd route: {dst}"))?),
                None => (dst, if v6 { 128 } else { 32 }),
            };
            let ip: IpAddr = addr.parse().map_err(|_| format!("an odd route: {dst}"))?;
            if ip.is_ipv6() != v6 || len > if v6 { 128 } else { 32 } {
                return Err(format!("an odd route: {dst}"));
            }
            let p = format!("{ip}/{len}");
            if !out.contains(&p) {
                out.push(p);
            }
        }
        Ok(out)
    }
    Ok((read(routes4, false)?, read(routes6, true)?))
}

/// The nft commands that set the home's networks in `table`'s sets: run at
/// start and whenever the box's routes change
pub fn lan_update(table: &str, lan4: &[String], lan6: &[String]) -> String {
    let mut s = format!("flush set inet {table} lan4\nflush set inet {table} lan6\n");
    if !lan4.is_empty() {
        s += &format!("add element inet {table} lan4 {{ {} }}\n", lan4.join(", "));
    }
    if !lan6.is_empty() {
        s += &format!("add element inet {table} lan6 {{ {} }}\n", lan6.join(", "));
    }
    s
}

/// The nftables table a box loads for its hosted VMs. A VM's network is
/// QEMU's user-mode stack, as CI's jobs (ci.md, Job isolation): every
/// connection it makes is a socket of its QEMU process, which runs as that
/// computer's own user, one of `uids` (first, last), so the rules match
/// those users' outgoing traffic. That includes the guest's way to the
/// host through the user-mode gateway (10.0.2.2 is the box's loopback, seen
/// here as a local address). Nothing is forwarded into a VM (no tap, no
/// bridge: nothing is routed through the box for a VM); a computer's SSH is
/// reached over its owner's private network, a NIC whose link the box's
/// network service holds, not an IP path through the box. Refused: the
/// box's own addresses, LAN and WAN (`fib daddr type local`); the home's
/// networks (`lan4`, `lan6`, from `on_link`); broadcast, multicast and
/// anycast; every range that is not public; port 25 and mining pools.
/// `mining4` and `mining6` are the sets the box keeps filled from the fleet's
/// mining-pool list.
pub fn nft(table: &str, uids: (u32, u32)) -> String {
    let ports: Vec<u16> = MAIL_PORTS.iter().chain(MINING_PORTS.iter()).copied().collect();
    rules(table, &format!("{}-{}", uids.0, uids.1), "", "  set mining4 { type ipv4_addr; flags interval; }\n  set mining6 { type ipv6_addr; flags interval; }\n", &["ip daddr @mining4", "ip6 daddr @mining6"], &ports)
}

/// The table for the program that is the way to the internet of the box
/// owner's own devices (docs/design/network-way-out.md), run as the user
/// `uid`: the same without mining pools, and names asked of the servers the
/// box itself asks (`names4`, `names6`), which mostly are the home's router.
pub fn nft_way_out(table: &str, uid: u32) -> String {
    let names = format!(
        "    meta skuid {uid} ip daddr @names4 meta l4proto {{ tcp, udp }} th dport 53 accept
    meta skuid {uid} ip6 daddr @names6 meta l4proto {{ tcp, udp }} th dport 53 accept\n"
    );
    rules(table, &uid.to_string(), &names, "  set names4 { type ipv4_addr; }\n  set names6 { type ipv6_addr; }\n", &[], &MAIL_PORTS)
}

/// The nft commands that set the name servers in the way out's table
pub fn names_update(table: &str, names: &[IpAddr]) -> String {
    let mut s = String::new();
    for (set, of) in [("names4", true), ("names6", false)] {
        s += &format!("flush set inet {table} {set}\n");
        for a in names.iter().filter(|a| a.is_ipv4() == of) {
            s += &format!("add element inet {table} {set} {{ {a} }}\n");
        }
    }
    s
}

/// An IPv6 network on the box's link, as wide as what a provider gives one
/// home: another of the home's networks lies beside it, behind the router
pub fn whole_home(net: &str) -> String {
    let Some((a, len)) = net.split_once('/') else { return net.into() };
    match (a.parse::<Ipv6Addr>(), len.parse::<u8>()) {
        (Ok(a), Ok(len)) if len > 56 && public_v6(a) => format!("{}/56", Ipv6Addr::from(u128::from(a) >> 72 << 72)),
        _ => net.into(),
    }
}

// `first` goes before every refusal; `more` are addresses refused besides
fn rules(table: &str, uid: &str, first: &str, sets: &str, more: &[&str], ports: &[u16]) -> String {
    let mut v4 = Vec::new();
    for (n, l) in V4_PRIVATE {
        v4.push(format!("{}.{}.{}.{}/{}", n[0], n[1], n[2], n[3], l));
    }
    let mut v6 = vec!["::/8".to_string(), "::ffff:0:0/96".to_string()];
    for (n, l) in V6_PRIVATE.iter().skip(1) {
        v6.push(format!("{}/{}", Ipv6Addr::new(n[0], n[1], 0, 0, 0, 0, 0, 0), l));
    }
    let ports: Vec<String> = ports.iter().map(|p| p.to_string()).collect();
    let more: String = more.iter().map(|m| format!("    meta skuid {uid} {m} reject with icmpx admin-prohibited\n")).collect();
    format!(
        "table inet {table} {{
{sets}  set lan4 {{ type ipv4_addr; flags interval; auto-merge; }}
  set lan6 {{ type ipv6_addr; flags interval; auto-merge; }}
  chain output {{
    type filter hook output priority filter - 1; policy accept;
{first}    meta skuid {uid} fib daddr type local reject with icmpx admin-prohibited
    meta skuid {uid} ip daddr @lan4 reject with icmpx admin-prohibited
    meta skuid {uid} ip6 daddr @lan6 reject with icmpx admin-prohibited
    meta skuid {uid} fib daddr type {{ broadcast, multicast, anycast }} reject with icmpx admin-prohibited
    meta skuid {uid} ip daddr {{ {v4} }} reject with icmpx admin-prohibited
    meta skuid {uid} ip6 daddr {{ {v6} }} reject with icmpx admin-prohibited
{more}    meta skuid {uid} tcp dport {{ {ports} }} reject with icmpx admin-prohibited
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
        let t = nft("commonty-compute", (62500, 63499));
        for (n, l) in V4_PRIVATE {
            assert!(t.contains(&format!("{}.{}.{}.{}/{}", n[0], n[1], n[2], n[3], l)));
        }
        for p in MAIL_PORTS.iter().chain(MINING_PORTS.iter()) {
            assert!(t.contains(&p.to_string()));
        }
        assert!(t.contains("fc00::/7") && t.contains("fe80::/10") && t.contains("::ffff:0:0/96"));
        assert!(t.contains("meta skuid 62500-63499 fib daddr type local reject"), "never the box itself, loopback included");
        assert_eq!(t.matches("meta skuid 62500-63499").count(), 10, "every rule is the computers' users'");
        assert!(t.contains("@lan4") && t.contains("@lan6"));
    }

    #[test]
    fn the_way_out_asks_names_and_reaches_no_other_port_of_the_home() {
        let t = nft_way_out("w", 990);
        let (names, first) = (t.find("@names6").unwrap(), t.find("reject").unwrap());
        assert!(names < first && t.matches("accept\n").count() == 2 && t.matches("th dport 53 accept").count() == 2);
        assert!(t.contains("tcp dport { 25 } reject") && !t.contains("mining") && !t.contains("3333"));
        assert_eq!(t.matches("meta skuid 990").count(), 10);
        let u = names_update("w", &[v("192.168.1.1"), v("fd00::1")]);
        assert_eq!(u, "flush set inet w names4\nadd element inet w names4 { 192.168.1.1 }\nflush set inet w names6\nadd element inet w names6 { fd00::1 }\n");
        for (net, whole) in [("2a02:1234:5678:9abc::/64", "2a02:1234:5678:9a00::/56"), ("2a02:1234::/32", "2a02:1234::/32"), ("fe80::/64", "fe80::/64"), ("fd00:1:2:3::/64", "fd00:1:2:3::/64")] {
            assert_eq!(whole_home(net), whole);
        }
    }

    #[test]
    fn the_homes_networks_are_whatever_is_on_link() {
        // a LAN on a public-looking range and a delegated global IPv6 prefix
        let r4 = r#"[{"dst":"default","gateway":"203.0.113.1","dev":"eth0"},
                    {"dst":"44.10.0.0/16","dev":"eth0","protocol":"kernel","scope":"link","prefsrc":"44.10.0.5"},
                    {"dst":"100.64.0.0/10","dev":"tailscale0"},
                    {"dst":"8.8.8.0/24","gateway":"44.10.0.1","dev":"eth0"},
                    {"type":"local","dst":"44.10.0.5","table":"local","dev":"eth0"},
                    {"type":"broadcast","dst":"44.10.0.255","table":"local","dev":"eth0"},
                    {"type":"unreachable","dst":"10.9.0.0/16"}]"#;
        let r6 = r#"[{"dst":"2a02:1234:5678::/64","dev":"eth0","protocol":"ra"},
                    {"dst":"fe80::/64","dev":"eth0"},
                    {"dst":"default","gateway":"fe80::1","dev":"eth0"},
                    {"type":"multicast","dst":"ff00::/8","table":"local","dev":"eth0"},
                    {"type":"local","dst":"2a02:1234:5678::5","table":"local","dev":"eth0"}]"#;
        let (l4, l6) = on_link(r4, r6).unwrap();
        assert_eq!(l4, ["44.10.0.0/16", "100.64.0.0/10"]);
        assert_eq!(l6, ["2a02:1234:5678::/64", "fe80::/64"]);
        let u = lan_update("t", &l4, &l6);
        assert!(u.contains("add element inet t lan4 { 44.10.0.0/16, 100.64.0.0/10 }"));
        assert!(u.starts_with("flush set inet t lan4"));
        assert!(on_link(r#"[{"dst":"x/8"}]"#, "[]").is_err());
        assert!(on_link(r#"[{"dst":"::/0"}]"#, "[]").is_err(), "a v6 route in the v4 table");
    }
}
