//! On Windows every program reaches the private networks through a network
//! adapter, which only an administrator's program can make. That program is
//! `commonty-network-adapter.exe`, a service of its own, put there by
//! `commonty-network-setup.exe`; the app, which has no
//! such rights, asks it over a pipe and carries the packets itself
//! (docs/design/network-windows.md).
//!
//! One connection is one network. It opens with the app's own addresses there
//! (`Plan`), and then each side sends packets. When it ends, for whatever
//! reason, the adapter, its addresses, its routes and its names go with it.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

#[cfg(windows)]
pub mod ask;
#[cfg(windows)]
pub mod pipe;
#[cfg(windows)]
pub mod place;

/// Which program this is: the app asks for the set-up again when the one
/// installed is another. Raised with every change to the service.
pub const VERSION: u8 = 1;

/// The networks' packets, whole (`commonty_network::packet::MTU`)
pub const MTU: usize = 1280;

/// What the service answers to a hello
pub const READY: u8 = 0;
pub const OTHER_VERSION: u8 = 1;
pub const REFUSED: u8 = 2;

/// All that the app may ask for: its own addresses on one private network.
/// The ranges led into the adapter come from them, so nothing outside
/// Commonty's own ranges can be asked for: no default route, no other DNS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub v6: Ipv6Addr,
    pub v4: Option<Ipv4Addr>,
}

pub const HELLO: usize = 22;

impl Plan {
    /// The addresses, if they are a node's on a private network: an fd00::/8
    /// address in subnet 0, and one of 100.64.0.0/10; neither the network's
    /// own DNS address
    pub fn of(v6: Ipv6Addr, v4: Option<Ipv4Addr>) -> Option<Plan> {
        let p = Plan { v6, v4 };
        let o = v6.octets();
        let host = u64::from_be_bytes(o[8..].try_into().ok()?);
        let six = o[0] == 0xfd && o[6..8] == [0, 0] && host != 0 && v6 != p.dns();
        let four = v4.is_none_or(|a| {
            let o = a.octets();
            o[0] == 100 && (64..128).contains(&o[1]) && !matches!([o[2], o[3]], [0, 0] | [0, 53] | [255, 255])
        });
        (six && four).then_some(p)
    }

    /// The network's /48
    pub fn range6(&self) -> Ipv6Addr {
        let mut o = [0; 16];
        o[..6].copy_from_slice(&self.v6.octets()[..6]);
        o.into()
    }

    /// The network's /16, where it has one here
    pub fn range4(&self) -> Option<Ipv4Addr> {
        self.v4.map(|a| Ipv4Addr::new(100, a.octets()[1], 0, 0))
    }

    /// Where the network answers names
    pub fn dns(&self) -> Ipv6Addr {
        let mut o = self.range6().octets();
        o[15] = 0x53;
        o.into()
    }

    /// The adapter's name, as Windows shows it
    pub fn name(&self) -> String {
        let o = self.v6.octets();
        format!("Commonty {:02x}{:02x}{:02x}{:02x}{:02x}", o[1], o[2], o[3], o[4], o[5])
    }

    fn mine(&self, a: IpAddr) -> bool {
        match a {
            IpAddr::V6(a) => a == self.v6,
            IpAddr::V4(a) => Some(a) == self.v4,
        }
    }

    fn inside(&self, a: IpAddr) -> bool {
        match a {
            IpAddr::V6(a) => a.octets()[..6] == self.v6.octets()[..6],
            IpAddr::V4(a) => self.v4.is_some_and(|m| a.octets()[..2] == m.octets()[..2]),
        }
    }

    /// A packet from this computer to another node of the network
    pub fn may_leave(&self, p: &[u8]) -> bool {
        addrs(p).is_some_and(|(from, to)| self.mine(from) && self.inside(to) && !self.mine(to))
    }

    /// A packet from another node of the network to this computer: the app
    /// cannot make Windows believe a packet from anywhere else
    pub fn may_arrive(&self, p: &[u8]) -> bool {
        addrs(p).is_some_and(|(from, to)| self.mine(to) && self.inside(from) && !self.mine(from))
    }

