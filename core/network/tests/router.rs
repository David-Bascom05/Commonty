// The router end to end over the in-process transport: packets between a
// device and a VM's node on a box, the network's names, a stranger refused,
// a guest kept to its server, and a node the records drop cut off at once.

use bytes::Bytes;
use commonty_network::addr::NetId;
use commonty_network::packet::{addrs, make_udp, udp};
use commonty_network::rules::{Entry, Kind, Network, Role};
use commonty_network::{NetTrust, Router};
use commonty_transport::mem::Hub;
use commonty_transport::NodeKey;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

fn e(name: &str, owner: &str, k: u8, role: Role, hosted: bool) -> Entry {
    Entry { name: name.into(), owner: owner.into(), carrier: NodeKey([k; 32]), device: None, role, hosted }
}

fn member(with_laptop: bool) -> Network {
    let mut nodes = vec![e("db.blog", "alice", 1, Role::Full, true)];
    if with_laptop {
        nodes.push(e("laptop", "alice", 2, Role::Full, false));
    }
    Network::new(NetId::of("member", &[10; 32]), Kind::Member, "alice", nodes)
}

fn game() -> Network {
    Network::new(
        NetId::of("game", b"game/craft"),
        Kind::Game,
        "alice",
        vec![e("craft", "alice", 1, Role::Hub, true), e("pc", "gus", 3, Role::Spoke, false), e("laptop", "alice", 2, Role::Spoke, false)],
    )
}

fn router(hub: &Arc<Hub>, k: u8) -> Arc<Router> {
    let trust = NetTrust::new();
    let t = hub.node(NodeKey([k; 32]), trust.clone(), vec![commonty_network::ALPN.to_vec()]);
    let r = Router::new(t);
    trust.set(&r);
    tokio::spawn(r.clone().serve());
    r
}

fn v6(net: &Network, name: &str) -> IpAddr {
    net.nodes.iter().find(|n| n.name == name).unwrap().v6.into()
}

async fn next(port: &mut commonty_network::Port) -> Option<Bytes> {
    tokio::time::timeout(Duration::from_secs(1), port.rx.recv()).await.ok().flatten()
}

// sends until one arrives: the first packets wait on the dial
async fn deliver(from: &Arc<Router>, net: &NetId, node: &str, p: &[u8], to: &mut commonty_network::Port) -> Option<Bytes> {
    for _ in 0..5 {
        from.send(net, node, Bytes::copy_from_slice(p));
        if let Some(b) = next(to).await {
            return Some(b);
        }
    }
    None
}

#[tokio::test]
async fn device_to_vm_names_and_removal() {
    let hub = Hub::new();
    let (bx, laptop) = (router(&hub, 1), router(&hub, 2));
    let nets = vec![member(true), game()];
    bx.set(nets.clone());
    laptop.set(nets.clone());
    let m = member(true);
    let mut db = bx.attach(&m.id, "db.blog.alice").unwrap();
    let mut lp = laptop.attach(&m.id, "laptop.alice").unwrap();
    assert!(laptop.attach(&m.id, "db.blog.alice").is_none(), "a node is attached only where it runs");

    let p = make_udp(v6(&m, "laptop"), 4000, v6(&m, "db.blog"), 5432, b"hi").unwrap();
    let got = deliver(&laptop, &m.id, "laptop.alice", &p, &mut db).await.expect("delivered");
    assert_eq!(udp(&got).unwrap().2, b"hi");
    let back = make_udp(v6(&m, "db.blog"), 5432, v6(&m, "laptop"), 4000, b"ho").unwrap();
    let got = deliver(&bx, &m.id, "db.blog.alice", &back, &mut lp).await.expect("answered");
    assert_eq!(udp(&got).unwrap().2, b"ho");

    // a source that is not the sender's own is dropped
    let spoofed = make_udp("fd00::1".parse().unwrap(), 4000, v6(&m, "db.blog"), 5432, b"x").unwrap();
    laptop.send(&m.id, "laptop.alice", spoofed.into());
    assert!(next(&mut db).await.is_none());

    // the network's names, answered on the node
    let mut q = vec![0, 7, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for l in ["db", "blog", "internal"] {
        q.push(l.len() as u8);
        q.extend_from_slice(l.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 28, 0, 1]);
    let dq = make_udp(v6(&m, "laptop"), 5353, m.id.dns6().into(), 53, &q).unwrap();
    laptop.send(&m.id, "laptop.alice", dq.into());
    let a = next(&mut lp).await.expect("an answer");
    let (src, _) = addrs(&a).unwrap();
    assert_eq!(src, IpAddr::from(m.id.dns6()));
    let body = udp(&a).unwrap().2;
    let ip: [u8; 16] = body[body.len() - 16..].try_into().unwrap();
    assert_eq!(IpAddr::from(ip), v6(&m, "db.blog"));

    // the records drop the laptop: the box closes it and refuses its packets
    bx.set(vec![member(false)]);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!bx.connected(&NodeKey([2; 32])));
    laptop.send(&m.id, "laptop.alice", p.clone().into());
    assert!(next(&mut db).await.is_none());
}

