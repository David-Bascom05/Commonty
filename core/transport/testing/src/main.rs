// The pieces of tests/transport/nat (the VM test across two NATs), one
// program in four parts, never on a box:
//   nat relay <listen> <url> <cert.der> <box-seed>...   a relay on a box, self-signed
//   nat cf <listen>                                     the Cloudflare relay, counting frames
//   nat box <seed> <peer-seed> <relay-url> <cert.der> <cf-url> <addr-file>
//   nat fetch <seed> <box-seed> <addr-file> <relay-url> <cert.der> <cf-url>
// A box serves its owner's space over the transport and through the
// Cloudflare stand-in; fetch, on the other box, writes and reads a blob there
// as the owner (its node key is its own box key, checked against the other
// box's records) and prints how the bytes went and how many frames the
// Cloudflare stand-in carried.
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::keys::Keys;
use commonty_storage_net::config::owner_signer;
use commonty_storage_net::link::{roster_of, serve, BoxTrust, Link, ALPN, PORT};
use commonty_storage_net::relay_gate::RelayGate;
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::relay;
use commonty_storage_net::wire::hex;
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::{NodeAddr, NodeKey, Roster, Transport};
use ed25519_dalek::SigningKey;
use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio_tungstenite::tungstenite::Message;

const OWNER_MASTER: [u8; 32] = [9; 32];

fn box_key(seed: &str) -> SigningKey {
    let n: u8 = seed.parse().expect("a seed is a small number");
    SigningKey::from_bytes(&[n; 32])
}

fn public(k: &SigningKey) -> [u8; 32] {
    k.verifying_key().to_bytes()
}

fn main() {
    let _ = Arc::unwrap_or_clone(iroh::tls::default_provider()).install_default();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rt = tokio::runtime::Runtime::new().unwrap();
    match args.first().map(String::as_str) {
        Some("relay") => rt.block_on(run_relay(&args[1], &args[2], &args[3], &args[4..])),
        Some("cf") => rt.block_on(run_cf(&args[1])),
        Some("box") => run_box(&rt, &args[1..]),
        Some("fetch") => fetch(&rt, &args[1..]),
        _ => eprintln!("nat relay|cf|box|fetch ..."),
    }
}

async fn run_relay(listen: &str, url: &str, cert_out: &str, seeds: &[String]) {
    let host = url.trim_start_matches("https://").split(':').next().unwrap().to_string();
    let cert = rcgen::generate_simple_self_signed(vec![host]).unwrap();
    std::fs::write(cert_out, cert.cert.der()).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::from(rustls::pki_types::PrivatePkcs8KeyDer::from(
        cert.signing_key.serialize_der(),
    ));
    let tls = rustls::ServerConfig::builder_with_provider(iroh::tls::default_provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert.der().clone()], key)
        .unwrap();
    let boxes = Roster::new();
    boxes.replace(roster_of(
        &seeds.iter().map(|s| (format!("box{s}"), public(&box_key(s)))).collect::<Vec<_>>(),
    ));
    let listener = std::net::TcpListener::bind(listen).unwrap();
    let qad = std::net::SocketAddr::new(listener.local_addr().unwrap().ip(), 7842);
    let _relay = commonty_transport::relay::Relay::spawn_tls(listener, tls, Some(qad), url, RelayGate::new(boxes, None), 0)
        .await
        .unwrap();
    println!("relay ready");
    std::future::pending::<()>().await;
}

