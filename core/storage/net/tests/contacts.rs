//! A box's half of recovery contacts (contacts.rs), asked as anyone would ask
//! it: signed frames, answered by the whole server; the users log is the users
//! Worker's own code, and signed time the stand-in operators'.
//! ann is account 2 with the recovery key 3 and the device 4; bob is account
//! 10 with the recovery key 11 and the device 12; 20 is the one-off key bob
//! accepts with, 21 his own; 31 and on are boxes.

use commonty_accounts_contacts::space::{self, Of, Order};
use commonty_accounts_contacts::parts;
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::signin::{Change, Step, Way, DEVICE};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::closing;
use commonty_accounts_worker::recovery_contacts::{proof_bytes, who, Change as C, Entry as E, Proof, DAY, WEEK};
use commonty_accounts_worker::service::{Service, State};
use commonty_accounts_worker::wire::{accept_contact_bytes, request, root_bytes, signed_bytes, way_bytes, Act, Sig, Signed, SSH_NAMESPACE};
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore};
use commonty_storage::stripe::{piece_name, stripe_name};
use commonty_storage::time_evidence::{fake, Evidence, Policy};
use commonty_storage_net::closed::TimeSource;
use commonty_storage_net::contacts::{put_body, shown_bytes, AppOut, Ask, Contacts, Holds, Kept, Log, Shown, NAME};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::wire::{now, Answer, Op, Request, Status};
use ed25519_dalek::{Signer, SigningKey};
use rand_core::OsRng;
use serde_json::{json, Value};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const SALT: Key = [7; 32];
const FLEET: u8 = 200;

fn signing(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i.wrapping_add(1); 32])
}
fn public(i: u8) -> Key {
    signing(i).verifying_key().to_bytes()
}
fn fleet() -> Key {
    public(FLEET)
}
fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}
fn bob_opens() -> crypto_box::SecretKey {
    crypto_box::SecretKey::from_bytes([8; 32])
}
fn signed(act: &Act, by: u8) -> Signed {
    request(act, &public(by), &Sig::Ed(signing(by).sign(&signed_bytes(&fleet(), act, &public(by))).to_bytes()))
}

// the users Worker, with the log as the boxes read it: what it shows them is
// set apart, so that it can hide a step
struct World {
    s: Service,
    now: u64,
    shown: Arc<Mutex<State>>,
    hides: bool,
}

struct Reads(Arc<Mutex<State>>);
impl Log for Reads {
    fn state(&self) -> Result<State, String> {
        Ok(self.0.lock().unwrap().clone())
    }
}

impl World {
    fn batch(&mut self, entries: Vec<Signed>, extra: Value) {
        let mut b = json!({ "entries": entries });
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        let r = self.s.handle("POST", "/v1/batch", None, b.to_string().as_bytes(), self.now, &mut OsRng);
        assert_eq!(r.status, 200, "{}", r.body);
        if !self.hides {
            *self.shown.lock().unwrap() = self.s.state().clone();
        }
    }

    fn names(&mut self, signer: u8, seq: u64, action: Action, by: u8, extra: Value) {
        self.batch(vec![signed(&Act::Names(Entry { signer: public(signer), seq, action, at: 0 }), by)], extra);
    }

    fn register(&mut self, account: u8, root: u8, device: u8) {
        let w = Way { key: public(device), kind: DEVICE };
        let act = Act::SignIn(Step { account: public(account), by: public(account), seq: 1, change: Change::Register(public(root), w), proven: true, at: 0 });
        let mut s = signed(&act, account);
        s.proof = Some(hex::encode(signing(device).sign(&way_bytes(&fleet(), &public(account), &w)).to_bytes()));
        if root != account {
            s.root_proof = Some(hex::encode(signing(root).sign(&root_bytes(&fleet(), &public(account), &public(root))).to_bytes()));
        }
        self.batch(vec![s], json!({}));
    }

