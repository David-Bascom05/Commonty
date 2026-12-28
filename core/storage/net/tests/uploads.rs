// What a box lets a locked phone's add key do (docs/design/add-key.md), asked
// with signed frames as they come over the network, on a real disk.
use commonty_storage::account::{Account, Member, ACCOUNT};
use commonty_storage::adder::{drop_name, Grant, GOOD_FOR};
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Key, KeySigner};
use commonty_storage_net::adders::NO_ROOM;
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::wire::{hex, now, request_id, Answer, Op, Request, Status};
use commonty_storage_net::link::{serve_with, BoxTrust, ALPN};
use commonty_transport::{mem::Hub, Conn, Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
use ed25519_dalek::SigningKey;
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PHONE: u8 = 2;
const LAPTOP: u8 = 3;
const TABLET: u8 = 4;
// the phone's add key, and the tablet's
const ADDS: u8 = 7;
const TABLET_ADDS: u8 = 8;

fn key(n: u8) -> SigningKey { SigningKey::from_bytes(&[n; 32]) }
fn public(n: u8) -> Key { key(n).public() }
fn member(n: u8) -> Member { Member { id: n as u64, name: format!("d{n}"), sign: public(n), seal: [n; 32] } }
fn keys(n: u8) -> GenKeys { GenKeys::from_secret([n; 32], &[n + 1; 32]) }
fn of(name: &str) -> String { format!("{}{name}", owner_prefix(&public(1))) }
fn part(adder: u8, item: u8, part: Option<u64>) -> String { of(&drop_name(&public(adder), &[item; 16], part)) }
fn grant_name(adder: u8) -> String { of(&format!("adders/{}", hex(&public(adder)))) }

struct Home { dir: tempfile::TempDir, server: Arc<PieceServer>, account: Account }

fn serve(dir: &std::path::Path) -> PieceServer {
    let disk = Arc::new(DirStore::create(dir).unwrap());
    PieceServer::new(disk, key(10), &[public(1)], &[public(11)], &[public(12)], 1 << 30)
}

impl Home {
    // a box with half its disk free, the account on it with its three devices
    fn new() -> Home {
        let dir = tempfile::tempdir().unwrap();
        let server = Arc::new(serve(&dir.path().join("box")).uploads_on_a_disk_of(500 << 20, 1000 << 20));
        let mut account = Account::new(public(1));
        account.append(&key(1), 1, [9; 32], vec![member(PHONE), member(LAPTOP), member(TABLET)], &keys(20), None, &[]).unwrap();
        let h = Home { dir, server, account };
        h.tell_account();
        h
    }
    fn restarted(&mut self) {
        self.server = Arc::new(serve(&self.dir.path().join("box")).uploads_on_a_disk_of(500 << 20, 1000 << 20));
    }
    fn tell_account(&self) {
        assert_eq!(self.ask(1, Op::Put, &of(ACCOUNT), &self.account.encode()).status, Status::Ok);
    }
    fn ask(&self, signer: u8, op: Op, name: &str, body: &[u8]) -> Answer { self.ask_with(signer, op, name, 0, body) }
    fn ask_with(&self, signer: u8, op: Op, name: &str, a: u64, body: &[u8]) -> Answer {
        let frame = self.frame(signer, op, name, a, body);
        self.open(&frame, &self.server.handle(&frame))
    }
    fn frame(&self, signer: u8, op: Op, name: &str, a: u64, body: &[u8]) -> Vec<u8> {
        Request::new(op, name, a, 0, self.server.key(), body.to_vec()).seal(&key(signer), now() + 1).unwrap()
    }
    fn open(&self, frame: &[u8], answer: &[u8]) -> Answer { Answer::open(answer, &self.server.key(), &request_id(frame).unwrap()).unwrap() }
    fn remove_the_phone(&mut self) {
        self.account.append(&key(LAPTOP), 2, [9; 32], vec![member(LAPTOP), member(TABLET)], &keys(30), Some(&keys(20)), &[]).unwrap();
        self.tell_account();
    }
    fn grant(&self, device: u8, adder: u8, number: u64) -> Grant {
        Grant { owner: public(1), device: public(device), adder: public(adder), gen: self.account.gen(), number, ends: now() + GOOD_FOR, bytes: 10_000, parts: 10, half: 15_000 }
    }
    // put there by the laptop, as any of the account's devices may carry it
    fn give(&self, device: u8, g: &Grant) -> Answer {
        self.ask(LAPTOP, Op::Put, &of(&format!("adders/{}", hex(&g.adder))), &g.sign(&key(device)).unwrap())
    }
    fn whole(&self, signer: u8, name: &str, bytes: &[u8]) -> Answer {
        self.ask_with(signer, Op::Exists, name, bytes.len() as u64, blake3::hash(bytes).as_bytes())
    }
}
fn ok(a: Answer) { assert_eq!((a.status, String::from_utf8_lossy(&a.body).into_owned()), (Status::Ok, String::new())); }
fn no(a: Answer, what: &str) { assert_eq!(a.status, Status::Refused, "{what}: {}", String::from_utf8_lossy(&a.body)); }

#[test]
fn a_phone_puts_parts_down_and_its_owner_takes_them() {
    let h = Home::new();
    let (first, head) = (part(ADDS, 1, Some(0)), part(ADDS, 1, None));
    no(h.ask(ADDS, Op::Put, &first, b"sealed"), "before any grant");
    ok(h.give(PHONE, &h.grant(PHONE, ADDS, 1)));
    ok(h.ask(ADDS, Op::Put, &first, b"sealed"));
    ok(h.ask(ADDS, Op::Put, &head, b"header"));
    assert_eq!(h.ask(ADDS, Op::Put, &first, b"sealed"), Answer::ok(b"held".to_vec()), "sent again");
    assert_eq!(h.whole(ADDS, &first, b"sealed"), Answer::ok(vec![1]));
    assert_eq!(h.whole(ADDS, &first, b"sealeD"), Answer::ok(vec![0]));
    assert_eq!(h.whole(ADDS, &part(ADDS, 1, Some(1)), b"sealed"), Answer::ok(vec![0]), "not there");
    // the account's devices read and clear it, as all else in the space
    assert_eq!(h.ask(LAPTOP, Op::Get, &first, &[]), Answer::ok(b"sealed".to_vec()));
    ok(h.ask(LAPTOP, Op::Delete, &first, &[]));
    assert_eq!(h.ask(LAPTOP, Op::Get, &first, &[]).status, Status::NotFound);
    no(h.ask(LAPTOP, Op::Put, &first, b"other"), "an owner's device puts a part");
}

#[test]
fn an_add_key_may_ask_nothing_else() {
    let h = Home::new();
    ok(h.give(PHONE, &h.grant(PHONE, ADDS, 1)));
    ok(h.give(TABLET, &h.grant(TABLET, TABLET_ADDS, 1)));
    let (mine, theirs) = (part(ADDS, 1, Some(0)), part(TABLET_ADDS, 1, Some(0)));
    ok(h.ask(ADDS, Op::Put, &mine, b"sealed"));
    ok(h.ask(TABLET_ADDS, Op::Put, &theirs, b"sealed"));
    ok(h.ask(LAPTOP, Op::Put, &of("index/1"), b"catalog"));
    let ops = [Op::Get, Op::Range, Op::Exists, Op::Put, Op::Delete, Op::List, Op::ListPage, Op::Spot, Op::Place, Op::ReserveCapacity, Op::ChargedUsage,
        Op::ProtectionState, Op::RecoveryCommit, Op::RecoveryReceipt, Op::RetirementProof];
    let names = [mine.clone(), theirs.clone(), part(TABLET_ADDS, 9, Some(0)), grant_name(ADDS), grant_name(9), of("index/1"), of("index/2"), of(ACCOUNT), of("account-head"),
        of("pieces/ab"), of("stripes/ab"), of("keep/ab"), of("drops/"), of(""), of("recovery/policy"), of("drops/x"), format!("{mine}/x"), "s/ab/x".into(), "public/x".into()];
    for op in ops {
        for name in &names {
            if *name == mine && matches!(op, Op::Put | Op::Exists) { continue; }
            let a = h.ask(ADDS, op, name, b"sealed");
            assert!(!matches!(a.status, Status::Ok | Status::NotFound), "{op:?} {name}: {:?}", a.status);
            // and it is told no more than a key nobody knows
            assert_eq!(a, h.ask(99, op, name, b"sealed"), "{op:?} {name}");
        }
    }
    for op in [Op::Free, Op::Disks, Op::Reach, Op::Home] { no(h.ask(ADDS, op, "", &[]), "a question about the box"); }
    no(h.ask(ADDS, Op::Put, &mine, b"other"), "a part changed");
    assert_eq!(h.ask(LAPTOP, Op::Get, &mine, &[]), Answer::ok(b"sealed".to_vec()));
    assert_eq!(h.ask(LAPTOP, Op::Get, &theirs, &[]), Answer::ok(b"sealed".to_vec()));
    assert_eq!(h.ask(LAPTOP, Op::Get, &of("index/1"), &[]), Answer::ok(b"catalog".to_vec()));
}

#[test]
fn a_removed_phone_adds_nothing_from_the_moment_the_box_has_the_link() {
    let mut h = Home::new();
    ok(h.give(PHONE, &h.grant(PHONE, ADDS, 1)));
    ok(h.give(TABLET, &h.grant(TABLET, TABLET_ADDS, 1)));
    ok(h.ask(ADDS, Op::Put, &part(ADDS, 1, Some(0)), b"sealed"));
    assert!(h.server.adds_for_any(&public(ADDS)));
    h.remove_the_phone();
    no(h.ask(ADDS, Op::Put, &part(ADDS, 1, Some(1)), b"sealed"), "a removed phone");
    assert!(!h.server.adds_for_any(&public(ADDS)), "and is let in no more");
    no(h.give(PHONE, &h.grant(PHONE, ADDS, 2)), "a grant it signs after");
    // the tablet stays, and needs a grant of the new generation
    no(h.ask(TABLET_ADDS, Op::Put, &part(TABLET_ADDS, 1, Some(0)), b"sealed"), "the old generation");
    ok(h.give(TABLET, &h.grant(TABLET, TABLET_ADDS, 2)));
    ok(h.ask(TABLET_ADDS, Op::Put, &part(TABLET_ADDS, 1, Some(0)), b"sealed"));
    // what the phone had put down is still there for the owner to look at
    assert_eq!(h.ask(LAPTOP, Op::Get, &part(ADDS, 1, Some(0)), &[]), Answer::ok(b"sealed".to_vec()));
}

#[test]
fn only_a_higher_number_replaces_a_grant() {
    let mut h = Home::new();
    let old = h.grant(PHONE, ADDS, 4);
    ok(h.give(PHONE, &old));
    assert_eq!(h.give(PHONE, &old), Answer::ok(b"held".to_vec()));
    // a new add key of the same phone: the one before is over
    ok(h.give(PHONE, &h.grant(PHONE, 9, 5)));
    no(h.ask(ADDS, Op::Put, &part(ADDS, 1, Some(0)), b"sealed"), "the replaced key");
    let later = Grant { ends: old.ends + 3600, ..old.clone() };
    for g in [&old, &later] { no(h.give(PHONE, g), "an old grant shown again"); }
    no(h.ask(LAPTOP, Op::Delete, &grant_name(9), &[]), "the newest grant taken away");
    ok(h.ask(LAPTOP, Op::Delete, &grant_name(ADDS), &[]));
    h.restarted();
    no(h.give(PHONE, &old), "and again after a restart");
    ok(h.ask(9, Op::Put, &part(9, 1, Some(0)), b"sealed"));
    // not signed by the device it names, or under another key's name
    let mut forged = h.grant(PHONE, ADDS, 9).sign(&key(PHONE)).unwrap();
    *forged.last_mut().unwrap() ^= 1;
    assert_eq!(h.ask(LAPTOP, Op::Put, &grant_name(ADDS), &forged).status, Status::Bad);
    let other = h.grant(PHONE, ADDS, 9).sign(&key(PHONE)).unwrap();
    assert_eq!(h.ask(LAPTOP, Op::Put, &grant_name(9), &other).status, Status::Bad);
    // an end nobody may ask for, and one that has passed
    for (number, ends) in [(10, now() + 40 * 86_400), (11, now() - 1)] {
        ok(h.give(PHONE, &Grant { ends, ..h.grant(PHONE, ADDS, number) }));
        no(h.ask(ADDS, Op::Put, &part(ADDS, 1, Some(0)), b"sealed"), "a grant with a wrong end");
    }
}

#[test]
fn two_phones_share_the_half_and_a_restart_forgets_nothing() {
    let mut h = Home::new();
    ok(h.give(PHONE, &h.grant(PHONE, ADDS, 1)));
    ok(h.give(TABLET, &h.grant(TABLET, TABLET_ADDS, 1)));
    let full = |a: Answer| assert_eq!((a.status, a.body), (Status::Refused, NO_ROOM.as_bytes().to_vec()));
    // 10,000 bytes each, 15,000 together
    ok(h.ask(ADDS, Op::Put, &part(ADDS, 1, Some(0)), &[1; 9_000]));
    full(h.ask(ADDS, Op::Put, &part(ADDS, 1, Some(1)), &[1; 1_001]));
    ok(h.ask(TABLET_ADDS, Op::Put, &part(TABLET_ADDS, 1, Some(0)), &[1; 6_000]));
    full(h.ask(TABLET_ADDS, Op::Put, &part(TABLET_ADDS, 1, Some(1)), &[1; 1]));
    h.restarted();
    full(h.ask(TABLET_ADDS, Op::Put, &part(TABLET_ADDS, 1, Some(1)), &[1; 1]));
    // taken in by a device, there is room again
    ok(h.ask(LAPTOP, Op::Delete, &part(ADDS, 1, Some(0)), &[]));
    ok(h.ask(TABLET_ADDS, Op::Put, &part(TABLET_ADDS, 1, Some(1)), &[1; 1_000]));
    // and the number of parts has its end too
    for n in 0..10 { ok(h.ask(ADDS, Op::Put, &part(ADDS, 2, Some(n)), b"x")); }
    full(h.ask(ADDS, Op::Put, &part(ADDS, 2, None), b"x"));
}

#[test]
fn a_box_nearly_full_keeps_its_last_tenth() {
    let mut h = Home::new();
    h.server = Arc::new(serve(&h.dir.path().join("box")).uploads_on_a_disk_of(100_100, 1_000_000));
    ok(h.give(PHONE, &h.grant(PHONE, ADDS, 1)));
    ok(h.ask(ADDS, Op::Put, &part(ADDS, 1, Some(0)), &[1; 100]));
    let a = h.ask(ADDS, Op::Put, &part(ADDS, 1, Some(1)), &[1; 101]);
    assert_eq!((a.status, a.body), (Status::Refused, NO_ROOM.as_bytes().to_vec()));
}

#[test]
fn two_parts_at_once_do_not_both_take_the_last_room() {
    let h = Home::new();
    ok(h.give(PHONE, &h.grant(PHONE, ADDS, 1)));
    let taken: usize = std::thread::scope(|s| {
        let asks: Vec<_> = (0..8).map(|n| { let h = &h; s.spawn(move || h.ask(ADDS, Op::Put, &part(ADDS, 1, Some(n)), &[1; 3_000]).status == Status::Ok) }).collect();
        asks.into_iter().map(|a| a.join().unwrap() as usize).sum()
    });
    assert_eq!(taken, 3);
}

#[test]
fn the_disk_says_what_the_box_counted() {
    let h = Home::new();
    ok(h.give(PHONE, &h.grant(PHONE, ADDS, 1)));
    ok(h.ask(ADDS, Op::Put, &part(ADDS, 1, Some(0)), &[1; 700]));
    let disk = DirStore::create(&h.dir.path().join("box")).unwrap();
    assert_eq!(disk.sizes(&of("drops/")).unwrap(), vec![(part(ADDS, 1, Some(0)), 700)]);
    assert!(disk.exists(&grant_name(ADDS)).unwrap());
}

// the box on the network, with the protocols it answers, and a key's own end
fn network(h: &Home) -> (Arc<Hub>, tokio::task::JoinHandle<()>) {
    let hub = Hub::new();
    let trust = Arc::new(BoxTrust { boxes: Roster::new(), servers: vec![h.server.clone()] });
    let me = hub.node(NodeKey(h.server.key()), trust, vec![ALPN.to_vec(), commonty_feed::ALPN.to_vec()]);
    (hub, tokio::spawn(serve_with(me, h.server.clone(), None, None)))
}
async fn dial(h: &Home, hub: &Arc<Hub>, from: u8, alpn: &[u8]) -> Result<Conn, commonty_transport::Error> {
    let boxes = Roster::new();
    boxes.set(NodeKey(h.server.key()), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
    hub.node(NodeKey(public(from)), boxes, vec![]).dial(&NodeAddr::new(NodeKey(h.server.key())), alpn).await
}
async fn over(h: &Home, conn: &Conn, frame: &[u8]) -> Option<Answer> {
    let mut s = conn.open().await.ok()?;
    s.send.write_all(frame).await.ok()?;
    s.send.shutdown().await.ok()?;
    let mut got = vec![];
    s.recv.read_to_end(&mut got).await.ok()?;
    (!got.is_empty()).then(|| h.open(frame, &got))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_lasts_as_long_as_the_grant_and_is_for_uploads_alone() {
    let mut h = Home::new();
    let (hub, _box) = network(&h);
    assert!(dial(&h, &hub, ADDS, ALPN).await.is_err(), "let in with no grant");
    ok(h.give(PHONE, &h.grant(PHONE, ADDS, 1)));
    let conn = dial(&h, &hub, ADDS, ALPN).await.unwrap();
    ok(over(&h, &conn, &h.frame(ADDS, Op::Put, &part(ADDS, 1, Some(0)), 0, b"sealed")).await.unwrap());
    // no other protocol answers the key, though a device's would be
    let feed = dial(&h, &hub, ADDS, commonty_feed::ALPN).await.unwrap();
    tokio::time::timeout(Duration::from_secs(20), feed.closed()).await.expect("the feed stays open to an add key");
    h.remove_the_phone();
    assert_eq!(over(&h, &conn, &h.frame(ADDS, Op::Put, &part(ADDS, 1, Some(1)), 0, b"sealed")).await, None);
    tokio::time::timeout(Duration::from_secs(20), conn.closed()).await.expect("the connection outlives the phone's place in the account");
    assert!(dial(&h, &hub, ADDS, ALPN).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_upload_comes_through_the_cloudflare_relay() {
    let h = Home::new();
    ok(h.give(PHONE, &h.grant(PHONE, ADDS, 1)));
    let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", relay.local_addr().unwrap());
    let _box = tokio::spawn(commonty_storage_net::service::relay(h.server.clone(), key(10), base));
    let mut ws = tokio_tungstenite::accept_async(relay.accept().await.unwrap().0).await.unwrap();
    let mut through = async |frame: Vec<u8>| {
        ws.send(tokio_tungstenite::tungstenite::Message::Binary([vec![0, 0, 0, 1], frame.clone()].concat().into())).await.unwrap();
        loop {
            match ws.next().await.unwrap().unwrap() {
                tokio_tungstenite::tungstenite::Message::Binary(b) => return h.open(&frame, &b[4..]),
                _ => continue,
            }
        }
    };
    let name = part(ADDS, 1, Some(0));
    no(through(h.frame(ADDS, Op::Put, &name, 0, b"sealed")).await, "an upload by the relay");
    no(through(h.frame(ADDS, Op::Exists, &name, 6, blake3::hash(b"sealed").as_bytes())).await, "a question about one");
    // a device's own request goes that way as before
    assert_eq!(through(h.frame(LAPTOP, Op::Get, &name, 0, &[])).await.status, Status::NotFound);
}

#[test]
fn a_phones_file_goes_to_a_box_over_the_network_and_opens_there_for_the_owner() {
    use commonty_storage::dropped::{open_header, open_part, About};
    use commonty_storage::keys::Ring;
    use commonty_storage::sending::{DropBox, Sent, Upload};
    use commonty_storage_net::drops::DropAt;
    use commonty_storage_net::remote::Route;
    let h = Home::new();
    ok(h.give(PHONE, &Grant { bytes: 1 << 20, half: 1 << 20, ..h.grant(PHONE, ADDS, 1) }));
    let rt = tokio::runtime::Runtime::new().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    rt.spawn(commonty_storage_net::service::direct(listener, h.server.clone(), key(10)));
    let routes = vec![Route::Relay("http://127.0.0.1:9".into()), Route::Direct(format!("http://{addr}"))];
    assert!(DropAt::new(&public(1), h.server.key(), Arc::new(key(ADDS)), routes[..1].to_vec(), None).is_none(), "only by the relay");
    let at = DropAt::new(&public(1), h.server.key(), Arc::new(key(ADDS)), routes, None).unwrap();
    let file = vec![7u8; 5000];
    let mut u = Upload::begin(About { name: "a.jpg".into(), ..About::default() }, &file[..]).unwrap();
    let inbox = keys(20).inbox_public();
    let sent = u.go(&key(ADDS), (1, &inbox), &mut std::io::Cursor::new(&file), &[(1, &at)], now(), &mut |_| Ok(true)).unwrap();
    assert_eq!(sent, Sent::All);
    let get = |p| h.ask(LAPTOP, Op::Get, &of(&drop_name(&public(ADDS), &u.id(), p)), &[]).body;
    let mut ring = Ring::default();
    ring.gens.insert(1, keys(20));
    let head = open_header(&ring, &public(ADDS), &u.id(), &get(None)).unwrap();
    assert_eq!(open_part(&head, 0, &get(Some(0))).unwrap(), file);
    let name = drop_name(&public(ADDS), &u.id(), Some(0));
    assert!(at.whole(&name, get(Some(0)).len() as u64, blake3::hash(&get(Some(0))).as_bytes()).unwrap());
    assert!(!at.whole(&name, 3, &[0; 32]).unwrap());
}
