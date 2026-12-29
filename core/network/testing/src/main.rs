// The pieces of tests/network (a member's private network across two homes),
// one program, never on a box:
//   privnet relay <listen> <url> <cert.der>              a relay that serves anyone
//   privnet issue <feed.sock> <dir>                      the records' sources, told to a box
//   privnet tell-early <feed.sock>                       a log page past any log, told every 2 s
//   privnet box <seed> <attach.sock> <feed.sock> <relay-url> <cert.der>
//   privnet device <seed> <relay-url> <cert.der> <out> [claim]
//   privnet forward <seed> <relay-url> <cert.der> <listen> <name> <port>
//   privnet vm <attach.sock> <network-hex> <node> <netns> <tap>  inside the VM's netns
//   privnet way ...                                      how fast it carries (way.rs)
// Nothing is placed by hand: `issue` is what the users Worker, members'
// devices and the controller say (a real users log, account chains and an
// access record from the Worker's own logic, the guests ledger under the
// names key, placements under the controller's key), handed to box1 on its
// feed socket as the control agent hands it placements. The boxes keep and
// check them as the storage service does (`kept::Keeper` on the feed's hub,
// the router following it), pass them to each other over the feed, and
// devices take them from the box they follow. `issue` goes on: a file
// `revoke` in its dir revokes alice's tablet (her newer chain), `remove`
// has an admin remove bob (the log's next page). `claim` is a node that
// adds itself to alice's network, as a stranger would; `vm` is QEMU's side
// of a VM's link, a TAP device in a network namespace.
mod way;

use commonty_accounts::transport::Local;
use commonty_accounts::Users;
use commonty_accounts_core::access::Kind as AccessKind;
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_feed::{Event, Follower, FollowerConfig, Gate, Hub};
use commonty_accounts_worker::guestbook::Act as GuestAct;
use commonty_control_worker::engine::{Config as EngineConfig, Engine};
use commonty_network::book;
use commonty_network::kept::{self, Keeper, Rec, Signers};
use commonty_network::records::Key;
use commonty_network::rules::{Entry as NetEntry, Network, Role};
use commonty_network::{NetTrust, Router};
use commonty_storage::account::{Account, Member};
use commonty_storage::keys::{GenKeys, Keys};
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::{Kind, NodeAddr, NodeKey, Peer, Transport, Trust};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CONTROLLER: [u8; 32] = [77; 32];
const NAMES: [u8; 32] = [78; 32];
const FLEET: [u8; 32] = [79; 32];
const BOXES: [&str; 2] = ["1", "2"];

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

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn signers() -> Signers {
    Signers {
        owner: public(&SigningKey::from_bytes(&FLEET)),
        admins: vec![admin().public_key().to_openssh().unwrap()],
        names: public(&SigningKey::from_bytes(&NAMES)),
        controller: public(&SigningKey::from_bytes(&CONTROLLER)),
    }
}

struct Person {
    master: u8,
    devices: Vec<(&'static str, &'static str)>,
}

impl Person {
    fn account(&self) -> SigningKey {
        SigningKey::from_bytes(&[self.master + 100; 32])
    }
    fn keys(&self) -> Keys {
        Keys::from_master([self.master; 32])
    }
    fn chain(&self, gen: u64) -> Account {
        let keys = self.keys();
        let mut a = Account::new(keys.owner());
        let mut g = 1;
        let mut all: Vec<(&str, &str)> = PEOPLE_ALL.iter().find(|p| p.0 == self.master).map(|p| p.1.to_vec()).unwrap_or_default();
        loop {
            let devices: Vec<Member> = all
                .iter()
                .enumerate()
                .map(|(i, (name, seed))| Member { id: i as u64 + 1, name: name.to_string(), sign: public(&seed_key(seed)), seal: [5; 32] })
                .collect();
            a.append(keys.signer(), g, keys.recovery_public(), devices, &GenKeys::from_secret([self.master; 32], &[g as u8; 32]), None, &[])
                .expect("a chain");
            if g >= gen {
                return a;
            }
            g += 1;
            all.retain(|(_, s)| self.devices.iter().any(|(_, d)| d == s));
        }
    }
}

