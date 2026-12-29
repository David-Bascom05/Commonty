// What the router reads of an IP packet (its addresses), and the UDP packets
// it makes itself (DNS answers).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The largest packet a network interface takes: IPv6's minimum, so nothing
/// is ever fragmented on the way.
pub const MTU: usize = 1280;

pub fn addrs(p: &[u8]) -> Option<(IpAddr, IpAddr)> {
    match p.first()? >> 4 {
        4 if p.len() >= 20 => {
            let s: [u8; 4] = p[12..16].try_into().ok()?;
            let d: [u8; 4] = p[16..20].try_into().ok()?;
            Some((Ipv4Addr::from(s).into(), Ipv4Addr::from(d).into()))
        }
        6 if p.len() >= 40 => {
            let s: [u8; 16] = p[8..24].try_into().ok()?;
            let d: [u8; 16] = p[24..40].try_into().ok()?;
            Some((Ipv6Addr::from(s).into(), Ipv6Addr::from(d).into()))
        }
        _ => None,
    }
}

/// Where a TCP or UDP packet goes, for a rule on ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Tcp { from: u16, to: u16 },
    Udp { from: u16, to: u16 },
    /// a fragment after the first: nothing without that one, which holds the
    /// ports
    Later,
}

/// None for every other packet: another protocol, IPv4 options, IPv6
/// extension headers but one fragment header, a first part without its ports
pub fn flow(p: &[u8]) -> Option<Flow> {
    let be = |at: usize| Some(u16::from_be_bytes([*p.get(at)?, *p.get(at + 1)?]));
    let (proto, at, offset) = match p.first()? {
        0x45 => (*p.get(9)?, 20, be(6)? & 0x1fff),
        b if b >> 4 == 6 => match *p.get(6)? {
            44 => (*p.get(40)?, 48, be(42)? >> 3),
            n => (n, 40, 0),
        },
        _ => return None,
    };
    if proto != 6 && proto != 17 {
        return None;
    }
    if offset != 0 {
        return Some(Flow::Later);
    }
    let (from, to) = (be(at)?, be(at + 2)?);
    Some(if proto == 6 { Flow::Tcp { from, to } } else { Flow::Udp { from, to } })
}

/// A UDP packet's ports and payload, if `p` is one (no IPv6 extension headers).
pub fn udp(p: &[u8]) -> Option<(u16, u16, &[u8])> {
    let (proto, off) = match p.first()? >> 4 {
        4 => (p.get(9).copied()?, ((p[0] & 15) as usize) * 4),
        6 => (p.get(6).copied()?, 40),
        _ => return None,
    };
    if proto != 17 || p.len() < off + 8 {
        return None;
    }
    let u = &p[off..];
    let len = u16::from_be_bytes([u[4], u[5]]) as usize;
    if len < 8 || len > u.len() {
        return None;
    }
    Some((u16::from_be_bytes([u[0], u[1]]), u16::from_be_bytes([u[2], u[3]]), &u[8..len]))
}

fn sum(mut acc: u32, b: &[u8]) -> u32 {
    let mut i = 0;
    while i + 1 < b.len() {
        acc += u16::from_be_bytes([b[i], b[i + 1]]) as u32;
        i += 2;
    }
    if i < b.len() {
        acc += (b[i] as u32) << 8;
    }
    acc
}

fn fold(mut acc: u32) -> u16 {
    while acc > 0xffff {
        acc = (acc & 0xffff) + (acc >> 16);
    }
    !(acc as u16)
}

/// A UDP packet from `src` to `dst`, checksummed.
pub fn make_udp(src: IpAddr, sport: u16, dst: IpAddr, dport: u16, payload: &[u8]) -> Option<Vec<u8>> {
    let ulen = 8 + payload.len();
    let mut u = Vec::with_capacity(ulen);
    u.extend_from_slice(&sport.to_be_bytes());
    u.extend_from_slice(&dport.to_be_bytes());
    u.extend_from_slice(&(ulen as u16).to_be_bytes());
    u.extend_from_slice(&[0, 0]);
    u.extend_from_slice(payload);
    match (src, dst) {
        (IpAddr::V4(s), IpAddr::V4(d)) => {
            let mut acc = sum(0, &s.octets());
            acc = sum(acc, &d.octets());
            acc += 17 + ulen as u32;
            let c = fold(sum(acc, &u));
            u[6..8].copy_from_slice(&(if c == 0 { 0xffff } else { c }).to_be_bytes());
            let total = 20 + ulen;
            let mut h = vec![0x45, 0, 0, 0, 0, 0, 0x40, 0, 64, 17, 0, 0];
            h[2..4].copy_from_slice(&(total as u16).to_be_bytes());
            h.extend_from_slice(&s.octets());
            h.extend_from_slice(&d.octets());
            let c = fold(sum(0, &h));
            h[10..12].copy_from_slice(&c.to_be_bytes());
            h.extend_from_slice(&u);
            Some(h)
        }
        (IpAddr::V6(s), IpAddr::V6(d)) => {
            let mut acc = sum(0, &s.octets());
            acc = sum(acc, &d.octets());
            acc += 17 + ulen as u32;
            let c = fold(sum(acc, &u));
            u[6..8].copy_from_slice(&(if c == 0 { 0xffff } else { c }).to_be_bytes());
            let mut h = vec![0x60, 0, 0, 0];
            h.extend_from_slice(&(ulen as u16).to_be_bytes());
            h.extend_from_slice(&[17, 64]);
            h.extend_from_slice(&s.octets());
            h.extend_from_slice(&d.octets());
            h.extend_from_slice(&u);
            Some(h)
        }
        _ => None,
    }
}

/// The checksum over an ICMPv6 message with its pseudo-header.
pub fn icmp6_sum(src: &Ipv6Addr, dst: &Ipv6Addr, msg: &[u8]) -> u16 {
    let mut acc = sum(0, &src.octets());
    acc = sum(acc, &dst.octets());
    acc += msg.len() as u32 + 58;
    fold(sum(acc, msg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn udp_round_trip() {
        for (s, d) in [
            (IpAddr::from([100, 70, 1, 2]), IpAddr::from([100, 70, 0, 53])),
            ("fd00::1".parse().unwrap(), "fd00::53".parse().unwrap()),
        ] {
            let p = make_udp(s, 5000, d, 53, b"hello").unwrap();
            assert_eq!(addrs(&p), Some((s, d)));
            assert_eq!(udp(&p), Some((5000, 53, &b"hello"[..])));
            // a correct checksum sums to zero with its pseudo-header
            let off = if s.is_ipv4() { 20 } else { 40 };
            let mut acc = match (s, d) {
                (IpAddr::V4(a), IpAddr::V4(b)) => sum(sum(0, &a.octets()), &b.octets()),
                (IpAddr::V6(a), IpAddr::V6(b)) => sum(sum(0, &a.octets()), &b.octets()),
                _ => unreachable!(),
            };
            acc += 17 + (p.len() - off) as u32;
            assert_eq!(fold(sum(acc, &p[off..])), 0);
        }
    }
}