    pub fn hello(&self) -> [u8; HELLO] {
        let mut h = [0; HELLO];
        h[0] = VERSION;
        h[1..17].copy_from_slice(&self.v6.octets());
        if let Some(a) = self.v4 {
            h[17] = 1;
            h[18..].copy_from_slice(&a.octets());
        }
        h
    }

    /// What a hello asks for, or the answer that refuses it
    pub fn asked(h: &[u8; HELLO]) -> Result<Plan, u8> {
        if h[0] != VERSION {
            return Err(OTHER_VERSION);
        }
        let v6: [u8; 16] = h[1..17].try_into().map_err(|_| REFUSED)?;
        let v4: [u8; 4] = h[18..].try_into().map_err(|_| REFUSED)?;
        let v4 = match h[17] {
            0 if v4 == [0; 4] => None,
            1 => Some(v4.into()),
            _ => return Err(REFUSED),
        };
        Plan::of(v6.into(), v4).ok_or(REFUSED)
    }
}

fn addrs(p: &[u8]) -> Option<(IpAddr, IpAddr)> {
    match p.first()? >> 4 {
        4 if p.len() >= 20 => {
            let a = |i: usize| p.get(i..i + 4)?.try_into().ok().map(|o: [u8; 4]| IpAddr::V4(o.into()));
            Some((a(12)?, a(16)?))
        }
        6 if p.len() >= 40 => {
            let a = |i: usize| p.get(i..i + 16)?.try_into().ok().map(|o: [u8; 16]| IpAddr::V6(o.into()));
            Some((a(8)?, a(24)?))
        }
        _ => None,
    }
}

/// Carries packets over a connection until either side ends: what comes from
/// `from` is sent, what is received is given to `to`. Both ends use it. A
/// length no packet has ends the connection.
pub async fn carry<S: AsyncRead + AsyncWrite>(s: S, mut from: mpsc::Receiver<Vec<u8>>, mut to: impl FnMut(Vec<u8>)) -> io::Result<()> {
    let (r, mut w) = tokio::io::split(s);
    let mut r = tokio::io::BufReader::with_capacity(1 << 16, r);
    let sending = async {
        let mut out = Vec::with_capacity(1 << 16);
        while let Some(p) = from.recv().await {
            out.clear();
            let mut next = Some(p);
            // those already waiting go in one write
            while let Some(p) = next {
                if (1..=MTU).contains(&p.len()) {
                    out.extend((p.len() as u16).to_be_bytes());
                    out.extend(&p);
                }
                next = if out.len() < 60_000 { from.try_recv().ok() } else { None };
            }
            w.write_all(&out).await?;
        }
        Ok(())
    };
    let receiving = async {
        loop {
            let n = match r.read_u16().await {
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                n => n? as usize,
            };
            if !(1..=MTU).contains(&n) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "no packet has that length"));
            }
            let mut p = vec![0; n];
            r.read_exact(&mut p).await?;
            to(p);
        }
    };
    tokio::select! { r = sending => r, r = receiving => r }
}

