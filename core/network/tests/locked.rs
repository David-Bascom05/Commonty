// The service that carries a locked device's private networks
// (docs/design/network-locked.md): alice's tablet by its network key, her
// boxes real keepers answering on commonty/net-records/1, packets through real
// routers; what it does when the tablet is removed, when a box is silent or
// tells old things, and when its own files are damaged.
use commonty_network::kept::{self, Keeper};
use commonty_network::locked::service::{run, stands, Ended, Mine};
use commonty_network::net_records::{self, Records};
use commonty_network::packet::{make_udp, udp};
use commonty_network::rules::Kind;
use commonty_network::{follow_records, Either, NetTrust, Port, Router};
use commonty_transport::mem::Hub as Switch;
use commonty_transport::{Kind as PeerKind, NodeAddr, NodeKey, Peer, Roster, Transport};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod world;
use world::*;

const NET: u8 = 121;
const TABLET: u8 = 25;

struct ABox {
    keeper: Arc<Keeper>,
    router: Arc<Router>,
}

// a box as commonty-storage-box runs it: its keeper, router and records
fn a_box(switch: &Arc<Switch>, w: &World, b: u8, recs: &[Vec<u8>]) -> ABox {
    let keeper = Arc::new(w.keeper());
    keeper.take(recs, now());
    let trust = NetTrust::new();
    let t: Arc<dyn Transport> = switch.node(nk(&key(b)), trust.clone(), vec![commonty_network::ALPN.to_vec(), net_records::ALPN.to_vec()]);
    let router = Router::new(t.clone());
    trust.set(&router);
    tokio::spawn(follow_records(keeper.clone(), router.clone()));
    let (records, r) = (Records::new(keeper.clone()), router.clone());
    tokio::spawn(async move {
        while let Some(c) = t.accept().await {
            if c.alpn() == net_records::ALPN {
                tokio::spawn(records.clone().answer(c));
            } else {
                r.take(c);
            }
        }
    });
    ABox { keeper, router }
}

struct Tablet {
    keeper: Arc<Keeper>,
    router: Arc<Router>,
    shown: Arc<Mutex<Vec<String>>>,
    ended: tokio::task::JoinHandle<Ended>,
}

impl Tablet {
    fn over(&self) -> bool {
        self.ended.is_finished()
    }
}

fn start(switch: &Arc<Switch>, w: &World, file: &Path, boxes: &[u8]) -> std::io::Result<Tablet> {
    let keeper = Arc::new(Keeper::open_whole(w.signers.clone(), file.to_path_buf(), now())?);
    let (known, trust) = (Roster::new(), NetTrust::new());
    for b in boxes {
        known.set(nk(&key(*b)), Peer { kind: PeerKind::Box, name: format!("box{b}"), owner: String::new() });
    }
    let t: Arc<dyn Transport> = switch.node(nk(&key(NET)), Arc::new(Either { first: known, net: trust.clone() }), vec![commonty_network::ALPN.to_vec()]);
    let router = Router::new(t.clone());
    trust.set(&router);
    tokio::spawn(router.clone().serve());
    let shown = Arc::new(Mutex::new(vec![]));
    let s = shown.clone();
    let show = move |t| {
        s.lock().unwrap().push(t);
        async {}
    };
    let (k, r) = (keeper.clone(), router.clone());
    let to = boxes.iter().map(|b| NodeAddr::new(nk(&key(*b)))).collect();
    let ended = tokio::spawn(async move {
        let e = run(t.clone(), r, k, mine(), to, show).await;
        t.close().await;
        e
    });
    Ok(Tablet { keeper, router, shown, ended })
}

fn mine() -> Mine {
    Mine { account: public(&key(1)), device: public(&key(TABLET)) }
}