// everyone's devices at first: alice's tablet goes at `revoke`
const PEOPLE_ALL: &[(u8, &[(&str, &str)])] =
    &[(11, &[("laptop", "21"), ("tablet", "25")]), (12, &[("laptop", "22")]), (13, &[("pc", "23")])];

fn people() -> Vec<Person> {
    PEOPLE_ALL
        .iter()
        .map(|(m, d)| Person { master: *m, devices: d.to_vec() })
        .collect()
}

fn names_act(u: &Users, signer: Key, action: Action) -> Act {
    let st = u.state().unwrap();
    Act::Names(Entry { signer, seq: Users::next_names_seq(&st, &signer), action, at: 0 })
}

// The controller as it runs (core/control/worker's engine): each box's
// agent asks it for its things' placements (`net-placements`, signed with
// the box's control key, naming its storage node key) and hands what it
// signs to the box's feed socket.
struct Controller {
    engine: Engine,
    config: EngineConfig,
}

// a box's control key at the controller (its agent's), not its node key
fn control_key(seed: &str) -> SigningKey {
    SigningKey::from_bytes(&[seed.parse::<u8>().unwrap() + 80; 32])
}

impl Controller {
    fn new() -> Controller {
        use commonty_control_worker::protocol::ResourceRequest;
        use commonty_control_worker::scheduler::{Lifecycle, Node};
        let t = now();
        let mut engine = Engine::new(1, t).unwrap();
        let none = || ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 1, named: vec![] };
        for (i, seed) in BOXES.iter().enumerate() {
            let id = i as u64 + 1;
            engine.state.nodes.insert(id, Node {
                id, epoch: 1, key: hex::encode(public(&control_key(seed))), name: format!("box{seed}"), endpoint: None, origins: Default::default(),
                legacy_home: Default::default(), architecture: "x86_64".into(), capabilities: vec![], capacity: none(), headroom: none(),
                installed: Default::default(), release: hex::encode([9; 32]), release_counter: 1, lifecycle: Lifecycle::Active, sequence: 0, seen: t,
                admission_backoff: 0, observed: Default::default(), report_minute: 0, reports: 0,
            });
        }
        let config = EngineConfig { fleet: hex::encode(public(&SigningKey::from_bytes(&FLEET))), controller: hex::encode(public(&SigningKey::from_bytes(&CONTROLLER))), epoch: 1 };
        Controller { engine, config }
    }

    fn place(&mut self, owner: &Key, name: &str, kind: &str, seed: &str) {
        self.engine.net.place(&hex::encode(owner), name, kind, &hex::encode(public(&control_key(seed))), now()).unwrap();
    }

    // what the box's agent is answered, as records for its feed socket
    fn ask(&mut self, seed: &str) -> Vec<Vec<u8>> {
        use commonty_control_worker::authority::{Challenge, ClientRequest};
        let by = control_key(seed);
        let signer = SigningKey::from_bytes(&CONTROLLER);
        let mut nonce = [0u8; 32];
        nonce[..8].copy_from_slice(&now().to_be_bytes());
        nonce[8] = seed.parse().unwrap();
        let req = |op: &str, nonce: String, payload: String, fleet: &str| {
            let mut r = ClientRequest { subject: hex::encode(public(&by)), nonce, expires: now() + 30, operation: op.into(), payload, signature: String::new() };
            r.signature = hex::encode(by.sign(&r.bytes(fleet).unwrap()).to_bytes());
            r
        };
        let r = req("challenge", hex::encode(nonce), "null".into(), &self.config.fleet);
        let c: Challenge = serde_json::from_str(&self.engine.client(&self.config, &r, None, "home", now(), &signer).unwrap().payload).unwrap();
        let ask = json!({ "carrier": hex::encode(public(&seed_key(seed))) }).to_string();
        let r = req("net-placements", c.nonce, ask, &self.config.fleet);
        let a: commonty_control_worker::network::Answer = serde_json::from_str(&self.engine.client(&self.config, &r, None, "home", now(), &signer).unwrap().payload).unwrap();
        a.placements.into_iter().map(|s| Rec::Placement(book::Signed { placement: s.placement, signature: s.signature }).encode()).collect()
    }
}

