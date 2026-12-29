// Names under .internal, answered on each node from the networks it is on
// (docs/design/compute.md, Networking): `<node>.<owner>.internal` for every
// node it may reach, and `<node>.internal` for those of its own member's
// network first, then its organisations'. Nothing else is answered here: where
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

/// Whether it asks for a name that is not under `.internal`: only such a
/// question ever goes to another server
pub fn is_elsewhere(q: &[u8]) -> bool {
    asked(q).is_some_and(|(labels, _)| !is_ours(&labels))
}

/// The answer that another server gave to `q`, under the question's own
/// number; without a sound one, that it failed for now
pub fn from_elsewhere(q: &[u8], a: Option<Vec<u8>>) -> Option<Vec<u8>> {
    const FAILED: u8 = 2;
    let (_, qend) = asked(q)?;
    let mut a = a.filter(|a| a.len() >= 12 && a.len() <= MOST && a[2] & 0x80 != 0).unwrap_or_else(|| {
        let mut f = q[..qend].to_vec();
        f[2] = 0x80 | (q[2] & 0x01);
        f[3] = 0x80 | FAILED;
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
    let rcode = match (ours, found) {
        (false, _) => 5,
        (true, None) => 3,
        (true, Some(_)) => 0,
    };
    let mut records: Vec<Vec<u8>> = vec![];
    if let Some((v4, v6)) = found {
        let addrs: Vec<IpAddr> = match qtype {
            1 => v4.iter().map(|a| (*a).into()).collect(),
            28 => v6.iter().map(|a| (*a).into()).collect(),
            255 => v4.iter().map(|a| IpAddr::from(*a)).chain(v6.iter().map(|a| IpAddr::from(*a))).collect(),
            _ => vec![],
        };
        for a in addrs {
            let (t, data) = match a {
                IpAddr::V4(a) => (1u16, a.octets().to_vec()),
                IpAddr::V6(a) => (28u16, a.octets().to_vec()),
            };
            let mut r = vec![0xc0, 12];
            r.extend_from_slice(&t.to_be_bytes());
            r.extend_from_slice(&1u16.to_be_bytes());
            r.extend_from_slice(&TTL.to_be_bytes());
            r.extend_from_slice(&(data.len() as u16).to_be_bytes());
            r.extend_from_slice(&data);
            records.push(r);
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
        let got = from_elsewhere(&q, Some(a.clone())).unwrap();
        assert_eq!((&got[..2], &got[2..]), (&q[..2], &a[2..]));
        // nothing, too little, a question, too much
        for bad in [None, Some(vec![0x80; 11]), Some(q.clone()), Some(vec![0x80; 65_001])] {
            let f = from_elsewhere(&q, bad).unwrap();
            assert_eq!((&f[..2], f[2], f[3], &f[4..12], &f[12..]), (&q[..2], 0x81, 0x82, &[0, 1, 0, 0, 0, 0, 0, 0][..], &q[12..]));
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
