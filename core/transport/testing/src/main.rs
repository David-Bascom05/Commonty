// The pieces of tests/transport/nat (the VM test across two NATs), one
// program in four parts, never on a box:
//   nat relay <listen> <url> <cert.der> <box-seed|owner>...   a relay on a box, self-signed
//   nat cf <listen>                                     the Cloudflare relay, counting frames
//   nat box <seed> <peer-seed> <relay-url> <cert.der> <cf-url> <addr-file>
//   nat fetch <seed> <box-seed> <addr-file> <relay-url> <cert.der> <cf-url>
//   nat relaybox <seed> <peer-seed> <cf-url> <members-file> <dir>
//   nat check <seed> <box-seed> <spec-file>
//   nat fetchp <seed> <box-seed> <addr-file> <spec-file> <cf-url>
//   nat stranger|member <spec-file> [once]
//   nat guest <spec-file> [once]                        and once as the same key showing nothing
//   nat guests                                          the line the relay box's <dir>/guests holds
//   nat feed <box-seed> <addr-file> <relay-url> <cert.der> <cf-url> <rounds>
//   nat copies <seed> <seeds,comma> <relay-url> <cert.der> <dir>
// copies (tests/transport/copies, docs/design/addresses.md, Copies across
// homes) is one box as the storage box runs its copies: it signs its record
// and room, notes where the others' connections come from (homes), places a
// stand-in public site ("site", answered on 127.0.0.1:8080 with the box's
// name) from the book, beats to the other copy over the transport, and is a
// front door on port 7495. The test carries the books between the boxes (in
// <dir>/book.json out, <dir>/in.json in): no Worker, no controller.
// The relay box (docs/design/transport.md, Members-only relay addresses)
// asks its router to map the relay's ports, offers the relay it got, and
// serves the fleet's boxes, members' devices by their chain (the users log
// read from <members-file>, one "owner root" hex pair a line) and guests'
// devices by theirs, while <dir>/guests has them on a server. check, from a box of another home, reaches it from outside
// and tells it so; then it is a relay, and its address discovery and
// relaying are what the others use.
// A box serves its owner's space over the transport and through the
// Cloudflare stand-in; fetch, on the other box, writes and reads a blob there
// as the owner (its node key is its own box key, checked against the other
// box's records) and prints how the bytes went and how many frames the
// Cloudflare stand-in carried. feed, on the other box as the owner's
// device, follows the owner's space on the box's live change feed and
// writes there: how long from each write's start to its signal.
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::keys::Keys;
use commonty_storage_net::config::owner_signer;
use commonty_storage_net::link::{roster_of, BoxTrust, Link, ALPN, PORT};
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
        Some("feed") => feed(&rt, &args[1..]),
        Some("relaybox") => relay_box(&rt, &args[1..]),
        Some("check") => check(&rt, &args[1..]),
        Some("fetchp") => fetch_pinned(&rt, &args[1..]),
        Some("stranger") => as_stranger(&rt, &args[1]),
        Some("member") => as_member(&rt, &args[1], args.get(2).is_some_and(|a| a == "once")),
        Some("owner") => {
            let o = hex::encode(Keys::from_master(OWNER_MASTER).owner());
            println!("{o} {o}");
        }
        Some("guest") => as_guest(&rt, &args[1], args.get(2).is_some()),
        Some("guests") => println!("{} {}", hex(&guest_chain().owner), hex(&public(&box_key(GUEST)))),
        Some("copies") => copies(&rt, &args[1..]),
        _ => eprintln!("nat relay|cf|box|fetch|relaybox|check|fetchp|stranger|member|guest|guests ..."),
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
    // "owner": the owner's device, admitted as a member's device is by its
    // chain (the relay box's own test checks that rule)
    boxes.replace(roster_of(
        &seeds
            .iter()
            .map(|s| match s.as_str() {
                "owner" => ("owner".to_string(), public(&owner_signer(&Keys::from_master(OWNER_MASTER)))),
                s => (format!("box{s}"), public(&box_key(s))),
            })
            .collect::<Vec<_>>(),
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
    // where it listens, for a caller that asked for any free port (:0)
    println!("cf listening {}", l.local_addr().unwrap());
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
        c.alpns = vec![ALPN.to_vec(), commonty_feed::ALPN.to_vec()];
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
    // the live change feed, as the storage box runs it: told of each change
    // stored, devices let follow by the box's own read rule
    let hub = {
        let _in = rt.enter();
        commonty_feed::Hub::new(NodeKey(public(&key)), Arc::new(commonty_storage_net::feed::BoxGate { servers: vec![server.clone()] }), None, None)
    };
    server.set_feed(hub.clone());
    let t = node(rt, &key, Arc::new(BoxTrust { boxes, servers: vec![server.clone()] }), relay_url, cert, true);
    rt.spawn(commonty_storage_net::link::serve_with(t.clone(), server.clone(), None, Some(hub)));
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

// The owner's device on the other side of both NATs follows the owner's
// space at the box (by the owner's key, which the box's read rule lets
// follow) while another device of the account writes `rounds` small index
// entries there (a box does not tell a device of its own change); each
// write's signal is timed from the write's start, so the time holds the
// write's way there, the box storing it and the signal's way back
fn feed(rt: &tokio::runtime::Runtime, a: &[String]) {
    use commonty_feed::follow::Space;
    use commonty_feed::{Event, Follower, FollowerConfig};
    let (target, addr_file, relay_url, cert, cf, rounds) = (&a[0], &a[1], &a[2], &a[3], &a[4], a[5].parse::<usize>().unwrap());
    let target_key = public(&box_key(target));
    let keys = Keys::from_master(OWNER_MASTER);
    let owner = owner_signer(&keys);
    let boxes = Roster::new();
    boxes.replace(roster_of(&[(format!("box{target}"), target_key)]));
    let t = node(rt, &owner, boxes, relay_url, cert, false);
    let link = Link::new(rt.handle().clone());
    link.set(t.clone());
    let spec = std::fs::read_to_string(addr_file).unwrap();
    let mut to = NodeAddr::parse(NodeKey(target_key), spec.trim()).unwrap();
    to.relays = vec![relay_url.clone()];
    let space_as = |signer: SigningKey| {
        let remote = RemoteStore::new(target_key, Arc::new(signer), vec![Route::Net(to.clone()), Route::Relay(cf.clone())]).with_link(link.clone());
        Scoped::new(Arc::new(remote) as Arc<dyn PieceStore>, &keys.owner())
    };
    space_as(owner.clone()).put(commonty_storage::account::ACCOUNT, &chain().encode()).unwrap();
    let space = space_as(box_key(MEMBER_DEVICE));
    let prefix = format!("o/{}/", hex::encode(keys.owner()));
    let (tx, rx) = std::sync::mpsc::channel();
    let signer = owner.clone();
    let cfg = FollowerConfig {
        me: public(&owner),
        seal: [0; 32],
        push: vec![],
        sign: Arc::new(move |m| ed25519_dalek::Signer::sign(&signer, m).to_bytes()),
        readers: Arc::new(|_, _| None),
    };
    let follower = Follower::start(rt.handle(), t, vec![to], vec![Space { prefix: prefix.clone(), reader: None }], cfg, Arc::new(move |e| {
        let _ = tx.send((std::time::Instant::now(), e));
    }));
    let started = std::time::Instant::now();
    while follower.connected().is_none() {
        assert!(started.elapsed() < Duration::from_secs(60), "never followed the box");
        std::thread::sleep(Duration::from_millis(50));
    }
    // one write first, so the path has settled before the timed ones
    space.put("index/feed-warm", b"warm").unwrap();
    std::thread::sleep(Duration::from_secs(1));
    while rx.try_recv().is_ok() {}
    let mut times = Vec::new();
    for i in 0..rounds {
        let t0 = std::time::Instant::now();
        space.put(&format!("index/feed-{i}"), b"x").unwrap();
        let put = t0.elapsed();
        let signal = loop {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok((at, Event::Changed { prefix: p, .. })) if p == prefix => break at.duration_since(t0),
                Ok(_) => continue,
                Err(_) => panic!("no signal for write {i} within 5 s"),
            }
        };
        println!("feed write {i}: stored in {} ms, signalled {} ms after it began", put.as_millis(), signal.as_millis());
        times.push(signal);
        std::thread::sleep(Duration::from_millis(300));
    }
    times.sort();
    let path = match link.path(&NodeKey(target_key)) {
        Some(commonty_transport::Path::Direct(a)) => format!("direct {a}"),
        Some(commonty_transport::Path::Relayed(u)) => format!("relayed {u}"),
        other => format!("unknown {other:?}"),
    };
    println!("feed path {path}");
    println!("feed median {} ms worst {} ms over {rounds}", times[times.len() / 2].as_millis(), times[times.len() - 1].as_millis());
}

// the users log as a file the test edits: "owner root" a line
struct FileRoots(String);

impl commonty_storage_net::removed::RootSource for FileRoots {
    fn roots(&self) -> Result<std::collections::BTreeMap<[u8; 32], [u8; 32]>, String> {
        let text = std::fs::read_to_string(&self.0).map_err(|e| e.to_string())?;
        let k = |s: &str| -> Result<[u8; 32], String> { hex::decode(s).ok().and_then(|b| b.try_into().ok()).ok_or_else(|| format!("not a key: {s}")) };
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| {
                let (o, r) = l.split_once(' ').ok_or("not a pair")?;
                Ok((k(o.trim())?, k(r.trim())?))
            })
            .collect()
    }
    fn allows(&self, _storage: &[u8; 32], _purpose: commonty_accounts_core::policy::Purpose, _now: u64) -> Result<bool, String> {
        self.roots().map(|_| true)
    }
}

