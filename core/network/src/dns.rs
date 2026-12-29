// Names under .internal, answered on each node from the networks it is on
// (docs/design/compute.md, Networking): `<node>.<owner>.internal` for every
// node it may reach, and `<node>.internal` for those of its own member's
// network first, then its organisations'; and backwards, what a private
// address is called. Nothing else is answered here: where
// the system asks this server for every name (Android's VPN), the router has
// the others asked elsewhere (`Router::set_elsewhere`).

use crate::addr::NetId;
use crate::rules::{may, Kind, Network};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub const SUFFIX: &str = "internal";
const TTL: u32 = 30;
// one UDP packet's worth
const MOST: usize = 65_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub map: HashMap<String, (Vec<Ipv4Addr>, Vec<Ipv6Addr>)>,
}

impl Names {
    /// What the node `node` (its `name.owner`) of network `net` resolves:
    /// names of what it may reach. A hosted node (a VM on a box that carries
    /// other members' too) is answered from its own network only; a device,
    /// whose key is one person's, from every network it is on.
    pub fn for_node(nets: &[Network], net: &NetId, node: &str) -> Names {
        let Some(me) = nets.iter().find(|n| n.id == *net).and_then(|n| n.nodes.iter().find(|x| x.key() == node)) else {
            return Names::default();
        };
        if me.hosted {
            let only: Vec<&Network> = nets.iter().filter(|n| n.id == *net).collect();
            Names::build(&only, &|n, x| n.id == *net && x.key() == node)
        } else {
            let all: Vec<&Network> = nets.iter().collect();
            Names::build(&all, &|_, x| x.carrier == me.carrier && !x.hosted)
        }
    }

    fn build(nets: &[&Network], mine: &dyn Fn(&Network, &crate::rules::Node) -> bool) -> Names {
        let mut order: Vec<&Network> = nets.to_vec();
        order.sort_by_key(|n| match n.kind {
            Kind::Member => 0,
            Kind::Org => 1,
            Kind::Game => 2,
        });
        let mut names = Names::default();
        let mut short: HashMap<String, (Vec<Ipv4Addr>, Vec<Ipv6Addr>)> = HashMap::new();
        for n in order {
            let mine: Vec<usize> = (0..n.nodes.len()).filter(|&i| mine(n, &n.nodes[i])).collect();
            if mine.is_empty() {
                continue;
            }
            for (b, node) in n.nodes.iter().enumerate() {
                if !mine.iter().any(|&a| a == b || may(n, a, b)) {
                    continue;
                }
                let full = format!("{}.{}.{SUFFIX}", node.name, node.owner);
                let e = names.map.entry(full).or_default();
                e.0.extend(node.v4);
                e.1.push(node.v6);
                if n.kind != Kind::Game && node.owner == n.label {
                    let s = format!("{}.{SUFFIX}", node.name);
                    short.entry(s).or_insert_with(|| (node.v4.into_iter().collect(), vec![node.v6]));
                }
            }
        }
        for (k, v) in short {
            names.map.entry(k).or_insert(v);
        }
        names
    }

    // what an address of these networks is called, in full
    fn called(&self, a: IpAddr) -> Option<&str> {
        let is = |(v4, v6): &(Vec<Ipv4Addr>, Vec<Ipv6Addr>)| match a {
            IpAddr::V4(a) => v4.contains(&a),
            IpAddr::V6(a) => v6.contains(&a),
        };
        self.map.iter().filter(|(_, at)| is(at)).map(|(n, _)| n.as_str()).max_by_key(|n| (n.len(), *n))
    }

    pub fn lookup(&self, name: &str) -> Option<&(Vec<Ipv4Addr>, Vec<Ipv6Addr>)> {
        self.map.get(name.trim_end_matches('.').to_ascii_lowercase().as_str())
    }
}

// a question's name by its labels, and where it ends; None: no question
fn asked(q: &[u8]) -> Option<(Vec<String>, usize)> {
    if q.len() < 12 || q[2] & 0x80 != 0 || u16::from_be_bytes([q[4], q[5]]) != 1 {
        return None;
    }
    let mut i = 12;
    let mut labels = vec![];
    loop {
        let l = *q.get(i)? as usize;
        i += 1;
        if l == 0 {
            break;
        }
        if l > 63 {
            return None;
        }
        labels.push(String::from_utf8_lossy(q.get(i..i + l)?).to_ascii_lowercase());
        i += l;
    }
    q.get(..i + 4)?;
    Some((labels, i + 4))
}

