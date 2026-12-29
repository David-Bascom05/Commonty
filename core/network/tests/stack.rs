// The app's own network stack end to end over the in-process transport: a
// connection from a device to a computer's port, as `commonty computer ssh`
// and a forwarded port make one. How fast it carries, and how soon a letter
// typed comes back.

use commonty_network::addr::NetId;
use commonty_network::rules::{Entry, Kind, Network, Role};
use commonty_network::userspace::Stack;
use commonty_network::{NetTrust, Router};
use commonty_transport::mem::Hub;
use commonty_transport::NodeKey;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

fn network() -> Network {
    let node = |name: &str, k: u8| Entry { name: name.into(), owner: "alice".into(), carrier: NodeKey([k; 32]), device: None, role: Role::Full, hosted: k == 1 };
    Network::new(NetId::of("member", &[10; 32]), Kind::Member, "alice", vec![node("dev", 1), node("laptop", 2)])
}

fn router(hub: &Arc<Hub>, k: u8) -> Arc<Router> {
    let trust = NetTrust::new();
    let r = Router::new(hub.node(NodeKey([k; 32]), trust.clone(), vec![commonty_network::ALPN.to_vec()]));
    trust.set(&r);
    tokio::spawn(r.clone().serve());
    r.set(vec![network()]);
    r
}

