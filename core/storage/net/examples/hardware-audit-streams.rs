//! Linux audit probe: incomplete storage frames, no disk I/O.
//! RSS includes both client/server and MemTransport pipes; this is not real QUIC.
use commonty_storage_net::{disks::Handle, link};
use commonty_transport::{Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tokio::io::AsyncWriteExt;
struct Sink(AtomicUsize);
impl Handle for Sink {
    fn handle(&self, _: &[u8]) -> Vec<u8> {
        self.0.fetch_add(1, Ordering::Relaxed);
        vec![]
    }
}
fn rss() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find(|l| l.starts_with("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap()
}
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let roster = Roster::new();
    let a = NodeKey([1; 32]);
    let b = NodeKey([2; 32]);
    for (key, kind) in [(a, Kind::Device), (b, Kind::Box)] {
        roster.set(
            key,
            Peer {
                kind,
                name: String::new(),
                owner: String::new(),
            },
        );
    }
    let hub = commonty_transport::mem::Hub::new();
    let server = hub.node(b, roster.clone(), vec![link::ALPN.to_vec()]);
    let client = hub.node(a, roster, vec![]);
    let sink = Arc::new(Sink(AtomicUsize::new(0)));
    let task = tokio::spawn(link::serve(server, sink.clone()));
    let conn = client.dial(&NodeAddr::new(b), link::ALPN).await.unwrap();
    let payload = vec![7u8; 1 << 20];
    let base = rss();
    let mut held = Vec::new();
    for i in 1..=64 {
        let mut s = conn.open().await.unwrap();
        if let Err(error) = s.send.write_all(&payload).await {
            println!("admission stopped at stream {i}: {error}; retained_streams={} delta_kib={}", held.len(), rss().saturating_sub(base));
            break;
        }
        held.push(s);
        if [1, 16, 32, 64].contains(&i) {
            tokio::task::yield_now().await;
            println!(
                "open_streams={i} rss_kib={} delta_kib={} handled={}",
                rss(),
                rss().saturating_sub(base),
                sink.0.load(Ordering::Relaxed)
            );
        }
    }
    println!(
        "Retained {} incomplete streams; maximum frame remains {} MiB",
        held.len(),
        commonty_storage_net::wire::MOST_FRAME >> 20
    );
    drop(held);
    conn.close("audit complete");
    task.abort();
}