fn is_ours(labels: &[String]) -> bool {
    labels.last().is_some_and(|l| l == SUFFIX)
}

/// What a name under `in-addr.arpa` or `ip6.arpa` stands for: an address, or
/// the range of all that begin alike, as so many bits of an IPv6 address
/// (IPv4 as `::ffff:a.b.c.d`)
fn backwards(labels: &[String]) -> Option<(u128, u32)> {
    let (arpa, rest) = labels.split_last()?;
    let (kind, rest) = rest.split_last()?;
    if arpa != "arpa" {
        return None;
    }
    let (mut at, mut bits, each, most) = match kind.as_str() {
        "in-addr" => (0xffff << 32, 96, 8, 4),
        "ip6" => (0, 0, 4, 32),
        _ => return None,
    };
    // what stands before the address, as `b._dns-sd._udp`, is of it
    for l in rest.iter().rev().take(most) {
        let n = if each == 8 { l.parse::<u8>().ok() } else { u8::from_str_radix(l, 16).ok().filter(|_| l.len() == 1) };
        let Some(n) = n else { break };
        bits += each;
        at |= u128::from(n) << (128 - bits);
    }
    Some((at, bits))
}

/// The addresses that mean something only where they are used (RFC 6303):
/// whose they are is nobody's elsewhere to know, nor that it was asked
const PRIVATE: &[(&str, u32)] = &[
    ("::ffff:0.0.0.0", 104),
    ("::ffff:10.0.0.0", 104),
    ("::ffff:100.64.0.0", 106),
    ("::ffff:127.0.0.0", 104),
    ("::ffff:169.254.0.0", 112),
    ("::ffff:172.16.0.0", 108),
    ("::ffff:192.168.0.0", 112),
    ("::ffff:255.255.255.255", 128),
    ("::", 128),
    ("::1", 128),
    ("fc00::", 7),
    ("fe80::", 10),
];

fn is_private((at, bits): (u128, u32)) -> bool {
    PRIVATE.iter().any(|(range, long)| {
        let range: Ipv6Addr = range.parse().expect("written above");
        bits >= *long && (at ^ u128::from(range)) >> (128 - long) == 0
    })
}

/// Whether it asks for a name that is neither under `.internal` nor a private
/// address's: only such a question ever goes to another server
pub fn is_elsewhere(q: &[u8]) -> bool {
    asked(q).is_some_and(|(labels, _)| !is_ours(&labels) && !backwards(&labels).is_some_and(is_private))
}

// where the name at `i` of a message ends
fn past(a: &[u8], mut i: usize) -> Option<usize> {
    loop {
        match *a.get(i)? as usize {
            0 => return Some(i + 1),
            l if l < 64 => i += 1 + l,
            // the rest of it stands elsewhere in the message
            l if l >= 0xc0 => return a.get(i + 1).map(|_| i + 2),
            _ => return None,
        }
    }
}

/// The addresses in an answer, those beside a service's name too (`HTTPS`,
/// RFC 9460); None where it cannot be read to its end
fn addresses(a: &[u8]) -> Option<Vec<IpAddr>> {
    let two = |i: usize| Some(u16::from_be_bytes([*a.get(i)?, *a.get(i + 1)?]) as usize);
    let four = |d: &[u8]| d.chunks_exact(4).map(|d| IpAddr::from(<[u8; 4]>::try_from(d).expect("four"))).collect::<Vec<_>>();
    let six = |d: &[u8]| d.chunks_exact(16).map(|d| IpAddr::from(<[u8; 16]>::try_from(d).expect("sixteen")).to_canonical()).collect::<Vec<_>>();
    let mut i = 12;
    for _ in 0..two(4)? {
        i = past(a, i)? + 4;
    }
    let mut found = vec![];
    for _ in 0..two(6)? + two(8)? + two(10)? {
        i = past(a, i)?;
        let (kind, from) = (two(i)?, i + 10);
        i = from + two(i + 8)?;
        let d = a.get(from..i)?;
        match kind {
            1 => found.extend(four(d)),
            28 => found.extend(six(d)),
            64 | 65 => {
                let mut at = past(a, from + 2)?;
                while at < i {
                    let (key, end) = (two(at)?, at + 4 + two(at + 2)?);
                    let v = a.get(at + 4..end)?;
                    match key {
                        4 => found.extend(four(v)),
                        6 => found.extend(six(v)),
                        _ => {}
                    }
                    at = end;
                }
            }
            _ => {}
        }
    }
    Some(found)
}