// what is said to port 22 of the computer, answered by `with`
async fn connected<F: std::future::Future<Output = ()> + Send + 'static>(with: impl Fn(TcpStream) -> F + Send + 'static) -> (TcpStream, Vec<Arc<Stack>>) {
    let there = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = there.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((s, _)) = there.accept().await {
            tokio::spawn(with(s));
        }
    });
    let hub = Hub::new();
    let (bx, laptop) = (router(&hub, 1), router(&hub, 2));
    let id = network().id;
    let computer = Stack::computer(bx.clone(), bx.attach(&id, "dev.alice").unwrap(), 22, at).unwrap();
    let stack = Stack::start(laptop.clone(), laptop.attach(&id, "laptop.alice").unwrap()).unwrap();
    let here = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let to = (stack.resolve("dev.alice.internal").unwrap(), 22).into();
    let s = TcpStream::connect(here.local_addr().unwrap()).await.unwrap();
    s.set_nodelay(true).unwrap();
    tokio::spawn(stack.clone().forward(here, to));
    (s, vec![computer, stack])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flood_comes_whole_and_soon() {
    const MOST: usize = 5_000_000;
    let (mut s, _on) = connected(|mut s| async move {
        let b: Vec<u8> = (0..MOST).map(|i| (i / 7) as u8).collect();
        s.write_all(&b).await.unwrap();
        s.shutdown().await.unwrap();
    }).await;
    let from = Instant::now();
    let mut got = Vec::new();
    let r = tokio::time::timeout(Duration::from_secs(20), s.read_to_end(&mut got)).await;
    println!("{} bytes in {:?}", got.len(), from.elapsed());
    assert!(r.is_ok(), "{} of {MOST} bytes in {:?}", got.len(), from.elapsed());
    assert!(got.len() == MOST && got.iter().enumerate().all(|(i, b)| *b == (i / 7) as u8));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_letter_comes_back_at_once() {
    let (mut s, _on) = connected(|mut s| async move {
        let mut b = [0u8; 64];
        while let Ok(n) = s.read(&mut b).await {
            if n == 0 || s.write_all(&b[..n]).await.is_err() {
                break;
            }
        }
    }).await;
    let mut b = [0u8; 1];
    let mut took = vec![];
    for i in 0..41u8 {
        let from = Instant::now();
        s.write_all(&[i]).await.unwrap();
        s.read_exact(&mut b).await.unwrap();
        assert_eq!(b[0], i);
        took.push(from.elapsed());
        tokio::time::sleep(Duration::from_millis(60)).await; // nothing else on its way
    }
    took.remove(0); // the way there made first
    took.sort();
    println!("half within {:?}, all within {:?}", took[20], took[39]);
    assert!(took[20] < Duration::from_millis(15), "half took {:?} or more", took[20]);
}

// a server of datagrams on the computer's port 19132: what it says to each
// one it gets, as (from which of its ports, what)
async fn datagrams(says: impl Fn(u16, &[u8]) -> Vec<(u16, Vec<u8>)> + Send + 'static) -> (Arc<Router>, Arc<Stack>, std::net::SocketAddr) {
    use commonty_network::packet::{addrs, make_udp, split, udp, Join, Joined};
    let hub = Hub::new();
    let (bx, laptop) = (router(&hub, 1), router(&hub, 2));
    let id = network().id;
    let mut port = bx.attach(&id, "dev.alice").unwrap();
    tokio::spawn(async move {
        // large ones in two both ways, as the computer's own system does it
        let (mut join, mut id_of) = (Join::default(), 0);
        while let Some(p) = port.rx.recv().await {
            let p = match join.take(&p) {
                Joined::Whole => p,
                Joined::Now(p) => p.into(),
                Joined::Kept => continue,
            };
            let (Some((src, dst)), Some((sport, 19132, b))) = (addrs(&p), udp(&p)) else { continue };
            for (from, b) in says(sport, b) {
                id_of += 1;
                for p in split(make_udp(dst, from, src, sport, &b).unwrap(), id_of) {
                    bx.send(&id, "dev.alice", p.into());
                }
            }
        }
    });
    let stack = Stack::start(laptop.clone(), laptop.attach(&id, "laptop.alice").unwrap()).unwrap();
    let here = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let at = here.local_addr().unwrap();
    let to = (stack.resolve("dev.alice.internal").unwrap(), 19132).into();
    tokio::spawn(stack.clone().forward_udp(here, to));
    (laptop, stack, at)
}

async fn program(at: std::net::SocketAddr) -> UdpSocket {
    let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    s.connect(at).await.unwrap();
    s
}

async fn answer(s: &UdpSocket) -> Vec<u8> {
    let mut b = vec![0u8; 2000];
    let n = tokio::time::timeout(Duration::from_secs(10), s.recv(&mut b)).await.expect("an answer").unwrap();
    b.truncate(n);
    b
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_programs_datagrams_come_back_whole_to_it_alone() {
    let (_laptop, _on, at) = datagrams(|_, b| vec![(19132, b.to_vec())]).await;
    let (a, b) = (program(at).await, program(at).await);
    // empty, small, the largest one packet takes, and in two: Valve's games
    // send up to 1300 bytes
    for n in [0usize, 1, 700, commonty_network::packet::MTU - 48, commonty_network::packet::MTU - 47, 1300, commonty_network::packet::UDP_MOST] {
        a.send(&vec![1u8; n]).await.unwrap();
        b.send(&vec![2u8; n]).await.unwrap();
        assert_eq!(answer(&a).await, vec![1u8; n]);
        assert_eq!(answer(&b).await, vec![2u8; n]);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_address_forwarded_to_answers() {
    // first from another port of the same computer, then from the right one
    let (_laptop, _on, at) = datagrams(|_, _| vec![(4444, b"not asked".to_vec()), (19132, b"asked".to_vec())]).await;
    let a = program(at).await;
    a.send(b"hi").await.unwrap();
    assert_eq!(answer(&a).await, b"asked");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_datagram_too_large_is_dropped_whole_and_the_next_goes() {
    let (_laptop, _on, at) = datagrams(|_, b| vec![(19132, b.to_vec())]).await;
    let a = program(at).await;
    a.send(&vec![7u8; commonty_network::packet::UDP_MOST + 1]).await.unwrap();
    a.send(&[7u8; 9000]).await.unwrap();
    a.send(b"next").await.unwrap();
    assert_eq!(answer(&a).await, b"next");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_program_too_many_takes_the_place_of_the_longest_silent() {
    // each is told the port it has on the network
    let (_laptop, _on, at) = datagrams(|sport, _| vec![(19132, sport.to_be_bytes().to_vec())]).await;
    let mut all = vec![];
    for _ in 0..commonty_network::userspace::UDP_PROGRAMS + 1 {
        let p = program(at).await;
        p.send(b"hi").await.unwrap();
        let port = answer(&p).await;
        all.push((p, port));
    }
    // the last ones keep theirs, the first begins again with a new one
    let (last, had) = all.last().unwrap();
    last.send(b"hi").await.unwrap();
    assert_eq!(&answer(last).await, had);
    let (first, had) = &all[0];
    first.send(b"hi").await.unwrap();
    assert_ne!(&answer(first).await, had);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forward_ends_with_its_stack() {
    let hub = Hub::new();
    let laptop = router(&hub, 2);
    let id = network().id;
    let stack = Stack::start(laptop.clone(), laptop.attach(&id, "laptop.alice").unwrap()).unwrap();
    let to = (stack.resolve("dev.alice.internal").unwrap(), 22).into();
    let tcp = tokio::spawn(stack.clone().forward(TcpListener::bind("127.0.0.1:0").await.unwrap(), to));
    let udp = tokio::spawn(stack.forward_udp(UdpSocket::bind("127.0.0.1:0").await.unwrap(), to));
    // joined another way: the node's port is taken from the stack
    let _port = laptop.attach(&id, "laptop.alice").unwrap();
    let ended = async { tokio::join!(tcp, udp) };
    let (tcp, udp) = tokio::time::timeout(Duration::from_secs(10), ended).await.expect("both end");
    tcp.unwrap();
    udp.unwrap();
}

// A device's names are those of every network it is on (dns.rs), and a forward
// takes the stack that answers: each only for what is on its own network
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stack_answers_for_its_own_network_alone() {
    let node = |name: &str, owner: &str, k: u8, role| Entry { name: name.into(), owner: owner.into(), carrier: NodeKey([k; 32]), device: None, role, hosted: k == 1 };
    let game = Network::new(NetId::of("game", b"arena"), Kind::Game, "bob", vec![node("arena", "bob", 1, Role::Hub), node("laptop", "alice", 2, Role::Spoke)]);
    let laptop = router(&Hub::new(), 2);
    laptop.set(vec![network(), game.clone()]);
    let on = |id: &NetId| Stack::start(laptop.clone(), laptop.attach(id, "laptop.alice").unwrap()).unwrap();
    let (hers, his) = (on(&network().id), on(&game.id));
    let has = |s: &Stack, n: &Network, name: &str| s.resolve(name).is_some_and(|ip| n.nodes.iter().any(|x| ip == x.v6));
    assert!(has(&hers, &network(), "dev.alice.internal") && hers.resolve("arena.bob.internal").is_none());
    assert!(has(&his, &game, "arena.bob.internal") && his.resolve("dev.alice.internal").is_none());
    // the laptop itself is on both
    assert!(has(&hers, &network(), "laptop.alice.internal") && has(&his, &game, "laptop.alice.internal"));
}