#[tokio::test]
async fn strangers_and_guests() {
    let hub = Hub::new();
    let (bx, gus, laptop, stranger) = (router(&hub, 1), router(&hub, 3), router(&hub, 2), router(&hub, 9));
    let real = vec![member(true), game()];
    bx.set(real.clone());
    gus.set(real.clone());
    laptop.set(real.clone());
    let g = game();
    let mut craft = bx.attach(&g.id, "craft.alice").unwrap();
    let mut alice_on_game = laptop.attach(&g.id, "laptop.alice").unwrap();
    let mut pc = gus.attach(&g.id, "pc.gus").unwrap();

    // the guest reaches the server, and the server the guest
    let p = make_udp(v6(&g, "pc"), 1, v6(&g, "craft"), 25565, b"join").unwrap();
    assert!(deliver(&gus, &g.id, "pc.gus", &p, &mut craft).await.is_some());
    let p = make_udp(v6(&g, "craft"), 25565, v6(&g, "pc"), 1, b"ok").unwrap();
    assert!(deliver(&bx, &g.id, "craft.alice", &p, &mut pc).await.is_some());
    // but not another player
    let p = make_udp(v6(&g, "pc"), 1, v6(&g, "laptop"), 1, b"psst").unwrap();
    assert!(deliver(&gus, &g.id, "pc.gus", &p, &mut alice_on_game).await.is_none());

    // a stranger that puts itself on the network is refused by the others
    let mut forged = member(true);
    let mut entries: Vec<Entry> = forged.nodes.iter().map(|x| Entry { name: x.name.clone(), owner: x.owner.clone(), carrier: x.carrier, device: x.device, role: x.role, hosted: x.hosted }).collect();
    entries.push(e("intruder", "alice", 9, Role::Full, false));
    forged = Network::new(forged.id, forged.kind, &forged.label, entries);
    stranger.set(vec![forged.clone()]);
    let m = member(true);
    let mut db = bx.attach(&m.id, "db.blog.alice").unwrap();
    let p = make_udp(v6(&forged, "intruder"), 1, v6(&m, "db.blog"), 5432, b"let me in").unwrap();
    assert!(deliver(&stranger, &forged.id, "intruder.alice", &p, &mut db).await.is_none());
    assert!(!bx.connected(&NodeKey([9; 32])));
    // nor does a guest's device carry anything on alice's own network
    assert!(gus.attach(&m.id, "laptop.alice").is_none());
}

