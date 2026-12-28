//! A NAS (docs/design/nas.md) at a relay on one of our boxes: let in, called
//! and read through it over TLS, with the very program the container runs;
//! and whom the relay carries
#![cfg(unix)]
use commonty_nas::client::{self, addr, Me};
use commonty_nas::folders::Folders;
use commonty_nas::join::Relays;
use commonty_nas::pass::{Pass, Ticket, Word};
use commonty_nas::proto::{Folder, Order};
use commonty_nas::serve::{start, Next};
use commonty_nas::{now, run, Key};
use commonty_storage::account::{Account, Member};
use commonty_storage::keys::{DeviceKey, FileDeviceKey, GenKeys, KeySigner, Keys};
use commonty_storage_net::relay_gate::{token, RelayGate};
use commonty_storage_net::removed::{RootGate, RootSource};
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::relay::{probe, Relay, RelayCert};
use commonty_transport::{Conn, Kind, NodeKey, Peer, RelaySpec, Roster, Transport};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Members(Vec<Key>);
impl RootSource for Members {
    fn roots(&self) -> Result<BTreeMap<Key, Key>, String> {
        Ok(self.0.iter().map(|k| (*k, *k)).collect())
    }
}

fn dev(n: u8) -> (FileDeviceKey, Member) {
    let k = FileDeviceKey::from_secret([n; 32]);
    let m = Member { id: n as u64, name: format!("d{n}"), sign: k.public(), seal: k.seal_public() };
    (k, m)
}

fn account(devices: &[u8]) -> (Keys, Account) {
    let root = Keys::generate().unwrap();
    let mut a = Account::new(root.owner());
    a.append(root.signer(), 0, root.recovery_public(), devices.iter().map(|n| dev(*n).1).collect(), &root.gen0(), None, &[]).unwrap();
    (root, a)
}

fn gate(boxes: Arc<Roster>, members: &[Key]) -> Arc<RelayGate> {
    RelayGate::new(boxes, Some(Arc::new(RootGate::new(Box::new(Members(members.to_vec())), 0))))
}

#[test]
fn a_relay_carries_a_nas_while_a_device_of_its_owner_speaks_for_it() {
    let (root, a) = account(&[1, 2]);
    let chain = a.encode();
    let nas = NodeKey([3; 32]);
    let shown = |by: u8, chain: &[u8], for_: &Key, until: u64| {
        let (k, _) = dev(by);
        Pass { chain: chain.to_vec(), word: Word::sign(&a.owner, for_, until, k.public(), |m| k.sign(m)) }.token()
    };
    let g = gate(Roster::new(), &[a.owner]);
    let kicked = Arc::new(Mutex::new(vec![]));
    let k = kicked.clone();
    g.on_kick(Arc::new(move |key| k.lock().unwrap().push(*key)));
    assert!(g.admit_nas(&nas, &shown(2, &chain, &nas.0, now() + 1000)));
    assert_eq!(g.sweep(), 0);
    // another key with its pass, one run out, one by a stranger
    assert!(!g.admit_nas(&NodeKey([4; 32]), &shown(2, &chain, &nas.0, now() + 1000)));
    assert!(!g.admit_nas(&nas, &shown(2, &chain, &nas.0, now())));
    assert!(!g.admit_nas(&nas, &shown(7, &chain, &nas.0, now() + 1000)));
    assert!(!g.admit_nas(&nas, "nas.x"));
    // it is no device: the chain alone does not let it in
    assert!(!g.admit_device(&nas, &token(&chain)));
    // of no member
    assert!(!gate(Roster::new(), &[]).admit_nas(&nas, &shown(2, &chain, &nas.0, now() + 1000)));

    // device 2, which spoke for it, is removed: closed, and in again by 1
    let mut b = a.clone();
    let next = GenKeys::from_secret([5; 32], &[9; 32]);
    b.append(root.signer(), 1, root.recovery_public(), vec![dev(1).1], &next, Some(&root.gen0()), &[]).unwrap();
    assert!(g.admit_device(&NodeKey(dev(1).0.public()), &token(&b.encode())));
    assert_eq!(*kicked.lock().unwrap(), vec![nas]);
    assert!(!g.admit_nas(&nas, &shown(2, &chain, &nas.0, now() + 1000)), "the older chain does not bring it in");
    assert!(g.admit_nas(&nas, &shown(1, &b.encode(), &nas.0, now() + 1000)));
}

