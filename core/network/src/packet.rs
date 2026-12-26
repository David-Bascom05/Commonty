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

/// A UDP packet's ports and payload, if `p` is one (no IPv6 extension headers)
/// and whole.
pub fn udp(p: &[u8]) -> Option<(u16, u16, &[u8])> {
    let (proto, off) = match p.first()? >> 4 {
        4 => (p.get(9).copied()?, ((p[0] & 15) as usize) * 4),
        6 => (p.get(6).copied()?, 40),
        _ => return None,
    };
    if proto != 17 || p.len() < off + 8 || (off != 40 && piece_v4(p)) {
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

fn piece_v4(p: &[u8]) -> bool {
    p[0] >> 4 == 4 && u16::from_be_bytes([p[6], p[7]]) & 0x3fff != 0
}

/// Whether `p` is a piece of a packet
pub fn is_piece(p: &[u8]) -> bool {
    match p.first().map(|b| b >> 4) {
        Some(4) => p.len() >= 20 && piece_v4(p),
        Some(6) => p.len() >= 40 && p[6] == 44,
        _ => false,
    }
}

/// The most a forwarded datagram holds. Over what one packet takes, it goes
/// in two, as IP splits it (RFC 791, RFC 8200): the computer's own system
/// joins them, and splits its answers the same way.
pub const UDP_MOST: usize = 1400;

/// A packet of `make_udp` as the packets that carry it: itself, or two
pub fn split(p: Vec<u8>, id: u32) -> Vec<Vec<u8>> {
    if p.len() <= MTU {
        return vec![p];
    }
    let v6 = p[0] >> 4 == 6;
    let (head, body) = p.split_at(if v6 { 40 } else { 20 });
    let cut = (MTU - head.len() - if v6 { 8 } else { 0 }) / 8 * 8;
    let piece = |at: usize, b: &[u8], more: bool| {
        let mut h = head.to_vec();
        if v6 {
            h[4..6].copy_from_slice(&(8 + b.len() as u16).to_be_bytes());
            h[6] = 44;
            h.extend_from_slice(&[17, 0]);
            h.extend_from_slice(&(at as u16 | more as u16).to_be_bytes());
            h.extend_from_slice(&id.to_be_bytes());
        } else {
            h[2..4].copy_from_slice(&(20 + b.len() as u16).to_be_bytes());
            h[4..6].copy_from_slice(&(id as u16).to_be_bytes());
            h[6..8].copy_from_slice(&((at / 8) as u16 | if more { 0x2000 } else { 0 }).to_be_bytes());
            checksum_v4(&mut h);
        }
        h.extend_from_slice(b);
        h
    };
    vec![piece(0, &body[..cut], true), piece(cut, &body[cut..], false)]
}

fn checksum_v4(h: &mut [u8]) {
    h[10..12].copy_from_slice(&[0, 0]);
    let c = fold(sum(0, h));
    h[10..12].copy_from_slice(&c.to_be_bytes());
}

struct Piece {
    from: IpAddr,
    to: IpAddr,
    id: u32,
    at: usize,
    more: bool,
    body: Vec<u8>,
    since: std::time::Instant,
}

/// The pieces of datagrams split in two, until the other comes: `PIECES` of
/// them for `PIECE_WAIT` at most, the oldest dropped for one more. Pieces of
/// anything else, of more than two or of more than `UDP_MOST` are dropped
#[derive(Default)]
pub struct Join(std::collections::VecDeque<Piece>);

pub const PIECES: usize = 128;
const PIECE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// What a packet is to `Join`
pub enum Joined {
    /// no piece: as it came
    Whole,
    /// a piece whose other one is awaited, or that is dropped
    Kept,
    /// the last one missing: the datagram's packet
    Now(Vec<u8>),
}

impl Join {
    pub fn take(&mut self, p: &[u8]) -> Joined {
        if !is_piece(p) {
            return Joined::Whole;
        }
        let now = std::time::Instant::now();
        self.0.retain(|x| now.duration_since(x.since) < PIECE_WAIT);
        let Some(new) = Self::read(p, now) else { return Joined::Kept };
        let of = |x: &Piece| (x.from, x.to, x.id) == (new.from, new.to, new.id);
        let Some(i) = self.0.iter().position(of) else {
            if self.0.len() >= PIECES {
                self.0.pop_front();
            }
            self.0.push_back(new);
            return Joined::Kept;
        };
        // the same half again: the first stays, and waits on
        if self.0[i].more == new.more {
            return Joined::Kept;
        }
        let Some(had) = self.0.remove(i) else { return Joined::Kept };
        let (first, last) = if had.more { (had, new) } else { (new, had) };
        if first.at != 0 || last.at != first.body.len() || last.at + last.body.len() > 8 + UDP_MOST {
            return Joined::Kept;
        }
        let mut body = first.body;
        body.extend_from_slice(&last.body);
        let len = body.len() as u16;
        let mut h = match (first.from, first.to) {
            (IpAddr::V4(s), IpAddr::V4(d)) => {
                let mut h = vec![0x45, 0, 0, 0, 0, 0, 0, 0, 64, 17, 0, 0];
                h[2..4].copy_from_slice(&(20 + len).to_be_bytes());
                h.extend_from_slice(&s.octets());
                h.extend_from_slice(&d.octets());
                checksum_v4(&mut h);
                h
            }
            (IpAddr::V6(s), IpAddr::V6(d)) => {
                let mut h = vec![0x60, 0, 0, 0];
                h.extend_from_slice(&len.to_be_bytes());
                h.extend_from_slice(&[17, 64]);
                h.extend_from_slice(&s.octets());
                h.extend_from_slice(&d.octets());
                h
            }
            _ => return Joined::Kept,
        };
        h.extend_from_slice(&body);
        Joined::Now(h)
    }

    // a piece of a datagram, in a packet with no options and no other header
    fn read(p: &[u8], since: std::time::Instant) -> Option<Piece> {
        let (from, to) = addrs(p)?;
        let two = |i: usize| u16::from_be_bytes([p[i], p[i + 1]]);
        let (at, more, id, body) = if p[0] >> 4 == 4 {
            let len = two(2) as usize;
            if p[0] != 0x45 || p[9] != 17 || fold(sum(0, &p[..20])) != 0 {
                return None;
            }
            ((two(6) & 0x1fff) as usize * 8, two(6) & 0x2000 != 0, two(4) as u32, p.get(20..len)?)
        } else {
            let len = two(4) as usize;
            if p.len() < 48 || p[40] != 17 {
                return None;
            }
            ((two(42) & !7) as usize, two(42) & 1 != 0, u32::from_be_bytes([p[44], p[45], p[46], p[47]]), p.get(48..40 + len)?)
        };
        let sound = !body.is_empty() && at + body.len() <= 8 + UDP_MOST && (more == (at == 0)) && (!more || body.len() % 8 == 0);
        sound.then(|| Piece { from, to, id, at, more, body: body.to_vec(), since })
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

    fn pairs() -> [(IpAddr, IpAddr); 2] {
        [([100, 70, 1, 2].into(), [100, 70, 0, 53].into()), ("fd00::1".parse().unwrap(), "fd00::53".parse().unwrap())]
    }

    fn now(j: &mut Join, p: &[u8]) -> Option<Vec<u8>> {
        match j.take(p) { Joined::Now(v) => Some(v), _ => None }
    }

    #[test]
    fn a_datagram_in_two_is_joined_in_either_order_and_never_in_part() {
        for (s, d) in pairs() {
            for n in [1233, 1253, 1300, UDP_MOST] {
                let b: Vec<u8> = (0..n).map(|i| (i * 31) as u8).collect();
                let of = |id| split(make_udp(s, 5000, d, 53, &b).unwrap(), id);
                let mut j = Join::default();
                let p = of(1);
                assert!(p.iter().all(|x| x.len() <= MTU));
                if p.len() == 1 {
                    assert!(matches!(j.take(&p[0]), Joined::Whole));
                    continue;
                }
                // a piece is no datagram by itself, nor two halves of two
                assert!(p.iter().all(|x| udp(x).is_none()));
                assert_eq!(now(&mut j, &p[0]), None);
                assert_eq!(now(&mut j, &of(2)[1]), None);
                assert_eq!(now(&mut j, &p[0]), None, "the same half again");
                for whole in [now(&mut j, &p[1]).unwrap(), now(&mut j, &of(2)[0]).unwrap()] {
                    assert_eq!(addrs(&whole), Some((s, d)));
                    assert_eq!(udp(&whole), Some((5000, 53, &b[..])));
                }
                assert!(j.0.is_empty());
            }
        }
    }

    #[test]
    fn pieces_that_never_meet_fill_nothing_and_no_wrong_one_is_joined() {
        for (s, d) in pairs() {
            let mut j = Join::default();
            for id in 0..10_000u32 {
                j.take(&split(make_udp(s, 5000, d, 53, &[7; 1400]).unwrap(), id)[(id % 2) as usize]);
            }
            assert_eq!(j.0.len(), PIECES);
            assert!(j.0.iter().map(|p| p.body.capacity()).sum::<usize>() <= PIECES * MTU);
            // too long, a gap, cut short, another protocol
            let mut j = Join::default();
            let long = split(make_udp(s, 5000, d, 53, &[7; UDP_MOST + 1]).unwrap(), 1);
            assert!(long.iter().all(|p| now(&mut j, p).is_none()));
            let other = split(make_udp(s, 5000, d, 53, &[7; 1300]).unwrap(), 1);
            for cut in 0..other[0].len() {
                assert_eq!(now(&mut Join::default(), &other[0][..cut]), None);
            }
            let mut gap = other.clone();
            if s.is_ipv6() { gap[1][43] += 8 } else { gap[1][7] += 1; let h = &mut gap[1][..20]; checksum_v4(h) }
            let mut j = Join::default();
            assert!(gap.iter().all(|p| now(&mut j, p).is_none()));
        }
    }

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
