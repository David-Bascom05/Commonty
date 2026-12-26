//! A TV at a box (docs/design/tv.md, Threats): served what its owner's pass
//! names, and nothing else, whatever it asks.

use commonty_accounts_limited::list::{Stale, FRESH};
use commonty_accounts_limited::ordered::Order;
use commonty_accounts_limited::rules::Maker;
use commonty_accounts_limited::services::Tv;
use commonty_accounts_limited::testing::{conformance, Trial};
use commonty_accounts_limited::tv::{Pass, NOTE_MOST};
use commonty_accounts_limited::token::new_id;
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore, Scoped};
use commonty_storage::keys::{KeySigner, Keys};
use commonty_storage::stripe::{piece_name, stripe_name};
use commonty_storage_net::config::owner_signer;
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::tv::{pass_name, Heads, TvGate};
use commonty_storage_net::wire::{hex, now, request_id, Answer, Op, Request, Status};
use ed25519_dalek::SigningKey;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

type Key = [u8; 32];
const FILM: Key = [0xf1; 32];
const PRIVATE: Key = [0xee; 32];

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}
fn public(n: u8) -> Key {
    key(n).verifying_key().to_bytes()
}

/// The users Worker, as this box hears it: a head, nothing ordered, or
/// silence.
#[derive(Default)]
struct Worker(Mutex<(Option<Order>, bool, usize)>);
impl Worker {
    fn says(&self, order: Option<Order>) {
        self.0.lock().unwrap().0 = order;
    }
    fn silent(&self, silent: bool) {
        self.0.lock().unwrap().1 = silent;
    }
    fn asked(&self) -> usize {
        self.0.lock().unwrap().2
    }
}
impl Heads for Worker {
    fn head(&self, _: &Key, _: &Key) -> Result<Option<Order>, String> {
        let mut w = self.0.lock().unwrap();
        w.2 += 1;
        if w.1 { Err("no answer".into()) } else { Ok(w.0) }
    }
}

struct World {
    _dir: tempfile::TempDir,
    keys: Keys,
    space: Scoped,
    disk: Arc<DirStore>,
    worker: Arc<Worker>,
    server: PieceServer,
    pass: Pass,
}

const TV: u8 = 30;

// an owner with a film and something private stored, and a TV given the film
fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let keys = Keys::from_master([42; 32]);
    let disk = Arc::new(DirStore::create(&dir.path().join("box")).unwrap());
    let worker = Arc::new(Worker::default());
    let server = PieceServer::new(disk.clone(), key(10), &[keys.owner()], &[], &[], 1 << 30)
        .with_tvs(Arc::new(TvGate::new(worker.clone())));
    let space = Scoped::new(disk.clone(), &keys.owner());
    for (bundle, text) in [(FILM, b"film".as_slice()), (PRIVATE, b"mail")] {
        space.put(&piece_name(&bundle, 2, 1, 0), text).unwrap();
        space.put(&stripe_name(&bundle, 2, 1), text).unwrap();
    }
    space.put("index/1", b"index").unwrap();
    let pass = Pass::new([1; 32], [2; 32], [3; 32], &new_id().unwrap(), &public(TV), now()).unwrap();
    let mut w = World { _dir: dir, keys, space, disk, worker, server, pass };
    w.gives([FILM]);
    w.space.put(&shelf(TV, "titles"), b"sealed titles").unwrap();
    w
}

fn shelf(tv: u8, name: &str) -> String {
    format!("tv/{}/shelf/{name}", hex(&public(tv)))
}
fn note(tv: u8) -> String {
    format!("tv/{}/note", hex(&public(tv)))
}