// one that waits to be let in shows no chain: the relay has it from the
// owner's own device, and until it has, carries nothing
#[test]
fn a_relay_carries_a_waiting_nas_by_the_chain_it_holds_itself() {
    let (root, a) = account(&[1, 2]);
    let joining = NodeKey([3; 32]);
    let shown = |by: u8, for_: &Key, until: u64| {
        let (k, _) = dev(by);
        Ticket { owner: a.owner, word: Word::sign(&a.owner, for_, until, k.public(), |m| k.sign(m)) }.token()
    };
    let g = gate(Roster::new(), &[a.owner]);
    assert!(!g.admit_joining(&joining, &shown(1, &joining.0, now() + 1000)), "an account it does not know");
    assert!(g.admit_device(&NodeKey(dev(1).0.public()), &token(&a.encode())));
    assert!(g.admit_joining(&joining, &shown(1, &joining.0, now() + 1000)));
    assert_eq!(g.sweep(), 0);
    // for another key, run out, for longer than an hour, by a stranger
    assert!(!g.admit_joining(&NodeKey([4; 32]), &shown(1, &joining.0, now() + 1000)));
    assert!(!g.admit_joining(&joining, &shown(1, &joining.0, now())));
    assert!(!g.admit_joining(&joining, &shown(1, &joining.0, now() + 3 * 3600)));
    assert!(!g.admit_joining(&joining, &shown(7, &joining.0, now() + 1000)));
    // by a device removed since
    let mut b = a.clone();
    let next = GenKeys::from_secret([5; 32], &[9; 32]);
    b.append(root.signer(), 1, root.recovery_public(), vec![dev(1).1], &next, Some(&root.gen0()), &[]).unwrap();
    assert!(g.admit_device(&NodeKey(dev(1).0.public()), &token(&b.encode())));
    assert!(!g.admit_joining(&joining, &shown(2, &joining.0, now() + 1000)));
    // of no member any more
    let none = gate(Roster::new(), &[]);
    assert!(!none.admit_device(&NodeKey(dev(1).0.public()), &token(&a.encode())));
    assert!(!none.admit_joining(&joining, &shown(1, &joining.0, now() + 1000)));
}

// a locked device, by its network key's record (docs/design/network-locked.md)
#[test]
fn a_relay_carries_a_network_key_while_its_device_is_listed_and_no_newer_is_known() {
    use commonty_network::netkey::{self, NetKey};
    use commonty_storage_net::relay_gate::GuestLedger;
    // the box's keeper: whether it lets the record stand
    struct Keeper(Arc<Mutex<bool>>);
    impl GuestLedger for Keeper {
        fn reaches(&self, _: &Key, _: &str) -> Option<bool> {
            None
        }
        fn net_key_stands(&self, _: &Key, _: &NetKey) -> bool {
            *self.0.lock().unwrap()
        }
    }
    let (root, a) = account(&[1, 2]);
    let own = |n: u8| ed25519_dalek::SigningKey::from_bytes(&[n; 32]);
    let node = |n: u8| NodeKey(own(n).verifying_key().to_bytes());
    let shown = |by: u8, a: &Account, net: u8, number: u64| {
        let (k, _) = dev(by);
        netkey::token(&a.encode(), &netkey::sign([9; 32], k.public(), |m| k.sign(m), Some(&own(net)), number))
    };
    let stands = Arc::new(Mutex::new(true));
    let made = |members: &[Key]| gate(Roster::new(), members).with_guests(Arc::new(Keeper(stands.clone())));
    let g = made(&[a.owner]);
    let kicked = Arc::new(Mutex::new(vec![]));
    let k = kicked.clone();
    g.on_kick(Arc::new(move |key| k.lock().unwrap().push(*key)));
    let t = now();
    assert!(g.admit_net(&node(50), &shown(2, &a, 50, t)));
    assert_eq!(g.sweep(), 0);
    // another key with its record, a stranger's, one ended, no member's, one
    // without a keeper to ask, and the record as anything else
    assert!(!g.admit_net(&node(51), &shown(2, &a, 50, t)));
    assert!(!g.admit_net(&node(50), &shown(7, &a, 50, t)));
    assert!(!g.admit_net(&node(50), &shown(2, &a, 50, t - 31 * 86_400)));
    assert!(!made(&[]).admit_net(&node(50), &shown(2, &a, 50, t)));
    assert!(!gate(Roster::new(), &[a.owner]).admit_net(&node(50), &shown(2, &a, 50, t)));
    assert!(!g.admit_net(&node(50), "net.x") && !g.admit_net(&node(50), "net.x.y"));
    assert!(!g.admit_device(&node(50), &shown(2, &a, 50, t)) && !g.admit_device(&node(50), &token(&a.encode())));
    // replaced: the old one is closed, and stays out
    assert!(g.admit_net(&node(52), &shown(2, &a, 52, t + 1)));
    assert_eq!(std::mem::take(&mut *kicked.lock().unwrap()), vec![node(50)]);
    commonty_transport::relay::Admit::left(&*g, &node(50));
    assert!(!g.admit_net(&node(50), &shown(2, &a, 50, t)));
    // the box heard of a newer one from elsewhere
    *stands.lock().unwrap() = false;
    assert_eq!(g.sweep(), 1);
    *stands.lock().unwrap() = true;
    kicked.lock().unwrap().clear();
    // its device removed: closed as soon as the chain is seen
    assert!(g.admit_net(&node(52), &shown(2, &a, 52, t + 1)));
    let mut b = a.clone();
    let next = GenKeys::from_secret([5; 32], &[9; 32]);
    b.append(root.signer(), 1, root.recovery_public(), vec![dev(1).1], &next, Some(&root.gen0()), &[]).unwrap();
    assert!(g.admit_device(&NodeKey(dev(1).0.public()), &token(&b.encode())));
    assert_eq!(*kicked.lock().unwrap(), vec![node(52)]);
    assert!(!g.admit_net(&node(52), &shown(2, &a, 52, t + 2)) && !g.admit_net(&node(52), &shown(2, &b, 52, t + 2)));
}