// the member's account: one device, seed 50
const MEMBER_DEVICE: &str = "50";
const GUEST: &str = "60";

// the box's records of guests as a file the test edits: "account device" a
// line, each with a server of some member's (kept.rs and storage-net's own
// tests make them from real records)
struct FileGuests(std::path::PathBuf);

impl FileGuests {
    fn lines(&self) -> Vec<(String, [u8; 32])> {
        let text = std::fs::read_to_string(&self.0).unwrap_or_default();
        text.lines().filter_map(|l| l.split_once(' ')).filter_map(|(a, d)| Some((a.to_string(), hex::decode(d.trim()).ok()?.try_into().ok()?))).collect()
    }
}

impl commonty_storage_net::relay_gate::Guests for FileGuests {
    fn shows(&self, chain: &commonty_storage::account::Account) -> bool {
        self.lines().iter().any(|(a, _)| *a == hex(&chain.owner))
    }
    fn devices(&self) -> std::collections::HashSet<[u8; 32]> {
        self.lines().into_iter().map(|(_, d)| d).collect()
    }
}

fn chain_of(master: [u8; 32], device: &str) -> commonty_storage::account::Account {
    use commonty_storage::account::{Account, Member};
    let keys = Keys::from_master(master);
    let mut a = Account::new(keys.owner());
    let gen = commonty_storage::keys::GenKeys::from_secret([1; 32], &[2; 32]);
    a.append(keys.signer(), 1, keys.recovery_public(), vec![Member { id: 1, name: "phone".into(), sign: public(&box_key(device)), seal: [5; 32] }], &gen, None, &[])
        .unwrap();
    a
}

