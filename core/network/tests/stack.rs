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
use tokio::net::{TcpListener, TcpStream};

fn network() -> Network {
    let node = |name: &str, k: u8| Entry { name: name.into(), owner: "alice".into(), carrier: NodeKey([k; 32]), role: Role::Full, hosted: k == 1 };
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
