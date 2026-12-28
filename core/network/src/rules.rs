// Who may send what on a private network (docs/design/compute.md, Networking;
// proofs/model/Network/Admission.lean). A network is its nodes as the signed
// records give them, each carried by one transport key (a device's own key, or
// the box a computer, site, database or game server runs on). A packet is
// taken only from the key that carries its source address, and only to a node
// its sender may reach: on a member's or an organisation's network any other
// node, on a game server's network the server and nobody else.

use crate::addr::{node4, node6, NetId};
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
    /// a device in the home a box stands in, on its owner's network (home.rs):
    /// the owner's own devices reach it, and nothing they run does
    Home,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// its own name (a device's, a computer's, `db.blog`)
    pub name: String,
    /// the member or organisation it belongs to, as a label
    pub owner: String,
    pub carrier: NodeKey,
    /// a device's own key, whichever carries its packets (netkey.rs): what
    /// anything but a packet is asked with
    pub device: Option<NodeKey>,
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
    /// a device's own key, whichever carries its packets (netkey.rs): what
    /// anything but a packet is asked with
    pub device: Option<NodeKey>,
    pub role: Role,
    pub hosted: bool,
}

impl Network {
    /// Addresses from the names; one node per `name.owner` (the first), and
    /// an IPv4 address only to the first, by that order, of names that clash
    pub fn new(id: NetId, kind: Kind, label: &str, mut entries: Vec<Entry>) -> Network {
        // devices at home last: not every node knows of them, and one that does
        // must give everything else the address the others give it
        let order = |e: &Entry| (e.role == Role::Home, e.owner.clone(), e.name.clone(), e.device.unwrap_or(e.carrier));
        entries.sort_by_key(order);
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
                device: e.device,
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
        (Role::Spoke, Role::Hub) | (Role::Hub, Role::Spoke) => true,
        (Role::Spoke, _) | (_, Role::Spoke) => false,
        (Role::Home, Role::Full) => !y.hosted,
        (Role::Full, Role::Home) => !x.hosted,
        (Role::Home, _) | (_, Role::Home) => false,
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

/// Whether `key` is the own key of a device that may reach a node `me`
/// carries, whichever key carries its packets: who may dial with a question
pub fn device_peers(nets: &[Network], me: &NodeKey, key: &NodeKey) -> bool {
    nets.iter().any(|n| {
        (0..n.nodes.len()).any(|a| n.nodes[a].device == Some(*key) && (0..n.nodes.len()).any(|b| n.nodes[b].carrier == *me && may(n, a, b)))
    })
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
        Entry { name: name.into(), owner: owner.into(), carrier: NodeKey([k; 32]), device: None, role, hosted: false }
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
