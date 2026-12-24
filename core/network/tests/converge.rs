// Signed records end up the same on every box, whatever order they come in
// (docs/design/testing/network.md). Two real hubs with real keepers, linked
// over the in-process transport on a paused clock. A records' source keeps its
// own order (the users log, one account's chain, the controller, a device);
// sources interleave freely and each tells one box, once. With the links up
// throughout, both boxes must then hold exactly what a keeper holds that was
// told everything in the order it was made.
//
// The cases are the same on every machine and every run. More of them:
// NETSIM_CASES=100000 cargo test -p commonty-network --test converge
//
// The same holds when the link between the boxes drops and heals and a box
// restarts from its file on the way. What a box held early is in memory only,
// so after a restart the sources that told it say it again, as they do when
// they connect again.

use commonty_accounts::transport::Local;
use commonty_accounts::Users;
use commonty_accounts_core::access::Kind as AccessKind;
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_guests::Guests;
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_feed::{Gate, Hub, ALPN};
use commonty_network::book::{self, Placement};
use commonty_network::kept::{self, Keeper, Ledger, Rec, Signers};
use commonty_storage::account::{Account, Member};
use commonty_storage::keys::{GenKeys, Keys};
use commonty_transport::mem::Hub as Switch;
use commonty_transport::{Conn, Error, Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
use ed25519_dalek::SigningKey;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRng, TestRunner};
use serde_json::json;
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

type Key = [u8; 32];
// what one offer carries
type Step = Vec<Vec<u8>>;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

fn public(k: &SigningKey) -> Key {
    k.verifying_key().to_bytes()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn member(d: &SigningKey) -> Member {
    Member { id: 1, name: "laptop".into(), sign: public(d), seal: [5; 32] }
}

fn first_chain(keys: &Keys, device: &SigningKey) -> Account {
    let mut chain = Account::new(keys.owner());
    let gens = GenKeys::from_secret([1; 32], &[2; 32]);
    chain.append(keys.signer(), 1, keys.recovery_public(), vec![member(device)], &gens, None, &[]).unwrap();
    chain
}

// The fleet's history: who the records' sources are, and what each says, in
// its own order
// (source, step) as they were made
const MADE: [(usize, usize); 10] = [(0, 0), (1, 0), (2, 0), (3, 0), (0, 1), (2, 1), (4, 0), (4, 1), (5, 0), (6, 0)];

struct History {
    signers: Signers,
    sources: Vec<(&'static str, Vec<Step>)>,
}

impl History {
    fn new() -> History {
        let fleet = public(&key(200));
        let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
        let admins = vec![admin.public_key().to_openssh().unwrap()];
        let names = key(77);
        let controller = key(90);
        let local = Local::new(Worker::new(fleet, admins.clone()));
        *local.now.lock().unwrap() = now();
        local.service.lock().unwrap().set_names_key(names.clone());
        let u = Users::new(Box::new(local.clone()), fleet, admins.clone());
        u.set_names_key(Some(public(&names)));

        let (alice, bob) = (key(1), key(2));
        let (alice_keys, bob_keys) = (Keys::from_master([1; 32]), Keys::from_master([2; 32]));
        let (alice_laptop, bob_laptop) = (key(21), key(22));
        let st = u.state().unwrap();
        let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(public(&alice)), at: 0 });
        let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
        u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
        let a = u.sign_up(&alice, "alice", alice_keys.signer(), &alice_laptop, None).unwrap();
        u.invite(&a, &alice_laptop, &public(&bob), None, None).unwrap();
        u.sign_up(&bob, "bob", bob_keys.signer(), &bob_laptop, None).unwrap();
        let acme = u.found(&a, &alice_laptop, "acme").unwrap();
        let record = u.access_create(&a, &alice_laptop, &acme, AccessKind::Work).unwrap();
        let access = kept::access_pages(&record, &u.access_read(&record, &a, &alice_laptop).unwrap().changes);
        let joined = kept::log_records(&u.records(), u.signed_head());

        // bob replaces his recovery key: a step in the users log, then a
        // hand-over in his chain
        let bob_before = first_chain(&bob_keys, &bob_laptop);
        let new_keys = Keys::from_master([9; 32]);
        let step = u.rotate_root_signed(&public(&bob), bob_keys.signer(), new_keys.signer(), &bob_laptop).unwrap();
        u.send_signed(&step).unwrap();
        u.state().unwrap();
        let rotated = kept::log_records(&u.records(), u.signed_head());
        let mut bob_after = bob_before.clone();
        let (gens, prev) = (GenKeys::from_secret([3; 32], &[4; 32]), GenKeys::from_secret([1; 32], &[2; 32]));
        bob_after.hand_over(bob_keys.signer(), new_keys.signer(), &bob_laptop, new_keys.recovery_public(), &gens, &prev).unwrap();

        let thing = commonty_accounts_guests::game_thing(&a, "craft");
        let place = |name: &str, kind: &str, on: u8, thing: &str| {
            let p = Placement {
                owner: hex::encode(a),
                name: name.into(),
                kind: kind.into(),
                carrier: hex::encode(public(&key(on))),
                thing: thing.into(),
                until: now() + 3600,
                seq: 1,
                gone: false,
            };
            Rec::Placement(book::sign(&controller, &p)).encode()
        };
        let invites = kept::Invites { thing: thing.clone(), version: 1, managers: vec![], invited: vec![hex::encode(public(&bob))] };

        History {
            signers: Signers { owner: fleet, admins, names: public(&names), controller: public(&controller) },
            sources: vec![
                ("users log", vec![joined, rotated]),
                ("alice's chain", vec![vec![kept::chain_record(&first_chain(&alice_keys, &alice_laptop))]]),
                ("bob's chain", vec![vec![kept::chain_record(&bob_before)], vec![kept::chain_record(&bob_after)]]),
                ("acme's access record", vec![access]),
                ("controller", vec![vec![place("db", "computer", 50, "")], vec![place("craft", "game-server", 51, &thing)]]),
                ("alice's invite list", vec![vec![kept::sign_invites(&alice_laptop, &invites).encode()]]),
                ("guests ledger", vec![vec![kept::sign_guests(&names, &Ledger::of(1, &Guests::default())).encode()]]),
            ],
        }
    }

    // the order it was all made in: what a keeper told so holds is the truth
    fn truth(&self) -> BTreeSet<Vec<u8>> {
        let k = Keeper::new(self.signers.clone(), None);
        for (s, i) in MADE {
            let (_, refused) = k.take(&self.sources[s].1[i], now());
            // a later head's first pages are the ones already held
            assert!(refused.iter().all(|r| *r == kept::Refused::Stale), "{}: {refused:?}", self.sources[s].0);
        }
        k.all().into_iter().collect()
    }
}

