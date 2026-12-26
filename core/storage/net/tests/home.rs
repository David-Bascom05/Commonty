// A device at home from the owner's laptop to the device's port
// (docs/design/compute.md, Devices at home): real records, the box's own
// answer, router and stack over the in-process transport, and a stand-in for
// the home program that notes what it was asked to open. No real network.
#![cfg(target_os = "linux")]

use commonty_accounts::{transport::Local, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_network::home::{Device, For, List, Signed};
use commonty_network::kept::{self, Keeper, Refused, Signers};
use commonty_network::userspace::Stack;
use commonty_network::{NetTrust, Router};
use commonty_storage::account::{Account, Member};
use commonty_storage::keys::{GenKeys, Keys};
use commonty_storage_net::home::{Home, ALPN};
use commonty_transport::mem::Hub;
use commonty_transport::{NodeKey, Transport};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const BOX: u8 = 50;
const PRINTER: &str = "3c:2a:f4:00:00:01";
const CAMERA: &str = "3c:2a:f4:00:00:02";

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}
fn public(k: &SigningKey) -> [u8; 32] {
    k.verifying_key().to_bytes()
}
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}
fn members(d: &[(&str, u8)]) -> Vec<Member> {
    d.iter().enumerate().map(|(i, (n, k))| Member { id: i as u64 + 1, name: n.to_string(), sign: public(&key(*k)), seal: [5; 32] }).collect()
}

struct Person {
    n: u8,
    keys: Keys,
    chain: Account,
}

impl Person {
    fn new(n: u8, devices: &[(&str, u8)]) -> Person {
        let keys = Keys::from_master([n; 32]);
        let mut chain = Account::new(keys.owner());
        chain.append(keys.signer(), 1, keys.recovery_public(), members(devices), &GenKeys::from_secret([n; 32], &[2; 32]), None, &[]).unwrap();
        Person { n, keys, chain }
    }
    fn id(&self) -> [u8; 32] {
        public(&key(self.n))
    }
    fn only(&mut self, devices: &[(&str, u8)]) -> Vec<u8> {
        let gen = self.chain.gen();
        self.chain.append(self.keys.signer(), gen + 1, self.keys.recovery_public(), members(devices), &GenKeys::from_secret([3; 32], &[4; 32]), None, &[]).unwrap();
        kept::chain_record(&self.chain)
    }
}

struct World {
    alice: Person,
    bob: Person,
    signers: Signers,
    records: Vec<Vec<u8>>,
}

// alice (laptop 21, phone 25) and bob (laptop 22), members both
fn world() -> World {
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let fleet = public(&key(200));
    let admins = vec![admin.public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = now();
    local.service.lock().unwrap().set_names_key(key(77));
    let u = Users::new(Box::new(local.clone()), fleet, admins.clone());
    u.set_names_key(Some(public(&key(77))));
    let (alice, bob) = (Person::new(1, &[("laptop", 21), ("phone", 25)]), Person::new(2, &[("laptop", 22)]));
    let st = u.state().unwrap();
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(alice.id()), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let a = u.sign_up(&key(1), "alice", alice.keys.signer(), &key(21), None).unwrap();
    u.invite(&a, &key(21), &bob.id(), None, None).unwrap();
    u.sign_up(&key(2), "bob", bob.keys.signer(), &key(22), None).unwrap();
    u.state().unwrap();
    let mut records = kept::log_records(&u.records(), u.signed_head());
    records.extend([kept::chain_record(&alice.chain), kept::chain_record(&bob.chain)]);
    let signers = Signers { owner: fleet, admins, names: public(&key(77)), controller: public(&key(90)) };
    World { alice, bob, signers, records }
}

fn device(name: &str, mac: &str, ports: &[u16]) -> Device {
    Device { name: name.into(), title: name.into(), kind: "other".into(), mac: mac.into(), ports: ports.to_vec() }
}

fn list(account: [u8; 32], version: u64, devices: Vec<Device>, by: u8) -> Signed {
    let l = List { account: hex::encode(account), box_key: hex::encode(NodeKey([BOX; 32]).0), version, devices };
    l.sign(public(&key(by)), |m| key(by).sign(m).to_bytes()).unwrap()
}

// the home program's stand-in: whatever it opens answers with what was asked
fn program(at: &Path) -> Arc<Mutex<Vec<String>>> {
    let opened: Arc<Mutex<Vec<String>>> = Default::default();
    let l = tokio::net::UnixListener::bind(at).unwrap();
    let o = opened.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let o = o.clone();
            tokio::spawn(async move {
                let line = commonty_network::homelan::read_line(&mut s, 1024).await.unwrap();
                let v: Value = serde_json::from_slice(&line).unwrap();
                if v["do"] == "scan" {
                    let found = json!({ "found": [{ "mac": PRINTER, "address": "192.168.0.5", "title": "HP", "maker": "", "kind": "printer", "ports": [631] }] });
                    s.write_all(format!("{found}\n").as_bytes()).await.unwrap();
                    return;
                }
                let what = format!("{} {}", v["mac"].as_str().unwrap(), v["port"]);
                o.lock().unwrap().push(what.clone());
                s.write_all(format!("{{\"ok\":true}}\n{what}").as_bytes()).await.unwrap();
                let mut rest = [0u8; 64];
                while s.read(&mut rest).await.is_ok_and(|n| n > 0) {}
                o.lock().unwrap().push(format!("closed {what}"));
            });
        }
    });
    opened
}