impl World {
    fn puts(&mut self, next: Pass) {
        self.space.put(&pass_name(&public(TV), &next.order()), &next.encode()).unwrap();
        self.worker.says(Some(next.order()));
        self.pass = next;
    }
    fn gives<const N: usize>(&mut self, objects: [Key; N]) {
        self.puts(self.pass.with_objects(BTreeSet::from(objects)).unwrap());
    }
    fn send(&self, signer: &dyn KeySigner, op: Op, inner: &str, body: &[u8]) -> Answer {
        let name = format!("{}{inner}", owner_prefix(&self.keys.owner()));
        self.send_named(signer, op, &name, body)
    }
    fn send_named(&self, signer: &dyn KeySigner, op: Op, name: &str, body: &[u8]) -> Answer {
        let mut req = Request::new(op, name, 0, if op == Op::Range { 2 } else { 0 }, self.server.key(), body.to_vec());
        let frame = req.seal(signer, now() + 1).unwrap();
        let id = request_id(&frame).unwrap();
        Answer::open(&self.server.handle(&frame), &self.server.key(), &id).unwrap()
    }
    fn tv(&self, op: Op, inner: &str) -> Answer {
        self.send(&key(TV), op, inner, b"")
    }
    // the gate alone, at a time of the test's choosing
    fn at(&self, gate: &TvGate, inner: &str, maker: Maker, time: u64) -> Status {
        let mut req = Request::new(Op::Get, inner, 0, 0, self.server.key(), vec![]);
        req.from = public(TV);
        gate.answer(&req, &self.keys.owner(), inner, self.disk.as_ref(), maker, time).status
    }
    fn gate(&self) -> TvGate {
        TvGate::new(self.worker.clone())
    }
}

fn film() -> String {
    piece_name(&FILM, 2, 1, 0)
}

#[test]
fn a_tv_plays_what_it_was_given() {
    let w = world();
    assert_eq!(w.tv(Op::Get, &film()), Answer::ok(b"film".to_vec()));
    assert_eq!(w.tv(Op::Range, &film()), Answer::ok(b"fi".to_vec()));
    assert_eq!(w.tv(Op::Get, &stripe_name(&FILM, 2, 1)), Answer::ok(b"film".to_vec()));
    assert_eq!(w.tv(Op::Get, &shelf(TV, "titles")), Answer::ok(b"sealed titles".to_vec()));
    assert_eq!(w.tv(Op::Get, &shelf(TV, "absent")).status, Status::NotFound);
}

#[test]
fn a_tv_reads_nothing_else_of_its_owner() {
    let w = world();
    let other_tv = shelf(31, "titles");
    w.space.put(&other_tv, b"another's").unwrap();
    let own_pass = pass_name(&public(TV), &w.pass.order());
    for name in [
        piece_name(&PRIVATE, 2, 1, 0).as_str(), &stripe_name(&PRIVATE, 2, 1), "index/1", "account", "account-head", "manifests/1",
        &other_tv, &own_pass, &note(TV), &format!("tv/{}/shelf", hex(&public(TV))),
        // the film's name dressed as another's, and names that climb
        &film().to_uppercase(), &format!("{}x", film()), &shelf(TV, "../pass/1"), &shelf(TV, "../../../index/1"),
    ] {
        for op in [Op::Get, Op::Range, Op::Exists] {
            let a = w.tv(op, name);
            assert!(matches!(a.status, Status::Refused | Status::Bad), "{op:?} {name}: {a:?}");
        }
    }
    for prefix in ["", "pieces/", "tv/", &format!("tv/{}/shelf/", hex(&public(TV)))] {
        for op in [Op::List, Op::ListPage] {
            assert_ne!(w.tv(op, prefix).status, Status::Ok, "{op:?} {prefix}");
        }
    }
}

#[test]
fn a_tv_changes_nothing_but_its_own_note() {
    let w = world();
    let me = key(TV);
    for name in [film().as_str(), "index/1", "account", &shelf(TV, "titles"), &note(31), &pass_name(&public(TV), &w.pass.order()), &pass_name(&public(31), &w.pass.order())] {
        let before = w.space.get(name).ok();
        for op in [Op::Put, Op::Delete, Op::Place, Op::RecoveryCommit, Op::ReserveCapacity] {
            assert_ne!(w.send(&me, op, name, b"mine").status, Status::Ok, "{op:?} {name}");
        }
        assert_eq!(w.space.get(name).ok(), before, "{name}");
    }
    assert_eq!(w.send(&me, Op::Put, &note(TV), b"stopped at 12").status, Status::Ok);
    assert_eq!(w.space.get(&note(TV)).unwrap(), b"stopped at 12");
    assert_eq!(w.send(&me, Op::Put, &note(TV), &vec![0; NOTE_MOST as usize]).status, Status::Ok);
    assert_eq!(w.send(&me, Op::Put, &note(TV), &vec![0; NOTE_MOST as usize + 1]).status, Status::Refused);
    assert_ne!(w.send(&me, Op::Delete, &note(TV), b"").status, Status::Ok);
}