// One telling: which source speaks next, which box each of its steps goes to,
// and whether the boxes finish with it before the next one comes
#[derive(Clone, Debug)]
struct Telling {
    turns: Vec<(prop::sample::Index, bool, bool)>,
}

fn telling(steps: usize) -> impl Strategy<Value = Telling> {
    prop::collection::vec((any::<prop::sample::Index>(), any::<bool>(), any::<bool>()), steps).prop_map(|turns| Telling { turns })
}

// every source in order, interleaved as the telling says
fn interleave<'a>(h: &'a History, t: &Telling) -> Vec<(&'static str, &'a Step, bool, bool)> {
    let mut next = vec![0usize; h.sources.len()];
    t.turns
        .iter()
        .map(|(pick, second_box, settle)| {
            let left: Vec<usize> = (0..h.sources.len()).filter(|&s| next[s] < h.sources[s].1.len()).collect();
            let s = left[pick.index(left.len())];
            next[s] += 1;
            (h.sources[s].0, &h.sources[s].1[next[s] - 1], *second_box, *settle)
        })
        .collect()
}

struct NoReads;

impl Gate for NoReads {
    fn may_read(&self, _: &Key, _: &str, _: Option<&Key>) -> bool {
        false
    }
    fn serves(&self, _: &str) -> bool {
        false
    }
}

// the clock is paused: this runs everything that can run, then moves it on
async fn settle() {
    tokio::time::sleep(Duration::from_secs(5)).await;
}

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

// One box's end of the link between them: nothing connects while it is cut,
// and every connection it made or took can be closed
struct End {
    inner: Arc<dyn Transport>,
    cut: Arc<AtomicBool>,
    conns: Mutex<Vec<Conn>>,
}

impl End {
    fn drop_all(&self) {
        for c in self.conns.lock().unwrap().drain(..) {
            c.close("the link dropped");
        }
    }
}