struct Fleet {
    w: World,
    dir: tempfile::TempDir,
    hub: Arc<Hub>,
    keeper: Arc<Keeper>,
    home: Arc<Home>,
    opened: Arc<Mutex<Vec<String>>>,
}

fn node(hub: &Arc<Hub>, k: [u8; 32], keeper: &Arc<Keeper>) -> (Arc<Router>, Arc<dyn Transport>) {
    let trust = NetTrust::new();
    let t = hub.node(NodeKey(k), trust.clone(), vec![commonty_network::ALPN.to_vec(), ALPN.to_vec()]);
    let r = Router::new(t.clone());
    trust.set(&r);
    tokio::spawn(commonty_network::follow_records(keeper.clone(), r.clone()));
    (r, t)
}

fn owned_by(dir: &Path, p: &Person) {
    std::fs::write(dir.join("owner.json"), json!({ "space": hex::encode(p.chain.owner) }).to_string()).unwrap();
}

async fn fleet() -> Fleet {
    let w = world();
    let dir = tempfile::tempdir().unwrap();
    owned_by(dir.path(), &w.alice);
    let hub = Hub::new();
    let keeper = Arc::new(Keeper::new(w.signers.clone(), Some(dir.path().join("network-records.json"))));
    keeper.take(&w.records, now());
    let (router, t) = node(&hub, [BOX; 32], &keeper);
    let sock = dir.path().join("sock");
    let opened = program(&sock);
    let home = Home::new(sock, dir.path().join("owner.json"), router.clone(), keeper.clone());
    tokio::spawn(home.clone().follow());
    let h = home.clone();
    tokio::spawn(async move {
        while let Some(c) = t.accept().await {
            if c.alpn() == ALPN {
                tokio::spawn(h.clone().answer(c));
            } else {
                router.take(c);
            }
        }
    });
    Fleet { w, dir, hub, keeper, home, opened }
}

struct Laptop {
    keeper: Arc<Keeper>,
    stack: Arc<Stack>,
}

impl Fleet {
    // a member's device with their in-app stack on their own network, going
    // by whatever lists `boxes` lets it
    async fn laptop(&self, p: &Person, k: u8, name: &str) -> Laptop {
        let keeper = Arc::new(Keeper::new(self.w.signers.clone(), None));
        keeper.take(&self.w.records, now());
        keeper.homes_for(For::Device { account: p.id(), boxes: BTreeSet::from([NodeKey([BOX; 32])]) });
        let (router, _) = node(&self.hub, public(&key(k)), &keeper);
        tokio::spawn(router.clone().serve());
        let me = commonty_network::addr::NetId::of("member", &p.id());
        let port = soon(|| router.attach(&me, name)).await;
        let stack = Stack::start(router.clone(), port).unwrap();
        Laptop { keeper, stack }
    }

    async fn ask(&self, k: u8, ask: Value) -> Result<Value, String> {
        self.home.one(ask.to_string().as_bytes(), &NodeKey(public(&key(k)))).await
    }
}

