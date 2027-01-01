//! What the private networks promise: a node's addresses come from its
//! network and name alone and stay inside that network; a packet is taken
//! only from the key that carries its source, to a node it may reach; only
//! the controller's unexpired signature places a hosted thing.

use commonty_network::addr::{label, node4, node6, valid_name, NetId};
use commonty_network::book::{self, Placement, MOST_PLACEMENT};
use commonty_network::packet::{addrs, make_udp, udp};
use commonty_network::rules::{admit, may, peers, route, Entry, Kind, Network, Role};
use commonty_network::{only_network, ALPN, NET_ONLY};
use commonty_transport::{Kind as PeerKind, NodeKey, Peer};
use ed25519_dalek::SigningKey;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

fn e(name: &str, owner: &str, k: u8, role: Role) -> Entry {
    Entry { name: name.into(), owner: owner.into(), carrier: NodeKey([k; 32]), device: None, role, hosted: false }
}

fn member() -> Network {
    Network::new(NetId::of("member", &[1; 32]), Kind::Member, "alice", vec![e("phone", "alice", 1, Role::Full), e("laptop", "alice", 2, Role::Full), e("db.blog", "alice", 3, Role::Full)])
}

fn at(n: &Network, name: &str) -> usize {
    n.nodes.iter().position(|x| x.name == name).unwrap()
}

#[test]
fn a_node_keeps_its_addresses_whichever_key_carries_it() {
    let id = NetId::of("member", &[1; 32]);
    let here = Network::new(id, Kind::Member, "alice", vec![e("db.blog", "alice", 3, Role::Full)]);
    let moved = Network::new(id, Kind::Member, "alice", vec![e("db.blog", "alice", 9, Role::Full)]);
    assert_eq!(here.nodes[0].v6, moved.nodes[0].v6);
    assert_eq!(here.nodes[0].v4, moved.nodes[0].v4);
    assert_eq!(here.nodes[0].v6, node6(&id, "db.blog.alice"));
    assert_eq!(here.nodes[0].v4, Some(node4(&id, "db.blog.alice")));
}

#[test]
fn addresses_stay_inside_their_own_network() {
    let a = NetId::of("member", &[1; 32]);
    let org = NetId::of("org", &[1; 32]);
    assert_ne!(a, org, "the kind is part of the id");
    for name in ["phone.alice", "db.blog.alice", "", "ü"] {
        let (v6, v4) = (node6(&a, name), node4(&a, name));
        assert!(a.contains(v6.into()) && a.contains(v4.into()));
        assert!(!org.contains(v6.into()));
        assert_ne!(v6, a.dns6());
        assert_ne!(v4, a.dns4());
        assert_eq!(v6.octets()[0], 0xfd);
        assert_eq!(v4.octets()[0], 100);
        assert_ne!(v4.octets()[2], 0);
    }
    assert!(!a.contains(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))));
    assert!(!a.contains(IpAddr::V6(Ipv6Addr::LOCALHOST)));
}

#[test]
fn the_order_records_come_in_does_not_change_the_network() {
    let id = NetId::of("org", &[5; 32]);
    let mut entries = vec![e("ci", "acme", 1, Role::Full), e("phone", "bob", 2, Role::Full), e("tablet", "alice", 3, Role::Full), e("ci", "acme", 4, Role::Full)];
    let one = Network::new(id, Kind::Org, "acme", entries.clone());
    entries.reverse();
    let two = Network::new(id, Kind::Org, "acme", entries);
    assert_eq!(one, two);
    assert_eq!(one.nodes.len(), 3, "one node per name.owner");
}