impl Transport for End {
    fn key(&self) -> NodeKey {
        self.inner.key()
    }
    fn addr(&self) -> NodeAddr {
        self.inner.addr()
    }
    fn dial<'a>(&'a self, to: &'a NodeAddr, alpn: &'a [u8]) -> Boxed<'a, Result<Conn, Error>> {
        Box::pin(async move {
            if self.cut.load(Ordering::SeqCst) {
                return Err(Error::Unreachable("cut".into()));
            }
            let c = self.inner.dial(to, alpn).await?;
            self.conns.lock().unwrap().push(c.clone());
            Ok(c)
        })
    }
    fn accept(&self) -> Boxed<'_, Option<Conn>> {
        Box::pin(async move {
            let c = self.inner.accept().await?;
            self.conns.lock().unwrap().push(c.clone());
            Some(c)
        })
    }
    fn close(&self) -> Boxed<'_, ()> {
        self.inner.close()
    }
}

struct Running {
    hub: Arc<Hub>,
    keeper: Arc<Keeper>,
    end: Arc<End>,
    tasks: [tokio::task::JoinHandle<()>; 2],
}

impl Running {
    fn stop(&self) {
        self.tasks.iter().for_each(|t| t.abort());
        self.hub.close_all();
        self.end.drop_all();
    }
}

// What happens to the fleet before a turn
#[derive(Clone, Copy, Debug)]
enum Fault {
    None,
    Cut,
    Heal,
    Restart(bool),
}

