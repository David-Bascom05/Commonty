// The pieces of tests/network (a member's private network across two homes),
// one program, never on a box:
//   privnet relay <listen> <url> <cert.der>                a relay that serves anyone
//   privnet book <dir> [without-bob]                       the signed records
//   privnet box <seed> <book> <attach.sock> <relay-url> <cert.der>
//   privnet device <seed> <book> <relay-url> <cert.der> <out> [claim]
//   privnet forward <seed> <book> <relay-url> <cert.der> <listen> <name> <port>
//   privnet vm <attach.sock> <network-hex> <node> <netns> <tap>  inside the VM's netns
// The book is what the signed records say: the users log (an admin's
// signature stands in for the Worker's), each account's chain, the
// controller's placements. Boxes and devices check it, build the networks
// from it and take it again whenever the file changes. `claim` is a node
// that adds itself to alice's network, as a stranger would; `vm` is QEMU's
// side of a VM's link, a TAP device in a network namespace.
use base64::Engine;
use commonty_accounts_core::access::{act, new_access, Kind as AccessKind, Op};
use commonty_accounts_core::org::Role as OrgRole;
use commonty_accounts_guests::{Grant, Guest, Guests};
use commonty_network::book::{self, Placement, Records, Signed};
use commonty_network::records::{networks, Key, Org, Server};
use commonty_network::rules::{Entry, Network, Role};
use commonty_network::{NetTrust, Router};
use commonty_storage::account::{Account, Member};
use commonty_storage::keys::{GenKeys, Keys};
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::{NodeKey, Transport};
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CONTROLLER: [u8; 32] = [77; 32];
const ADMIN: [u8; 32] = [78; 32];
const LOG: &[u8] = b"commonty test users log\0";

fn seed_key(seed: &str) -> SigningKey {
    let n: u8 = seed.parse().expect("a seed is a small number");
    SigningKey::from_bytes(&[n; 32])
}

fn public(k: &SigningKey) -> [u8; 32] {
    k.verifying_key().to_bytes()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

#[derive(Serialize, Deserialize, Clone)]
struct PersonRec {
    account: String,
    name: String,
    guest: bool,
}

#[derive(Serialize, Deserialize, Clone)]
struct OrgRec {
    key: String,
    name: String,
    owner: String,
    members: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone)]