#[test]
fn a_tv_is_a_stranger_outside_its_owners_space() {
    let w = world();
    let elsewhere = owner_prefix(&[9; 32]);
    for name in [film(), shelf(TV, "titles"), note(TV)] {
        assert_eq!(w.send_named(&key(TV), Op::Get, &format!("{elsewhere}{name}"), b"").status, Status::Refused);
    }
    for op in [Op::Reach, Op::Home] {
        assert_ne!(w.send_named(&key(TV), op, "", b"").status, Status::Ok, "{op:?}");
    }
}

#[test]
fn a_key_no_one_let_in_is_refused_and_asks_the_worker_nothing() {
    let w = world();
    for name in [film(), shelf(TV, "titles"), shelf(77, "titles"), note(77)] {
        assert_eq!(w.send(&key(77), Op::Get, &name, b"").status, Status::Refused);
    }
    assert_eq!(w.worker.asked(), 0);
    assert_eq!(w.server.knows(&public(77)), None);
}

#[test]
fn a_box_knows_a_tv_as_a_tv_and_an_owners_device_as_a_device() {
    let w = world();
    assert_eq!(w.server.knows(&public(TV)), Some(commonty_transport::Kind::Tv));
    assert_eq!(w.server.knows(&owner_signer(&w.keys).public()), Some(commonty_transport::Kind::Device));
}

#[test]
fn a_request_sent_again_is_refused() {
    let w = world();
    let name = format!("{}{}", owner_prefix(&w.keys.owner()), film());
    let mut req = Request::new(Op::Get, &name, 0, 0, w.server.key(), vec![]);
    let frame = req.seal(&key(TV), now() + 1).unwrap();
    let id = request_id(&frame).unwrap();
    let send = || Answer::open(&w.server.handle(&frame), &w.server.key(), &id).unwrap().status;
    assert_eq!(send(), Status::Ok);
    assert_eq!(send(), Status::Stale);
}

#[test]
fn a_removed_tv_is_refused_within_ten_seconds() {
    let mut w = world();
    let gate = w.gate();
    let t = now();
    assert_eq!(w.at(&gate, &film(), Maker::Own, t), Status::Ok);
    w.puts(w.pass.removed(t).unwrap());
    assert_eq!(w.at(&gate, &film(), Maker::Own, t + FRESH), Status::Refused);
    assert_eq!(w.at(&gate, &shelf(TV, "titles"), Maker::Own, t + FRESH), Status::Refused);
}

#[test]
fn a_removal_counts_at_a_box_it_never_reached() {
    let w = world();
    let gate = w.gate();
    let t = now();
    assert_eq!(w.at(&gate, &film(), Maker::Own, t), Status::Ok);
    // ordered at the Worker; this box was away and still holds the old pass
    w.worker.says(Some(w.pass.removed(t).unwrap().order()));
    assert_eq!(w.at(&gate, &film(), Maker::Own, t + FRESH), Status::Refused);
    assert_eq!(w.at(&gate, &film(), Maker::Own, t + 5 * FRESH), Status::Refused);
}

#[test]
fn a_silent_worker_stops_a_tv_after_ten_seconds_and_not_before() {
    let w = world();
    let gate = w.gate();
    let t = now();
    assert_eq!(w.at(&gate, &film(), Maker::Own, t), Status::Ok);
    w.worker.silent(true);
    assert_eq!(w.at(&gate, &film(), Maker::Own, t + FRESH - 1), Status::Ok, "a short silence does not stop a film");
    assert_eq!(w.at(&gate, &film(), Maker::Own, t + FRESH), Status::Refused);
    w.worker.silent(false);
    assert_eq!(w.at(&gate, &film(), Maker::Own, t + FRESH + 1), Status::Ok, "and it goes on once the Worker answers");
}

