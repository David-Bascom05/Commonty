// A connection of a protocol without datagrams keeps none: the heap is
// measured while real connections are sent many.

use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::{Kind, NodeKey, Peer, Roster, Transport};
use iroh::endpoint::presets;
use iroh::RelayMode;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        LIVE.fetch_add(new as isize - l.size() as isize, Ordering::Relaxed);
        unsafe { System.realloc(p, l, new) }
    }
}
#[global_allocator]
static A: Counting = Counting;

const ALPN: &[u8] = b"commonty/test/1";
const CONNECTIONS: usize = 8;
const EACH: usize = 6000;
// what one connection may hold after it
const MOST: isize = 64 << 10;

#[tokio::test(flavor = "multi_thread")]
async fn datagrams_nobody_reads_are_not_kept() {
    for size in [0, 1] {
        flooded(size).await;
    }
}

async fn flooded(size: usize) {
    let device = iroh::SecretKey::from_bytes(&[2; 32]);
    let roster = Roster::new();
    roster.set(NodeKey(*device.public().as_bytes()), Peer { kind: Kind::Device, name: "phone".into(), owner: "ann".into() });
    let mut c = Config::new([1; 32], roster);
    c.alpns = vec![ALPN.to_vec()];
    c.bind = vec!["127.0.0.1:0".parse().unwrap()];
    let on_box = IrohTransport::bind(c).await.unwrap();
    // the peer's own program, which sends what ours would not
    let peer = iroh::Endpoint::builder(presets::Minimal)
        .secret_key(device)
        .relay_mode(RelayMode::Disabled)
        .clear_address_lookup()
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0".parse::<std::net::SocketAddr>().unwrap())
        .unwrap()
        .bind()
        .await
        .unwrap();
    let at = iroh::EndpointAddr::new(iroh::PublicKey::from_bytes(&on_box.key().0).unwrap())
        .with_ip_addr(*on_box.addr().direct.iter().find(|a| a.ip().is_loopback()).unwrap());
    let mut held = vec![];
    for _ in 0..CONNECTIONS {
        let theirs = peer.connect(at.clone(), ALPN).await.unwrap();
        let ours = on_box.accept().await.unwrap();
        assert!(ours.max_datagram().is_none() && ours.send_datagram(vec![1].into()).is_err());
        held.push((theirs, ours));
    }
    let before = LIVE.load(Ordering::Relaxed);
    let sent: Vec<_> = held.iter().map(|(theirs, _)| {
        let c = theirs.clone();
        tokio::spawn(async move {
            for i in 0..EACH {
                c.send_datagram_wait(vec![7; size].into()).await.unwrap();
                // a few in a packet at most, or they would share it
                if i % 8 == 0 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
        })
    }).collect();
    for s in sent {
        s.await.unwrap();
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let each = (LIVE.load(Ordering::Relaxed) - before) / CONNECTIONS as isize;
    let came: u64 = held.iter().map(|(_, ours)| ours.heard().unwrap()).min().unwrap();
    eprintln!("{} KiB held for each connection by datagrams of {size}, after at least {came} packets of {EACH} datagrams", each >> 10);
    assert!(came > 300, "too few came to say: {came}");
    assert!(each < MOST, "{each} bytes held for each connection");
    // and it goes on being used for what it is for
    let (theirs, ours) = &held[0];
    let (mut s, _r) = theirs.open_bi().await.unwrap();
    s.write_all(b"hello").await.unwrap();
    let mut b = [0; 5];
    tokio::io::AsyncReadExt::read_exact(&mut ours.accept().await.unwrap().recv, &mut b).await.unwrap();
    assert_eq!(&b, b"hello");
    drop(held);
    peer.close().await;
    on_box.close().await;
}
