// "My servers" (docs/design/games.md, How a guest's device reaches its
// server), with a real users log, real chains, the controller's placements
// and what the users Worker's own logic signs of each server's guests: a box
// that never heard of gus's device is asked by a frame, as the storage
// Worker's relay hands it on, and answers it alone.
use base64::Engine;
use commonty_accounts::transport::Local;
use commonty_accounts::Users;
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_guests::{game_thing, link_key, prove};
use commonty_accounts_worker::guestbook::Act as Step;
use commonty_accounts_worker::service::Service;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_network::book::{self, Placement};
use commonty_network::kept::{self, Keeper, Rec, Signers};
use commonty_storage::account::{Account, Member};
use commonty_storage::boxes::DirStore;
use commonty_storage::keys::{GenKeys, Keys};
use commonty_storage_net::disks::{DiskServers, Handle};
use commonty_storage_net::feed::BoxGate;
use commonty_storage_net::my_servers::{self, asking, MyServers};
use commonty_storage_net::arbiter::{addrs_message, relay_message};
use commonty_storage_net::reach::{vouch_message, Book, Record};
use commonty_storage_net::relay_gate::BoxGuests;
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::wire::{now, Answer, Op, Request, Status};
use commonty_transport::NodeKey;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use std::sync::Arc;

const NAMES: u8 = 77;
const CONTROLLER: u8 = 90;
const HERE: u8 = 50;
const THERE: u8 = 51;
const WORKER: u8 = 60;
const SPEC: &str = "https://81.2.69.142:443 7842 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HOUSE: &str = "http://192.168.1.21:7480";

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

fn public(k: &SigningKey) -> [u8; 32] {
    k.verifying_key().to_bytes()
}

struct Person {
    account: SigningKey,
    device: SigningKey,
    keys: Keys,
    chain: Account,
}

impl Person {
    fn new(n: u8) -> Person {
        let (keys, device) = (Keys::from_master([n; 32]), key(n + 20));
        let mut chain = Account::new(keys.owner());
        let list = vec![Member { id: 1, name: "pc".into(), sign: public(&device), seal: [5; 32] }];
        chain.append(keys.signer(), 1, keys.recovery_public(), list, &GenKeys::from_secret([n; 32], &[2; 32]), None, &[]).unwrap();
        Person { account: key(n), device, keys, chain }
    }

    fn id(&self) -> [u8; 32] {
        public(&self.account)
    }
}

struct World {
    u: Users,
    service: Arc<std::sync::Mutex<Service>>,
    alice: Person,
    gus: Person,
    zoe: Person,
    // what gus's accept was answered with
    his: Vec<Vec<u8>>,
    keeper: Arc<Keeper>,
    server: DiskServers,
    my: Arc<MyServers>,
    _dir: tempfile::TempDir,
}