// The storage Worker's relay as boxes see it: a box dials out and proves its
// key once (`connect_url`); senders post frames to /relay/send/<box>; each
// is counted. GET /count says how many.
async fn run_cf(listen: &str) {
    let l = tokio::net::TcpListener::bind(listen).await.unwrap();
    type Waiting = Arc<Mutex<HashMap<u32, tokio::sync::oneshot::Sender<Vec<u8>>>>>;
    type Boxes = Arc<Mutex<HashMap<String, (tokio::sync::mpsc::Sender<Message>, Waiting)>>>;
    let boxes: Boxes = Default::default();
    let frames = Arc::new(AtomicUsize::new(0));
    let ids = Arc::new(AtomicU64::new(1));
    println!("cf ready");
    loop {
        let (s, _) = l.accept().await.unwrap();
        let (boxes, frames, ids) = (boxes.clone(), frames.clone(), ids.clone());
        tokio::spawn(async move {
            let mut peek = [0u8; 512];
            let n = s.peek(&mut peek).await.unwrap_or(0);
            let head = String::from_utf8_lossy(&peek[..n]).to_string();
            if head.starts_with("GET /relay/connect") {
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                let me = path.split("box=").nth(1).and_then(|r| r.split('&').next()).unwrap_or("").to_string();
                let Ok(ws) = tokio_tungstenite::accept_async(s).await else { return };
                let (mut tx, mut rx) = ws.split();
                let (out, mut outq) = tokio::sync::mpsc::channel::<Message>(16);
                let waiting: Waiting = Default::default();
                boxes.lock().unwrap().insert(me, (out, waiting.clone()));
                tokio::spawn(async move {
                    while let Some(m) = outq.recv().await {
                        if tx.send(m).await.is_err() {
                            break;
                        }
                    }
                });
                while let Some(Ok(m)) = rx.next().await {
                    if let Message::Binary(b) = m {
                        if b.len() >= 4 {
                            let id = u32::from_le_bytes(b[..4].try_into().unwrap());
                            if let Some(w) = waiting.lock().unwrap().remove(&id) {
                                let _ = w.send(b[4..].to_vec());
                            }
                        }
                    }
                }
                return;
            }
            let mut r = BufReader::new(s);
            let mut line = String::new();
            r.read_line(&mut line).await.unwrap_or(0);
            let mut len = 0;
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).await.unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; len];
            let _ = r.read_exact(&mut body).await;
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let answer = if path == "/count" {
                frames.load(Ordering::SeqCst).to_string().into_bytes()
            } else if let Some(to) = path.strip_prefix("/relay/send/") {
                frames.fetch_add(1, Ordering::SeqCst);
                let found = boxes.lock().unwrap().get(to).cloned();
                match found {
                    Some((out, waiting)) => {
                        let id = ids.fetch_add(1, Ordering::SeqCst) as u32;
                        let (tx, rx) = tokio::sync::oneshot::channel();
                        waiting.lock().unwrap().insert(id, tx);
                        let mut msg = id.to_le_bytes().to_vec();
                        msg.extend_from_slice(&body);
                        let _ = out.send(Message::Binary(msg.into())).await;
                        tokio::time::timeout(Duration::from_secs(60), rx).await.ok().and_then(|r| r.ok()).unwrap_or_default()
                    }
                    None => vec![],
                }
            } else {
                vec![]
            };
            let status = if answer.is_empty() { "503 Unavailable" } else { "200 OK" };
            let mut s = r.into_inner();
            let _ = s
                .write_all(format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", answer.len()).as_bytes())
                .await;
            let _ = s.write_all(&answer).await;
        });
    }
}

fn node(rt: &tokio::runtime::Runtime, key: &SigningKey, trust: Arc<dyn commonty_transport::Trust>, relay_url: &str, cert: &str, serving: bool) -> Arc<IrohTransport> {
    let mut c = Config::new(key.to_bytes(), trust);
    if serving {
        c.alpns = vec![ALPN.to_vec()];
    }
    c.relays = vec![relay_url.to_string()];
    c.relay_roots = vec![std::fs::read(cert).unwrap()];
    // both families, as a box binds them: iroh sends some IPv4 probes as
    // IPv4-mapped IPv6 addresses
    c.bind = vec![([0, 0, 0, 0], PORT).into(), (std::net::Ipv6Addr::UNSPECIFIED, PORT).into()];
    let t = rt.block_on(IrohTransport::bind(c)).unwrap();
    // the relay may not answer (when the test has stopped it)
    let online = rt.block_on(t.online(Duration::from_secs(10)));
    // what the node learnt of itself: with the relay's address discovery,
    // the address its NAT gives it
    std::thread::sleep(Duration::from_secs(2));
    eprintln!("node {} online {online}: {}", t.key(), t.addr().spec());
    t
}