async fn dial(t: &IrohTransport, may: &Roster, key: &Key, relays: &Relays, alpn: &[u8]) -> Conn {
    may.set(NodeKey(*key), Peer { kind: Kind::Device, name: String::new(), owner: String::new() });
    for _ in 0..60 {
        if let Ok(c) = t.dial(&addr(key, relays), alpn).await {
            return c;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    panic!("the NAS is not reached");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn let_in_and_read_through_a_boxs_relay() {
    let (_, a) = account(&[1]);
    let chain = a.encode();
    // the relay on a box
    let boxed = FileDeviceKey::from_secret([91; 32]);
    let boxes = Roster::new();
    boxes.set(NodeKey(boxed.public()), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
    let cert = RelayCert::make().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let tcp = listener.local_addr().unwrap();
    let url = RelaySpec::new(tcp, 0, cert.pin()).url;
    let relay = Relay::spawn_public_on(listener, ([127, 0, 0, 1], 0).into(), &cert, &[url], gate(boxes, &[a.owner]), 0).await.unwrap();
    let spec = RelaySpec::new(tcp, relay.quic_addr().unwrap().port(), cert.pin());
    probe(&spec, boxed.signing_key().to_bytes()).await.unwrap();
    let relays = Relays { urls: vec![], pinned: vec![spec.to_string()] };

    // the phone, by its chain
    let (key, _) = dev(1);
    let may = Roster::new();
    let mut c = Config::new(key.signing_key().to_bytes(), may.clone());
    (c.relay_only, c.pinned, c.relay_token) = (true, vec![spec], Some(token(&chain)));
    let phone = IrohTransport::bind(c).await.unwrap();
    assert!(phone.online(Duration::from_secs(20)).await);
    let me = Me { owner: a.owner, chain: &chain, device: &key };

    // the container's own program, from its first start on
    let (j, by) = me.text(&relays).unwrap();
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("folders/films")).unwrap();
    let film: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 + i / 251) as u8).collect();
    std::fs::write(d.path().join("folders/films/film.mkv"), &film).unwrap();
    let (at, text) = (d.path().to_path_buf(), j.encode());
    let program = tokio::spawn(async move {
        loop {
            let f = || Folders::new(at.join("folders"));
            match start(&at, f(), Some(&text)).unwrap() {
                Next::Join(mut c) => run::join(&mut c, &f(), "Attic").await,
                Next::Serve(n) => run::serve(n).await,
                Next::Wait(why) => return why,
            }
        }
    });

    let conn = dial(&phone, &may, &by, &relays, commonty_nas::join::ALPN).await;
    let (h, nas) = client::hello(&conn, &by).await.unwrap();
    assert_eq!(h.folders, ["films"]);
    let order = Order { number: 1, name: "Attic".into(), open: [("films".to_string(), Folder {})].into() };
    client::allow(&conn, me.call(&nas, &relays, order)).await.unwrap();
    conn.close("done");

    let conn = dial(&phone, &may, &nas, &relays, commonty_nas::proto::ALPN).await;
    let mut got = vec![];
    client::read(&conn, "films", "film.mkv", 0, 1 << 30, &mut got).await.unwrap();
    assert!(got == film);
    client::forget(&conn).await.unwrap();
    assert!(tokio::time::timeout(Duration::from_secs(20), program).await.unwrap().unwrap().contains("used"));
}