// what the unlocked app gives the service: the records of its networks
fn given(w: &World, file: &Path) {
    let app = w.keeper();
    app.take(&w.all(), now());
    app.take(&[net_key(w.alice.id(), &key(TABLET), Some(&key(NET)), now())], now());
    Keeper::new(w.signers.clone(), Some(file.to_path_buf())).take(&app.for_networks(&public(&key(NET)), now()), now());
}

fn with_key(w: &World) -> Vec<Vec<u8>> {
    let mut all = w.all();
    all.push(net_key(w.alice.id(), &key(TABLET), Some(&key(NET)), now()));
    all
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never: {what}");
}

fn addr(r: &Router, name: &str) -> std::net::IpAddr {
    r.networks().iter().find(|n| n.kind == Kind::Member).unwrap().nodes.iter().find(|n| n.name == name).unwrap().v6.into()
}

async fn arrives(from: &Arc<Router>, p: &[u8], to: &mut Port, tries: usize) -> bool {
    let (net, node) = from.local_nodes().into_iter().next().unwrap_or((from.networks().first().map(|n| n.id).unwrap_or(commonty_network::addr::NetId([0; 32])), "tablet.alice".into()));
    for _ in 0..tries {
        from.send(&net, &node, p.to_vec().into());
        if let Ok(Some(b)) = tokio::time::timeout(Duration::from_millis(500), to.rx.recv()).await {
            return udp(&b).is_some();
        }
    }
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_device_is_on_its_networks_until_it_is_removed() {
    let mut w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("records.json");
    let switch = Switch::new();
    given(&w, &file);
    let one = a_box(&switch, &w, BOX1, &with_key(&w));
    let t = start(&switch, &w, &file, &[BOX1]).unwrap();
    until("on her network", || !t.router.local_nodes().is_empty() && !one.router.local_nodes().is_empty()).await;
    // her own network, and nothing of the organisation's
    assert!(t.router.networks().iter().all(|n| n.kind != Kind::Org), "{:?}", t.router.networks());
    let member = one.router.networks().into_iter().find(|n| n.kind == Kind::Member && n.label == "alice").unwrap();
    let mut db = one.router.attach(&member.id, "db.alice").unwrap();
    let p = make_udp(addr(&t.router, "tablet"), 4000, addr(&t.router, "db"), 5432, b"hi").unwrap();
    assert!(arrives(&t.router, &p, &mut db, 10).await);
    assert!(t.shown.lock().unwrap().first().is_some_and(|s| commonty_network::netkey::is_token(s)));

    // the box tells it what is new: before that, one removed is only refused
    // (`one_removed_before_it_could_be_told_reaches_nothing`)
    one.keeper.take(&[w.placement(&w.alice.id(), "web", BOX1, now() + 3600)], now());
    until("told of what is new", || t.router.networks().iter().any(|n| n.nodes.iter().any(|x| x.name == "web"))).await;

    // removed on another device: the box hears, the service hears from it
    w.alice.keep_only(&["laptop"]);
    let chain = kept::chain_record(&w.alice.chain);
    assert!(one.keeper.take(std::slice::from_ref(&chain), now()).1.is_empty());
    until("the service ends", || t.over()).await;
    assert_eq!(t.ended.await.unwrap(), Ended::Removed);
    until("the box lets go", || !one.router.connected(&nk(&key(NET)))).await;
    assert!(!arrives(&t.router, &p, &mut db, 2).await);

    // and it is not back after a restart: that was on the disk before
    let again = Keeper::open_whole(w.signers.clone(), file, now()).unwrap();
    assert_eq!(stands(&again, &mine(), &nk(&key(NET)), now()), Err(Ended::Removed));
}

// Removed while it was off or away: no box takes its key any more, so none
// can tell it, and it goes on for nothing until its key runs out
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_removed_before_it_could_be_told_reaches_nothing() {
    let mut w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("records.json");
    let switch = Switch::new();
    given(&w, &file);
    let one = a_box(&switch, &w, BOX1, &with_key(&w));
    w.alice.keep_only(&["laptop"]);
    assert!(one.keeper.take(&[kept::chain_record(&w.alice.chain)], now()).1.is_empty());
    // one that only begins has no networks yet, and knows no key either
    let hers = || one.router.networks().into_iter().find(|n| n.kind == Kind::Member && n.label == "alice");
    until("the box refuses it", || hers().is_some() && one.router.knows(&nk(&key(NET))).is_none()).await;
    let member = hers().unwrap();
    let mut db = one.router.attach(&member.id, "db.alice").unwrap();
    let t = start(&switch, &w, &file, &[BOX1]).unwrap();
    until("on her network, as it thinks", || !t.router.networks().is_empty()).await;
    let p = make_udp(addr(&t.router, "tablet"), 4000, addr(&t.router, "db"), 5432, b"hi").unwrap();
    assert!(!arrives(&t.router, &p, &mut db, 4).await);
    assert!(!one.router.connected(&nk(&key(NET))));
}

// Another device of hers is removed while this one is locked. One box says
// nothing of it, or shows the old chain; the other tells
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_device_is_refused_whichever_box_is_silent_and_after_a_restart() {
    let mut w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("records.json");
    let switch = Switch::new();
    given(&w, &file);
    let old = a_box(&switch, &w, BOX1, &with_key(&w));
    // the second carries something of hers too, or it would send her nothing
    let mut recs = with_key(&w);
    recs.push(w.placement(&w.alice.id(), "web", BOX2, now() + 3600));
    let two = a_box(&switch, &w, BOX2, &recs);
    let t = start(&switch, &w, &file, &[BOX1, BOX2]).unwrap();
    let laptop = nk(&key(21));
    let on = |r: &Router| r.networks().iter().any(|n| n.carries(&laptop));
    until("both of her devices", || on(&t.router)).await;
    w.alice.keep_only(&["tablet"]);
    let chain = kept::chain_record(&w.alice.chain);
    two.keeper.take(std::slice::from_ref(&chain), now());
    until("the laptop is off", || !on(&t.router)).await;
    assert!(on(&old.router), "the silent box knows no better");
    // the old chain is told again and again
    let before = old.keeper.chain_of(&w.alice.id()).unwrap();
    t.keeper.take(std::slice::from_ref(&before), now());
    assert!(!on(&t.router) && !t.over());
    // the service killed, and started with only the silent box there
    t.ended.abort();
    let _ = t.ended.await;
    drop(t.keeper);
    let t = start(&switch, &w, &file, &[BOX1]).unwrap();
    until("on again", || !t.router.local_nodes().is_empty()).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(!on(&t.router) && t.router.knows(&laptop).is_none());
}

#[test]
fn damaged_files_start_nothing_and_no_older_ones_are_taken_for_them() {
    let mut w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("records.json");
    let open = || Keeper::open_whole(w.signers.clone(), file.clone(), now());
    // nothing was ever given: a keeper, and nothing that stands
    assert_eq!(stands(&open().unwrap(), &mine(), &nk(&key(NET)), now()), Err(Ended::Unknown));
    given(&w, &file);
    assert_eq!(stands(&open().unwrap(), &mine(), &nk(&key(NET)), now()), Ok(()));
    w.alice.keep_only(&["tablet"]);
    let open = || Keeper::open_whole(w.signers.clone(), file.clone(), now());
    open().unwrap().take(&[kept::chain_record(&w.alice.chain)], now());
    let whole = std::fs::read(&file).unwrap();
    // the one before it is there, whole, and still lists the laptop
    let last = dir.path().join("records.json.last");
    assert!(last.exists());
    for cut in [0, 1, whole.len() / 2, whole.len() - 1] {
        std::fs::write(&file, &whole[..cut]).unwrap();
        assert!(open().is_err(), "cut at {cut}");
        assert!(open().is_err(), "and at the next start");
    }
    let mut changed = whole.clone();
    let at = changed.len() / 2;
    changed[at] ^= 1;
    std::fs::write(&file, &changed).unwrap();
    assert!(open().is_err());
    // half way through a write
    std::fs::remove_file(&file).unwrap();
    assert!(open().is_err());
    std::fs::write(&file, &whole).unwrap();
    assert!(open().unwrap().lists(&w.alice.id(), &public(&key(TABLET))));
    // the marks, both copies of them
    for f in std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().path()) {
        if f.to_string_lossy().contains("netkeys") {
            std::fs::write(&f, b"x").unwrap();
        }
    }
    assert!(open().is_err());
}

