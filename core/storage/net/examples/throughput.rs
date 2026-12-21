// How fast pieces go straight and through the relay, on this machine:
//   node workers/storage/serve.mjs (with BOXES naming the box key below, and
//   RELAY_SCALE=1000: the relay's caps would stop a measurement)
//   cargo run --release --example throughput -- http://127.0.0.1:8787
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::Keys;
use commonty_storage_net::config::owner_signer;
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::{direct, relay};
use commonty_storage_net::wire::hex;
use ed25519_dalek::SigningKey;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() {
    // ring, as everywhere here (rustls 0.23.48 marks it for lacking post-quantum key exchange)
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let relay_url = std::env::args()
        .nth(1)
        .unwrap_or("http://127.0.0.1:8787".into());
    let dir = tempfile::TempDir::new().unwrap();
    let keys = Keys::from_master([9; 32]);
    let owner = owner_signer(&keys);
    let boxkey = SigningKey::from_bytes(&[3; 32]);
    eprintln!(
        "owner {} box {}",
        hex(&keys.owner()),
        hex(&boxkey.verifying_key().to_bytes())
    );
    let store = Arc::new(DirStore::create(dir.path()).unwrap());
    let server = Arc::new(PieceServer::new(
        store,
        boxkey.clone(),
        &[keys.owner()],
        &[],
        &[],
        1 << 30,
    ));
    let rt = tokio::runtime::Runtime::new().unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    rt.spawn(direct(listener, server.clone(), boxkey.clone()));
    rt.spawn(relay(server, boxkey.clone(), relay_url.clone()));
    std::thread::sleep(Duration::from_secs(2));
    let pk = boxkey.verifying_key().to_bytes();
    for (label, route) in [
        ("direct", Route::Direct(format!("http://{addr}"))),
        ("relay", Route::Relay(relay_url.clone())),
    ] {
        let r = RemoteStore::new(pk, Arc::new(owner.clone()), vec![route]);
        for size in [1usize << 20, 8 << 20] {
            let data: Vec<u8> = (0..size).map(|i| (i * 31 % 251) as u8).collect();
            let rounds = (64 << 20) / size;
            let t = Instant::now();
            for i in 0..rounds {
                r.put(&format!("index/t{i}"), &data).unwrap();
            }
            let put = t.elapsed();
            let t = Instant::now();
            for i in 0..rounds {
                assert_eq!(r.get(&format!("index/t{i}")).unwrap().len(), size);
            }
            let get = t.elapsed();
            let mb = (rounds * size) as f64 / 1e6;
            println!(
                "{label:6} {:>2} MiB blobs: put {:6.1} MB/s, get {:6.1} MB/s",
                size >> 20,
                mb / put.as_secs_f64(),
                mb / get.as_secs_f64()
            );
        }
    }
}