#[test]
fn labels_are_dns_safe_whatever_the_name() {
    for s in ["David's Phone", "--x--", "ÄÖÜ ß", "a\u{0}b", "", "-", &"x-".repeat(100), "Ⅻ", "日本"] {
        let l = label(s);
        assert!(l.len() <= 63, "{s}");
        assert!(l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'), "{s} -> {l}");
        assert!(!l.starts_with('-') && !l.ends_with('-'), "{s} -> {l}");
        assert_eq!(label(&l), l, "a label is its own label");
    }
    assert!(valid_name("db.blog"));
    for bad in ["", ".", "db.", ".db", "db..blog", "Db", "db_blog", "db blog", &"a.".repeat(101)] {
        assert!(!valid_name(bad), "{bad}");
    }
}

#[test]
fn a_packet_is_taken_only_from_the_key_that_carries_its_source() {
    let n = member();
    let (phone, db) = (at(&n, "phone"), at(&n, "db.blog"));
    let (src, dst): (IpAddr, IpAddr) = (n.nodes[phone].v6.into(), n.nodes[db].v6.into());
    assert_eq!(admit(&n, &NodeKey([1; 32]), src, dst), Some((phone, db)));
    assert_eq!(admit(&n, &NodeKey([2; 32]), src, dst), None, "the laptop may not speak as the phone");
    assert_eq!(admit(&n, &NodeKey([9; 32]), src, dst), None);
    assert_eq!(admit(&n, &NodeKey([1; 32]), src, IpAddr::V6(Ipv6Addr::LOCALHOST)), None);
    // a local node's packets leave only under its own source
    assert_eq!(route(&n, phone, src, dst), Some(db));
    assert_eq!(route(&n, phone, n.nodes[at(&n, "laptop")].v6.into(), dst), None);
    assert_eq!(route(&n, 99, src, dst), None);
}

#[test]
fn on_a_game_network_players_reach_only_the_server() {
    let n = Network::new(NetId::of("game", b"srv"), Kind::Game, "alice", vec![e("srv", "alice", 1, Role::Hub), e("phone", "bob", 2, Role::Spoke), e("pc", "carol", 3, Role::Spoke)]);
    let (srv, phone, pc) = (at(&n, "srv"), at(&n, "phone"), at(&n, "pc"));
    assert!(may(&n, phone, srv) && may(&n, srv, phone));
    assert!(!may(&n, phone, pc));
    assert!(!may(&n, srv, srv), "never to itself");
    assert!(!may(&n, srv, 99));
    let nets = [n];
    assert!(peers(&nets, &NodeKey([1; 32]), &NodeKey([2; 32])));
    assert!(!peers(&nets, &NodeKey([2; 32]), &NodeKey([3; 32])));
}

#[test]
fn a_peer_let_in_for_the_networks_speaks_only_their_protocol() {
    let net_only = Peer { kind: PeerKind::Device, name: "x".into(), owner: NET_ONLY.into() };
    let member = Peer { kind: PeerKind::Device, name: "x".into(), owner: "alice".into() };
    assert!(!only_network(&net_only, ALPN));
    assert!(!only_network(&net_only, b"commonty/way-out/1"));
    assert!(only_network(&net_only, commonty_network::out::SAY), "a locked device switches nothing on");
    assert!(only_network(&net_only, b"commonty/feed/1"));
    assert!(!only_network(&member, b"commonty/feed/1"));
    assert_eq!(ALPN, b"commonty/net/1");
}

#[test]
fn udp_packets_read_back_and_garbage_reads_as_nothing() {
    let pairs: [(IpAddr, IpAddr); 2] = [
        (Ipv4Addr::new(100, 64, 1, 2).into(), Ipv4Addr::new(100, 64, 0, 53).into()),
        ("fd00::2".parse().unwrap(), "fd00::53".parse().unwrap()),
    ];
    for (s, d) in pairs {
        let p = make_udp(s, 5353, d, 53, b"query").unwrap();
        assert_eq!(addrs(&p), Some((s, d)));
        assert_eq!(udp(&p), Some((5353, 53, &b"query"[..])));
        for n in 0..p.len() {
            let _ = addrs(&p[..n]);
            let _ = udp(&p[..n]);
        }
    }
    assert!(make_udp(pairs[0].0, 1, pairs[1].1, 2, b"").is_none(), "v4 to v6");
    assert_eq!(addrs(&[]), None);
    assert_eq!(udp(&[0x4f]), None);
    assert_eq!(udp(&[0x45; 30]), None);
}

#[test]
fn only_the_controllers_unexpired_signature_places_a_thing() {
    let ctl = SigningKey::from_bytes(&[1; 32]);
    let p = Placement {
        owner: hex::encode([2; 32]),
        name: "db.blog".into(),
        kind: "database".into(),
        carrier: hex::encode([3; 32]),
        thing: String::new(),
        until: 1_000_000,
        seq: 1,
        gone: false,
    };
    let s = book::sign(&ctl, &p);
    let vk = ctl.verifying_key();
    assert_eq!(book::verify(&vk, &s, 999_999), Some(p.clone()));
    assert_eq!(book::check(&vk, &s, 999_999).unwrap().carrier, NodeKey([3; 32]));
    assert!(book::verify(&vk, &s, 1_000_000).is_none(), "run out");
    assert!(book::verify(&vk, &s, 1_000_000 - MOST_PLACEMENT - 1).is_none(), "too far ahead");
    assert!(book::verify(&SigningKey::from_bytes(&[9; 32]).verifying_key(), &s, 999_999).is_none());
    let mut bent = s.clone();
    bent.signature.replace_range(0..2, if bent.signature.starts_with("00") { "01" } else { "00" });
    assert!(book::verify(&vk, &bent, 999_999).is_none());
    // a tombstone is the controller's word too, but places nothing
    let gone = book::sign(&ctl, &Placement { gone: true, seq: 2, ..p.clone() });
    assert!(book::verify(&vk, &gone, 999_999).unwrap().gone);
    assert!(book::check(&vk, &gone, 999_999).is_none());
    let odd = book::sign(&ctl, &Placement { kind: "toaster".into(), ..p });
    assert!(book::check(&vk, &odd, 999_999).is_none());
}