async fn soon<T>(f: impl Fn() -> Option<T>) -> T {
    for _ in 0..200 {
        if let Some(v) = f() {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("not within 10 s")
}

// what the port answers with first; None when nothing does in the time
async fn heard(l: &Laptop, name: &str, port: u16) -> Option<(String, tokio::sync::mpsc::Sender<Vec<u8>>, tokio::sync::mpsc::Receiver<Vec<u8>>)> {
    let ip = l.stack.resolve(name)?;
    let (up, mut down) = l.stack.open((ip, port).into()).await?;
    let b = tokio::time::timeout(Duration::from_secs(3), down.recv()).await.ok()??;
    Some((String::from_utf8(b).unwrap(), up, down))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_reached_until_a_device_is_switched_on_and_then_only_it() {
    let f = fleet().await;
    let l = f.laptop(&f.w.alice, 21, "laptop.alice").await;
    assert!(l.stack.resolve("printer.home.alice.internal").is_none());
    assert_eq!(f.ask(21, json!({ "do": "scan" })).await.unwrap()["found"][0]["mac"], PRINTER);
    // a look switches nothing on
    assert!(f.keeper.home_lists().is_empty() && f.opened.lock().unwrap().is_empty());

    let one = list(f.w.alice.id(), 1, vec![device("printer", PRINTER, &[631])], 21);
    assert_eq!(f.ask(21, json!({ "do": "set", "list": one })).await, Ok(json!(true)));
    l.keeper.take_home(&one, now()).unwrap();
    soon(|| l.stack.resolve("printer.home.alice.internal")).await;
    let (said, _up, _down) = loop {
        if let Some(h) = heard(&l, "printer.home.alice.internal", 631).await {
            break h;
        }
    };
    assert_eq!(said, format!("{PRINTER} 631"));
    // a port not switched on is not asked of the home
    assert!(heard(&l, "printer.home.alice.internal", 22).await.is_none());
    let opened = |what: &str| f.opened.lock().unwrap().iter().filter(|o| o.starts_with(what)).count();
    assert_eq!((opened(PRINTER), opened("closed")), (1, 0));
    assert!(f.opened.lock().unwrap().iter().all(|o| o.ends_with(" 631")));

    // off, by her phone: the open connection into the home ends, and the box says nothing for it more
    let none = list(f.w.alice.id(), 2, vec![], 25);
    f.ask(25, json!({ "do": "set", "list": none })).await.unwrap();
    soon(|| (opened("closed") == 1).then_some(())).await;
    // the laptop, which has not heard, tries on
    assert!(heard(&l, "printer.home.alice.internal", 631).await.is_none());
    assert_eq!(opened(PRINTER), 1);
    // and what was on is not on again by its old list
    assert_eq!(f.ask(21, json!({ "do": "set", "list": one })).await, Err("stale".into()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_owners_devices_ask_and_only_their_word_counts() {
    let mut f = fleet().await;
    for ask in [json!({ "do": "scan" }), json!({ "do": "list" }), json!({ "do": "set", "list": list(f.w.bob.id(), 1, vec![], 22) })] {
        assert_eq!(f.ask(22, ask).await, Err("not your box".into()), "another member");
    }
    let on = vec![device("camera", CAMERA, &[554])];
    // for bob's account, by bob's device in alice's name, and for another box
    assert!(f.ask(21, json!({ "do": "set", "list": list(f.w.bob.id(), 1, on.clone(), 22) })).await.is_err());
    assert!(f.ask(21, json!({ "do": "set", "list": list(f.w.alice.id(), 1, on.clone(), 22) })).await.is_err());
    let other = List { account: hex::encode(f.w.alice.id()), box_key: hex::encode([51; 32]), version: 1, devices: on.clone() };
    let other = other.sign(public(&key(21)), |m| key(21).sign(m).to_bytes()).unwrap();
    assert!(f.ask(21, json!({ "do": "set", "list": other })).await.is_err());
    assert!(f.keeper.home_lists().is_empty());

    f.ask(25, json!({ "do": "set", "list": list(f.w.alice.id(), 1, on.clone(), 25) })).await.unwrap();
    let reached = |f: &Fleet| f.keeper.networks(now()).iter().any(|n| n.nodes.iter().any(|x| x.name == "camera.home"));
    assert!(reached(&f));
    // the phone that signed it is removed: it asks nothing more, and its
    // word ends until a device still there says it again
    let chain = f.w.alice.only(&[("laptop", 21)]);
    f.keeper.take(&[chain], now());
    assert_eq!(f.ask(25, json!({ "do": "list" })).await, Err("not your box".into()));
    assert!(!reached(&f));
    f.ask(21, json!({ "do": "set", "list": list(f.w.alice.id(), 2, on, 21) })).await.unwrap();
    assert!(reached(&f));

    // a list from past the clock would be the last: refused
    let far = list(f.w.alice.id(), now() + 10 * 24 * 3600, vec![], 21);
    assert!(f.ask(21, json!({ "do": "set", "list": far })).await.is_err() && reached(&f));

    // the box changes hands: nothing of the last owner's stays
    owned_by(f.dir.path(), &f.w.bob);
    assert_eq!(f.ask(21, json!({ "do": "list" })).await, Err("not your box".into()));
    assert_eq!(f.ask(22, json!({ "do": "list" })).await.unwrap()["list"], Value::Null);
    assert!(!reached(&f));
    // and with no owner, nobody asks
    std::fs::remove_file(f.dir.path().join("owner.json")).unwrap();
    assert!(f.ask(22, json!({ "do": "list" })).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_owner_runs_and_other_members_do_not_reach_the_home() {
    use commonty_network::book::{self, Placement};
    let f = fleet().await;
    f.ask(21, json!({ "do": "set", "list": list(f.w.alice.id(), 1, vec![device("nas", CAMERA, &[445])], 21) })).await.unwrap();
    let p = Placement { owner: hex::encode(f.w.alice.id()), name: "dev".into(), kind: "computer".into(), carrier: hex::encode([BOX; 32]), thing: String::new(), until: now() + 3600, seq: 1, gone: false };
    f.keeper.take(&[kept::Rec::Placement(book::sign(&key(90), &p)).encode()], now());
    let nets = f.keeper.networks(now());
    let mut seen = 0;
    for n in &nets {
        let Some(nas) = n.nodes.iter().position(|x| x.name == "nas.home") else { continue };
        for (i, x) in n.nodes.iter().enumerate() {
            seen += 1;
            assert_eq!(commonty_network::rules::may(n, i, nas), !x.hosted, "{}", x.key());
            assert_eq!(commonty_network::rules::may(n, nas, i), !x.hosted, "{}", x.key());
            assert_eq!(x.owner, "alice");
        }
    }
    assert_eq!(seen, 4, "two devices, the computer and the NAS itself, on her network alone");
    // no box passes it on, and no device is sent it with the records
    let all = [f.keeper.all(), f.keeper.for_device(&public(&key(21)), now()), f.keeper.for_device(&public(&key(22)), now())].concat();
    assert!(!all.iter().any(|r| String::from_utf8_lossy(r).contains(CAMERA)));
}

#[test]
fn what_is_switched_off_stays_off_after_a_restart() {
    let w = world();
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("network-records.json");
    let open = || {
        let k = Keeper::new(w.signers.clone(), Some(file.clone()));
        k.take(&w.records, now());
        k.homes_for(For::Box { me: NodeKey([BOX; 32]), owner: w.alice.id() });
        k
    };
    let on = list(w.alice.id(), 5, vec![device("tv", PRINTER, &[8009])], 21);
    open().take_home(&on, now()).unwrap();
    let k = open();
    assert_eq!(k.home_lists().len(), 1);
    k.take_home(&list(w.alice.id(), 6, vec![], 21), now()).unwrap();
    let k = open();
    assert_eq!(k.take_home(&on, now()), Err(Refused::Stale));
    assert!(k.home_lists().iter().all(|(_, l, _)| l.devices.is_empty()));
}

#[test]
fn a_list_that_cannot_be_read_now_is_not_forgotten() {
    let w = world();
    let d = tempfile::tempdir().unwrap();
    let (file, homes) = (d.path().join("network-records.json"), d.path().join("network-records.homes"));
    let open = || {
        let k = Keeper::new(w.signers.clone(), Some(file.clone()));
        k.take(&w.records, now());
        k.homes_for(For::Box { me: NodeKey([BOX; 32]), owner: w.alice.id() });
        k
    };
    let on = list(w.alice.id(), 5, vec![device("tv", PRINTER, &[8009])], 21);
    open().take_home(&on, now()).unwrap();
    open().take_home(&list(w.alice.id(), 6, vec![], 21), now()).unwrap();
    // not readable for a while (a folder in its place): an old list is not
    // taken for the first one, and the newer one counts once it reads
    let aside = d.path().join("aside");
    std::fs::rename(&homes, &aside).unwrap();
    std::fs::create_dir(&homes).unwrap();
    let k = open();
    assert_eq!(k.take_home(&on, now()), Err(Refused::Early));
    std::fs::remove_dir(&homes).unwrap();
    std::fs::rename(&aside, &homes).unwrap();
    assert_eq!(k.take_home(&on, now()), Err(Refused::Stale));
    // both copies damaged: begun anew, and what was there is kept beside
    for f in [&homes, &d.path().join("network-records.homes.last")] {
        std::fs::write(f, b"no list").unwrap();
    }
    open().take_home(&on, now()).unwrap();
    assert_eq!(open().home_lists().len(), 1);
    assert!(std::fs::read_dir(d.path()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".unreadable-")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_devices_switching_at_once_lose_nothing_and_a_removed_ones_word_is_said_again() {
    use commonty_network::home::Switch;
    use commonty_storage_net::home_list::settle;
    let mut f = fleet().await;
    let sw = |name: &str, mac: &str, on| Switch { device: device(name, mac, &[80]), on };
    let of = |k: u8| {
        let keeper = Keeper::new(f.w.signers.clone(), None);
        keeper.take(&f.w.records, now());
        keeper.homes_for(For::Device { account: f.w.alice.id(), boxes: BTreeSet::from([NodeKey([BOX; 32])]) });
        (k, keeper)
    };
    let (laptop, phone) = (of(21), of(25));
    let me = f.w.alice.id();
    async fn go(f: &Fleet, d: &(u8, Keeper), me: [u8; 32], waiting: Vec<Switch>) -> usize {
        let took = Mutex::new(0);
        let ask = |a| {
            let home = f.home.clone();
            let k = public(&key(d.0));
            async move { home.one(&serde_json::to_vec(&a).unwrap(), &NodeKey(k)).await }
        };
        settle(&d.1, &me, &[BOX; 32], &key(d.0), || waiting.clone(), |t| *took.lock().unwrap() += t.len(), ask).await.unwrap();
        took.into_inner().unwrap()
    }
    let on = |k: &Keeper| k.home_lists().into_iter().flat_map(|(_, l, _)| l.devices).map(|d| d.name).collect::<Vec<_>>();
    // nothing switched: nothing signed
    assert_eq!(go(&f, &laptop, me, vec![]).await, 0);
    assert!(f.keeper.home_lists().is_empty());
    assert_eq!(go(&f, &laptop, me, vec![sw("printer", PRINTER, true)]).await, 1);
    // the phone has not heard of the printer: it stays on
    assert_eq!(go(&f, &phone, me, vec![sw("camera", CAMERA, true)]).await, 1);
    assert_eq!(on(&f.keeper), ["printer", "camera"]);
    // the laptop, which has not heard of the camera, switches the printer off
    go(&f, &laptop, me, vec![sw("printer", PRINTER, false)]).await;
    assert_eq!((on(&f.keeper), on(&laptop.1)), (vec!["camera".to_string()], vec!["camera".to_string()]));
    go(&f, &phone, me, vec![sw("tv", PRINTER, true)]).await;
    go(&f, &laptop, me, vec![]).await;

    // the phone, which signed the last list, is removed
    let chain = f.w.alice.only(&[("laptop", 21)]);
    f.keeper.take(std::slice::from_ref(&chain), now());
    laptop.1.take(&[chain], now());
    let reached = |k: &Keeper| k.networks(now()).iter().any(|n| n.nodes.iter().any(|x| x.name == "camera.home"));
    assert!(!reached(&f.keeper));
    go(&f, &laptop, me, vec![]).await;
    assert!(reached(&f.keeper) && reached(&laptop.1));
    assert_eq!(on(&f.keeper), ["camera", "tv"]);

    // the box lost its disk: given the same list again
    let v = f.keeper.home_mark(&NodeKey([BOX; 32]));
    let fresh = Arc::new(Keeper::new(f.w.signers.clone(), None));
    fresh.take(&f.keeper.all(), now());
    let home = Home::new(f.dir.path().join("sock"), f.dir.path().join("owner.json"), f.home.router.clone(), fresh.clone());
    let f = Fleet { home, keeper: fresh, ..f };
    go(&f, &laptop, me, vec![]).await;
    assert_eq!(f.keeper.home_mark(&NodeKey([BOX; 32])), v);
}