// alice's servers craft (gus is its guest) and cave (zoe is), both on the
// other box; this one holds all of it but gus's chain and grant
fn world() -> World {
    let fleet = public(&key(200));
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let admins = vec![admin.public_key().to_openssh().unwrap()];
    let local = Local::new(Service::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = now();
    local.service.lock().unwrap().set_names_key(key(NAMES));
    let service = local.service.clone();
    let u = Users::new(Box::new(local), fleet, admins.clone());
    u.set_names_key(Some(public(&key(NAMES))));
    let (alice, gus, zoe) = (Person::new(1), Person::new(2), Person::new(3));
    let st = u.state().unwrap();
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(alice.id()), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    u.sign_up(&alice.account, "alice", alice.keys.signer(), &alice.device, None).unwrap();
    let mut told = vec![];
    for (n, (who, name, server)) in [(&zoe, "zoe", "cave"), (&gus, "gus", "craft")].into_iter().enumerate() {
        let st = u.state().unwrap();
        let act = Act::Names(Entry { signer: alice.id(), seq: Users::next_names_seq(&st, &alice.id()), action: Action::InviteGuest(who.id()), at: 0 });
        u.submit(vec![u.signed(&act, &alice.device)], json!({})).unwrap();
        u.sign_up(&who.account, name, who.keys.signer(), &who.device, None).unwrap();
        let secret = [40 + n as u8; 32];
        let token = hex::encode(public(&link_key(&secret)));
        u.guest_step(&alice.id(), &alice.device, &Step::Invite { thing: game_thing(&alice.id(), server), token: token.clone() }).unwrap();
        let proof = hex::encode(prove(&secret, &who.id()));
        told.push(kept::guest_records(&u.guest_step(&who.id(), &who.device, &Step::Accept { token, name: name.into(), proof }).unwrap()));
    }
    let keeper = Arc::new(Keeper::new(Signers { owner: fleet, admins, names: public(&key(NAMES)), controller: public(&key(CONTROLLER)) }, None));
    u.state().unwrap();
    let mut held = kept::log_records(&u.records(), u.signed_head());
    held.extend([kept::chain_record(&alice.chain), kept::chain_record(&zoe.chain)]);
    held.extend(told[0].clone());
    for name in ["craft", "cave"] {
        let p = Placement {
            owner: hex::encode(alice.id()),
            name: name.into(),
            kind: "game-server".into(),
            carrier: hex::encode(public(&key(THERE))),
            thing: game_thing(&alice.id(), name),
            until: now() + 3600,
            seq: 1,
            gone: false,
        };
        held.push(Rec::Placement(book::sign(&key(CONTROLLER), &p)).encode());
    }
    assert!(keeper.take(&held, now()).1.is_empty());

    let dir = tempfile::tempdir().unwrap();
    let disk = Arc::new(DirStore::create(dir.path()).unwrap());
    let pieces = Arc::new(PieceServer::new(disk, key(HERE), &[], &[], &[], 1 << 20));
    let feed = commonty_feed::Hub::new(NodeKey(public(&key(HERE))), Arc::new(BoxGate { servers: vec![pieces.clone()] }), None, None);
    feed.set_carry(keeper.clone());
    let (b, w, t) = (key(THERE), key(WORKER), now());
    let addrs = vec![HOUSE.to_string()];
    let sign = |k: &SigningKey, m: String| hex::encode(k.sign(m.as_bytes()).to_bytes());
    let record = json!({ "key": hex::encode(public(&b)), "addrs": addrs, "addrs_at": t, "addrs_sig": sign(&b, addrs_message(&public(&b), t, &addrs)),
        "relay": SPEC, "relay_ok": true, "relay_at": t, "relay_sig": sign(&b, relay_message(&public(&b), t, SPEC, true)),
        "vouch_at": t, "vouch_sig": sign(&w, vouch_message(&public(&b), SPEC, t)) });
    let mut reach = Book::default();
    assert!(reach.take(Record::from_json(&record, &public(&w), t).unwrap()));
    let server = DiskServers::new(key(HERE), vec![], vec![]);
    let my = Arc::new(MyServers { guests: BoxGuests { keeper: keeper.clone(), feed }, book: Box::new(move || reach.clone()) });
    server.set_my_servers(my.clone());
    let his = told.remove(1);
    World { u, service, alice, gus, zoe, his, keeper, server, my, _dir: dir }
}

fn sent(w: &World, by: &SigningKey, body: Vec<u8>, time: u64) -> Answer {
    let here = public(&key(HERE));
    let frame = Request::new(Op::Servers, "", 0, 0, here, body).seal(by, time).unwrap();
    let id = Request::open(&frame).unwrap().1;
    Answer::open(&w.server.handle(&frame), &here, &id).unwrap()
}

// the ask as a frame, and its answer opened with the one-time key
fn ask(w: &World, by: &SigningKey, chain: &Account, records: &[Vec<u8>]) -> Value {
    let once = crypto_box::SecretKey::generate(&mut crypto_box::aead::OsRng);
    let mut body = asking(chain, records);
    body["key"] = json!(hex::encode(once.public_key().to_bytes()));
    let a = sent(w, by, body.to_string().into_bytes(), now());
    assert_eq!(a.status, Status::Ok);
    assert!(!String::from_utf8_lossy(&a.body).contains("servers"), "sealed");
    serde_json::from_slice(&once.unseal(&a.body).unwrap()).unwrap()
}

fn nothing() -> Value {
    json!({ "servers": [], "relays": [] })
}

#[test]
fn a_box_that_never_heard_of_a_guests_device_tells_it_its_server_and_no_more() {
    let w = world();
    let me = public(&w.gus.device);
    assert!(w.keeper.guest_servers(&me, now()).is_empty());
    let got = ask(&w, &w.gus.device, &w.gus.chain, &w.his);
    let list = got["servers"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{got}");
    let s = &list[0];
    assert_eq!((&s["thing"], &s["server"]["name"], &s["server"]["owner"]), (&json!(game_thing(&w.alice.id(), "craft")), &json!("craft"), &json!("alice")));
    // the placement is the controller's, checked by the device itself, and
    // the addresses are those of the network the server's box makes
    let placed: book::Signed = serde_json::from_value(s["placement"].clone()).unwrap();
    let h = book::check(&key(CONTROLLER).verifying_key(), &placed, now()).unwrap();
    assert_eq!((h.name.as_str(), h.carrier), ("craft", NodeKey(public(&key(THERE)))));
    let nets = w.keeper.networks(now());
    let net = nets.iter().find(|n| n.nodes.iter().any(|x| x.name == "craft") && n.kind == commonty_network::rules::Kind::Game).unwrap();
    for (at, hosted) in [("server", true), ("me", false)] {
        let n = net.nodes.iter().find(|x| x.hosted == hosted && (hosted || x.carrier.0 == me)).unwrap();
        assert_eq!((&s[at]["v6"], &s[at]["v4"]), (&json!(n.v6), &json!(n.v4)));
    }
    // the relay as its box signed it; no house address, no one else
    assert_eq!(got["relays"][0]["relay"], SPEC);
    let text = got.to_string();
    for not in [HOUSE, "192.168", "cave", "zoe", &hex::encode(w.zoe.id()), &hex::encode(public(&w.zoe.device)), &hex::encode(public(&w.alice.device))] {
        assert!(!text.contains(not), "{not} in {text}");
    }
    // the box holds the device now: relays and the server's network let it in
    assert!(w.keeper.guest_devices(now()).contains(&me));
    // asked again with its chain alone
    assert_eq!(ask(&w, &w.gus.device, &w.gus.chain, &[])["servers"], got["servers"]);

    // taken off: the next ask says nothing, whatever it shows
    let after = w.u.guest_step(&w.alice.id(), &w.alice.device, &Step::Revoke { guest: hex::encode(w.gus.id()), thing: game_thing(&w.alice.id(), "craft") }).unwrap();
    assert!(w.keeper.take(&kept::guest_records(&after), now()).1.is_empty());
    assert_eq!(ask(&w, &w.gus.device, &w.gus.chain, &w.his), nothing());
}

#[test]
fn whoever_reaches_nothing_hears_the_same_as_a_stranger() {
    let w = world();
    let before = w.keeper.all();
    let stranger = Person::new(9);
    // a stranger's chain; a guest's shown by another's device; a member's
    // own; no chain: the same empty answer, and nothing kept of it
    assert_eq!(ask(&w, &stranger.device, &stranger.chain, &w.his), nothing());
    assert_eq!(ask(&w, &stranger.device, &w.gus.chain, &w.his), nothing());
    assert_eq!(ask(&w, &w.alice.device, &w.alice.chain, &w.his), nothing());
    let once = crypto_box::SecretKey::generate(&mut crypto_box::aead::OsRng);
    let bare = json!({ "key": hex::encode(once.public_key().to_bytes()) }).to_string().into_bytes();
    let a = sent(&w, &w.gus.device, bare.clone(), now());
    assert_eq!(serde_json::from_slice::<Value>(&once.unseal(&a.body).unwrap()).unwrap(), nothing());
    assert_eq!(w.keeper.all(), before);
    // a guest with no grant yet: his chain is kept, for when it comes
    assert_eq!(ask(&w, &w.gus.device, &w.gus.chain, &[]), nothing());
    // records of any other kind are not passed on by a guest
    let fake = Rec::Chain { chain: base64::engine::general_purpose::STANDARD.encode(stranger.chain.encode()) }.encode();
    let held = w.keeper.all();
    assert_eq!(ask(&w, &w.gus.device, &w.gus.chain, &[fake, b"junk".to_vec()]), nothing());
    assert_eq!(w.keeper.all(), held);
    // an old frame, a body with no key, a box that holds no records
    assert_eq!(sent(&w, &w.gus.device, bare.clone(), now() - 3600).status, Status::Stale);
    assert_eq!(sent(&w, &w.gus.device, b"{}".to_vec(), now()).status, Status::Bad);
    let mut none = w;
    none.server = DiskServers::new(key(HERE), vec![], vec![]);
    assert_eq!(sent(&none, &none.gus.device, bare, now()).status, Status::Refused);
}

// The device's side: it takes only what checks out, whatever box answered,
// and is then on a network of two nodes that reach each other
#[test]
fn a_guests_device_takes_only_what_checks_out() {
    let w = world();
    let (me, t) = (public(&w.gus.device), now());
    let (control, boxes) = (key(CONTROLLER).verifying_key(), [public(&key(HERE)), public(&key(THERE))]);
    let got = ask(&w, &w.gus.device, &w.gus.chain, &w.his);
    let s = &got["servers"][0];
    let take = |v: &Value| my_servers::mine(v, &me, &control, &boxes, t);
    let m = take(s).unwrap();
    assert_eq!((m.thing.as_str(), m.carrier), (game_thing(&w.alice.id(), "craft").as_str(), boxes[1]));
    // the same two nodes, and the same rule, as on the server's box
    let nets = w.keeper.networks(t);
    let there = nets.iter().find(|n| n.id == m.network.id).unwrap();
    assert!(m.network.nodes.iter().all(|n| there.nodes.contains(n)), "{:?}", m.network);
    assert!(commonty_network::rules::may(&m.network, 0, 1) && commonty_network::rules::may(&m.network, 1, 0));
    // an address a namesake has: gone here too, and nothing else of it
    let mut clash = s.clone();
    clash["me"]["v4"] = Value::Null;
    assert_eq!(take(&clash).unwrap().network.nodes[1].v4, None);

    let changed = |f: &dyn Fn(&mut Value)| {
        let mut v = s.clone();
        f(&mut v);
        v
    };
    let forged = {
        let mut p: Placement = serde_json::from_str(s["placement"]["placement"].as_str().unwrap()).unwrap();
        p.carrier = hex::encode(boxes[0]);
        json!(book::sign(&key(CONTROLLER + 1), &p))
    };
    for (why, v) in [
        ("another server's name", changed(&|v| v["thing"] = json!(game_thing(&w.alice.id(), "cave")))),
        ("a placement the controller did not sign", changed(&|v| v["placement"] = forged.clone())),
        ("an address not the name's", changed(&|v| v["server"]["v6"] = v["me"]["v6"].clone())),
        ("an IPv4 address not the name's", changed(&|v| v["me"]["v4"] = json!("100.64.1.1"))),
        ("a server under another name", changed(&|v| v["server"]["name"] = json!("bank"))),
        ("a name that is no label", changed(&|v| v["me"]["owner"] = json!("gus.internal"))),
        ("nothing", Value::Null),
    ] {
        assert_eq!(take(&v), None, "{why}");
    }
    assert_eq!(my_servers::mine(s, &me, &control, &boxes[..1], t), None, "a box not on the signed list");
    assert_eq!(my_servers::mine(s, &me, &control, &boxes, t + 7200), None, "a placement that ran out");

    let worker = public(&key(WORKER));
    assert_eq!(my_servers::relays(&got, &worker, &boxes, t).len(), 1);
    assert!(my_servers::relays(&got, &worker, &boxes[..1], t).is_empty(), "a relay of a box not on the list");
    assert!(my_servers::relays(&got, &public(&key(WORKER + 1)), &boxes, t).is_empty(), "one the Worker did not vouch for");

    // given to the device's keeper: its networks are that, until it runs out
    let k = Keeper::new(Signers { owner: public(&key(200)), admins: vec![], names: public(&key(NAMES)), controller: public(&key(CONTROLLER)) }, None);
    let before = k.changes.load(std::sync::atomic::Ordering::SeqCst);
    k.set_given(Some(vec![(m.until, m.network.clone())]));
    assert_eq!(k.networks(t), vec![m.network.clone()]);
    assert!(k.networks(m.until).is_empty());
    k.set_given(Some(vec![(m.until, m.network)]));
    assert_eq!(k.changes.load(std::sync::atomic::Ordering::SeqCst), before + 1, "the same again changes nothing");
}

// asked as the device asks: over HTTP, as the storage Worker's relay takes it
#[test]
fn the_ask_goes_as_a_frame_through_a_relay() {
    use commonty_storage_net::remote::{fleet_routes, RemoteStore};
    use std::io::{Read, Write};
    let w = world();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let here = public(&key(HERE));
    let (chain, his, path) = (w.gus.chain.clone(), w.his.clone(), format!("/relay/send/{}", hex::encode(here)));
    let asked = std::thread::spawn(move || {
        let store = RemoteStore::new(here, Arc::new(key(22)), fleet_routes(&here, &[], &url, &[]));
        my_servers::ask(&store, &asking(&chain, &his))
    });
    let (mut c, _) = listener.accept().unwrap();
    let mut got = Vec::new();
    let mut b = [0u8; 65536];
    let (head, body) = loop {
        let n = c.read(&mut b).unwrap();
        assert!(n > 0);
        got.extend_from_slice(&b[..n]);
        let Some(end) = got.windows(4).position(|x| x == b"\r\n\r\n") else { continue };
        let head = String::from_utf8_lossy(&got[..end]).to_lowercase();
        let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).unwrap().trim().parse().unwrap();
        if got.len() == end + 4 + len {
            break (head, got[end + 4..].to_vec());
        }
    };
    assert!(head.starts_with(&format!("post {path}")), "{head}");
    let a = w.server.handle(&body);
    c.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", a.len()).as_bytes()).unwrap();
    c.write_all(&a).unwrap();
    let v = asked.join().unwrap().unwrap();
    assert_eq!(v["servers"][0]["thing"], json!(game_thing(&w.alice.id(), "craft")));
}

// a box that was cut off while a guest was taken off a server reads the
// ledger itself, by its place in the storage Worker's signed list, and the
// guest is on no network there any more; a box not in that list reads nothing
#[test]
fn a_box_reads_for_itself_who_was_taken_off() {
    use commonty_accounts_worker::allowance::box_message;
    use commonty_storage_net::allowance::own_entry;
    use commonty_storage_net::network::{feed_own, guests_of};
    let w = world();
    let me = public(&w.gus.device);
    ask(&w, &w.gus.device, &w.gus.chain, &w.his);
    assert_eq!(w.keeper.guest_servers(&me, now()).len(), 1);
    // taken off, and nobody tells this box
    let gone = Step::Revoke { guest: hex::encode(w.gus.id()), thing: game_thing(&w.alice.id(), "craft") };
    w.u.guest_step(&w.alice.id(), &w.alice.device, &gone).unwrap();
    assert_eq!(w.keeper.guest_servers(&me, now()).len(), 1);

    let listed = |keys: &[u8]| {
        let entry = |i: &u8| {
            let k = public(&key(*i));
            json!({ "name": format!("home{i}"), "key": hex::encode(k), "at": 7, "sig": hex::encode(key(WORKER).sign(box_message(&format!("home{i}"), &k, 7).as_bytes()).to_bytes()) })
        };
        json!({ "boxes": keys.iter().map(entry).collect::<Vec<_>>() }).to_string()
    };
    {
        let mut s = w.service.lock().unwrap();
        s.set_allowance(None, Some(public(&key(WORKER))));
        s.set_allowance_boxes(&listed(&[HERE]), now());
    }
    let users = format!("http://{}", commonty_accounts_worker::local::serve_at("127.0.0.1:0", w.service.clone()).unwrap());
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let fleet = public(&key(200));
    let entry = |i: u8| own_entry(&listed(&[i]), &public(&key(i))).unwrap();
    let e = guests_of(&agent, &users, &fleet, &key(THERE), &entry(THERE)).unwrap_err().0;
    assert!(e.contains("409"), "{e}");
    // another's entry, signed with a key of its own
    assert!(guests_of(&agent, &users, &fleet, &key(THERE), &entry(HERE)).is_err());

    let dir = tempfile::tempdir().unwrap();
    let feed = commonty_feed::Hub::new(NodeKey(public(&key(HERE))), Arc::new(BoxGate { servers: vec![] }), None, None);
    feed.set_carry(w.keeper.clone());
    let (hub, keeper, data, mine) = (feed.clone(), w.keeper.clone(), dir.path().to_path_buf(), entry(HERE));
    std::thread::spawn(move || {
        feed_own(hub, keeper, users, vec![], data, std::time::Duration::from_millis(100), Some(fleet), Box::new(move || Some((key(HERE), mine.clone()))))
    });
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !w.keeper.guest_servers(&me, now()).is_empty() {
        assert!(std::time::Instant::now() < end, "still on the server's network");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(w.keeper.guest_servers(&public(&w.zoe.device), now()).len(), 1, "nobody else is off");
}

// the owner's device brings the server's box, on the game protocol, the
// record of a guest it took off: the box holds it from then on and says so;
// whoever may not invite there gets no word, and nothing is taken from them
#[tokio::test]
async fn the_owner_hears_from_the_box_that_a_guest_is_off() {
    use commonty_storage_net::game::{Game, ALPN};
    use commonty_transport::{mem, Kind as PeerKind, NodeAddr, Peer, Roster, Transport};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let w = world();
    let me = public(&w.gus.device);
    let there = NodeKey(public(&key(THERE)));
    let hub = mem::Hub::new();
    let devices = Roster::new();
    for d in [&w.alice.device, &w.gus.device, &w.zoe.device, &key(222)] {
        devices.set(NodeKey(public(d)), Peer { kind: PeerKind::Device, name: "d".into(), owner: String::new() });
    }
    let at_box = hub.node(there, devices, vec![ALPN.to_vec()]);
    let game = Arc::new(Game { socket: "/nowhere".into(), router: commonty_network::Router::new(at_box.clone()), keeper: w.keeper.clone(), mine: Some(w.my.clone()) });
    tokio::spawn(async move {
        while let Some(conn) = at_box.accept().await {
            tokio::spawn(game.clone().answer(conn));
        }
    });
    let by = async |d: &SigningKey, record: &str| -> Value {
        let boxes = Roster::new();
        boxes.set(there, Peer { kind: PeerKind::Box, name: "box".into(), owner: String::new() });
        let conn = hub.node(NodeKey(public(d)), boxes, vec![]).dial(&NodeAddr::new(there), ALPN).await.unwrap();
        let mut s = conn.open().await.unwrap();
        s.send.write_all(json!({ "guests": record }).to_string().as_bytes()).await.unwrap();
        s.send.shutdown().await.unwrap();
        let mut out = Vec::new();
        (&mut s.recv).take(1 << 20).read_to_end(&mut out).await.unwrap();
        serde_json::from_slice(&out).unwrap()
    };

    ask(&w, &w.gus.device, &w.gus.chain, &w.his);
    assert_eq!(w.keeper.guest_servers(&me, now()).len(), 1);
    let thing = game_thing(&w.alice.id(), "craft");
    let (old, before) = w.keeper.server_record(&thing).unwrap();
    let before = String::from_utf8(before).unwrap();
    let gone = Step::Revoke { guest: hex::encode(w.gus.id()), thing: thing.clone() };
    let after = kept::guest_records(&w.u.guest_step(&w.alice.id(), &w.alice.device, &gone).unwrap());
    let newer = after.iter().find(|r| matches!(Rec::decode(r), Some(Rec::GuestsAt { .. }))).unwrap();
    let newer = std::str::from_utf8(newer).unwrap();
    // the guest, another server's guest, a stranger
    for d in [&w.gus.device, &w.zoe.device, &key(222)] {
        assert_eq!(by(d, newer).await["error"], "no game server of yours on this box");
    }
    assert_eq!(by(&w.alice.device, "hello").await["error"], "not a record of a server's guests");
    // what the names key did not sign, and an older one, change nothing: the
    // owner reads the number of what the box still holds
    let sig = newer.rfind("\"sig\":\"").unwrap() + 7;
    let forged = format!("{}{}{}", &newer[..sig], if newer[sig..].starts_with('0') { '1' } else { '0' }, &newer[sig + 1..]);
    for r in [forged.as_str(), &before] {
        assert_eq!(by(&w.alice.device, r).await, json!({ "ok": { "version": old } }));
    }
    assert_eq!(w.keeper.guest_servers(&me, now()).len(), 1);
    let said = by(&w.alice.device, newer).await;
    assert!(said["ok"]["version"].as_u64().unwrap() > old, "{said}");
    assert!(w.keeper.guest_servers(&me, now()).is_empty(), "off the network as the box says so");
}