#[test]
fn a_key_that_ended_was_replaced_or_turned_off_carries_nothing() {
    let w = World::new();
    let k = w.keeper();
    k.take(&with_key(&w), now());
    let net: NodeKey = nk(&key(NET));
    let t = now();
    assert_eq!(stands(&k, &mine(), &net, t), Ok(()));
    assert_eq!(stands(&k, &mine(), &net, t + 31 * 86_400), Err(Ended::Over));
    k.take(&[net_key(w.alice.id(), &key(TABLET), Some(&key(122)), t + 1)], t);
    assert_eq!(stands(&k, &mine(), &net, t), Err(Ended::Over));
    k.take(&[net_key(w.alice.id(), &key(TABLET), None, t + 2)], t);
    assert_eq!(stands(&k, &mine(), &nk(&key(122)), t), Err(Ended::Over));
}

#[test]
fn a_device_that_signed_once_knows_the_records_after_its_own_has_ended() {
    let w = World::new();
    let k = w.keeper();
    let t = now();
    k.take(&w.all(), t);
    let (a, laptop, tablet) = (w.alice.id(), public(&key(21)), public(&key(TABLET)));
    k.take(&[net_key(a, &key(21), None, t)], t);
    assert!(k.knows_net_keys(&a, &laptop) && !k.knows_net_keys(&a, &tablet));
    k.take(&[net_key(a, &key(TABLET), None, t + 1)], t + 31 * 86_400);
    k.take(&w.log(), t + 31 * 86_400);
    k.take(&[w.placement(&a, "x", BOX1, t + 40 * 86_400)], t + 31 * 86_400);
    assert!(k.net_key_of(&a, &laptop).is_none(), "ended");
    assert!(k.knows_net_keys(&a, &laptop));
}