    // ann named bob for 30 days, he accepted, and the week is over
    fn new() -> World {
        use ssh_key::{HashAlg, SshSig};
        let mut s = Service::new(fleet(), vec![admin().public_key().to_openssh().unwrap()]);
        s.set_contacts(true);
        let shown = Arc::new(Mutex::new(s.state().clone()));
        let mut w = World { s, now: 1000, shown, hides: false };
        let first = Act::Names(Entry { signer: fleet(), seq: 1, action: Action::Invite(public(0)), at: 0 });
        let sig = SshSig::sign(&admin(), SSH_NAMESPACE, HashAlg::Sha512, &signed_bytes(&fleet(), &first, &fleet())).unwrap();
        w.batch(vec![request(&first, &fleet(), &Sig::Ssh(sig.to_pem(ssh_key::LineEnding::LF).unwrap()))], json!({}));
        w.names(0, 1, Action::Claim(Name::new(b"david").unwrap()), 0, json!({}));
        w.register(0, 0, 50);
        for (n, (account, root, device, name)) in [(2, 3, 4, "ann"), (10, 11, 12, "bob")].into_iter().enumerate() {
            w.names(0, 2 + n as u64, Action::Invite(public(account)), 50, json!({}));
            w.names(account, 1, Action::Claim(Name::new(name.as_bytes()).unwrap()), account, json!({ "email": format!("{name}@example.org") }));
            w.register(account, root, device);
        }
        w.contact(C::Name { key: public(20), who: who(&fleet(), &public(2), &public(10), &SALT), days: 30 }, 4);
        w.contact(C::Accept { key: public(21), seal: *bob_opens().public_key().as_bytes() }, 20);
        w.now += WEEK;
        w
    }

    fn step(&self, change: C, by: u8) -> Signed {
        let seq = self.s.state().contact(&public(2)).revision + 1;
        let mut s = signed(&Act::Contact(E { account: public(2), by: public(by), seq, change, at: 0 }), by);
        if let C::Accept { key, seal } = change {
            s.proof = Some(hex::encode(signing(21).sign(&accept_contact_bytes(&fleet(), &public(2), &public(by), &key, &seal, seq)).to_bytes()));
        }
        s
    }

    fn contact(&mut self, change: C, by: u8) -> Signed {
        let s = self.step(change, by);
        let (_, p) = commonty_accounts_worker::wire::parse(&fleet(), &serde_json::to_vec(&s).unwrap(), 0).unwrap();
        let extra = if change.by_contact() { json!({ "contact": shows(&signed_bytes(&fleet(), &p.act, &p.by), 10, 12) }) } else { json!({}) };
        self.batch(vec![s.clone()], extra);
        s
    }

    fn naming(&self) -> u64 {
        self.s.state().contact(&public(2)).named.unwrap().m
    }

    // bob asked and the Worker let him take after the wait, by its own time
    fn asked_and_taken(&mut self) {
        self.contact(C::Ask, 21);
        self.now += 30 * DAY;
        self.contact(C::Take, 21);
    }
}

fn shows(msg: &[u8], account: u8, device: u8) -> Proof {
    let m = proof_bytes(&fleet(), &public(2), &public(account), msg);
    Proof { account: public(account), salt: SALT, by: public(device), signature: signing(device).sign(&m).to_bytes() }
}

fn shown(naming: u64, key: u8, account: u8, device: u8) -> Shown {
    let msg = shown_bytes(&fleet(), &public(2), naming, &public(device));
    Shown { naming, proof: shows(&msg, account, device), signature: hex::encode(signing(key).sign(&msg).to_bytes()) }
}

// signed time, as the test sets it; 0: no operator answers
#[derive(Clone)]
struct Clock(Arc<AtomicU64>);
impl TimeSource for Clock {
    fn evidence(&self, _: &Policy, nonce: &[u8; 32]) -> io::Result<Evidence> {
        match self.0.load(Ordering::SeqCst) {
            0 => Err(io::Error::other("no operator answers")),
            t => Ok(fake::evidence(60, nonce, t)),
        }
    }
}

struct Box {
    dir: tempfile::TempDir,
    key: u8,
    store: Arc<DirStore>,
    server: PieceServer,
    contacts: Arc<Contacts>,
    clock: Clock,
    log: Arc<Mutex<State>>,
}

impl Box {
    fn on(dir: tempfile::TempDir, key: u8, clock: Clock, log: Arc<Mutex<State>>) -> Box {
        let disk = dir.path().join("disk");
        let store = Arc::new(DirStore::open(&disk).or_else(|_| DirStore::create(&disk)).unwrap());
        let server = PieceServer::new(store.clone(), signing(key), &[public(3)], &[], &[], 1 << 20);
        server.restarted_at(now() - 60);
        let contacts = Arc::new(Contacts::load(dir.path(), Arc::new(Reads(log.clone())), fake::policy(60), std::boxed::Box::new(clock.clone())).unwrap());
        let _ = server.contacts.set(contacts.clone());
        Box { dir, key, store, server, contacts, clock, log }
    }