fn run_box(rt: &tokio::runtime::Runtime, a: &[String]) {
    let (seed, peer, relay_url, cert, cf, addr_file) = (&a[0], &a[1], &a[2], &a[3], &a[4], &a[5]);
    let key = box_key(seed);
    let keys = Keys::from_master(OWNER_MASTER);
    let dir = tempfile::TempDir::new().unwrap();
    let store = Arc::new(DirStore::create(dir.path()).unwrap());
    let peer_key = public(&box_key(peer));
    let server = Arc::new(PieceServer::new(store, key.clone(), &[keys.owner()], &[peer_key], &[], 1 << 30));
    let boxes = Roster::new();
    boxes.replace(roster_of(&[(format!("box{peer}"), peer_key)]));
    let t = node(rt, &key, Arc::new(BoxTrust { boxes, servers: vec![server.clone()] }), relay_url, cert, true);
    rt.spawn(serve(t.clone(), server.clone()));
    rt.spawn(relay(server, key.clone(), cf.clone()));
    let addr = t.addr();
    std::fs::write(addr_file, addr.spec()).unwrap();
    println!("box {} ready at {}", hex(&public(&key)), addr.spec());
    rt.block_on(std::future::pending::<()>());
}

fn fetch(rt: &tokio::runtime::Runtime, a: &[String]) {
    let (seed, target, addr_file, relay_url, cert, cf) = (&a[0], &a[1], &a[2], &a[3], &a[4], &a[5]);
    let key = box_key(seed);
    let target_key = public(&box_key(target));
    let boxes = Roster::new();
    boxes.replace(roster_of(&[(format!("box{target}"), target_key)]));
    let t = node(rt, &key, boxes, relay_url, cert, false);
    let link = Link::new(rt.handle().clone());
    link.set(t);
    let spec = std::fs::read_to_string(addr_file).unwrap();
    let mut to = NodeAddr::parse(NodeKey(target_key), spec.trim()).unwrap();
    // the relay, as fleet.json names it for every node
    to.relays = vec![relay_url.clone()];
    let keys = Keys::from_master(OWNER_MASTER);
    let owner = owner_signer(&keys);
    let remote = Arc::new(
        RemoteStore::new(target_key, Arc::new(owner), vec![Route::Net(to), Route::Relay(cf.clone())])
            .with_link(link.clone()),
    );
    let space = Scoped::new(remote.clone() as Arc<dyn PieceStore>, &keys.owner());
    let data: Vec<u8> = (0..(4usize << 20)).map(|i| (i * 7 % 251) as u8).collect();
    let name = format!("index/{}", std::process::id());
    std::thread::sleep(Duration::from_millis(1100));
    space.put(&name, &data).unwrap();
    assert_eq!(space.get(&name).unwrap(), data);
    // a connection starts through the relay and moves to a punched path when
    // one opens: given thirty seconds, then the bytes go once more
    for _ in 0..60 {
        if matches!(link.path(&NodeKey(target_key)), Some(commonty_transport::Path::Direct(_))) {
            break;
        }
        let _ = space.exists(&name);
        std::thread::sleep(Duration::from_millis(500));
    }
    assert_eq!(space.get(&name).unwrap(), data);
    let path = match (remote.route_used(), link.path(&NodeKey(target_key))) {
        (Some(Route::Net(_)), Some(commonty_transport::Path::Direct(a))) => format!("direct {a}"),
        (Some(Route::Net(_)), Some(commonty_transport::Path::Relayed(u))) => format!("relayed {u}"),
        (Some(Route::Relay(_)), _) => "cloudflare".into(),
        other => format!("unknown {other:?}"),
    };
    println!("fetched {} bytes, path {path}", data.len());
}