/// The answer that another server gave to `q`, under the question's own
/// number; without a sound one, that it failed for now. One that leads to an
/// address of our own networks (`own`) is refused: under a name of theirs a
/// stranger's page would be let talk to what runs there
pub fn from_elsewhere(q: &[u8], a: Option<Vec<u8>>, own: &dyn Fn(IpAddr) -> bool) -> Option<Vec<u8>> {
    const FAILED: u8 = 2;
    const REFUSED: u8 = 5;
    let (_, qend) = asked(q)?;
    let a = a.filter(|a| a.len() >= 12 && a.len() <= MOST && a[2] & 0x80 != 0);
    let a = match a.and_then(|a| Some((addresses(&a)?, a))) {
        None => Err(FAILED),
        Some((to, _)) if to.iter().any(|a| own(*a)) => Err(REFUSED),
        Some((_, a)) => Ok(a),
    };
    let mut a = a.unwrap_or_else(|code| {
        let mut f = q[..qend].to_vec();
        f[2] = 0x80 | (q[2] & 0x01);
        f[3] = 0x80 | code;
        f[6..12].fill(0);
        f
    });
    a[..2].copy_from_slice(&q[..2]);
    Some(a)
}

/// A DNS query's answer, or None for what is not a query.
pub fn answer(names: &Names, q: &[u8]) -> Option<Vec<u8>> {
    let (labels, qend) = asked(q)?;
    let qtype = u16::from_be_bytes([q[qend - 4], q[qend - 3]]);
    let name = labels.join(".");
    let ours = is_ours(&labels);
    let found = if ours { names.lookup(&name) } else { None };
    let private = backwards(&labels).filter(|a| is_private(*a));
    let called = private.filter(|(_, bits)| *bits == 128).and_then(|(a, _)| names.called(IpAddr::V6(a.into()).to_canonical()));
    let rcode = match (ours || private.is_some(), found.is_some() || called.is_some()) {
        (false, _) => 5,
        (true, false) => 3,
        (true, true) => 0,
    };
    let record = |t: u16, data: &[u8]| [&[0xc0, 12][..], &t.to_be_bytes(), &1u16.to_be_bytes(), &TTL.to_be_bytes(), &(data.len() as u16).to_be_bytes(), data].concat();
    let mut records: Vec<Vec<u8>> = vec![];
    if let Some(n) = called.filter(|_| matches!(qtype, 12 | 255)) {
        let name: Vec<u8> = n.split('.').flat_map(|l| [&[l.len() as u8], l.as_bytes()].concat()).chain([0]).collect();
        records.push(record(12, &name));
    }
    if let Some((v4, v6)) = found {
        let addrs: Vec<IpAddr> = match qtype {
            1 => v4.iter().map(|a| (*a).into()).collect(),
            28 => v6.iter().map(|a| (*a).into()).collect(),
            255 => v4.iter().map(|a| IpAddr::from(*a)).chain(v6.iter().map(|a| IpAddr::from(*a))).collect(),
            _ => vec![],
        };
        for a in addrs {
            records.push(match a {
                IpAddr::V4(a) => record(1, &a.octets()),
                IpAddr::V6(a) => record(28, &a.octets()),
            });
        }
    }
    let mut out = Vec::with_capacity(qend + records.len() * 28);
    out.extend_from_slice(&q[..2]);
    // a response, authoritative, recursion desired as asked, available
    out.push(0x84 | (q[2] & 0x01));
    out.push(0x80 | rcode);
    out.extend_from_slice(&[0, 1]);
    out.extend_from_slice(&(records.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&q[12..qend]);
    for r in records {
        out.extend_from_slice(&r);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{Entry, Role};
    use commonty_transport::NodeKey;

    fn query(name: &str, t: u16) -> Vec<u8> {
        let mut q = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
        for l in name.split('.') {
            q.push(l.len() as u8);
            q.extend_from_slice(l.as_bytes());
        }
        q.push(0);
        q.extend_from_slice(&t.to_be_bytes());
        q.extend_from_slice(&[0, 1]);
        q
    }

    fn e(name: &str, owner: &str, k: u8, role: Role) -> Entry {
        Entry { name: name.into(), owner: owner.into(), carrier: NodeKey([k; 32]), device: None, role, hosted: false }
    }

    #[test]
    fn only_names_that_are_not_ours_are_asked_elsewhere() {
        for (name, out) in [("commonty.org", true), ("printer", true), ("internal.example.com", true), ("notinternal", true), ("db.alice.internal", false), ("DB.Alice.INTERNAL", false), ("nobody.internal", false), ("internal", false)] {
            assert_eq!(is_elsewhere(&query(name, 1)), out, "{name}");
        }
        let q = query("commonty.org", 1);
        for cut in 0..q.len() {
            assert!(!is_elsewhere(&q[..cut]), "{cut}");
        }
        let mut answer = q.clone();
        answer[2] |= 0x80;
        assert!(!is_elsewhere(&answer), "an answer is no question");
    }

    #[test]
    fn an_answer_from_elsewhere_has_the_questions_number_and_none_is_a_failure() {
        let q = query("commonty.org", 1);
        let mut a = [&q[..], &[7; 3000]].concat();
        a[..3].copy_from_slice(&[9, 9, 0x81]);
        let got = from_elsewhere(&q, Some(a.clone()), &|_| false).unwrap();
        assert_eq!((&got[..2], &got[2..]), (&q[..2], &a[2..]));
        // nothing, too little, a question, too much
        for bad in [None, Some(vec![0x80; 11]), Some(q.clone()), Some(vec![0x80; 65_001])] {
            let f = from_elsewhere(&q, bad, &|_| false).unwrap();
            assert_eq!((&f[..2], f[2], f[3], &f[4..12], &f[12..]), (&q[..2], 0x81, 0x82, &[0, 1, 0, 0, 0, 0, 0, 0][..], &q[12..]));
        }
    }

    // `<labels>.in-addr.arpa` and the like: what a private address is called
    // is nobody's on the Wi-Fi or at the carrier to be asked
    #[test]
    fn whose_a_private_address_is_is_never_asked_elsewhere() {
        let own = "9.0.77.100.in-addr.arpa";
        for (name, out) in [
            (own, false),
            ("1.1.168.192.in-addr.arpa", false),
            ("5.0.0.10.IN-ADDR.ARPA", false),
            ("1.0.31.172.in-addr.arpa", false),
            ("1.0.254.169.in-addr.arpa", false),
            ("1.0.0.127.in-addr.arpa", false),
            ("168.192.in-addr.arpa", false),
            ("b._dns-sd._udp.0.1.168.192.in-addr.arpa", false),
            ("8.8.8.8.in-addr.arpa", true),
            ("1.0.32.172.in-addr.arpa", true),
            ("1.0.63.100.in-addr.arpa", true),
            ("1.0.128.100.in-addr.arpa", true),
            // a range that private ones are only a part of
            ("192.in-addr.arpa", true),
            ("in-addr.arpa", true),
            // no address: a name like another
            ("1.1.168.192.in-addr.arpa.example.com", true),
        ] {
            assert_eq!(is_elsewhere(&query(name, 12)), out, "{name}");
        }
        for (a, out) in [("fd63:6f6d:6d01::7", false), ("fc00::1", false), ("fe80::1", false), ("::1", false), ("::ffff:192.168.1.1", false), ("2606:2800::14", true), ("fec0::1", true)] {
            assert_eq!(is_elsewhere(&query(&back(a.parse().unwrap()), 12)), out, "{a}");
        }
        assert!(!is_elsewhere(&query("d.f.ip6.arpa", 6)));
        assert!(is_elsewhere(&query("f.ip6.arpa", 6)));
    }

    fn back(a: Ipv6Addr) -> String {
        a.octets().iter().rev().map(|b| format!("{:x}.{:x}.", b & 15, b >> 4)).collect::<String>() + "ip6.arpa"
    }

    #[test]
    fn a_private_address_is_called_what_the_networks_call_it() {
        let net = Network::new(NetId::of("member", &[1; 32]), Kind::Member, "alice", vec![e("phone", "alice", 1, Role::Full), e("db.blog", "alice", 2, Role::Full)]);
        let names = Names::for_node(std::slice::from_ref(&net), &net.id, "phone.alice");
        let db = net.nodes.iter().find(|n| n.name == "db.blog").unwrap();
        let [a, b, c, d] = db.v4.unwrap().octets();
        let v4 = format!("{d}.{c}.{b}.{a}.in-addr.arpa");
        for name in [v4.clone(), back(db.v6)] {
            let q = query(&name, 12);
            let r = answer(&names, &q).unwrap();
            assert_eq!((r[3] & 15, r[7]), (0, 1), "{name}");
            // its full name, as a name in a record is written
            assert_eq!(&r[q.len() + 12..], b"\x02db\x04blog\x05alice\x08internal\0");
        }
        // there, with nothing else to say of it; and one that is nobody's
        let r = answer(&names, &query(&v4, 16)).unwrap();
        assert_eq!((r[3] & 15, r[7]), (0, 0));
        for nobody in ["1.1.168.192.in-addr.arpa", "168.192.in-addr.arpa", "1.0.0.127.in-addr.arpa"] {
            let r = answer(&names, &query(nobody, 12)).unwrap();
            assert_eq!((r[3] & 15, r[7]), (3, 0), "{nobody}");
        }
        // still refused where nobody else is asked
        assert_eq!(answer(&names, &query("8.8.8.8.in-addr.arpa", 12)).unwrap()[3] & 15, 5);
    }

    fn record(kind: u16, data: &[u8]) -> Vec<u8> {
        [&[0xc0, 12][..], &kind.to_be_bytes(), &[0, 1, 0, 0, 0, 60], &(data.len() as u16).to_be_bytes(), data].concat()
    }

    // the answer with these records, `spot` 0 for answers, 1 and 2 for the parts after
    fn with(q: &[u8], spot: usize, records: &[Vec<u8>]) -> Vec<u8> {
        let mut a = q.to_vec();
        a[2] |= 0x80;
        a[7 + 2 * spot] = records.len() as u8;
        a.extend(records.concat());
        a
    }

    // a website's name that leads into the networks: a page of a stranger's
    // would reach a service there under its own name
    #[test]
    fn an_answer_from_elsewhere_leads_to_none_of_our_own_addresses() {
        let own = |a: IpAddr| match a {
            IpAddr::V4(a) => a.octets()[..2] == [100, 77],
            IpAddr::V6(a) => a.octets()[..6] == [0xfd, 0x63, 0x6f, 0x6d, 0x6d, 1],
        };
        let (site, ours) = (record(1, &[93, 184, 215, 14]), record(1, &[100, 77, 0, 9]));
        let six = |a: &str| a.parse::<Ipv6Addr>().unwrap().octets().to_vec();
        // the kind a browser asks beside the address: addresses may stand in it too
        let hint = |key: u8, a: &[u8]| [&[0, 1, 0, 0, 1, 0, 3, 2, b'h', b'2', 0, key, 0, a.len() as u8][..], a].concat();
        let q = query("shop.example.com", 1);
        for good in [
            vec![site.clone()],
            vec![record(5, &[0xc0, 12]), site.clone()],
            vec![record(28, &six("2606:2800::14"))],
            // the carrier's and the Wi-Fi's own addresses are theirs to name
            vec![record(1, &[100, 78, 0, 9]), record(1, &[192, 168, 1, 1])],
            vec![record(65, &hint(4, &[93, 184, 215, 14]))],
            vec![record(16, &[100, 77, 0, 9])],
            vec![],
        ] {
            let a = with(&q, 0, &good);
            assert_eq!(from_elsewhere(&q, Some(a.clone()), &own), Some(a), "{good:?}");
        }
        for (n, bad) in [
            vec![ours.clone()],
            vec![site.clone(), ours.clone()],
            vec![record(28, &six("fd63:6f6d:6d01::9"))],
            vec![record(28, &six("::ffff:100.77.0.9"))],
            vec![record(65, &hint(4, &[93, 184, 215, 14, 100, 77, 0, 9]))],
            vec![record(64, &hint(6, &six("fd63:6f6d:6d01::9")))],
        ]
        .iter()
        .enumerate()
        {
            for spot in 0..3 {
                let r = from_elsewhere(&q, Some(with(&q, spot, bad)), &own).unwrap();
                assert_eq!((r[3] & 15, &r[4..12], &r[12..]), (5, &[0, 1, 0, 0, 0, 0, 0, 0][..], &q[12..]), "{n} in {spot}");
            }
        }
        // what cannot be read to its end is no answer: nothing in it was looked at
        let whole = with(&q, 0, &[site.clone(), ours]);
        for cut in q.len()..whole.len() {
            let r = from_elsewhere(&q, Some(whole[..cut].to_vec()), &own).unwrap();
            assert_eq!((r[3] & 15, r.len()), (2, q.len()), "{cut}");
        }
    }

    #[test]
    fn answers_from_the_networks() {
        let member = Network::new(
            NetId::of("member", &[1; 32]),
            Kind::Member,
            "alice",
            vec![e("phone", "alice", 1, Role::Full), e("db.blog", "alice", 2, Role::Full), e("mybox", "alice", 2, Role::Full)],
        );
        let game = Network::new(
            NetId::of("game", b"g"),
            Kind::Game,
            "alice",
            vec![e("craft", "alice", 3, Role::Hub), e("pc", "gus", 4, Role::Spoke), e("laptop", "gil", 5, Role::Spoke)],
        );
        let nets = vec![member.clone(), game.clone()];
        let alice = Names::for_node(&nets, &member.id, "phone.alice");
        let a = answer(&alice, &query("db.blog.internal", 28)).unwrap();
        assert_eq!(a[3] & 15, 0);
        assert_eq!(u16::from_be_bytes([a[6], a[7]]), 1);
        assert!(a.ends_with(&member.nodes.iter().find(|n| n.name == "db.blog").unwrap().v6.octets()));
        assert!(alice.lookup("mybox.internal").is_some());
        assert!(alice.lookup("mybox.alice.internal").is_some());
        assert!(alice.lookup("craft.alice.internal").is_none(), "alice's phone is not on the game network");
        // a guest's device resolves the server and nobody else
        let gus = Names::for_node(&nets, &game.id, "pc.gus");
        assert!(gus.lookup("craft.alice.internal").is_some());
        assert!(gus.lookup("laptop.gil.internal").is_none());
        assert!(gus.lookup("mybox.internal").is_none());
        assert_eq!(answer(&gus, &query("mybox.internal", 1)).unwrap()[3] & 15, 3);
        assert_eq!(answer(&gus, &query("example.com", 1)).unwrap()[3] & 15, 5);
    }

    #[test]
    fn a_vm_resolves_only_its_own_network() {
        // one box carries alice's database and bob's computer
        let alice = Network::new(NetId::of("member", &[1; 32]), Kind::Member, "alice", vec![e("db", "alice", 9, Role::Full), e("phone", "alice", 1, Role::Full)]);
        let bob = Network::new(NetId::of("member", &[2; 32]), Kind::Member, "bob", vec![e("secret", "bob", 9, Role::Full)]);
        let mut nets = vec![alice.clone(), bob.clone()];
        for n in nets.iter_mut() {
            for x in n.nodes.iter_mut().filter(|x| x.carrier == NodeKey([9; 32])) {
                x.hosted = true;
            }
        }
        let db = Names::for_node(&nets, &alice.id, "db.alice");
        assert!(db.lookup("phone.alice.internal").is_some());
        assert!(db.lookup("secret.internal").is_none() && db.lookup("secret.bob.internal").is_none());
        let secret = Names::for_node(&nets, &bob.id, "secret.bob");
        assert!(secret.lookup("db.internal").is_none() && secret.lookup("phone.alice.internal").is_none());
    }
}