#[test]
fn a_title_taken_back_is_refused_and_one_added_plays() {
    let mut w = world();
    let gate = w.gate();
    let t = now();
    assert_eq!(w.at(&gate, &film(), Maker::Own, t), Status::Ok);
    w.gives([PRIVATE]);
    assert_eq!(w.at(&gate, &film(), Maker::Own, t + FRESH), Status::Refused);
    assert_eq!(w.at(&gate, &piece_name(&PRIVATE, 2, 1, 0), Maker::Own, t + FRESH), Status::Ok);
}

#[test]
fn an_older_pass_never_comes_back() {
    let mut w = world();
    let gate = w.gate();
    let t = now();
    let old = w.pass.order();
    w.gives([PRIVATE]);
    assert_eq!(w.at(&gate, &film(), Maker::Own, t), Status::Refused);
    // a Worker that shows the head before
    w.worker.says(Some(old));
    assert_eq!(w.at(&gate, &film(), Maker::Own, t + FRESH), Status::Refused);
}

#[test]
fn a_pass_nobody_ordered_counts_for_nothing() {
    let w = world();
    let t = now();
    let wide = w.pass.with_objects(BTreeSet::from([FILM, PRIVATE])).unwrap();
    // put on the box beside the ordered one, and over it
    w.space.put(&pass_name(&public(TV), &wide.order()), &wide.encode()).unwrap();
    assert_eq!(w.at(&w.gate(), &piece_name(&PRIVATE, 2, 1, 0), Maker::Own, t), Status::Refused);
    w.space.put(&pass_name(&public(TV), &w.pass.order()), &wide.encode()).unwrap();
    assert_eq!(w.at(&w.gate(), &piece_name(&PRIVATE, 2, 1, 0), Maker::Own, t), Status::Refused);
    w.worker.says(None);
    assert_eq!(w.at(&w.gate(), &film(), Maker::Own, t), Status::Refused);
}

#[test]
fn it_ends_by_itself_and_with_its_owner() {
    let w = world();
    let t = now();
    assert_eq!(w.at(&w.gate(), &film(), Maker::Gone, t), Status::Refused);
    let year = commonty_accounts_limited::rules::MAX_LIFE;
    assert_eq!(w.at(&w.gate(), &film(), Maker::Own, t + year - 60), Status::Ok);
    assert_eq!(w.at(&w.gate(), &film(), Maker::Own, t + year + 60), Status::Refused);
}

#[test]
fn a_film_asks_the_worker_a_few_times_a_minute_not_a_request() {
    let w = world();
    let gate = w.gate();
    let t = now();
    for i in 0..600 {
        assert_eq!(w.at(&gate, &film(), Maker::Own, t + i / 10), Status::Ok);
    }
    assert!(w.worker.asked() <= 13, "{} times a minute", w.worker.asked());
}

#[test]
fn a_refused_tv_does_not_ask_the_worker_at_every_request() {
    let w = world();
    let gate = w.gate();
    w.worker.says(None);
    for _ in 0..100 {
        assert_eq!(w.at(&gate, &film(), Maker::Own, now()), Status::Refused);
    }
    assert!(w.worker.asked() <= 5, "{}", w.worker.asked());
}