    fn restarted(self) -> Box {
        let Box { dir, key, clock, log, store, server, contacts } = self;
        drop((store, server, contacts));
        Box::on(dir, key, clock, log)
    }

    fn call(&self, by: u8, op: Op, name: &str, a: u64, b: u64, body: Vec<u8>) -> Answer {
        let mut r = Request::new(op, &format!("{}{name}", owner_prefix(&public(3))), a, b, self.server.key(), body);
        let frame = r.seal(&signing(by), now()).unwrap();
        let (_, id) = Request::open(&frame).unwrap();
        Answer::open(&self.server.handle(&frame), &self.server.key(), &id).unwrap()
    }

    fn ask(&self, by: u8, what: Ask, body: Vec<u8>) -> Answer {
        self.call(by, Op::Contact, NAME, what as u64, 0, body)
    }

    fn take(&self, naming: u64) -> Answer {
        self.take_as(12, shown(naming, 21, 10, 12))
    }

    fn take_as(&self, device: u8, s: Shown) -> Answer {
        self.ask(device, Ask::Take, json!({ "app": "photos", "shown": s }).to_string().into_bytes())
    }

    fn read(&self, by: u8, bundle: u8) -> Status {
        self.call(by, Op::Get, &piece_name(&[bundle; 32], 2, 1, 0), 0, 0, vec![]).status
    }

    fn pass(&self) {
        self.contacts.pass(&|_| true).unwrap();
    }

    // whether any file this box kept holds these bytes
    fn has(&self, bytes: &[u8]) -> bool {
        fn walk(d: &std::path::Path, bytes: &[u8]) -> bool {
            std::fs::read_dir(d).unwrap().any(|f| {
                let p = f.unwrap().path();
                if p.is_dir() { walk(&p, bytes) } else { std::fs::read(&p).unwrap().windows(bytes.len()).any(|w| w == bytes) }
            })
        }
        walk(&self.dir.path().join("contacts"), bytes)
    }
}

// three boxes, each holding pieces of the bundles 1, 2 and 3
fn boxes(w: &World) -> Vec<Box> {
    (31..34)
        .map(|k| {
            let b = Box::on(tempfile::tempdir().unwrap(), k, Clock(Arc::new(AtomicU64::new(1_900_000_000))), w.shown.clone());
            for bundle in 1..=3u8 {
                let p = owner_prefix(&public(3));
                b.store.put(&format!("{p}{}", piece_name(&[bundle; 32], 2, 1, 0)), &[bundle; 100]).unwrap();
                b.store.put(&format!("{p}{}", stripe_name(&[bundle; 32], 2, 1)), &[bundle; 50]).unwrap();
            }
            b
        })
        .collect()
}

struct Dealt {
    kept: Vec<Kept>,
    lists: Vec<Vec<u8>>,
    made: parts::Made,
}

// a space over some bundles, as ann's device `by` makes it
fn deal(w: &World, number: u64, by: u8, bundles: &[u8]) -> Dealt {
    let made = parts::make(bob_opens().public_key().as_bytes(), 3).unwrap();
    let lists: Vec<Vec<u8>> = bundles.iter().map(|b| vec![*b; 32]).collect();
    let door = format!("door {number}").into_bytes();
    let of = Of { fleet: fleet(), account: public(2), naming: w.naming(), app: "photos".into() };
    let order = Order {
        of, number, key: number, boxes: 3, check: made.check.clone(),
        sealed: space::hash(&made.sealed), door: space::hash(&door),
        lists: lists.iter().map(|l| space::list_hash(l)).collect(), by: public(by),
    };
    let signature = signing(by).sign(&order.bytes()).to_bytes();
    let kept = made.shares.iter().map(|s| Kept { order: order.clone(), signature, sealed: made.sealed.clone(), door: door.clone(), share: s.clone() }).collect();
    Dealt { kept, lists, made }
}

fn put(all: &[Box], d: &Dealt) {
    for (b, k) in all.iter().zip(&d.kept) {
        let a = b.ask(3, Ask::Put, put_body(k, &d.lists));
        assert_eq!(a.status, Status::Ok, "{}", String::from_utf8_lossy(&a.body));
    }
}