// The records' sources: the users Worker's logic, members' devices, the
// controller. Tells box1's feed socket everything, then each change.
// A page of a users log far past any log a box holds, told to a box again
// and again: early for good, and too early to check, so not held (the box
// asks for everything again)
fn run_tell_early(sock: &str) {
    let fleet = public(&SigningKey::from_bytes(&FLEET));
    let admins = signers().admins;
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = now();
    let u = Users::new(Box::new(local.clone()), fleet, admins);
    let act = names_act(&u, fleet, Action::Invite(public(&people()[0].account())));
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let alice = &people()[0];
    u.sign_up(&alice.account(), "alice", alice.keys().signer(), &seed_key("21"), None).unwrap();
    u.state().unwrap();
    let records = u.records();
    assert!(!records.is_empty(), "a log page holds records");
    let rec = Rec::Log { from: 1_000_000, records }.encode();
    println!("telling an early log page");
    loop {
        commonty_feed::local::tell_records(std::path::Path::new(sock), std::slice::from_ref(&rec));
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn run_issue(a: &[String]) {
    let (sock, dir) = (std::path::Path::new(&a[0]), std::path::Path::new(&a[1]));
    let fleet = public(&SigningKey::from_bytes(&FLEET));
    let admins = signers().admins;
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = now();
    local.service.lock().unwrap().set_names_key(SigningKey::from_bytes(&NAMES));
    let u = Users::new(Box::new(local.clone()), fleet, admins);
    u.set_names_key(Some(public(&SigningKey::from_bytes(&NAMES))));
    let mut ps = people();
    let (alice, bob, gus) = (ps[0].account(), ps[1].account(), ps[2].account());
    let _ = &mut ps;
    let dev = |seed: &str| seed_key(seed);
    // the admin invites alice, the fleet's first member; alice invites bob,
    // and invites gus as a guest (a member's link, no admin)
    let act = names_act(&u, fleet, Action::Invite(public(&alice)));
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let a = u.sign_up(&alice, "alice", ps[0].keys().signer(), &dev("21"), None).unwrap();
    u.invite(&a, &dev("21"), &public(&bob), None, None).unwrap();
    u.sign_up(&bob, "bob", ps[1].keys().signer(), &dev("22"), None).unwrap();
    let g = names_act(&u, a, Action::InviteGuest(public(&gus)));
    u.submit(vec![u.signed(&g, &dev("21"))], json!({})).unwrap();
    u.sign_up(&gus, "gus", ps[2].keys().signer(), &dev("23"), None).unwrap();
    // acme, alice's organisation, with bob a member
    let acme = u.found(&a, &dev("21"), "acme").unwrap();
    let record = u.access_create(&a, &dev("21"), &acme, AccessKind::Work).unwrap();
    let (_, next) = u.access_state(&record, &a, &dev("21")).unwrap();
    u.access_change(&record, next, &a, &dev("21"), &json!({"do": "add", "key": hex::encode(public(&bob)), "role": "member"})).unwrap();
    let access = u.access_read(&record, &a, &dev("21")).unwrap().changes;
    // gus may join alice's game server: her invite link, which he takes;
    // the users Worker orders both and signs the ledger with the names key
    let craft = commonty_accounts_guests::game_thing(&a, "craft");
    let secret = [44u8; 32];
    let token = commonty_accounts_guests::link_key(&secret).verifying_key().to_bytes();
    u.guest_step(&a, &dev("21"), &GuestAct::Invite { thing: craft, token: hex::encode(token) }).unwrap();
    let proof = commonty_accounts_guests::prove(&secret, &public(&gus));
    let ledger = u.guest_step(&public(&gus), &dev("23"), &GuestAct::Accept { token: hex::encode(token), name: "Gus".into(), proof: hex::encode(proof) }).unwrap();
    u.state().unwrap();
    let pages = kept::log_pages(&u.records());
    let head: Vec<Vec<u8>> = u.signed_head().map(|head| Rec::Head { head }.encode()).into_iter().collect();
    let chains: Vec<Vec<u8>> = ps.iter().map(|p| kept::chain_record(&p.chain(1))).collect();
    let mut recs = pages.clone();
    recs.extend(head.iter().cloned());
    recs.extend(chains.iter().cloned());
    recs.extend(kept::access_pages(&record, &access));
    recs.push(ledger.to_string().into_bytes());
    // the controller places alice's and acme's things; each box's agent asks
    let mut ctl = Controller::new();
    ctl.place(&a, "db.blog", "database", "1");
    ctl.place(&a, "replica.blog", "database", "2");
    ctl.place(&a, "craft", "game-server", "2");
    ctl.place(&acme, "ci", "computer", "1");
    recs.extend(ctl.ask("1"));
    recs.extend(ctl.ask("2"));
    let tell = |recs: &[Vec<u8>]| {
        // as the control agent and devices do: each record a datagram
        commonty_feed::local::tell_records(sock, recs);
        std::thread::sleep(Duration::from_millis(50));
    };
    // the networks' ids, as the test names them
    let k = Keeper::new(signers(), None);
    k.take(&recs, now());
    let mut ids = String::new();
    for n in k.networks(now()) {
        ids += &format!("{}-{:?} {}\n", n.label, n.kind, hex::encode(n.id.0));
    }
    std::fs::write(dir.join("ids"), ids).unwrap();
    // the worst order, once: the log's pages, then the account chains, then
    // (below) the head that counts their accounts. The chains are told this
    // once only, so a box that drops what comes before its log never has
    // them (network-vm, 2026-12-22)
    tell(&pages);
    tell(&chains);
    std::thread::sleep(Duration::from_secs(3));
    // the rest told again every few seconds until the box has it (a socket
    // not yet bound drops what is sent)
    let mut said: Vec<Vec<u8>> = recs.iter().filter(|r| !chains.contains(r)).cloned().collect();
    let (mut revoked, mut removed, mut unplaced) = (false, false, false);
    println!("issued {}", recs.len());
    loop {
        tell(&said);
        if !revoked && dir.join("revoke").exists() {
            ps[0].devices.retain(|(n, _)| *n != "tablet");
            said.push(kept::chain_record(&ps[0].chain(2)));
            revoked = true;
            println!("revoked alice's tablet");
        }
        if !removed && dir.join("remove").exists() {
            let held = u.records().len();
            u.remove_member(&a, &dev("21"), &public(&bob)).unwrap();
            u.state().unwrap();
            let log = u.records();
            said.push(Rec::Log { from: held as u64, records: log[held..].to_vec() }.encode());
            said.extend(u.signed_head().map(|head| Rec::Head { head }.encode()));
            removed = true;
            println!("removed bob");
        }
        // the controller takes alice's database off: its tombstone, as box1's
        // agent is told on the controller's hint
        if !unplaced && dir.join("unplace").exists() {
            ctl.engine.net.remove(&hex::encode(a), "db.blog", now());
            said.extend(ctl.ask("1"));
            unplaced = true;
            println!("unplaced db.blog");
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

// Lets every key in: the boxes as boxes, anyone else as a device. The
// router takes a packet only from a key its networks carry, so this is the
// test's stand-in for the storage service's BoxTrust.
struct Open;
impl Trust for Open {
    fn check<'a>(&'a self, key: &'a NodeKey) -> futures_util::future::BoxFuture<'a, Option<Peer>> {
        let kind = if BOXES.iter().any(|s| NodeKey(public(&seed_key(s))) == *key) { Kind::Box } else { Kind::Device };
        Box::pin(async move { Some(Peer { kind, name: key.hex()[..8].to_string(), owner: String::new() }) })
    }
}

struct Anyone;
impl Gate for Anyone {
    fn may_read(&self, _: &Key, _: &str, _: Option<&Key>) -> bool {
        true
    }
    fn serves(&self, _: &str) -> bool {
        true
    }
}

async fn transport(seed: &str, relay_url: &str, cert: &str, alpns: Vec<Vec<u8>>, trust: Arc<dyn Trust>) -> Arc<IrohTransport> {
    let mut c = Config::new(seed_key(seed).to_bytes(), trust);
    c.alpns = alpns;
    c.relays = vec![relay_url.to_string()];
    c.relay_roots = vec![std::fs::read(cert).unwrap()];
    c.bind = vec![([0, 0, 0, 0], 0).into(), (std::net::Ipv6Addr::UNSPECIFIED, 0).into()];
    let t = IrohTransport::bind(c).await.unwrap();
    let online = t.online(Duration::from_secs(10)).await;
    eprintln!("node {} online {online}", t.key());
    t
}

fn log_refused(router: Arc<Router>) {
    tokio::spawn(async move {
        let mut said = String::new();
        loop {
            let s = format!("refused {} closed-not-on-network {}", router.refused.load(std::sync::atomic::Ordering::Relaxed), router.not_on_network.load(std::sync::atomic::Ordering::Relaxed));
            if s != said {
                eprintln!("{s}");
                said = s;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    });
}

fn log_networks(keeper: Arc<Keeper>) {
    tokio::spawn(async move {
        let mut said = String::new();
        loop {
            let (l, c, ac, g, p) = keeper.counts();
            let s = format!("records log {l} chains {c} access {ac} guests {g} placements {p}");
            if s != said {
                eprintln!("{s}");
                said = s;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    });
}

async fn run_box(a: &[String]) {
    let (seed, attach, feed_sock, relay_url, cert) = (&a[0], &a[1], &a[2], &a[3], &a[4]);
    let t = transport(seed, relay_url, cert, vec![commonty_network::ALPN.to_vec(), commonty_feed::ALPN.to_vec()], Arc::new(Open)).await;
    let me = NodeKey(public(&seed_key(seed)));
    let keeper = Arc::new(Keeper::new(signers(), Some(format!("/tmp/network-records-{seed}.json").into())));
    let hub = Hub::new(me, Arc::new(Anyone), None, None);
    hub.set_carry(keeper.clone());
    let router = Router::new(t.clone());
    tokio::spawn(commonty_network::boxside::follow_records(keeper.clone(), router.clone()));
    let others: Vec<NodeAddr> = BOXES.iter().filter(|s| *s != seed).map(|s| NodeAddr::new(NodeKey(public(&seed_key(s))))).collect();
    tokio::spawn(hub.clone().keep_links(t.clone(), Arc::new(move || others.clone())));
    tokio::spawn(hub.clone().sweep());
    let (h, sock) = (hub.clone(), feed_sock.clone());
    tokio::spawn(async move { commonty_feed::local::listen(std::path::Path::new(&sock), h).await });
    let (h, r, t2) = (hub.clone(), router.clone(), t.clone());
    tokio::spawn(async move {
        while let Some(c) = t2.accept().await {
            if c.alpn() == commonty_network::ALPN {
                r.take(c);
            } else if c.alpn() == commonty_feed::ALPN {
                tokio::spawn(h.clone().handle(c));
            } else {
                c.close("no such protocol");
            }
        }
    });
    log_refused(router.clone());
    log_networks(keeper);
    let h = hub.clone();
    tokio::spawn(async move {
        let mut said = String::new();
        loop {
            let s = format!("links made {} asked again {}", h.links_made.load(std::sync::atomic::Ordering::Relaxed), h.asked_again.load(std::sync::atomic::Ordering::Relaxed));
            if s != said {
                eprintln!("{s}");
                said = s;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    });
    let l = commonty_network::boxside::attach_socket(std::path::Path::new(attach), None).unwrap();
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

// a node that puts itself on alice's network, as no record says
fn claim(mut nets: Vec<Network>, me: NodeKey) -> Vec<Network> {
    let alice = commonty_network::addr::NetId::of("member", &public(&people()[0].account()));
    let me_entry = NetEntry { name: "intruder".into(), owner: "alice".into(), carrier: me, device: None, role: Role::Full, hosted: false };
    for n in nets.iter_mut().filter(|n| n.id == alice) {
        let mut entries: Vec<NetEntry> = n.nodes.iter().map(|x| NetEntry { name: x.name.clone(), owner: x.owner.clone(), carrier: x.carrier, device: x.device, role: x.role, hosted: x.hosted }).collect();
        entries.push(me_entry.clone());
        *n = Network::new(n.id, n.kind, &n.label, entries);
    }
    if !nets.iter().any(|n| n.id == alice) {
        nets.push(Network::new(alice, commonty_network::rules::Kind::Member, "alice", vec![me_entry]));
    }
    nets
}

// A device: its records from the box it follows over the feed, its router
// following them; once they place it on a network, `ready` runs
async fn device_node(seed: &str, relay_url: &str, cert: &str, claiming: bool) -> (Arc<Router>, Arc<Keeper>, Follower) {
    let trust = NetTrust::new();
    struct Boxes(Arc<NetTrust>);
    impl Trust for Boxes {
        fn check<'a>(&'a self, key: &'a NodeKey) -> futures_util::future::BoxFuture<'a, Option<Peer>> {
            if BOXES.iter().any(|s| NodeKey(public(&seed_key(s))) == *key) {
                return Box::pin(async move { Some(Peer { kind: Kind::Box, name: "box".into(), owner: String::new() }) });
            }
            self.0.check(key)
        }
    }
    let t = transport(seed, relay_url, cert, vec![commonty_network::ALPN.to_vec()], Arc::new(Boxes(trust.clone()))).await;
    let router = Router::new(t.clone());
    trust.set(&router);
    let keeper = Arc::new(Keeper::new(signers(), None));
    if claiming {
        let (k, r) = (keeper.clone(), router.clone());
        tokio::spawn(async move {
            loop {
                r.set(claim(k.networks(now()), r.key()));
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        });
    } else {
        tokio::spawn(commonty_network::boxside::follow_records(keeper.clone(), router.clone()));
    }
    let d = seed_key(seed);
    let cfg = FollowerConfig {
        me: public(&d),
        seal: [0; 32],
        push: vec![],
        sign: Arc::new(move |m| Signer::sign(&d, m).to_bytes()),
        readers: Arc::new(|_, _| None),
    };
    let k = keeper.clone();
    let boxes = BOXES.iter().map(|s| NodeAddr::new(NodeKey(public(&seed_key(s))))).collect();
    let space = vec![commonty_feed::follow::Space { prefix: format!("o/{}/", hex::encode(public(&seed_key(seed)))), reader: None }];
    let f = Follower::start(&tokio::runtime::Handle::current(), t.clone(), boxes, space, cfg, Arc::new(move |e| {
        if let Event::Records(r) = e {
            let (kept, _) = k.take(&r, now());
            if !kept.is_empty() {
                eprintln!("records taken {}", kept.len());
            }
        }
    }));
    tokio::spawn(router.clone().serve());
    log_refused(router.clone());
    log_networks(keeper.clone());
    // on a network once the records say so (a stranger: never, but it claims)
    for _ in 0..600 {
        if !router.local_nodes().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    (router, keeper, f)
}

async fn run_device(a: &[String]) {
    let (seed, relay_url, cert, out) = (&a[0], &a[1], &a[2], &a[3]);
    let claiming = a.get(4).is_some_and(|s| s == "claim");
    let (router, _keeper, _f) = device_node(seed, relay_url, cert, claiming).await;
    let nets = router.networks();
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
    let (seed, relay_url, cert, listen, name, port) = (&a[0], &a[1], &a[2], &a[3], &a[4], &a[5]);
    let (router, _keeper, _f) = device_node(seed, relay_url, cert, false).await;
    let alice = commonty_network::addr::NetId::of("member", &public(&people()[0].account()));
    let (id, node) = router.local_nodes().into_iter().find(|(id, _)| *id == alice).expect("on alice's network");
    let stack = commonty_network::userspace::Stack::start(router.clone(), router.attach(&id, &node).unwrap()).unwrap();
    let ip = stack.resolve(name).expect("the name resolves");
    let l = tokio::net::TcpListener::bind(listen.as_str()).await.unwrap();
    println!("forward ready {name} {ip}");
    stack.forward(l, (ip, port.parse().unwrap()).into()).await;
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
    match args.first().map(String::as_str) {
        Some("vm") => return run_vm(&args[1..]),
        Some("way") if args[1] == "far" => return way::far(&args[2..]),
        Some("way") if args[1] == "close" => return commonty_network::out::closed::close(args[2].parse().unwrap()).unwrap(),
        Some("issue") => return run_issue(&args[1..]),
        Some("tell-early") => return run_tell_early(&args[1]),
        _ => {}
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    match args.first().map(String::as_str) {
        Some("relay") => rt.block_on(run_relay(&args[1], &args[2], &args[3])),
        Some("box") => rt.block_on(run_box(&args[1..])),
        Some("device") => rt.block_on(run_device(&args[1..])),
        Some("forward") => rt.block_on(run_forward(&args[1..])),
        Some("way") if args[1] == "home" => rt.block_on(way::home(&args[2..])),
        Some("way") if args[1] == "signin" => rt.block_on(way::signin(&args[2..])),
        Some("way") if args[1] == "through" => rt.block_on(way::through(&args[2..])),
        Some("way") => rt.block_on(way::run(&args[1..])),
        _ => eprintln!("privnet relay|issue|box|device|forward|vm|way ..."),
    }
}

#[cfg(test)]
mod tests {
    // the controller names a member's network and node as the network does
    #[test]
    fn the_controller_names_networks_as_the_network_does() {
        for k in [[1u8; 32], [200; 32]] {
            assert_eq!(commonty_control_worker::compute::member_network(&k), hex::encode(commonty_network::addr::NetId::of("member", &k).0));
        }
        for n in ["Alice B.", "dana", "Ünïcode Name", "x--y"] {
            assert_eq!(commonty_control_worker::compute::label(n), commonty_network::addr::label(n));
        }
    }

    // a game server's network, and its owner's invite list as the network
    // signs it, read by the controller (a chip-in's access)
    #[test]
    fn the_controller_names_game_networks_and_reads_invite_lists_as_the_network_does() {
        use commonty_accounts_guests::game_thing;
        use commonty_control_worker::games::{game_network, invited, SignedInvites};
        let owner = [1u8; 32];
        let thing = game_thing(&owner, "craft");
        assert_eq!(game_network(&hex::encode(owner), "craft"), hex::encode(commonty_network::addr::NetId::of("game", thing.as_bytes()).0));
        let dev = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        let b = hex::encode([2u8; 32]);
        let list = commonty_network::kept::Invites { thing: thing.clone(), version: 5, managers: vec![], invited: vec![b.clone()] };
        let commonty_network::kept::Rec::Invites { body, by, sig } = commonty_network::kept::sign_invites(&dev, &list) else { panic!("an invite list") };
        let ours = dev.verifying_key().to_bytes();
        assert_eq!(invited(&SignedInvites { body, by, sig }, &thing, &b, |k| *k == ours), Ok(5));
    }
}