#[tokio::test]
async fn a_packet_for_a_node_with_no_port_wakes_it_once_a_while() {
    let hub = Hub::new();
    let (bx, gus) = (router(&hub, 1), router(&hub, 3));
    let real = vec![member(true), game()];
    bx.set(real.clone());
    gus.set(real.clone());
    let woken = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let w = woken.clone();
    bx.set_wake(Arc::new(move |node: &str| w.lock().unwrap().push(node.to_string())));
    let g = game();
    let mut pc = gus.attach(&g.id, "pc.gus").unwrap();
    // the server is asleep: nothing attached for craft.alice on the box
    let p = make_udp(v6(&g, "pc"), 1, v6(&g, "craft"), 25565, b"join").unwrap();
    for _ in 0..20 {
        gus.send(&g.id, "pc.gus", Bytes::copy_from_slice(&p));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(*woken.lock().unwrap(), ["craft.alice"], "once, however many packets come");
    // once its port is attached (the server woke), packets go to it and
    // wake nothing
    let mut craft = bx.attach(&g.id, "craft.alice").unwrap();
    tokio::time::sleep(commonty_network::router::WAKE_EVERY).await;
    assert!(deliver(&gus, &g.id, "pc.gus", &p, &mut craft).await.is_some());
    assert_eq!(woken.lock().unwrap().len(), 1);
    // its port gone again (asleep again), the next packet wakes it
    drop(craft);
    tokio::time::sleep(commonty_network::router::WAKE_EVERY).await;
    for _ in 0..5 {
        gus.send(&g.id, "pc.gus", Bytes::copy_from_slice(&p));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(*woken.lock().unwrap(), ["craft.alice", "craft.alice"]);
    // a packet the rules refuse wakes nothing: a stranger's
    let stranger = router(&hub, 9);
    stranger.set(real.clone());
    tokio::time::sleep(commonty_network::router::WAKE_EVERY).await;
    stranger.send(&g.id, "pc.gus", Bytes::copy_from_slice(&p));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(woken.lock().unwrap().len(), 2);
    assert!(next(&mut pc).await.is_none());
}

// The change-over (docs/design/network-locked.md): the laptop's packets come
// from its network key from now on. Its own key may still ask a box, by the
// other protocols, but no packet of it counts; removed, neither gets in
#[tokio::test]
async fn after_the_change_over_packets_count_from_the_network_key_alone() {
    let hub = Hub::new();
    let (bx, own, net_key) = (router(&hub, 1), router(&hub, 2), router(&hub, 5));
    let by = |carrier: u8| {
        let laptop = Entry { carrier: NodeKey([carrier; 32]), device: Some(NodeKey([2; 32])), ..e("laptop", "alice", 2, Role::Full, false) };
        Network::new(NetId::of("member", &[10; 32]), Kind::Member, "alice", vec![e("db.blog", "alice", 1, Role::Full, true), laptop])
    };
    let (before, after) = (by(2), by(5));
    assert_eq!(v6(&before, "laptop"), v6(&after, "laptop"), "no address moves");
    bx.set(vec![before.clone()]);
    // the old side goes on believing it carries the laptop
    own.set(vec![before.clone()]);
    net_key.set(vec![after.clone()]);
    let mut db = bx.attach(&before.id, "db.blog.alice").unwrap();
    let _a = own.attach(&before.id, "laptop.alice").unwrap();
    let _b = net_key.attach(&after.id, "laptop.alice").unwrap();
    let p = make_udp(v6(&after, "laptop"), 4000, v6(&after, "db.blog"), 5432, b"hi").unwrap();
    assert!(deliver(&own, &before.id, "laptop.alice", &p, &mut db).await.is_some());
    assert!(deliver(&net_key, &after.id, "laptop.alice", &p, &mut db).await.is_none(), "not yet its key");

    bx.set(vec![after.clone()]);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!bx.connected(&NodeKey([2; 32])), "the open connection ends");
    assert!(deliver(&own, &before.id, "laptop.alice", &p, &mut db).await.is_none());
    assert!(deliver(&net_key, &after.id, "laptop.alice", &p, &mut db).await.is_some());
    let (two, five) = (NodeKey([2; 32]), NodeKey([5; 32]));
    assert!(bx.knows(&two).is_some() && bx.device(&two));
    assert!(bx.knows(&five).is_some() && !bx.device(&five));

    // removed, with packets under way
    bx.set(vec![member(false)]);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!bx.connected(&five));
    assert!(deliver(&net_key, &after.id, "laptop.alice", &p, &mut db).await.is_none());
    assert!(bx.knows(&two).is_none() && bx.knows(&five).is_none());
}