fn pass(all: &[Box]) {
    all.iter().for_each(Box::pass);
}

fn later(all: &[Box], seconds: u64) {
    for b in all {
        b.clock.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

#[test]
fn opens_after_the_wait_for_the_contact_alone_and_only_what_is_listed() {
    let mut w = World::new();
    let all = boxes(&w);
    let d = deal(&w, 1, 4, &[1, 2]);
    put(&all, &d);
    let m = w.naming();
    assert_eq!(all[0].take(m).status, Status::Refused);
    w.contact(C::Ask, 21);
    pass(&all);
    w.now += 30 * DAY;
    w.contact(C::Take, 21);
    // the Worker says open; each box counts for itself
    later(&all, 30 * DAY - 60);
    pass(&all);
    for b in &all {
        assert_eq!(b.take(m).status, Status::Refused);
        assert_eq!(b.read(12, 1), Status::Refused);
    }
    later(&all, 120);
    pass(&all);
    let shares: Vec<_> = all.iter().map(|b| {
        let a = b.take(m);
        assert_eq!(a.status, Status::Ok, "{}", String::from_utf8_lossy(&a.body));
        Kept::read(&mut commonty_storage::codec::Reader::new(&a.body)).unwrap()
    }).collect();
    let given: Vec<_> = shares[1..].iter().map(|k| k.share.clone()).collect();
    let key = parts::open(&bob_opens(), &shares[0].sealed, &d.made.worker, 3, &shares[0].order.check, &given).unwrap();
    assert_eq!(*key, *d.made.key);
    // what the lists name, and nothing beside it
    let b = &all[0];
    assert_eq!((b.read(12, 1), b.read(12, 2), b.read(12, 3)), (Status::Ok, Status::Ok, Status::Refused));
    let record = stripe_name(&[1; 32], 2, 1);
    assert_eq!(b.call(12, Op::Get, &record, 0, 0, vec![]).status, Status::Ok);
    for (op, name) in [(Op::Get, "account"), (Op::Get, "keep/x"), (Op::List, "pieces/"), (Op::Delete, record.as_str()), (Op::Put, record.as_str())] {
        assert_ne!(b.call(12, op, name, 0, 0, vec![]).status, Status::Ok, "{op:?} {name}");
    }
    // another of his keys, and somebody else
    assert_eq!((b.read(21, 1), b.read(9, 1)), (Status::Refused, Status::Refused));
    // closed: at once
    w.contact(C::Close, 4);
    assert_eq!((b.take(m).status, b.read(12, 1)), (Status::Refused, Status::Refused));
}

#[test]
fn a_worker_whose_time_runs_ahead_opens_no_box() {
    let mut w = World::new();
    let all = boxes(&w);
    put(&all, &deal(&w, 1, 4, &[1]));
    w.asked_and_taken();
    // first seen when it is open already: the count starts now
    pass(&all);
    later(&all, 29 * DAY);
    pass(&all);
    for b in &all {
        assert_eq!(b.take(w.naming()).status, Status::Refused);
    }
    later(&all, DAY + 60);
    pass(&all);
    assert_eq!(all[0].take(w.naming()).status, Status::Ok);
}

#[test]
fn no_signed_time_gives_nothing_and_a_restart_forgets_no_wait() {
    let mut w = World::new();
    let mut all = boxes(&w);
    put(&all, &deal(&w, 1, 4, &[1]));
    let b = all.remove(0);
    w.contact(C::Ask, 21);
    b.clock.0.store(0, Ordering::SeqCst);
    b.pass();
    b.clock.0.store(1_900_000_000, Ordering::SeqCst);
    b.pass();
    w.now += 30 * DAY;
    w.contact(C::Take, 21);
    b.clock.0.store(0, Ordering::SeqCst);
    let b = b.restarted();
    b.pass();
    assert_eq!(b.take(w.naming()).status, Status::Refused);
    b.clock.0.store(1_900_000_000 + 30 * DAY + 60, Ordering::SeqCst);
    b.pass();
    let b = b.restarted();
    assert_eq!(b.take(w.naming()).status, Status::Ok);
    assert_eq!(b.read(12, 1), Status::Ok);
}

#[test]
fn a_box_told_no_straight_gives_nothing_though_the_log_hides_it() {
    let mut w = World::new();
    let all = boxes(&w);
    put(&all, &deal(&w, 1, 4, &[1]));
    w.contact(C::Ask, 21);
    pass(&all);
    // the Worker never lets the "no" into the log
    let no = serde_json::to_vec(&w.step(C::No, 4)).unwrap();
    assert_eq!(all[0].ask(12, Ask::Told, no.clone()).status, Status::Refused);
    assert_eq!(all[0].ask(3, Ask::Told, no).status, Status::Ok);
    w.now += 30 * DAY;
    w.contact(C::Take, 21);
    later(&all, 31 * DAY);
    pass(&all);
    let m = w.naming();
    assert_eq!((all[0].take(m).status, all[1].take(m).status), (Status::Refused, Status::Ok));
    // a new ask after it counts, with a wait of its own
    w.contact(C::Close, 4);
    w.now += 30 * DAY;
    w.contact(C::Ask, 21);
    pass(&all);
    w.now += 30 * DAY;
    w.contact(C::Take, 21);
    later(&all, 30 * DAY - 60);
    pass(&all);
    assert_eq!(all[0].take(m).status, Status::Refused);
    later(&all, 120);
    pass(&all);
    assert_eq!(all[0].take(m).status, Status::Ok);
}

#[test]
fn only_a_real_step_of_now_by_a_device_of_hers_tells_a_box() {
    let mut w = World::new();
    let all = boxes(&w);
    w.contact(C::Open, 4);
    let told = |s: &Signed| all[0].ask(3, Ask::Told, serde_json::to_vec(s).unwrap()).status;
    put(&all, &deal(&w, 1, 4, &[1]));
    let mut forged = w.step(C::No, 4);
    forged.signature = w.step(C::Close, 4).signature;
    let far = signed(&Act::Contact(E { account: public(2), by: public(4), seq: 1_000_000, change: C::No, at: 0 }), 4);
    let old = signed(&Act::Contact(E { account: public(2), by: public(4), seq: 1, change: C::End, at: 0 }), 4);
    for s in [&forged, &far, &old, &w.step(C::No, 12), &w.step(C::Open, 4)] {
        assert_eq!(told(s), Status::Refused, "{}", s.action);
    }
    assert_eq!(all[0].take(w.naming()).status, Status::Ok);
    // an end: all of it goes, and nothing of this naming comes back
    assert_eq!(told(&w.step(C::End, 4)), Status::Ok);
    assert_eq!(all[0].take(w.naming()).status, Status::Refused);
    assert_eq!(all[0].ask(3, Ask::Holds, vec![]).body, b"[]");
}

#[test]
fn what_is_hidden_while_open_is_gone_at_the_next_read_and_the_old_share_with_it() {
    let mut w = World::new();
    let all = boxes(&w);
    let first = deal(&w, 1, 4, &[1, 2]);
    put(&all, &first);
    w.contact(C::Open, 4);
    let b = &all[0];
    let m = w.naming();
    // opened by the person: no wait
    assert_eq!(b.take(m).status, Status::Ok);
    assert_eq!((b.read(12, 1), b.read(12, 2)), (Status::Ok, Status::Ok));
    assert!(b.has(&first.kept[0].share.secret));
    // 2 is hidden: only what changed is sent
    let second = deal(&w, 2, 4, &[1]);
    assert_eq!(b.ask(3, Ask::Put, put_body(&second.kept[0], &[])).status, Status::Ok);
    assert_eq!((b.read(12, 1), b.read(12, 2)), (Status::Ok, Status::Refused));
    assert!(!b.has(&first.kept[0].share.secret) && !b.has(&[2; 32]));
    // the older one never comes back, and the same again is the same answer
    assert_eq!(b.ask(3, Ask::Put, put_body(&first.kept[0], &first.lists)).status, Status::Refused);
    assert_eq!(b.ask(3, Ask::Put, put_body(&second.kept[0], &[])).status, Status::Ok);
    let held: Vec<Holds> = serde_json::from_slice(&b.ask(3, Ask::Holds, vec![]).body).unwrap();
    let order = Some(hex::encode(space::hash(&second.kept[0].order.bytes())));
    assert_eq!(held, [Holds { app: "photos".into(), naming: m, number: 2, order }]);
    // a list this box doesn't have is asked for
    let third = deal(&w, 3, 4, &[3]);
    assert_eq!(b.ask(3, Ask::Put, put_body(&third.kept[0], &[])).status, Status::NotFound);
    // the app's switch is off: nothing of it
    let out = |number: u64, naming: u64| b.ask(3, Ask::Out, serde_json::to_vec(&AppOut { app: "photos".into(), naming, number }).unwrap()).status;
    assert_eq!((out(1, m), out(3, m + 1)), (Status::Refused, Status::Refused));
    assert_eq!(b.take(m).status, Status::Ok);
    assert_eq!((out(3, m), out(3, m)), (Status::Ok, Status::Ok));
    assert_eq!((b.take(m).status, b.read(12, 1)), (Status::NotFound, Status::Refused));
    assert!(!b.has(&second.kept[0].share.secret));
    // and no order from before comes back, whether it was here or not
    for d in [&second, &third] {
        assert_eq!(b.ask(3, Ask::Put, put_body(&d.kept[0], &d.lists)).status, Status::Refused);
    }
    let held: Vec<Holds> = serde_json::from_slice(&b.ask(3, Ask::Holds, vec![]).body).unwrap();
    assert_eq!(held, [Holds { app: "photos".into(), naming: m, number: 3, order: None }]);
}

#[test]
fn an_order_counts_only_from_her_devices_for_this_naming() {
    let w = World::new();
    let all = boxes(&w);
    let b = &all[0];
    let send = |d: &Dealt, by: u8| b.ask(by, Ask::Put, put_body(&d.kept[0], &d.lists)).status;
    assert_eq!(send(&deal(&w, 1, 12, &[1]), 3), Status::Refused);
    assert_eq!(send(&deal(&w, 1, 4, &[1]), 12), Status::Refused);
    let mut other = deal(&w, 1, 4, &[1]);
    other.kept[0].order.of.naming += 1;
    other.kept[0].signature = signing(4).sign(&other.kept[0].order.bytes()).to_bytes();
    assert_eq!(send(&other, 3), Status::Refused);
    let mut door = deal(&w, 1, 4, &[1]);
    door.kept[0].door = b"another".to_vec();
    assert_eq!(send(&door, 3), Status::Bad);
    assert_eq!(send(&deal(&w, 1, 4, &[1]), 3), Status::Ok);
}

#[test]
fn a_contact_who_left_reads_nothing_more() {
    let mut w = World::new();
    let all = boxes(&w);
    put(&all, &deal(&w, 1, 4, &[1]));
    w.contact(C::Open, 4);
    let (b, m) = (&all[0], w.naming());
    // not with the first key, as another account, or by a device of nobody's
    for s in [shown(m, 20, 10, 12), shown(m, 21, 0, 50), shown(m, 21, 10, 9), shown(m + 1, 21, 10, 12)] {
        let device = if s.proof.by == public(50) { 50 } else if s.proof.by == public(9) { 9 } else { 12 };
        assert_eq!(b.take_as(device, s).status, Status::Refused);
    }
    // nor a key that is no device of his, though his device says it may
    let msg = shown_bytes(&fleet(), &public(2), m, &public(9));
    let lent = Shown { naming: m, proof: shows(&msg, 10, 12), signature: hex::encode(signing(21).sign(&msg).to_bytes()) };
    assert_eq!(b.take_as(9, lent).status, Status::Refused);
    // nor his proof in somebody else's hands
    assert_eq!(b.take_as(50, shown(m, 21, 10, 12)).status, Status::Refused);
    assert_eq!((b.take(m).status, b.read(12, 1)), (Status::Ok, Status::Ok));
    w.batch(vec![signed(&Act::Closing(closing::Entry { account: public(10), by: public(11), seq: 1, change: closing::Change::Close, at: 0 }), 11)], json!({}));
    assert_eq!((b.take(m).status, b.read(12, 1)), (Status::Refused, Status::Refused));
}

#[test]
fn a_naming_that_ended_in_the_log_leaves_nothing_at_a_box() {
    let mut w = World::new();
    let all = boxes(&w);
    let d = deal(&w, 1, 4, &[1]);
    put(&all, &d);
    w.contact(C::End, 3);
    pass(&all);
    for (b, k) in all.iter().zip(&d.kept) {
        assert!(!b.has(&k.share.secret));
    }
}