// Its own records took what it signed while its clock ran a year ahead, and
// would refuse all it signs for that year once the clock is right
#[test]
fn a_device_whose_clock_was_put_right_takes_its_own_next_record_at_once() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("records.json");
    let open = || Keeper::open(w.signers.clone(), Some(file.clone()), now());
    let (alice, tablet, laptop) = (w.alice.id(), key(25), key(21));
    let year = now() + 365 * 24 * 3600;
    let rec = |device: &ed25519_dalek::SigningKey, at: u64| net_key(alice, device, None, at);
    let k = open();
    k.take(&w.all(), now());
    k.take(&[rec(&tablet, year), rec(&laptop, year)], year);
    k.take(&[rec(&tablet, now())], now());
    let held = |k: &Keeper| k.net_key_of(&alice, &public(&tablet)).map(|(n, _)| n.number);
    assert_ne!(held(&k), Some(now()), "refused");
    assert!(k.right_the_clock(&alice, &public(&tablet), now()));
    let next = now();
    k.take(&[rec(&tablet, next)], now());
    assert_eq!(held(&k), Some(next));
    // on the disk too; of another device the mark stays, and one rightly held
    let k = open();
    assert_eq!(held(&k), Some(next));
    assert!(!k.right_the_clock(&alice, &public(&tablet), now()));
    k.take(&[rec(&laptop, now())], now());
    assert_ne!(k.net_key_of(&alice, &public(&laptop)).map(|(n, _)| n.number), Some(now()));
}