struct ServerRec {
    thing: String,
    invited: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Log {
    people: Vec<PersonRec>,
    orgs: Vec<OrgRec>,
    servers: Vec<ServerRec>,
    // (guest account, thing, inviter)
    grants: Vec<(String, String, String)>,
}

#[derive(Serialize, Deserialize)]
struct Book {
    log: String,
    sig: String,
    chains: Vec<String>,
    placements: Vec<Signed>,
}

fn key(s: &str) -> Key {
    let mut k = [0; 32];
    hex::decode_to_slice(s, &mut k).expect("a hex key");
    k
}

struct Person {
    master: u8,
    name: &'static str,
    guest: bool,
    devices: &'static [(&'static str, &'static str)],
}

const PEOPLE: &[Person] = &[
    Person { master: 11, name: "alice", guest: false, devices: &[("laptop", "21"), ("tablet", "25")] },
    Person { master: 12, name: "bob", guest: false, devices: &[("laptop", "22")] },
    Person { master: 13, name: "gus", guest: true, devices: &[("pc", "23")] },
];

fn account(master: u8) -> Key {
    Keys::from_master([master; 32]).owner()
}

fn chain(p: &Person) -> Account {
    let keys = Keys::from_master([p.master; 32]);
    let mut a = Account::new(keys.owner());
    let gen = GenKeys::from_secret([p.master; 32], &[2; 32]);
    let devices = p
        .devices
        .iter()
        .enumerate()
        .map(|(i, (name, seed))| Member { id: i as u64 + 1, name: name.to_string(), sign: public(&seed_key(seed)), seal: [5; 32] })
        .collect();
    a.append(keys.signer(), 1, keys.recovery_public(), devices, &gen, None, &[]).expect("a chain");
    a
}

fn make_book(dir: &str, without_bob: bool) {
    let alice = hex::encode(account(11));
    let org = hex::encode([30u8; 32]);
    let log = Log {
        people: PEOPLE
            .iter()
            .filter(|p| !(without_bob && p.name == "bob"))
            .map(|p| PersonRec { account: hex::encode(account(p.master)), name: p.name.into(), guest: p.guest })
            .collect(),
        orgs: vec![OrgRec { key: org.clone(), name: "acme".into(), owner: alice.clone(), members: vec![hex::encode(account(12))] }],
        servers: vec![ServerRec { thing: "game/craft".into(), invited: vec![] }],
        grants: vec![(hex::encode(account(13)), "game/craft".into(), alice.clone())],
    };
    let log = serde_json::to_string(&log).unwrap();
    let mut m = LOG.to_vec();
    m.extend_from_slice(log.as_bytes());
    let sig = hex::encode(SigningKey::from_bytes(&ADMIN).sign(&m).to_bytes());
    let controller = SigningKey::from_bytes(&CONTROLLER);
    let place = |owner: &str, name: &str, kind: &str, seed: &str, thing: &str| {
        book::sign(
            &controller,
            &Placement {
                owner: owner.into(),
                name: name.into(),
                kind: kind.into(),
                carrier: hex::encode(public(&seed_key(seed))),
                thing: thing.into(),
                until: now() + 24 * 3600,
                seq: now(),
                gone: false,
            },
        )
    };
    let b = Book {
        log,
        sig,
        chains: PEOPLE.iter().map(|p| base64::engine::general_purpose::STANDARD.encode(chain(p).encode())).collect(),
        placements: vec![
            place(&alice, "db.blog", "database", "1", ""),
            place(&alice, "replica.blog", "database", "2", ""),
            place(&alice, "craft", "game-server", "2", "game/craft"),
            place(&org, "ci", "computer", "1", ""),
        ],
    };
    let tmp = format!("{dir}/book.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(&b).unwrap()).unwrap();
    std::fs::rename(tmp, format!("{dir}/book.json")).unwrap();
    let nets = networks(&book::facts(&TestRecords::check(&b).unwrap(), &controller.verifying_key(), &b.placements, now()));
    let mut ids = String::new();
    for n in &nets {
        ids += &format!("{}-{:?} {}\n", n.label, n.kind, hex::encode(n.id.0));
    }
    std::fs::write(format!("{dir}/ids"), ids).unwrap();
}

struct TestRecords {
    log: Log,
    devices: HashMap<Key, Vec<(String, NodeKey)>>,
}

impl TestRecords {
    fn check(b: &Book) -> Option<TestRecords> {
        let mut m = LOG.to_vec();
        m.extend_from_slice(b.log.as_bytes());
        let mut sig = [0u8; 64];
        hex::decode_to_slice(&b.sig, &mut sig).ok()?;
        VerifyingKey::from_bytes(&public(&SigningKey::from_bytes(&ADMIN))).ok()?.verify_strict(&m, &ed25519_dalek::Signature::from_bytes(&sig)).ok()?;
        let log: Log = serde_json::from_str(&b.log).ok()?;
        let mut devices = HashMap::new();
        for c in &b.chains {
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(c) else { continue };
            let Ok(a) = Account::decode(&bytes) else { continue };
            if a.valid() {
                devices.insert(a.owner, a.devices().iter().map(|d| (d.name.clone(), NodeKey(d.sign))).collect());
            }
        }
        Some(TestRecords { log, devices })
    }
}

impl Records for TestRecords {
    fn people(&self) -> Vec<(Key, String, bool)> {
        self.log.people.iter().map(|p| (key(&p.account), p.name.clone(), p.guest)).collect()
    }
    fn devices(&self, account: &Key) -> Vec<(String, NodeKey)> {
        self.devices.get(account).cloned().unwrap_or_default()
    }
    fn orgs(&self) -> Vec<Org> {
        let live: Vec<Key> = self.people().iter().map(|p| p.0).collect();
        self.log
            .orgs
            .iter()
            .map(|o| {
                let owner = key(&o.owner);
                let mut a = new_access(owner, AccessKind::Work, 0);
                for m in o.members.iter().map(|m| key(m)).filter(|m| live.contains(m)) {
                    let _ = act(&mut a, &owner, &Op::Add(m, OrgRole::Member), 1, &[]);
                }
                Org { key: key(&o.key), name: o.name.clone(), access: a }
            })
            .collect()
    }
    fn servers(&self) -> Vec<Server> {
        self.log.servers.iter().map(|s| Server { thing: s.thing.clone(), managers: vec![], invited: s.invited.iter().map(|k| key(k)).collect() }).collect()
    }
    fn guests(&self) -> Guests {
        let people = self.log.people.iter().filter(|p| p.guest);
        Guests {
            guests: people.map(|p| Guest { key: key(&p.account), name: p.name.clone(), joined: 0 }).collect(),
            grants: self.log.grants.iter().map(|(g, t, by)| Grant { guest: key(g), thing: t.clone(), by: key(by), at: 0 }).collect(),
            invites: vec![],
            now: now(),
        }
    }
}

fn load(path: &str) -> Option<Vec<Network>> {
    let b: Book = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let r = TestRecords::check(&b)?;
    let c = SigningKey::from_bytes(&CONTROLLER).verifying_key();
    Some(networks(&book::facts(&r, &c, &b.placements, now())))
}

// a node that puts itself on alice's network, as no record says
fn claim(mut nets: Vec<Network>, me: NodeKey) -> Vec<Network> {
    let alice = commonty_network::addr::NetId::of("member", &account(11));
    for n in nets.iter_mut().filter(|n| n.id == alice) {
        let mut entries: Vec<Entry> = n.nodes.iter().map(|x| Entry { name: x.name.clone(), owner: x.owner.clone(), carrier: x.carrier, role: x.role, hosted: x.hosted }).collect();
        entries.push(Entry { name: "intruder".into(), owner: "alice".into(), carrier: me, role: Role::Full, hosted: false });
        *n = Network::new(n.id, n.kind, &n.label, entries);
    }
    if !nets.iter().any(|n| n.id == alice) {
        nets.push(Network::new(alice, commonty_network::rules::Kind::Member, "alice", vec![Entry { name: "intruder".into(), owner: "alice".into(), carrier: me, role: Role::Full, hosted: false }]));
    }
    nets
}

// takes the book again whenever it changes
fn watch(router: Arc<Router>, path: String, claiming: bool) {
    tokio::spawn(async move {
        let mut last = None;
        let mut said = String::new();
        loop {
            let m = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if m != last {
                last = m;
                if let Some(mut nets) = load(&path) {
                    if claiming {
                        nets = claim(nets, router.key());
                    }
                    router.set(nets);
                    eprintln!("book taken");
                }
            }
            let s = format!("refused {}", router.refused.load(std::sync::atomic::Ordering::Relaxed));
            if s != said {
                eprintln!("{s}");
                said = s;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    });
}

async fn node(seed: &str, relay_url: &str, cert: &str) -> (Arc<Router>, Arc<IrohTransport>) {
    let trust = NetTrust::new();
    let mut c = Config::new(seed_key(seed).to_bytes(), trust.clone());
    c.alpns = vec![commonty_network::ALPN.to_vec()];
    c.relays = vec![relay_url.to_string()];
    c.relay_roots = vec![std::fs::read(cert).unwrap()];
    c.bind = vec![([0, 0, 0, 0], 0).into(), (std::net::Ipv6Addr::UNSPECIFIED, 0).into()];
    let t = IrohTransport::bind(c).await.unwrap();
    let router = Router::new(t.clone());
    trust.set(&router);
    let online = t.online(Duration::from_secs(10)).await;
    eprintln!("node {} online {online}", t.key());
    (router, t)
}

struct OpenAll;

impl commonty_transport::relay::Admit for OpenAll {
    fn admit<'a>(&'a self, _: &'a NodeKey, _: Option<String>) -> futures_util::future::BoxFuture<'a, bool> {
        Box::pin(async { true })
    }
}

async fn run_relay(listen: &str, url: &str, cert_out: &str) {
    let host = url.trim_start_matches("https://").split(':').next().unwrap().to_string();
    let cert = rcgen::generate_simple_self_signed(vec![host]).unwrap();
    std::fs::write(cert_out, cert.cert.der()).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::from(rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()));
    let tls = rustls::ServerConfig::builder_with_provider(iroh::tls::default_provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert.der().clone()], key)
        .unwrap();
    let listener = std::net::TcpListener::bind(listen).unwrap();
    let qad = std::net::SocketAddr::new(listener.local_addr().unwrap().ip(), 7842);
    let _relay = commonty_transport::relay::Relay::spawn_tls(listener, tls, Some(qad), url, Arc::new(OpenAll), 0).await.unwrap();
    println!("relay ready");
    std::future::pending::<()>().await;
}

async fn run_box(a: &[String]) {
    let (seed, book, attach, relay_url, cert) = (&a[0], &a[1], &a[2], &a[3], &a[4]);
    let (router, _t) = node(seed, relay_url, cert).await;
    watch(router.clone(), book.clone(), false);
    tokio::spawn(router.clone().serve());
    let _ = std::fs::remove_file(attach);
    let l = tokio::net::UnixListener::bind(attach).unwrap();
    println!("box ready");
    let r = router.clone();
    tokio::spawn(async move {
        let mut said = String::new();
        loop {
            let s: Vec<String> = ["21", "22", "23", "24", "25"].iter().filter(|s| r.connected(&NodeKey(public(&seed_key(s))))).map(|s| s.to_string()).collect();
            let s = format!("connected [{}]", s.join(","));
            if s != said {
                eprintln!("{s}");
                said = s;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    });
    commonty_network::vm::serve_attach(router, l).await;
}

async fn run_device(a: &[String]) {
    let (seed, book, relay_url, cert, out) = (&a[0], &a[1], &a[2], &a[3], &a[4]);
    let claiming = a.get(5).is_some_and(|s| s == "claim");
    let (router, _t) = node(seed, relay_url, cert).await;
    let mut nets = load(book).expect("a book");
    if claiming {
        nets = claim(nets, router.key());
    }
    router.set(nets.clone());
    watch(router.clone(), book.clone(), claiming);
    tokio::spawn(router.clone().serve());
    let mut lines = String::new();
    for (i, (id, node)) in router.local_nodes().into_iter().enumerate() {
        let name = format!("pn{seed}x{i}");
        let n = nets.iter().find(|n| n.id == id).unwrap();
        commonty_network::tun::create(&name, None, n, &node).unwrap();
        let fd = commonty_network::tun::open(&name).unwrap();
        let port = router.attach(&id, &node).unwrap();
        let x = n.nodes.iter().find(|x| x.key() == node).unwrap();
        lines += &format!("{}-{:?} {name} {} {} {}\n", n.label, n.kind, x.v6, x.v4.map(|a| a.to_string()).unwrap_or("-".into()), id.dns6());
        let r = router.clone();
        tokio::spawn(async move {
            let e = commonty_network::tun::run(r, port, fd).await;
            eprintln!("{name} ended: {e:?}");
        });
    }
    std::fs::write(out, lines).unwrap();
    println!("device ready");
    std::future::pending::<()>().await;
}

async fn run_forward(a: &[String]) {
    let (seed, book, relay_url, cert, listen, name, port) = (&a[0], &a[1], &a[2], &a[3], &a[4], &a[5], &a[6]);
    let (router, _t) = node(seed, relay_url, cert).await;
    router.set(load(book).expect("a book"));
    watch(router.clone(), book.clone(), false);
    tokio::spawn(router.clone().serve());
    let (id, node) = router.local_nodes().into_iter().find(|(id, _)| *id == commonty_network::addr::NetId::of("member", &account(11))).expect("on alice's network");
    let stack = commonty_network::userspace::Stack::start(router.clone(), router.attach(&id, &node).unwrap()).unwrap();
    let ip = stack.resolve(name).expect("the name resolves");
    let l = tokio::net::TcpListener::bind(listen.as_str()).await.unwrap();
    println!("forward ready {name} {ip}");
    stack.forward(l, (ip, port.parse().unwrap()).into()).await;
}

// QEMU's side of the link, on a TAP device in this network namespace
fn run_vm(a: &[String]) {
    let (attach, net, node, ns, tap) = (&a[0], &a[1], &a[2], &a[3], &a[4]);
    let mut id = [0u8; 32];
    hex::decode_to_slice(net, &mut id).unwrap();
    let (set, link) = commonty_network::vm::request(std::path::Path::new(attach), &commonty_network::addr::NetId(id), node).expect("attached");
    let tap_name = tap.clone();
    let tap = open_tap(&tap_name);
    let ip = |args: &[&str]| assert!(std::process::Command::new("ip").args(args).status().unwrap().success(), "ip {args:?}");
    ip(&["link", "set", "lo", "up"]);
    ip(&["link", "set", &tap_name, "address", &set.mac, "mtu", &set.mtu.to_string(), "up"]);
    ip(&["-6", "addr", "add", &set.v6, "dev", &tap_name, "nodad"]);
    if let Some(v4) = &set.v4 {
        ip(&["addr", "add", v4, "dev", &tap_name]);
    }
    std::fs::create_dir_all(format!("/etc/netns/{ns}")).unwrap();
    std::fs::write(format!("/etc/netns/{ns}/resolv.conf"), format!("nameserver {}\n", set.dns[0])).unwrap();
    println!("vm ready {} {}", set.v6, set.v4.clone().unwrap_or_default());
    let mut tap_r = std::fs::File::from(tap);
    let mut tap_w = tap_r.try_clone().unwrap();
    let mut s_r = std::os::unix::net::UnixStream::from(link);
    let mut s_w = s_r.try_clone().unwrap();
    let up = std::thread::spawn(move || {
        let mut buf = vec![0u8; 65536];
        while let Ok(n) = tap_r.read(&mut buf) {
            if s_w.write_all(&(n as u32).to_be_bytes()).is_err() || s_w.write_all(&buf[..n]).is_err() {
                break;
            }
        }
    });
    let mut len = [0u8; 4];
    let mut buf = vec![0u8; 65536];
    while s_r.read_exact(&mut len).is_ok() {
        let n = u32::from_be_bytes(len) as usize;
        if n > buf.len() || s_r.read_exact(&mut buf[..n]).is_err() {
            break;
        }
        let _ = tap_w.write(&buf[..n]);
    }
    eprintln!("link closed");
    let _ = up.join();
}

fn open_tap(name: &str) -> OwnedFd {
    #[repr(C)]
    struct IfReq {
        name: [u8; 16],
        flags: libc::c_short,
        _pad: [u8; 22],
    }
    let fd = unsafe { libc::open(c"/dev/net/tun".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    assert!(fd >= 0, "open tun");
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut req = IfReq { name: [0; 16], flags: 0x0002 | 0x1000, _pad: [0; 22] };
    req.name[..name.len()].copy_from_slice(name.as_bytes());
    assert!(unsafe { libc::ioctl(fd.as_raw_fd(), 0x400454ca as _, &mut req) } >= 0, "TUNSETIFF");
    fd
}

fn main() {
    let _ = Arc::unwrap_or_clone(iroh::tls::default_provider()).install_default();
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_writer(std::io::stderr).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("vm") {
        return run_vm(&args[1..]);
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    match args.first().map(String::as_str) {
        Some("relay") => rt.block_on(run_relay(&args[1], &args[2], &args[3])),
        Some("book") => make_book(&args[1], args.get(2).is_some_and(|a| a == "without-bob")),
        Some("box") => rt.block_on(run_box(&args[1..])),
        Some("device") => rt.block_on(run_device(&args[1..])),
        Some("forward") => rt.block_on(run_forward(&args[1..])),
        _ => eprintln!("privnet relay|book|box|device|forward|vm ..."),
    }
}