// what each of the two boxes holds after the telling
async fn told(h: &History, order: &[(&'static str, &Step, bool, bool)], faults: &[Fault], quiet: &mut Option<(Duration, u64)>) -> Vec<BTreeSet<Vec<u8>>> {
    let (switch, roster) = (Switch::new(), Roster::new());
    let ids = [NodeKey(public(&key(50))), NodeKey(public(&key(51)))];
    for id in ids {
        roster.set(id, Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
    }
    let dir = tempfile::tempdir().unwrap();
    let cut = Arc::new(AtomicBool::new(false));
    let start = |n: usize| {
        let id = ids[n];
        let inner: Arc<dyn Transport> = switch.node(id, roster.clone(), vec![ALPN.to_vec()]);
        let end = Arc::new(End { inner, cut: cut.clone(), conns: Mutex::default() });
        let hub = Hub::new(id, Arc::new(NoReads), None, None);
        let keeper = Arc::new(Keeper::open(h.signers.clone(), Some(dir.path().join(format!("box{n}"))), now()));
        hub.set_carry(keeper.clone());
        let (h2, t2) = (hub.clone(), end.clone());
        let accept = tokio::spawn(async move {
            while let Some(c) = t2.accept().await {
                tokio::spawn(h2.clone().handle(c));
            }
        });
        let all: Vec<NodeAddr> = ids.iter().map(|k| NodeAddr::new(*k)).collect();
        let links = tokio::spawn(hub.clone().keep_links(end.clone(), Arc::new(move || all.clone())));
        Running { hub, keeper, end, tasks: [accept, links] }
    };
    let mut boxes = [start(0), start(1)];
    settle().await;
    for (i, (_, step, second_box, wait)) in order.iter().enumerate() {
        match faults.get(i).copied().unwrap_or(Fault::None) {
            Fault::None => {}
            Fault::Cut => {
                cut.store(true, Ordering::SeqCst);
                boxes.iter().for_each(|b| b.end.drop_all());
                settle().await;
            }
            Fault::Heal => cut.store(false, Ordering::SeqCst),
            Fault::Restart(second) => {
                let n = usize::from(second);
                settle().await;
                boxes[n].stop();
                let kept: BTreeSet<Vec<u8>> = boxes[n].keeper.all().into_iter().collect();
                boxes[n] = start(n);
                let read: BTreeSet<Vec<u8>> = boxes[n].keeper.all().into_iter().collect();
                // all but what has been outdated since, as a chain under a
                // recovery key the log says was replaced
                let lost: Vec<String> = kept.difference(&read).filter(|r| h.truth().contains(*r)).map(|r| name(r)).collect();
                assert!(lost.is_empty(), "a restart lost {lost:?}");
                settle().await;
                for (_, step, _, _) in order[..i].iter().filter(|t| usize::from(t.2) == n) {
                    let (hub, step) = (boxes[n].hub.clone(), (*step).clone());
                    tokio::task::spawn_blocking(move || hub.offer(step)).await.unwrap();
                }
                settle().await;
            }
        }
        let (hub, step) = (boxes[usize::from(*second_box)].hub.clone(), (*step).clone());
        tokio::task::spawn_blocking(move || hub.offer(step)).await.unwrap();
        if *wait {
            settle().await;
        }
    }
    cut.store(false, Ordering::SeqCst);
    // long enough for a link to be made again
    tokio::time::sleep(Duration::from_secs(300)).await;
    // then left alone, if asked: what is sent meanwhile is counted
    if let Some((long, sent)) = quiet {
        let before = switch.sent();
        assert!(before > 0, "the records crossed uncounted");
        tokio::time::sleep(*long).await;
        *sent = switch.sent() - before;
    }
    let held = boxes.iter().map(|b| b.keeper.all().into_iter().collect()).collect();
    boxes.iter().for_each(Running::stop);
    held
}

fn run(f: impl std::future::Future<Output = Vec<BTreeSet<Vec<u8>>>>) -> Vec<BTreeSet<Vec<u8>>> {
    tokio::runtime::Builder::new_current_thread().enable_time().start_paused(true).build().unwrap().block_on(f)
}

// what a record is, for a failure's story
fn name(r: &[u8]) -> String {
    match Rec::decode(r) {
        Some(Rec::Log { from, records }) => format!("log {from}..{}", from as usize + records.len()),
        Some(Rec::Head { head }) => format!("head {}", head.count),
        Some(Rec::Chain { chain }) => format!("chain ..{}", &chain[chain.len() - 8..]),
        Some(Rec::Access { .. }) => "access".into(),
        Some(Rec::Guests { .. }) => "guests".into(),
        Some(Rec::Invites { .. }) => "invites".into(),
        Some(Rec::Placement(_)) => "placement".into(),
        None => "junk".into(),
    }
}

fn check(h: &History, truth: &BTreeSet<Vec<u8>>, order: &[(&'static str, &Step, bool, bool)]) -> Result<(), String> {
    check_with(h, truth, order, &[])
}

fn check_with(h: &History, truth: &BTreeSet<Vec<u8>>, order: &[(&'static str, &Step, bool, bool)], faults: &[Fault]) -> Result<(), String> {
    for (n, held) in run(told(h, order, faults, &mut None)).iter().enumerate() {
        if held != truth {
            let story: Vec<String> = order
                .iter()
                .enumerate()
                .map(|(i, (s, _, b, w))| format!("  {:?}: {s} tells box {}{}", faults.get(i).copied().unwrap_or(Fault::None), usize::from(*b) + 1, if *w { ", done" } else { "" }))
                .collect();
            let missing: Vec<String> = truth.difference(held).map(|r| name(r)).collect();
            let extra: Vec<String> = held.difference(truth).map(|r| name(r)).collect();
            return Err(format!("box {} lacks {missing:?}, has besides {extra:?} after:\n{}", n + 1, story.join("\n")));
        }
    }
    Ok(())
}

fn cases(default: u32) -> u32 {
    std::env::var("NETSIM_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

// the same cases every run
fn runner(cases: u32) -> TestRunner {
    let config = Config { cases, failure_persistence: None, ..Config::default() };
    let rng = TestRng::deterministic_rng(config.rng_algorithm);
    TestRunner::new_with_rng(config, rng)
}

#[test]
fn boxes_end_up_with_every_record_whatever_order_it_comes_in() {
    let h = History::new();
    let truth = h.truth();
    let steps = h.sources.iter().map(|s| s.1.len()).sum();
    let result = runner(cases(200)).run(&telling(steps), |t| {
        check(&h, &truth, &interleave(&h, &t)).map_err(TestCaseError::fail)
    });
    if let Err(e) = result {
        panic!("{e}");
    }
}

#[test]
fn boxes_end_up_with_every_record_across_cuts_and_restarts() {
    let h = History::new();
    let truth = h.truth();
    let steps = h.sources.iter().map(|s| s.1.len()).sum();
    let fault = prop_oneof![
        6 => Just(Fault::None),
        1 => Just(Fault::Cut),
        1 => Just(Fault::Heal),
        1 => any::<bool>().prop_map(Fault::Restart),
    ];
    let result = runner(cases(100)).run(&(telling(steps), prop::collection::vec(fault, steps)), |(t, faults)| {
        check_with(&h, &truth, &interleave(&h, &t), &faults).map_err(TestCaseError::fail)
    });
    if let Err(e) = result {
        panic!("{e}");
    }
}

// Boxes that hold the same and hear nothing new send each other nothing
// (docs/design/testing/network.md): an echo, or records sent over and over,
// would show here
#[test]
fn a_quiet_fleet_sends_nothing() {
    let h = History::new();
    let order: Vec<_> = MADE.iter().map(|&(s, i)| (h.sources[s].0, &h.sources[s].1[i], s % 2 == 1, true)).collect();
    let mut day = Some((Duration::from_secs(86_400), 0));
    run(told(&h, &order, &[], &mut day));
    let sent = day.unwrap().1;
    println!("two quiet boxes sent {sent} bytes in a day");
    assert_eq!(sent, 0);
}

// One telling written out: (source, its box, finished with before the next)
fn told_as<'a>(h: &'a History, turns: &[(&str, bool, bool)]) -> Vec<(&'static str, &'a Step, bool, bool)> {
    let mut next = vec![0usize; h.sources.len()];
    turns
        .iter()
        .map(|&(who, second_box, settle)| {
            let s = h.sources.iter().position(|s| s.0 == who).expect("a source");
            next[s] += 1;
            (h.sources[s].0, &h.sources[s].1[next[s] - 1], second_box, settle)
        })
        .collect()
}

// bob replaced his recovery key and a box hears his new chain before the log
// says so: it is early, not forged, and kept once the log comes
#[test]
fn a_chain_under_a_replaced_key_waits_for_the_log() {
    let h = History::new();
    let order = told_as(
        &h,
        &[("users log", false, true), ("bob's chain", false, true), ("bob's chain", false, true), ("users log", false, true), ("alice's chain", false, true), ("acme's access record", false, true), ("controller", false, true), ("controller", false, true), ("alice's invite list", false, true), ("guests ledger", false, true)],
    );
    check(&h, &h.truth(), &order).unwrap();
}

// an access page before the log it counts on, told to a box by a device or a
// program: held until the log comes
#[test]
fn an_access_page_before_its_log_waits_for_it() {
    let h = History::new();
    let order = told_as(&h, &[("acme's access record", false, true), ("users log", false, true), ("users log", false, true), ("alice's chain", false, true), ("bob's chain", false, true), ("bob's chain", false, true), ("controller", false, true), ("controller", false, true), ("alice's invite list", false, true), ("guests ledger", false, true)]);
    check(&h, &h.truth(), &order).unwrap();
}

// an invite list before the chain of the device that signed it: held until the
// chain says whose it is
#[test]
fn an_invite_list_before_its_signers_chain_waits_for_it() {
    let h = History::new();
    let order = told_as(&h, &[("users log", false, true), ("users log", false, true), ("controller", false, true), ("controller", false, true), ("alice's invite list", false, true), ("alice's chain", false, true), ("bob's chain", false, true), ("bob's chain", false, true), ("acme's access record", false, true), ("guests ledger", false, true)]);
    check(&h, &h.truth(), &order).unwrap();
}

// What a box sends another is in the order a keeper takes it, however the
// feed cuts it into frames: each record alone, nothing is early
#[test]
fn what_a_box_sends_is_taken_a_record_at_a_time() {
    let h = History::new();
    let from = Keeper::new(h.signers.clone(), None);
    for (s, i) in MADE {
        from.take(&h.sources[s].1[i], now());
    }
    for sent in [from.all(), from.for_device(&public(&key(21)), now())] {
        let to = Keeper::new(h.signers.clone(), None);
        for r in &sent {
            let (_, refused) = to.take(std::slice::from_ref(r), now());
            assert!(refused.is_empty(), "{} {refused:?}", name(r));
        }
    }
}

// Held before its log only as the users Worker placed it: a page changed on
// the way takes no room and is forged at once
#[test]
fn a_changed_access_page_is_never_held() {
    let h = History::new();
    let k = Keeper::new(h.signers.clone(), None);
    let page = &h.sources[3].1[0][0];
    let Some(Rec::Access { id, from, mut changes }) = Rec::decode(page) else { panic!("an access page") };
    changes[0].change.op.push(' ');
    let (_, refused) = k.take(&[Rec::Access { id, from, changes }.encode()], now());
    assert_eq!((refused, k.early_held()), (vec![kept::Refused::Forged], 0));
    let (_, refused) = k.take(std::slice::from_ref(page), now());
    assert_eq!((refused, k.early_held()), (vec![kept::Refused::Early], 1));
}

// A box told a record before what it needs, which then comes from the other
// box over their one link: the record goes to that box too, though the batch
// that let it in came from there
#[test]
fn a_record_let_in_by_the_other_box_goes_to_it() {
    let h = History::new();
    let order = told_as(
        &h,
        &[("users log", false, true), ("users log", false, true), ("alice's chain", false, true), ("alice's invite list", true, true), ("controller", false, true), ("controller", false, true), ("bob's chain", false, true), ("bob's chain", false, true), ("acme's access record", false, true), ("guests ledger", false, true)],
    );
    let mut faults = vec![Fault::None; order.len()];
    faults[0] = Fault::Cut;
    check_with(&h, &h.truth(), &order, &faults).unwrap();
}