fn chain() -> commonty_storage::account::Account {
    chain_of(OWNER_MASTER, MEMBER_DEVICE)
}

// a guest's own account, which no member's list has
fn guest_chain() -> commonty_storage::account::Account {
    chain_of([8; 32], GUEST)
}

fn spec_of(file: &str) -> commonty_transport::RelaySpec {
    commonty_transport::RelaySpec::parse(std::fs::read_to_string(file).unwrap().trim()).expect("a relay spec")
}

fn relay_box(rt: &tokio::runtime::Runtime, a: &[String]) {
    use commonty_storage_net::relay_check::{own_alias, tend, RelayRole, RelaySet, Running, CHECK_ALPN, RELAY_TCP, RELAY_UDP};
    use commonty_transport::relay::{Mapping, Relay, RelayCert};
    let (seed, peer, cf, members, dir) = (&a[0], &a[1], &a[2], &a[3], std::path::PathBuf::from(&a[4]));
    let key = box_key(seed);
    let me = NodeKey(public(&key));
    let keys = Keys::from_master(OWNER_MASTER);
    let store_dir = tempfile::TempDir::new().unwrap();
    let store = Arc::new(DirStore::create(store_dir.path()).unwrap());
    let peer_key = public(&box_key(peer));
    let server = Arc::new(PieceServer::new(store, key.clone(), &[keys.owner()], &[peer_key], &[], 1 << 30));
    let boxes = Roster::new();
    // itself too: its own relay serves it
    boxes.replace(roster_of(&[(format!("box{peer}"), peer_key), (format!("box{seed}"), public(&key))]));
    let mut c = Config::new(key.to_bytes(), Arc::new(BoxTrust { boxes: boxes.clone(), servers: vec![server.clone()] }));
    c.alpns = vec![ALPN.to_vec(), CHECK_ALPN.to_vec()];
    c.bind = vec![([0, 0, 0, 0], PORT).into(), (std::net::Ipv6Addr::UNSPECIFIED, PORT).into()];
    let t = rt.block_on(IrohTransport::bind(c)).unwrap();
    rt.spawn(relay(server.clone(), key.clone(), cf.clone()));
    let gate = RelayGate::new(boxes, Some(Arc::new(commonty_storage_net::removed::RootGate::new(Box::new(FileRoots(members.clone())), 0))))
        .with_guests(Arc::new(FileGuests(dir.join("guests"))));
    let cert = RelayCert::load_or_make(&dir.join("tls")).unwrap();
    let peer_node = NodeKey(peer_key);
    let role = RelayRole::new(
        me,
        cert.clone(),
        3600,
        Box::new(move |k: &NodeKey| {
            if *k == me {
                Some("home1".into())
            } else if *k == peer_node {
                Some("home2".into())
            } else {
                None
            }
        }),
    );
    rt.spawn(commonty_storage_net::link::serve_with(t.clone(), server, Some(role.clone()), None));
    // whom the gate closes goes through the relay running then
    let current: Arc<Mutex<Option<std::sync::Weak<Relay>>>> = Default::default();
    let cur = current.clone();
    gate.on_kick(Arc::new(move |k| {
        println!("relay: kicked {k}");
        if let Some(r) = cur.lock().unwrap().as_ref().and_then(|w| w.upgrade()) {
            r.kick(k);
        }
    }));
    let again = gate.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        again.recheck();
    });
    let (t2, role2) = (t.clone(), role.clone());
    rt.block_on(async move {
        let mapping = Mapping::new(RELAY_TCP, RELAY_UDP);
        let set = RelaySet::default();
        let start = move |spec: &commonty_transport::RelaySpec| -> futures_util::future::BoxFuture<'static, Result<Relay, String>> {
            let urls = vec![spec.url.clone(), own_alias(cert.pin()).url];
            let (cert, gate) = (cert.clone(), gate.clone());
            Box::pin(async move {
                Relay::spawn_public(([0, 0, 0, 0], RELAY_TCP).into(), ([0, 0, 0, 0], RELAY_UDP).into(), &cert, &urls, gate, 0).await
            })
        };
        let mut running: Option<Running> = None;
        let mut last = None;
        loop {
            tend(&role2, &mapping, &t2, &set, None, &mut running, &start).await;
            *current.lock().unwrap() = running.as_ref().map(|r| Arc::downgrade(&r.relay));
            let rec = role2.record(commonty_storage_net::wire::now());
            if rec != last {
                match &rec {
                    Some((spec, ok)) => {
                        std::fs::write(dir.join("spec"), spec.to_string()).unwrap();
                        std::fs::write(dir.join("addr"), t2.addr().spec()).unwrap();
                        println!("relay {} {}", if *ok { "passed" } else { "offered" }, spec);
                    }
                    None => println!("relay none"),
                }
                last = rec;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}

fn pinned_node(rt: &tokio::runtime::Runtime, key: &SigningKey, trust: Arc<dyn commonty_transport::Trust>, spec: &commonty_transport::RelaySpec, relay_only: bool, token: Option<String>) -> Arc<IrohTransport> {
    let mut c = Config::new(key.to_bytes(), trust);
    c.pinned = vec![spec.clone()];
    c.relay_only = relay_only;
    c.relay_token = token;
    rt.block_on(IrohTransport::bind(c)).unwrap()
}

// a box of another home: the relay box reached from outside and told
fn check(rt: &tokio::runtime::Runtime, a: &[String]) {
    use commonty_storage_net::relay_check::{check_others, RelaySet};
    let (seed, target, spec_file) = (&a[0], &a[1], &a[2]);
    let key = box_key(seed);
    let target_key = public(&box_key(target));
    let spec = spec_of(spec_file);
    let boxes = Roster::new();
    boxes.replace(roster_of(&[(format!("box{target}"), target_key)]));
    // beside the box's own transport on this machine: any port
    let t = rt.block_on(IrohTransport::bind(Config::new(key.to_bytes(), boxes))).unwrap();
    let set = RelaySet::default();
    let passed = rt.block_on(check_others(
        t.clone(),
        &set,
        key.to_bytes(),
        Some("home2".into()),
        vec![(NodeKey(target_key), Some("home1".into()), spec)],
    ));
    println!("checked: {} reachable", passed.len());
    // what this node learns of its own address through the relay's address
    // discovery: the address its NAT gives it
    for _ in 0..60 {
        let direct = t.addr().direct;
        if let Some(a) = direct.iter().find(|a| a.ip().to_string().starts_with("20.0.0.")) {
            println!("qad {a}");
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    println!("qad none: {}", t.addr().spec());
}

fn fetch_pinned(rt: &tokio::runtime::Runtime, a: &[String]) {
    let (seed, target, addr_file, spec_file, cf) = (&a[0], &a[1], &a[2], &a[3], &a[4]);
    let key = box_key(seed);
    let target_key = public(&box_key(target));
    let boxes = Roster::new();
    boxes.replace(roster_of(&[(format!("box{target}"), target_key)]));
    let t = pinned_node(rt, &key, boxes, &spec_of(spec_file), false, None);
    let online = rt.block_on(t.online(Duration::from_secs(10)));
    eprintln!("node {} online {online}", t.key());
    let link = Link::new(rt.handle().clone());
    link.set(t);
    let spec = std::fs::read_to_string(addr_file).unwrap();
    let to = NodeAddr::parse(NodeKey(target_key), spec.trim()).unwrap();
    let keys = Keys::from_master(OWNER_MASTER);
    let remote = Arc::new(
        RemoteStore::new(target_key, Arc::new(owner_signer(&keys)), vec![Route::Net(to), Route::Relay(cf.clone())]).with_link(link.clone()),
    );
    let space = Scoped::new(remote.clone() as Arc<dyn PieceStore>, &keys.owner());
    let data: Vec<u8> = (0..(1usize << 20)).map(|i| (i * 7 % 251) as u8).collect();
    let name = format!("index/p{}", std::process::id());
    space.put(&name, &data).unwrap();
    assert_eq!(space.get(&name).unwrap(), data);
    let path = match (remote.route_used(), link.path(&NodeKey(target_key))) {
        (Some(Route::Net(_)), Some(commonty_transport::Path::Direct(a))) => format!("direct {a}"),
        (Some(Route::Net(_)), Some(commonty_transport::Path::Relayed(u))) => format!("relayed {u}"),
        (Some(Route::Relay(_)), _) => "cloudflare".into(),
        other => format!("unknown {other:?}"),
    };
    println!("fetched {} bytes, path {path}", data.len());
}

// a key no record names: the relay does not serve it
fn as_stranger(rt: &tokio::runtime::Runtime, spec_file: &str) {
    match rt.block_on(commonty_transport::relay::probe(&spec_of(spec_file), [99; 32])) {
        Ok(()) => println!("stranger admitted"),
        Err(e) => println!("stranger refused: {e}"),
    }
}

// a member's device, by its account chain; stays connected until stopped
fn as_member(rt: &tokio::runtime::Runtime, spec_file: &str, once: bool) {
    let token = commonty_storage_net::relay_gate::token(&chain().encode());
    let t = pinned_node(rt, &box_key(MEMBER_DEVICE), Roster::new(), &spec_of(spec_file), true, Some(token));
    println!("member {} online {}", t.key(), rt.block_on(t.online(Duration::from_secs(if once { 5 } else { 10 }))));
    if !once {
        rt.block_on(std::future::pending::<()>());
    }
}

// a guest's device, by its own account's chain; stays connected until
// stopped, or once, and then once more as the same key showing nothing
fn as_guest(rt: &tokio::runtime::Runtime, spec_file: &str, once: bool) {
    let (spec, guest) = (spec_of(spec_file), box_key(GUEST));
    let token = commonty_storage_net::relay_gate::token(&guest_chain().encode());
    let t = pinned_node(rt, &guest, Roster::new(), &spec, true, Some(token));
    println!("guest {} online {}", t.key(), rt.block_on(t.online(Duration::from_secs(if once { 5 } else { 10 }))));
    if !once {
        rt.block_on(std::future::pending::<()>());
    }
    rt.block_on(t.close());
    let bare = pinned_node(rt, &guest, Roster::new(), &spec, true, None);
    println!("bare guest online {}", rt.block_on(bare.online(Duration::from_secs(5))));
}

fn copies(rt: &tokio::runtime::Runtime, a: &[String]) {
    use commonty_storage_net::copies::{Copies, CopiesConfig, FleetService, Site};
    use commonty_storage_net::reach::{Book, Record};
    let (seed, seeds, relay_url, cert, dir) = (&a[0], &a[1], &a[2], &a[3], std::path::PathBuf::from(&a[4]));
    let key = box_key(seed);
    let me = public(&key);
    let all: Vec<(String, [u8; 32])> = seeds.split(',').map(|s| (format!("box{s}"), public(&box_key(s)))).collect();
    let boxes = Roster::new();
    boxes.replace(roster_of(&all));
    let mut c = Config::new(key.to_bytes(), boxes.clone());
    c.alpns = vec![commonty_storage_net::replica::ALPN.to_vec(), commonty_storage_net::front::ALPN.to_vec()];
    c.relays = vec![relay_url.to_string()];
    c.relay_roots = vec![std::fs::read(cert).unwrap()];
    c.bind = vec![([0, 0, 0, 0], PORT).into(), (std::net::Ipv6Addr::UNSPECIFIED, PORT).into()];
    let t = rt.block_on(IrohTransport::bind(c)).unwrap();
    let online = rt.block_on(t.online(Duration::from_secs(10)));
    std::thread::sleep(Duration::from_secs(2));
    eprintln!("node {} online {online}: {}", t.key(), t.addr().spec());
    let listed = Arc::new(commonty_storage_net::listed::Listed::new(
        all.iter().map(|(n, k)| commonty_storage_net::arbiter::FleetBox { name: n.clone(), key: *k, at: 1, tpm_sig: None, addrs: vec![], relay: None }).collect(),
    ));
    let cfg = CopiesConfig {
        fleet: vec![FleetService { name: "site".into(), want: 2, cpu_millis: 100, memory: 1 << 20, local: Some("127.0.0.1:8080".into()) }],
        sites: vec![Site { hosts: vec!["*".into()], service: "site".into() }],
        room: Some((4000, 8 << 30)),
        front: Some("0.0.0.0:7495".into()),
        ..CopiesConfig::default()
    };
    let copies = Copies::new(Arc::new(key.clone()), listed.clone(), cfg, vec![], Some(dir.clone()));
    let observer = Arc::new(commonty_storage_net::observe::Observer::new(me));
    let none: commonty_storage_net::replica::SignersOf = Arc::new(|_| None);
    let replicas = commonty_storage_net::replica::Replicas::new(copies.clone(), t.clone(), none, Some(dir.clone()));
    // the stand-in site: which box answered
    let name = format!("served by box{seed}\n");
    rt.spawn(async move {
        let l = tokio::net::TcpListener::bind("127.0.0.1:8080").await.unwrap();
        loop {
            let Ok((mut s, _)) = l.accept().await else { continue };
            let name = name.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{name}", name.len()).as_bytes()).await;
            });
        }
    });
    // what comes in: where it came from noted (homes), then answered
    {
        let (t, copies, replicas, observer) = (t.clone(), copies.clone(), replicas.clone(), observer.clone());
        rt.spawn(async move {
            while let Some(conn) = t.accept().await {
                if let commonty_transport::Path::Direct(at) = conn.path() {
                    observer.note(conn.key().0, at, commonty_storage_net::wire::now());
                }
                if conn.alpn() == commonty_storage_net::front::ALPN {
                    tokio::spawn(commonty_storage_net::front::answer(copies.clone(), conn));
                } else {
                    tokio::spawn(replicas.clone().answer(conn));
                }
            }
        });
    }
    rt.spawn(replicas.clone().beat());
    {
        let (copies, t) = (copies.clone(), t.clone() as Arc<dyn Transport>);
        rt.spawn(async move {
            let l = tokio::net::TcpListener::bind("0.0.0.0:7495").await.unwrap();
            commonty_storage_net::front::listen(l, copies, Some(t)).await
        });
    }
    println!("copies box{seed} ready");
    loop {
        // this box's record: its direct addresses, signed
        let at = commonty_storage_net::wire::now();
        let addrs: Vec<String> = t.addr().direct.iter().map(|a| format!("udp://{a}")).collect();
        let sig = ed25519_dalek::Signer::sign(&key, commonty_storage_net::arbiter::addrs_message(&me, at, &addrs).as_bytes()).to_bytes();
        listed.take_own(Record { key: me, addrs, addrs_at: at, addrs_sig: Some(sig), relay: None, room: None });
        listed.take_statements(observer.statements(at, &|m| ed25519_dalek::Signer::sign(&key, m).to_bytes()), vec![]);
        // the others' books, as the test carried them
        if let Ok(text) = std::fs::read(dir.join("in.json")) {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&text) {
                for b in v["books"].as_array().into_iter().flatten() {
                    listed.take_book(Book::from_json(b, &[0; 32], at));
                }
            }
        }
        let run = copies.round();
        let _ = std::fs::write(dir.join("book.json"), serde_json::to_vec(&listed.book().to_json()).unwrap());
        let _ = std::fs::write(dir.join("runs.json"), serde_json::to_vec(&run).unwrap());
        // a hello to every other box, so each sees where the others come from
        let book = listed.book();
        for (_, k) in all.iter().filter(|(_, k)| *k != me) {
            let addr = commonty_storage_net::replica::addr_of(&book, k);
            let t = t.clone();
            rt.spawn(async move {
                if let Ok(Ok(c)) = tokio::time::timeout(Duration::from_secs(5), t.dial(&addr, commonty_storage_net::replica::ALPN)).await {
                    if let Ok(mut s) = c.open().await {
                        let _ = s.send.write_all(b"{\"service\":\"hello\"}").await;
                        let _ = s.send.shutdown().await;
                        let mut b = Vec::new();
                        let _ = s.recv.read_to_end(&mut b).await;
                    }
                }
            });
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}
