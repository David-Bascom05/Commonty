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
use commonty_storage_net::my_servers::{asking, MyServers};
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
    alice: Person,
    gus: Person,
    zoe: Person,
    // what gus's accept was answered with
    his: Vec<Vec<u8>>,
    keeper: Arc<Keeper>,
    server: DiskServers,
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
    server.set_my_servers(Arc::new(MyServers { guests: BoxGuests { keeper: keeper.clone(), feed }, book: Box::new(move || reach.clone()) }));
    let his = told.remove(1);
    World { u, alice, gus, zoe, his, keeper, server, _dir: dir }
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