// every protocol a box speaks, over connections as it takes them
#[tokio::test]
async fn a_tv_speaks_no_protocol_but_storage() {
    use commonty_storage_net::link::{serve_all, BoxTrust, Other, ALPN};
    use commonty_transport::{mem, Conn, Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let w = world();
    let name = format!("{}{}", owner_prefix(&w.keys.owner()), film());
    let mut req = Request::new(Op::Get, &name, 0, 0, w.server.key(), vec![]);
    let frame = req.seal(&key(TV), now() + 1).unwrap();
    let id = request_id(&frame).unwrap();
    let (me, server) = (w.server.key(), Arc::new(w.server));

    let others: Vec<&'static [u8]> = vec![
        commonty_storage_convert::ALPN, commonty_storage_net::compute_now::ALPN, commonty_storage_net::game::ALPN, b"something later",
    ];
    // each of them answers whoever reaches it
    let greets: Other = Arc::new(|conn: Conn| {
        Box::pin(async move {
            while let Ok(mut s) = conn.accept().await {
                let _ = s.send.write_all(b"hello").await;
                let _ = s.send.shutdown().await;
            }
        })
    });
    let hub = mem::Hub::new();
    let trust = Arc::new(BoxTrust { boxes: Roster::new(), servers: vec![server.clone()] });
    let mut protocols: Vec<Vec<u8>> = others.iter().map(|a| a.to_vec()).collect();
    protocols.push(ALPN.to_vec());
    let at_box = hub.node(NodeKey(me), trust, protocols);
    let extra = vec![(others[3], greets.clone())];
    tokio::spawn(serve_all(at_box, server, None, None, Some(greets.clone()), None, Some(greets.clone()), Some(greets), None, extra));
    let device = |k: Key| {
        let roster = Roster::new();
        roster.set(NodeKey(me), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
        hub.node(NodeKey(k), roster, vec![])
    };
    let (tv, owners) = (device(public(TV)), device(owner_signer(&w.keys).public()));
    async fn ask(node: &Arc<mem::MemTransport>, to: Key, alpn: &[u8], bytes: &[u8]) -> Vec<u8> {
        let asked = async {
            let conn = node.dial(&NodeAddr::new(NodeKey(to)), alpn).await.ok()?;
            let mut s = conn.open().await.ok()?;
            s.send.write_all(bytes).await.ok()?;
            s.send.shutdown().await.ok()?;
            let mut out = Vec::new();
            s.recv.read_to_end(&mut out).await.ok()?;
            Some(out)
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), asked).await.expect("answered or closed").unwrap_or_default()
    }
    for alpn in others {
        let said = String::from_utf8_lossy(alpn);
        assert_eq!(ask(&tv, me, alpn, b"{}").await, b"", "a TV was let into {said}");
        assert_eq!(ask(&owners, me, alpn, b"{}").await, b"hello", "{said} is there for a device");
    }
    let answer = ask(&tv, me, ALPN, &frame).await;
    assert_eq!(Answer::open(&answer, &me, &id).unwrap(), Answer::ok(b"film".to_vec()));
}

// the limited keys' own kit, on the handler a box runs
#[test]
fn every_tv_action_is_checked() {
    conformance::<Tv>(|t: &Trial<Tv>| {
        let dir = tempfile::tempdir().unwrap();
        let store = DirStore::create(&dir.path().join("box")).unwrap();
        let owner = [5; 32];
        let space = format!("{}tv/{}/", owner_prefix(&owner), hex(&public(TV)));
        store.put(&format!("{space}shelf/{}", t.part), b"file").unwrap();
        // the kit's key, as this TV's when it is the one asking
        let mut pass = Pass { number: t.list.number.max(1), account: [1; 32], id: [2; 32], shelf: t.thing, keys: t.list.clone(), objects: BTreeSet::new() };
        for (id, e) in pass.keys.keys.iter_mut() {
            let whose = if id == t.key { TV } else { 99 };
            e.auth = commonty_accounts_limited::list::Auth::Proof { public: hex(&public(whose)) };
        }
        store.put(&format!("{}{}", owner_prefix(&owner), pass_name(&public(TV), &pass.order())), &pass.encode()).unwrap();
        let worker = Arc::new(Worker::default());
        match t.seen.current(t.list, t.time) {
            Ok(()) => worker.says(Some(pass.order())),
            Err(Stale::Old) => worker.silent(true),
            Err(_) => worker.says(Some(Order { number: pass.number + 1, ..pass.order() })),
        }
        let (op, inner) = match t.action {
            Tv::Play => (Op::Get, shelf(TV, t.part)),
            Tv::Note => (Op::Put, note(TV)),
        };
        let mut req = Request::new(op, &inner, 0, 0, [0; 32], if op == Op::Put { b"note".to_vec() } else { vec![] });
        req.from = public(TV);
        let done = TvGate::new(worker).answer(&req, &owner, &inner, &store, t.maker, t.time).status == Status::Ok;
        assert_eq!(store.exists(&format!("{space}note")).unwrap(), done && op == Op::Put, "a refused note is not kept");
        done
    });
}