/// A person's account on Windows, as its SID: only those of people, on this
/// computer, a domain or Microsoft's, never a group such as Everyone. It goes
/// into the pipe's and the service's permissions as it is.
pub fn is_person(sid: &str) -> bool {
    let rest = sid.strip_prefix("S-1-5-21-").or_else(|| sid.strip_prefix("S-1-12-1-"));
    rest.is_some_and(|r| {
        let parts: Vec<&str> = r.split('-').collect();
        parts.len() == 4 && parts.iter().all(|p| (1..=10).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// Who may use the service's pipe: the person it was set up for, to read and
/// write and no more. What they get leaves out making another end of the pipe
/// (0x4), with which one of them could answer another in the service's place.
/// It is the system's own: named, as what a service makes is otherwise the
/// administrators' as a group, and only the system can name it. A program of
/// theirs that Windows keeps at a low integrity level neither reads nor writes.
pub fn pipe_rights(who: &str) -> String {
    let theirs = if is_person(who) { format!("(A;;0x12019b;;;{who})") } else { String::new() };
    format!("O:SYD:P(A;;GA;;;SY){theirs}S:(ML;;NRNWNX;;;ME)")
}

/// Who may do what with the service: the same person may start it and ask
/// whether it runs; the rest is the system's and administrators'
pub fn service_rights(who: &str) -> String {
    let theirs = if is_person(who) { format!("(A;;LCRPRC;;;{who})") } else { String::new() };
    format!("D:P(A;;GA;;;SY)(A;;GA;;;BA){theirs}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Plan {
        Plan::of("fd12:3456:789a::aa".parse().unwrap(), Some("100.70.1.2".parse().unwrap())).unwrap()
    }

    fn packet(from: &str, to: &str) -> Vec<u8> {
        match (from.parse().unwrap(), to.parse().unwrap()) {
            (IpAddr::V6(f), IpAddr::V6(t)) => {
                let mut p = vec![0x60, 0, 0, 0, 0, 0, 59, 64];
                p.extend(f.octets());
                p.extend(t.octets());
                p
            }
            (IpAddr::V4(f), IpAddr::V4(t)) => {
                let mut p = vec![0x45, 0, 0, 20, 0, 0, 0, 0, 64, 59, 0, 0];
                p.extend(f.octets());
                p.extend(t.octets());
                p
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn only_a_nodes_own_addresses_can_be_asked_for() {
        let six = "fd12:3456:789a::aa";
        for bad in ["::1", "::", "2001:db8::1", "fe80::1", "fc12:3456:789a::aa", "fd12:3456:789a::", "fd12:3456:789a::53", "fd12:3456:789a:1::aa", "ff02::1"] {
            assert_eq!(Plan::of(bad.parse().unwrap(), None), None, "{bad}");
        }
        for bad in ["0.0.0.0", "10.0.0.1", "192.168.1.1", "100.63.0.1", "100.128.0.1", "127.0.0.1", "100.70.0.0", "100.70.0.53", "100.70.255.255"] {
            assert_eq!(Plan::of(six.parse().unwrap(), Some(bad.parse().unwrap())), None, "{bad}");
        }
        let p = plan();
        assert_eq!(p.range6(), "fd12:3456:789a::".parse::<Ipv6Addr>().unwrap());
        assert_eq!(p.range4(), Some("100.70.0.0".parse().unwrap()));
        assert_eq!(p.dns(), "fd12:3456:789a::53".parse::<Ipv6Addr>().unwrap());
    }

    #[test]
    fn a_hello_says_the_plan_and_any_other_is_refused() {
        let p = plan();
        assert_eq!(Plan::asked(&p.hello()), Ok(p));
        let six = Plan::of(p.v6, None).unwrap();
        assert_eq!(Plan::asked(&six.hello()), Ok(six));
        let mut h = p.hello();
        h[0] = VERSION + 1;
        assert_eq!(Plan::asked(&h), Err(OTHER_VERSION));
        let mut h = p.hello();
        h[17] = 2;
        assert_eq!(Plan::asked(&h), Err(REFUSED));
        let mut h = six.hello();
        h[20] = 9;
        assert_eq!(Plan::asked(&h), Err(REFUSED));
        assert_eq!(Plan::asked(&[VERSION; HELLO]), Err(REFUSED));
    }

    #[test]
    fn packets_are_between_this_computer_and_its_network_alone() {
        let p = plan();
        let (me, peer, me4, peer4) = ("fd12:3456:789a::aa", "fd12:3456:789a::bb", "100.70.1.2", "100.70.9.9");
        assert!(p.may_leave(&packet(me, peer)) && p.may_leave(&packet(me4, peer4)));
        assert!(p.may_leave(&packet(me, "fd12:3456:789a::53")), "names are asked");
        assert!(p.may_arrive(&packet(peer, me)) && p.may_arrive(&packet(peer4, me4)));
        for (from, to) in [("fd99::1", me), (peer, "fd12:3456:789a::cc"), ("::1", me), (me, me), ("8.8.8.8", me4), (peer4, "192.168.1.5"), ("127.0.0.1", me4), (me4, me4)] {
            assert!(!p.may_arrive(&packet(from, to)), "{from} to {to}");
        }
        for (from, to) in [("fe80::1", peer), (me, "ff02::1"), (me, "2001:db8::1"), ("192.168.1.5", peer4), (me4, "8.8.8.8"), (me4, "255.255.255.255")] {
            assert!(!p.may_leave(&packet(from, to)), "{from} to {to}");
        }
        for short in [&[][..], &[0x60; 39], &[0x45; 19], &[0x15; 60]] {
            assert!(!p.may_leave(short) && !p.may_arrive(short));
        }
        let six = Plan::of(p.v6, None).unwrap();
        assert!(!six.may_leave(&packet(me4, peer4)) && !six.may_arrive(&packet(peer4, me4)));
    }

    #[tokio::test]
    async fn packets_cross_whole_in_order_and_an_end_ends_both() {
        let (a, b) = tokio::io::duplex(5000);
        let (atx, arx) = mpsc::channel(64);
        let (_btx, brx) = mpsc::channel(64);
        let (got_tx, mut got) = mpsc::unbounded_channel();
        let one = tokio::spawn(carry(a, arx, |_| {}));
        let two = tokio::spawn(carry(b, brx, move |p| got_tx.send(p).unwrap()));
        for i in 0..200usize {
            atx.send(vec![i as u8; 1 + (i * 37) % MTU]).await.unwrap();
        }
        atx.send(vec![0; MTU + 1]).await.unwrap(); // none has this length: left out
        atx.send(vec![7; 3]).await.unwrap();
        for i in 0..200usize {
            assert_eq!(got.recv().await.unwrap(), vec![i as u8; 1 + (i * 37) % MTU]);
        }
        assert_eq!(got.recv().await.unwrap(), [7; 3]);
        drop(atx);
        one.await.unwrap().unwrap();
        two.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_length_no_packet_has_ends_the_connection() {
        for n in [0u16, MTU as u16 + 1, u16::MAX] {
            let (mut a, b) = tokio::io::duplex(100);
            let (_tx, rx) = mpsc::channel(1);
            let s = tokio::spawn(carry(b, rx, |_| panic!("no packet")));
            a.write_all(&n.to_be_bytes()).await.unwrap();
            assert_eq!(s.await.unwrap().unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
    }

    #[test]
    fn only_people_are_let_in_and_nothing_else_gets_into_the_rights() {
        let me = "S-1-5-21-1004336348-1177238915-682003330-1001".to_string();
        assert!(is_person(&me) && is_person("S-1-12-1-1-2-3-4"));
        for no in ["", "S-1-1-0", "S-1-5-11", "S-1-5-32-545", "S-1-5-18", "S-1-5-21-1-2-3", "S-1-5-21-1-2-3-4-5", "S-1-5-21-1-2-3-4)(A;;GA;;;WD", "S-1-5-21-1-2-3-", "S-1-5-21-1-2-3-12345678901", "WD"] {
            assert!(!is_person(no), "{no}");
        }
        for no in ["S-1-1-0", "S-1-5-21-1-2-3-4)(A;;GA;;;WD"] {
            assert_eq!((pipe_rights(no).as_str(), service_rights(no).as_str()), ("O:SYD:P(A;;GA;;;SY)S:(ML;;NRNWNX;;;ME)", "D:P(A;;GA;;;SY)(A;;GA;;;BA)"));
        }
        assert_eq!(pipe_rights(&me), format!("O:SYD:P(A;;GA;;;SY)(A;;0x12019b;;;{me})S:(ML;;NRNWNX;;;ME)"));
        assert_eq!(service_rights(&me), format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;LCRPRC;;;{me})"));
    }
}
