// Who may send what on a private network (docs/design/compute.md, Networking;
// proofs/model/Network/Admission.lean). A network is its nodes as the signed
// records give them, each carried by one transport key (a device's own key, or
// the box a computer, site, database or game server runs on). A packet is
// taken only from the key that carries its source address, and only to a node
// its sender may reach: on a member's or an organisation's network any other
// node, on a game server's network the server and nobody else; a guest of it
// only its open ports, held by the box it runs on (`guest_may`).

use crate::addr::{node4, node6, NetId};
use crate::packet::{flow, Flow};
use commonty_transport::NodeKey;
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Member,
    Org,
    Game,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Full,
    /// a game server on its players' network: what every spoke reaches
    Hub,
    /// a player's device on a game server's network: reaches the hub only
    Spoke,
    /// a guest's device there: reaches the hub's open ports only (`Open`)
    Guest,
}

impl Role {
    pub fn plays(self) -> bool {
        matches!(self, Role::Spoke | Role::Guest)
    }
}

/// The ports of a game server a guest may reach, as the box it runs on says
/// (games.md, How a guest's device reaches its server).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Open {
    pub tcp: Vec<u16>,
    pub udp: Vec<u16>,
}

/// Whether packet `p` may go between a guest and a server with these ports
/// open: to one of them, or (`answer`) from one of them. None: not known,
/// and closed.
pub fn guest_may(open: Option<&Open>, p: &[u8], answer: bool) -> bool {
    let Some(open) = open else { return false };
    match flow(p) {
        Some(Flow::Later) => true,
        Some(Flow::Tcp { from, to }) => open.tcp.contains(if answer { &from } else { &to }),
        Some(Flow::Udp { from, to }) => open.udp.contains(if answer { &from } else { &to }),
        None => false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// its own name (a device's, a computer's, `db.blog`)
    pub name: String,
    /// the member or organisation it belongs to, as a label
    pub owner: String,
    pub carrier: NodeKey,
    pub role: Role,
    /// a computer, site, database or game server, reached through its box
    pub hosted: bool,
    pub v6: Ipv6Addr,
    pub v4: Option<Ipv4Addr>,
}

impl Node {
    pub fn has(&self, ip: IpAddr) -> bool {
        match ip {
            IpAddr::V6(a) => a == self.v6,
            IpAddr::V4(a) => Some(a) == self.v4,
        }
    }

    /// `name.owner`: unique on its network
    pub fn key(&self) -> String {
        format!("{}.{}", self.name, self.owner)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub id: NetId,
    pub kind: Kind,
    /// the owner's label: `<node>.<label>.internal`
    pub label: String,
    pub nodes: Vec<Node>,
}

/// A node as the records give it, before its addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub owner: String,
    pub carrier: NodeKey,
    pub role: Role,
    pub hosted: bool,
}

impl Network {
    /// Addresses from the names; one node per `name.owner` (the first), and
    /// an IPv4 address only to the first, by that order, of names that clash
    pub fn new(id: NetId, kind: Kind, label: &str, mut entries: Vec<Entry>) -> Network {
        entries.sort_by(|a, b| (&a.owner, &a.name, a.carrier).cmp(&(&b.owner, &b.name, b.carrier)));
        let mut seen = HashSet::new();
        let mut v4s = HashSet::new();
        let mut nodes = vec![];
        for e in entries {
            let key = format!("{}.{}", e.name, e.owner);
            if !seen.insert(key.clone()) {
                continue;
            }
            let v4 = node4(&id, &key);
            nodes.push(Node {
                v6: node6(&id, &key),
                v4: v4s.insert(v4).then_some(v4),
                name: e.name,
                owner: e.owner,
                carrier: e.carrier,
                role: e.role,
                hosted: e.hosted,
            });
        }
        Network { id, kind, label: label.to_string(), nodes }
    }

    pub fn by_addr(&self, ip: IpAddr) -> Option<usize> {
        self.nodes.iter().position(|n| n.has(ip))
    }

    pub fn carries(&self, key: &NodeKey) -> bool {
        self.nodes.iter().any(|n| &n.carrier == key)
    }
}

/// Whether node `a` may send to node `b`: the one rule, both ways.
pub fn may(net: &Network, a: usize, b: usize) -> bool {
    let (Some(x), Some(y)) = (net.nodes.get(a), net.nodes.get(b)) else {
        return false;
    };
    a != b && match (x.role, y.role) {
        (x, Role::Hub) if x.plays() => true,
        (Role::Hub, y) if y.plays() => true,
        (x, y) if x.plays() || y.plays() => false,
        _ => true,
    }
}

/// A packet that came in from `from` with these addresses: the two nodes, if
/// `from` carries the source and the source may reach the destination.
pub fn admit(net: &Network, from: &NodeKey, src: IpAddr, dst: IpAddr) -> Option<(usize, usize)> {
    let a = net.by_addr(src)?;
    if &net.nodes[a].carrier != from {
        return None;
    }
    let b = net.by_addr(dst)?;
    may(net, a, b).then_some((a, b))
}

/// A packet a local node `a` sent: where it goes, if its source is that
/// node's and it may reach the destination.
pub fn route(net: &Network, a: usize, src: IpAddr, dst: IpAddr) -> Option<usize> {
    if !net.nodes.get(a)?.has(src) {
        return None;
    }
    let b = net.by_addr(dst)?;
    may(net, a, b).then_some(b)
}

/// Whether `key` carries a node that may reach a node `me` carries, on any of
/// these networks: who a node lets connect at all.
pub fn peers(nets: &[Network], me: &NodeKey, key: &NodeKey) -> bool {
    nets.iter().any(|n| {
        (0..n.nodes.len()).any(|a| {
            n.nodes[a].carrier == *key
                && (0..n.nodes.len()).any(|b| n.nodes[b].carrier == *me && may(n, a, b))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str, owner: &str, k: u8, role: Role) -> Entry {
        Entry { name: name.into(), owner: owner.into(), carrier: NodeKey([k; 32]), role, hosted: false }
    }

    fn game() -> Network {
        Network::new(
            NetId::of("game", b"srv"),
            Kind::Game,
            "alice",
            vec![e("srv", "alice", 1, Role::Hub), e("phone", "bob", 2, Role::Spoke), e("pc", "carol", 3, Role::Spoke)],
        )
    }

    #[test]
    fn spokes_reach_only_the_hub() {
        let n = game();
        let i = |name: &str| n.nodes.iter().position(|x| x.name == name).unwrap();
        let (srv, phone, pc) = (i("srv"), i("phone"), i("pc"));
        assert!(may(&n, phone, srv) && may(&n, srv, phone));
        assert!(!may(&n, phone, pc) && !may(&n, pc, phone));
        assert!(!may(&n, srv, srv));
        let (p, s) = (n.nodes[phone].v6.into(), n.nodes[srv].v6.into());
        assert_eq!(admit(&n, &NodeKey([2; 32]), p, s), Some((phone, srv)));
        // a source carried by another key is dropped
        assert_eq!(admit(&n, &NodeKey([3; 32]), p, s), None);
        assert_eq!(admit(&n, &NodeKey([9; 32]), p, s), None);
        assert!(peers(std::slice::from_ref(&n), &NodeKey([1; 32]), &NodeKey([2; 32])));
        assert!(!peers(std::slice::from_ref(&n), &NodeKey([2; 32]), &NodeKey([3; 32])));
        assert!(!peers(&[n], &NodeKey([1; 32]), &NodeKey([9; 32])));
    }

    fn cut(mut p: Vec<u8>, offset: u16) -> Vec<u8> {
        // the same IPv4 packet as a fragment at `offset` (in 8 bytes)
        p[6..8].copy_from_slice(&(offset | 0x2000).to_be_bytes());
        p
    }

    #[test]
    fn a_guest_reaches_open_ports_and_nothing_else() {
        use crate::packet::make_udp;
        let open = Open { tcp: vec![25565], udp: vec![2456, 2457] };
        for (s, d) in [("100.70.0.2", "100.70.0.1"), ("fd00::2", "fd00::1")] {
            let u = |from, to| make_udp(s.parse().unwrap(), from, d.parse().unwrap(), to, b"hi").unwrap();
            let as_tcp = |mut p: Vec<u8>| {
                let at = if p[0] >> 4 == 4 { 9 } else { 6 };
                p[at] = 6;
                p
            };
            assert!(guest_may(Some(&open), &u(4000, 2456), false) && guest_may(Some(&open), &u(4000, 2457), false));
            assert!(!guest_may(Some(&open), &u(4000, 25565), false), "open for TCP only");
            assert!(!guest_may(Some(&open), &u(2456, 22), false), "a source port opens nothing");
            assert!(guest_may(Some(&open), &as_tcp(u(4000, 25565)), false));
            assert!(!guest_may(Some(&open), &as_tcp(u(4000, 2456)), false) && !guest_may(Some(&open), &as_tcp(u(4000, 25575)), false));
            // the server answers from them, and opens nothing at the guest
            assert!(guest_may(Some(&open), &u(2456, 4000), true));
            assert!(!guest_may(Some(&open), &u(5000, 2456), true));
            // not known: closed
            assert!(!guest_may(None, &u(4000, 2456), false));
            // ping, and a packet cut before its ports
            let mut ping = u(4000, 2456);
            let (at, icmp) = if ping[0] >> 4 == 4 { (9, 1) } else { (6, 58) };
            ping[at] = icmp;
            assert!(!guest_may(Some(&open), &ping, false));
            let short = u(4000, 2456);
            let head = if short[0] >> 4 == 4 { 20 } else { 40 };
            assert!((0..head + 4).all(|n| !guest_may(Some(&open), &short[..n], false)));
        }
        // fragments: the first is held to its ports, the others are nothing alone
        let v4 = |to| make_udp("100.70.0.2".parse().unwrap(), 9, "100.70.0.1".parse().unwrap(), to, &[0; 64]).unwrap();
        assert!(guest_may(Some(&open), &cut(v4(2456), 0), false) && !guest_may(Some(&open), &cut(v4(22), 0), false));
        assert!(guest_may(Some(&open), &cut(v4(22), 3), false) && !guest_may(None, &cut(v4(22), 3), false));
        let v6 = |to: u16, offset: u16| {
            let mut p = make_udp("fd00::2".parse().unwrap(), 9, "fd00::1".parse().unwrap(), to, &[0; 64]).unwrap();
            p[6] = 44;
            let mut frag = vec![17, 0];
            frag.extend_from_slice(&(offset << 3 | 1).to_be_bytes());
            frag.extend_from_slice(&[0, 0, 0, 7]);
            p.splice(40..40, frag);
            p
        };
        assert!(guest_may(Some(&open), &v6(2456, 0), false) && !guest_may(Some(&open), &v6(22, 0), false) && guest_may(Some(&open), &v6(22, 5), false));
        // IPv4 options are refused whole
        let mut options = v4(2456);
        options[0] = 0x46;
        assert!(!guest_may(Some(&open), &options, false));
    }

    #[test]
    fn a_guest_and_a_player_reach_only_the_hub() {
        let n = Network::new(
            NetId::of("game", b"srv"),
            Kind::Game,
            "alice",
            vec![e("srv", "alice", 1, Role::Hub), e("phone", "bob", 2, Role::Spoke), e("pc", "gus", 3, Role::Guest), e("tab", "gil", 4, Role::Guest)],
        );
        let i = |name: &str| n.nodes.iter().position(|x| x.name == name).unwrap();
        for a in ["phone", "pc", "tab"] {
            assert!(may(&n, i(a), i("srv")) && may(&n, i("srv"), i(a)));
            for b in ["phone", "pc", "tab"] {
                assert!(!may(&n, i(a), i(b)), "{a} {b}");
            }
        }
    }

    #[test]
    fn one_node_per_name_and_no_shared_v4() {
        let id = NetId::of("member", &[7; 32]);
        let n = Network::new(id, Kind::Member, "a", vec![e("x", "a", 1, Role::Full), e("x", "a", 2, Role::Full)]);
        assert_eq!(n.nodes.len(), 1);
        let many: Vec<Entry> = (0..2000).map(|i| e(&format!("n{i}"), "a", 1, Role::Full)).collect();
        let n = Network::new(id, Kind::Member, "a", many);
        let v4: Vec<_> = n.nodes.iter().filter_map(|x| x.v4).collect();
        let set: HashSet<_> = v4.iter().collect();
        assert_eq!(v4.len(), set.len());
    }
}
