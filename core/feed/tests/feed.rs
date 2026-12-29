// The feed end to end on the in-process transport, and once over iroh on
// this machine (docs/design/feed.md, What it must show)

use commonty_feed::follow::Space;
use commonty_feed::wake::{Batcher, Counted};
use commonty_feed::{Event, Follower, FollowerConfig, Gate, Hub, Topic, ALPN};
use commonty_transport::mem::Hub as Switch;
use commonty_transport::{Kind, NodeAddr, NodeKey, Peer, Roster, Transport};
use ed25519_dalek::{Signer, SigningKey};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

type Key = [u8; 32];

#[derive(Default)]
struct Rules {
    // (device, prefix) pairs that may read
    reads: Mutex<HashSet<(Key, String)>>,
    // a shared space's current reader key
    readers: Mutex<Vec<(String, Key)>>,
    // how many follow checks were asked
    follows: std::sync::atomic::AtomicUsize,
}

impl Gate for Rules {
    fn may_read(&self, device: &Key, prefix: &str, reader: Option<&Key>) -> bool {
        if prefix.starts_with("s/") {
            return reader.is_some_and(|r| self.readers.lock().unwrap().iter().any(|(p, k)| p == prefix && k == r));
        }
        self.reads.lock().unwrap().contains(&(*device, prefix.to_string()))
    }
    fn may_follow(&self, device: &Key, prefix: &str, reader: Option<&Key>) -> bool {
        self.follows.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.may_read(device, prefix, reader)
    }
    fn serves(&self, _: &str) -> bool {
        true
    }
}

impl Rules {
    fn allow(&self, d: &SigningKey, prefix: &str) {
        self.reads.lock().unwrap().insert((d.verifying_key().to_bytes(), prefix.to_string()));
    }
    fn revoke(&self, d: &SigningKey) {
        let k = d.verifying_key().to_bytes();
        self.reads.lock().unwrap().retain(|(dk, _)| *dk != k);
    }
}

fn space(owner: u8) -> String {
    format!("o/{}/", hex::encode([owner; 32]))
}

fn key(b: u8) -> SigningKey {
    SigningKey::from_bytes(&[b; 32])
}

fn nk(k: &SigningKey) -> NodeKey {
    NodeKey(k.verifying_key().to_bytes())
}

struct World {
    switch: Arc<Switch>,
    rules: Arc<Rules>,
    roster: Arc<Roster>,
}

struct BoxNode {
    key: SigningKey,
    hub: Arc<Hub>,
    transport: Arc<dyn Transport>,
    wakes: Arc<Counted>,
}

impl World {
    fn new() -> World {
        World { switch: Switch::new(), rules: Arc::new(Rules::default()), roster: Roster::new() }
    }

    fn device(&self, d: &SigningKey) -> Arc<dyn Transport> {
        self.roster.set(nk(d), Peer { kind: Kind::Device, name: "phone".into(), owner: String::new() });
        self.switch.node(nk(d), self.roster.clone(), vec![])
    }

    fn boxed(&self, b: &SigningKey, all: Vec<NodeAddr>) -> BoxNode {
        self.roster.set(nk(b), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
        let t: Arc<dyn Transport> = self.switch.node(nk(b), self.roster.clone(), vec![ALPN.to_vec()]);
        let wakes = Arc::new(Counted::default());
        let batcher = Batcher::new(wakes.clone());
        tokio::spawn(batcher.clone().run());
        let hub = Hub::new(nk(b), self.rules.clone(), Some(batcher), None);
        let (h, t2) = (hub.clone(), t.clone());
        tokio::spawn(async move {
            while let Some(c) = t2.accept().await {
                tokio::spawn(h.clone().handle(c));
            }
        });
        let all = Arc::new(all);
        tokio::spawn(hub.clone().keep_links(t.clone(), Arc::new(move || all.as_ref().clone())));
        tokio::spawn(hub.clone().sweep());
        BoxNode { key: b.clone(), hub, transport: t, wakes }
    }
}

fn follow(
    t: Arc<dyn Transport>,
    d: &SigningKey,
    boxes: &[&BoxNode],
    spaces: Vec<Space>,
    push: &[u8],
) -> (Follower, mpsc::UnboundedReceiver<(Instant, Event)>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let dk = d.clone();
    let cfg = FollowerConfig {
        me: d.verifying_key().to_bytes(),
        seal: crypto_box::SecretKey::from_bytes(d.to_bytes()).public_key().to_bytes(),
        push: push.to_vec(),
        sign: Arc::new(move |m| dk.sign(m).to_bytes()),
        readers: Arc::new(|_, _| None),
    };
    let addrs = boxes.iter().map(|b| NodeAddr::new(nk(&b.key))).collect();
    let f = Follower::start(&tokio::runtime::Handle::current(), t, addrs, spaces, cfg, Arc::new(move |e| {
        let _ = tx.send((Instant::now(), e));
    }));
    (f, rx)
}

fn own(prefix: &str) -> Vec<Space> {
    vec![Space { prefix: prefix.into(), reader: None }]
}

async fn next_change(rx: &mut mpsc::UnboundedReceiver<(Instant, Event)>, within: Duration) -> Option<(Instant, Event)> {
    let until = Instant::now() + within;
    loop {
        let left = until.checked_duration_since(Instant::now())?;
        match tokio::time::timeout(left, rx.recv()).await {
            Ok(Some((t, e @ (Event::Changed { .. } | Event::Gap { .. })))) => return Some((t, e)),
            Ok(Some(_)) => continue,
            _ => return None,
        }
    }
}

// the box has taken the follow once its answer moved the cursor
async fn connected(f: &Follower, prefix: &str) {
    for _ in 0..1000 {
        if f.connected().is_some() && f.cursor(prefix).is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never connected");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_reaches_a_follower_at_once_and_only_one_that_follows() {
    let w = World::new();
    let b = w.boxed(&key(1), vec![]);
    let (alice, bob) = (key(10), key(11));
    let (mine, theirs) = (space(1), space(2));
    w.rules.allow(&alice, &mine);
    w.rules.allow(&bob, &theirs);
    let (fa, mut ra) = follow(w.device(&alice), &alice, &[&b], own(&mine), b"");
    let (fb, mut rb) = follow(w.device(&bob), &bob, &[&b], own(&theirs), b"");
    connected(&fa, &mine).await;
    connected(&fb, &theirs).await;
    let t0 = Instant::now();
    assert!(b.hub.stored(&format!("{mine}index/laptop.7"), b"x"));
    let (t, e) = next_change(&mut ra, Duration::from_secs(1)).await.expect("the follower heard");
    assert_eq!(e, Event::Changed { prefix: mine.clone(), topic: Topic::Files });
    assert!(t - t0 < Duration::from_millis(200), "{:?}", t - t0);
    assert!(next_change(&mut rb, Duration::from_millis(300)).await.is_none(), "bob follows another space");
    // pieces make no signal
    assert!(!b.hub.stored(&format!("{mine}pieces/ab/x.2-1.0"), b"x"));
    assert!(next_change(&mut ra, Duration::from_millis(200)).await.is_none());
    // nothing reached any Worker
    assert_eq!(b.wakes.requests(), 0);
}

// a change is not signalled back to the device that made it
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_is_not_told_of_its_own_change() {
    let w = World::new();
    let b = w.boxed(&key(1), vec![]);
    let (laptop, phone) = (key(10), key(11));
    let mine = space(1);
    w.rules.allow(&laptop, &mine);
    w.rules.allow(&phone, &mine);
    let (fl, mut rl) = follow(w.device(&laptop), &laptop, &[&b], own(&mine), b"");
    let (fp, mut rp) = follow(w.device(&phone), &phone, &[&b], own(&mine), b"");
    connected(&fl, &mine).await;
    connected(&fp, &mine).await;
    assert!(b.hub.stored_by(&format!("{mine}index/laptop.1"), b"x", &laptop.verifying_key().to_bytes()));
    assert!(next_change(&mut rp, Duration::from_secs(1)).await.is_some(), "the other device heard");
    assert!(next_change(&mut rl, Duration::from_millis(300)).await.is_none(), "told of its own change");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_space_the_device_may_not_read_is_refused() {
    let w = World::new();
    let b = w.boxed(&key(1), vec![]);
    let eve = key(12);
    let theirs = space(2);
    let (fe, mut re) = follow(w.device(&eve), &eve, &[&b], own(&theirs), b"");
    let mut refused = false;
    for _ in 0..50 {
        if let Ok(Some((_, Event::Refused { prefix }))) = tokio::time::timeout(Duration::from_millis(100), re.recv()).await {
            assert_eq!(prefix, theirs);
            refused = true;
            break;
        }
    }
    assert!(refused);
    b.hub.stored(&format!("{theirs}mail/1"), b"x");
    assert!(next_change(&mut re, Duration::from_millis(300)).await.is_none());
    drop(fe);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_revoked_device_hears_nothing_more_and_is_not_woken() {
    let w = World::new();
    let b = w.boxed(&key(1), vec![]);
    let alice = key(10);
    let mine = space(1);
    w.rules.allow(&alice, &mine);
    let (fa, mut ra) = follow(w.device(&alice), &alice, &[&b], own(&mine), b"push-handle");
    connected(&fa, &mine).await;
    b.hub.stored(&format!("{mine}index/a.1"), b"1");
    assert!(next_change(&mut ra, Duration::from_secs(1)).await.is_some());
    w.rules.revoke(&alice);
    // the very next change is not sent, without waiting for a sweep
    b.hub.stored(&format!("{mine}index/a.2"), b"2");
    assert!(next_change(&mut ra, Duration::from_millis(500)).await.is_none());
    // and it is closed; once away it is not parked, and never woken
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(b.hub.followers(), 0);
    b.hub.stored(&format!("{mine}index/a.3"), b"3");
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(b.hub.parked().is_empty());
    assert_eq!(b.wakes.requests(), 0);
    drop(fa);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_away_is_woken_once_and_not_after_revocation() {
    let w = World::new();
    let b = w.boxed(&key(1), vec![]);
    let phone = key(13);
    let mine = space(1);
    w.rules.allow(&phone, &mine);
    let (f, _r) = follow(w.device(&phone), &phone, &[&b], own(&mine), b"push-handle");
    connected(&f, &mine).await;
    // the app closed: the connection goes, the phone is parked here
    drop(f);
    for _ in 0..100 {
        if !b.hub.parked().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(b.hub.parked(), vec![phone.verifying_key().to_bytes()]);
    b.hub.stored(&format!("{mine}mail/1"), b"1");
    b.hub.stored(&format!("{mine}mail/2"), b"2");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let items: Vec<_> = b.wakes.batches.lock().unwrap().iter().flatten().cloned().collect();
    assert_eq!(items.len(), 1, "one wake for both, at most one in 30 s");
    assert_eq!(items[0].push, b"push-handle");
    // only the phone opens what the Worker carries
    let opened = commonty_feed::open_signal(&phone.to_bytes(), &items[0].sealed).unwrap();
    assert_eq!(opened.0, commonty_feed::SpaceId::of(&mine));
    assert_eq!(opened.2, Topic::Mail);
    // revoked: its parked entry and handle go at the next sweep
    w.rules.revoke(&phone);
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(b.hub.parked().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_on_another_box_reaches_followers_here_once() {
    let w = World::new();
    let (kx, kz) = (key(1), key(2));
    let addrs = vec![NodeAddr::new(nk(&kx)), NodeAddr::new(nk(&kz))];
    let x = w.boxed(&kx, addrs.clone());
    let z = w.boxed(&kz, addrs);
    let alice = key(10);
    let mine = space(1);
    w.rules.allow(&alice, &mine);
    let (f, mut r) = follow(w.device(&alice), &alice, &[&z], own(&mine), b"");
    connected(&f, &mine).await;
    // z links to x and says what it is interested in
    tokio::time::sleep(Duration::from_millis(300)).await;
    let t0 = Instant::now();
    // the same change written to both boxes is one signal
    let name = format!("{mine}index/laptop.9");
    x.hub.stored(&name, b"same");
    z.hub.stored(&name, b"same");
    let (t, e) = next_change(&mut r, Duration::from_secs(1)).await.expect("heard across boxes");
    assert!(matches!(e, Event::Changed { topic: Topic::Files, .. }));
    assert!(t - t0 < Duration::from_millis(500));
    assert!(next_change(&mut r, Duration::from_millis(300)).await.is_none(), "one signal for one change");
    // a change only on x
    x.hub.stored(&format!("{mine}git/repo/tip"), b"t");
    let (_, e) = next_change(&mut r, Duration::from_secs(1)).await.expect("heard across boxes");
    assert_eq!(e, Event::Changed { prefix: mine.clone(), topic: Topic::Git });
    assert_eq!(x.wakes.requests() + z.wakes.requests(), 0, "no Worker while boxes reach each other");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_follower_moves_to_the_next_box_and_looks_once() {
    let w = World::new();
    let (k1, k2) = (key(1), key(2));
    let b1 = w.boxed(&k1, vec![]);
    let b2 = w.boxed(&k2, vec![]);
    let alice = key(10);
    let mine = space(1);
    w.rules.allow(&alice, &mine);
    let (f, mut r) = follow(w.device(&alice), &alice, &[&b1, &b2], own(&mine), b"");
    connected(&f, &mine).await;
    assert_eq!(f.connected(), Some(nk(&k1)));
    b1.hub.stored(&format!("{mine}index/a.1"), b"1");
    assert!(next_change(&mut r, Duration::from_secs(1)).await.is_some());
    // the first box goes away
    b1.hub.close_all();
    b1.transport.close().await;
    let (_, e) = next_change(&mut r, Duration::from_secs(5)).await.expect("followed on the second");
    assert_eq!(e, Event::Gap { prefix: mine.clone() }, "what changed meanwhile is not known");
    assert_eq!(f.connected(), Some(nk(&k2)));
    b2.hub.stored(&format!("{mine}index/a.2"), b"2");
    assert!(next_change(&mut r, Duration::from_secs(1)).await.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_space_needs_its_current_reader_key() {
    let w = World::new();
    let b = w.boxed(&key(1), vec![]);
    let (alice, reader, old) = (key(10), key(30), key(31));
    let album = "s/rec/photos/album1/".to_string();
    w.rules.readers.lock().unwrap().push((album.clone(), reader.verifying_key().to_bytes()));
    let (tx, mut r) = mpsc::unbounded_channel();
    let dk = alice.clone();
    let rk = reader.clone();
    let cfg = FollowerConfig {
        me: alice.verifying_key().to_bytes(),
        seal: [0; 32],
        push: vec![],
        sign: Arc::new(move |m| dk.sign(m).to_bytes()),
        readers: Arc::new(move |_, m| Some(rk.sign(m).to_bytes())),
    };
    let f = Follower::start(
        &tokio::runtime::Handle::current(),
        w.device(&alice),
        vec![NodeAddr::new(nk(&b.key))],
        vec![Space { prefix: album.clone(), reader: Some(reader.verifying_key().to_bytes()) }],
        cfg,
        Arc::new(move |e| {
            let _ = tx.send((Instant::now(), e));
        }),
    );
    connected(&f, &album).await;
    b.hub.stored(&format!("{album}head"), b"h");
    assert!(next_change(&mut r, Duration::from_secs(1)).await.is_some());
    // a member taken out: a new reader key the device does not hold
    *w.rules.readers.lock().unwrap() = vec![(album.clone(), old.verifying_key().to_bytes())];
    b.hub.stored(&format!("{album}head"), b"h2");
    assert!(next_change(&mut r, Duration::from_millis(400)).await.is_none());
}

// A member's app stores a preview in an album (notes/<hash>) before the
// change: a phone parked here that reads the album is woken carrying it, the
// change after makes no second wake, and a follower online hears no signal
// of it (docs/design/feed.md, Notify-only key)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_preview_rides_the_wake_of_a_phone_that_reads_the_album() {
    use commonty_feed::notify;
    let w = World::new();
    let b = w.boxed(&key(1), vec![]);
    let (phone, reader, other) = (key(40), key(41), key(42));
    let album = "s/rec/photos/album1/".to_string();
    w.rules.readers.lock().unwrap().push((album.clone(), reader.verifying_key().to_bytes()));
    let (tx, _r) = mpsc::unbounded_channel();
    let (dk, rk) = (phone.clone(), reader.clone());
    let cfg = FollowerConfig {
        me: phone.verifying_key().to_bytes(),
        seal: crypto_box::SecretKey::from_bytes(phone.to_bytes()).public_key().to_bytes(),
        push: b"handle".to_vec(),
        sign: Arc::new(move |m| dk.sign(m).to_bytes()),
        readers: Arc::new(move |_, m| Some(rk.sign(m).to_bytes())),
    };
    let f = Follower::start(
        &tokio::runtime::Handle::current(),
        w.device(&phone),
        vec![NodeAddr::new(nk(&b.key))],
        vec![Space { prefix: album.clone(), reader: Some(reader.verifying_key().to_bytes()) }],
        cfg,
        Arc::new(move |e| {
            let _ = tx.send((Instant::now(), e));
        }),
    );
    connected(&f, &album).await;
    // a follower online hears nothing of a note: it reads the change itself
    let (g, mut gr) = {
        let rk = reader.clone();
        let ok = other.clone();
        let (tx, rx) = mpsc::unbounded_channel();
        let cfg = FollowerConfig {
            me: other.verifying_key().to_bytes(),
            seal: [0; 32],
            push: vec![],
            sign: Arc::new(move |m| ok.sign(m).to_bytes()),
            readers: Arc::new(move |_, m| Some(rk.sign(m).to_bytes())),
        };
        let g = Follower::start(&tokio::runtime::Handle::current(), w.device(&other), vec![NodeAddr::new(nk(&b.key))],
            vec![Space { prefix: album.clone(), reader: Some(reader.verifying_key().to_bytes()) }], cfg,
            Arc::new(move |e| { let _ = tx.send((Instant::now(), e)); }));
        (g, rx)
    };
    connected(&g, &album).await;
    drop(f);
    for _ in 0..100 {
        if !b.hub.parked().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let seed = [9u8; 32];
    let secret = notify::preview_secret(&seed, &album);
    let public = notify::public(&secret).unwrap();
    let note = notify::seal_note(&public, &notify::author_secret(&[3; 64]), &notify::Note::photos_added(3)).unwrap();
    b.hub.stored(&format!("{album}notes/{}", blake3::hash(&note).to_hex()), &note);
    b.hub.stored(&format!("{album}manifests/m1"), b"m1");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let items: Vec<_> = b.wakes.batches.lock().unwrap().iter().flatten().cloned().collect();
    assert_eq!(items.len(), 1, "the preview's wake, and none more for the change");
    assert_eq!(items[0].note, note);
    let (opened, _) = notify::open_note(&[(notify::key_id(&public), secret)], &items[0].note).unwrap();
    assert_eq!(opened.words(Some("Ann"), "Family").0, "Ann added 3 photos to Family");
    // the follower online: one signal, the change's, none for the note
    let mut changes = 0;
    while let Some((_, e)) = next_change(&mut gr, Duration::from_millis(200)).await {
        if matches!(e, Event::Changed { .. }) {
            changes += 1;
        }
    }
    assert_eq!(changes, 1);
    drop(g);
    // and a note too short or too long is no preview
    assert!(!b.hub.stored(&format!("{album}notes/x3"), &[0u8; 10]));
}

// Over iroh on this machine: a change reaches the other device's follower
// well under the 1 s the LAN target allows
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn over_iroh_a_signal_takes_milliseconds() {
    use commonty_transport::iroh::{Config, IrohTransport};
    let (kb, alice) = (key(1), key(10));
    let roster = Roster::new();
    roster.set(nk(&kb), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
    roster.set(nk(&alice), Peer { kind: Kind::Device, name: "phone".into(), owner: String::new() });
    let mut c = Config::new(kb.to_bytes(), roster.clone());
    c.alpns = vec![ALPN.to_vec()];
    c.bind = vec!["127.0.0.1:0".parse().unwrap()];
    let tb = IrohTransport::bind(c).await.unwrap();
    let mut c = Config::new(alice.to_bytes(), roster.clone());
    c.bind = vec!["127.0.0.1:0".parse().unwrap()];
    let ta = IrohTransport::bind(c).await.unwrap();
    let rules = Arc::new(Rules::default());
    let mine = space(1);
    rules.allow(&alice, &mine);
    let hub = Hub::new(nk(&kb), rules, None, None);
    let (h, t2) = (hub.clone(), tb.clone());
    tokio::spawn(async move {
        while let Some(c) = t2.accept().await {
            tokio::spawn(h.clone().handle(c));
        }
    });
    let (tx, mut r) = mpsc::unbounded_channel();
    let dk = alice.clone();
    let cfg = FollowerConfig {
        me: alice.verifying_key().to_bytes(),
        seal: [0; 32],
        push: vec![],
        sign: Arc::new(move |m| dk.sign(m).to_bytes()),
        readers: Arc::new(|_, _| None),
    };
    let f = Follower::start(&tokio::runtime::Handle::current(), ta, vec![tb.addr()], own(&mine), cfg, Arc::new(move |e| {
        let _ = tx.send((Instant::now(), e));
    }));
    connected(&f, &mine).await;
    let mut worst = Duration::ZERO;
    for i in 0..20 {
        let t0 = Instant::now();
        hub.stored(&format!("{mine}index/laptop.{i}"), b"x");
        let (t, _) = next_change(&mut r, Duration::from_secs(1)).await.expect("heard over iroh");
        worst = worst.max(t - t0);
    }
    eprintln!("worst signal over iroh on loopback: {worst:?}");
    assert!(worst < Duration::from_millis(250), "{worst:?}");
}

// A device that floods follows (each may ask the users Worker for a shared
// space) is cut off: at most FOLLOWS_A_MINUTE a connection a minute, at most
// MOST_WANTS spaces each, checked one at a time
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flood_of_follows_is_cut_off() {
    use commonty_feed::hub::{FOLLOWS_A_MINUTE, MOST_WANTS};
    use commonty_feed::wire::{self, Follow, Frame, Want};
    let w = World::new();
    let b = w.boxed(&key(1), vec![]);
    let eve = key(12);
    let t = w.device(&eve);
    let follow = |n: usize| {
        let mut f = Follow {
            to: b.key.verifying_key().to_bytes(),
            device: eve.verifying_key().to_bytes(),
            seal: [0; 32],
            time: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(),
            nonce: [0; 16],
            push: vec![],
            wants: (0..n).map(|i| Want { prefix: format!("s/r/files/t{i}/"), run: 0, seq: 0, proof: Some(([3; 32], [0; 64])) }).collect(),
            sig: [0; 64],
        };
        let e = eve.clone();
        f.sign(&move |m| e.sign(m).to_bytes(), &|_, _| Some([0; 64]));
        Frame::Follow(f)
    };
    let c = t.dial(&NodeAddr::new(nk(&b.key)), ALPN).await.unwrap();
    let mut s = c.open().await.unwrap();
    for _ in 0..FOLLOWS_A_MINUTE + 5 {
        if wire::write(&mut s.send, &follow(1)).await.is_err() {
            break;
        }
    }
    // everything answered is read until the box ends it
    let ended = tokio::time::timeout(Duration::from_secs(3), async { while wire::read(&mut s.recv).await.is_ok() {} }).await;
    assert!(ended.is_ok(), "the connection was ended");
    let asked = w.rules.follows.load(std::sync::atomic::Ordering::SeqCst);
    assert!(asked <= FOLLOWS_A_MINUTE, "{asked} checks");
    // one follow naming too many spaces is refused before any check
    let before = w.rules.follows.load(std::sync::atomic::Ordering::SeqCst);
    let c = t.dial(&NodeAddr::new(nk(&b.key)), ALPN).await.unwrap();
    let mut s = c.open().await.unwrap();
    wire::write(&mut s.send, &follow(MOST_WANTS + 1)).await.unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(3), async { while wire::read(&mut s.recv).await.is_ok() {} }).await;
    assert!(ended.is_ok());
    assert_eq!(w.rules.follows.load(std::sync::atomic::Ordering::SeqCst), before);
}

// A carry that keeps every record it is given, the same one again too (as
// the box's keeper kept an account chain it already held)
#[derive(Default)]
struct KeepsAll {
    taken: std::sync::atomic::AtomicUsize,
}

impl commonty_feed::hub::Carry for KeepsAll {
    fn take(&self, recs: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        self.taken.fetch_add(recs.len(), std::sync::atomic::Ordering::SeqCst);
        recs
    }
    fn all(&self) -> Vec<Vec<u8>> {
        vec![b"held".to_vec()]
    }
    fn for_device(&self, _: &Key) -> Vec<Vec<u8>> {
        vec![]
    }
}

// Three linked boxes pass a record on once each: never back and forth
// without end (2026-12-12: an account chain went round the fleet until each
// box's queues took all its memory)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn records_do_not_go_round_the_boxes() {
    let w = World::new();
    let keys = [key(1), key(2), key(3)];
    let addrs: Vec<NodeAddr> = keys.iter().map(|k| NodeAddr::new(nk(k))).collect();
    let boxes: Vec<BoxNode> = keys.iter().map(|k| w.boxed(k, addrs.clone())).collect();
    let carries: Vec<Arc<KeepsAll>> = boxes
        .iter()
        .map(|b| {
            let c = Arc::new(KeepsAll::default());
            b.hub.set_carry(c.clone());
            c
        })
        .collect();
    let taken = || carries.iter().map(|c| c.taken.load(std::sync::atomic::Ordering::SeqCst)).sum::<usize>();
    // the boxes link and send each other what they hold
    tokio::time::sleep(Duration::from_millis(500)).await;
    let h = boxes[0].hub.clone();
    tokio::task::spawn_blocking(move || h.offer(vec![b"new".to_vec()])).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let settled = taken();
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(taken(), settled, "records still going round");
    // each box hears each record from at most each other link, once
    assert!(settled <= 100, "{settled} records taken");
}

// A carry that can take a "chain" only after the "head" (as the box's keeper
// takes an account chain only once the signed head counts its account), and
// asks for everything again when one came first
#[derive(Default)]
struct NeedsHead {
    head: std::sync::atomic::AtomicBool,
    chains: std::sync::atomic::AtomicUsize,
}

impl commonty_feed::hub::Carry for NeedsHead {
    fn take(&self, recs: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        self.take_from(recs, &[0; 32]).0
    }
    fn take_from(&self, recs: Vec<Vec<u8>>, _: &Key) -> (Vec<Vec<u8>>, bool) {
        use std::sync::atomic::Ordering::SeqCst;
        let mut kept = vec![];
        let mut again = false;
        for r in recs {
            match r.as_slice() {
                b"head" if !self.head.swap(true, SeqCst) => kept.push(r),
                b"chain" if self.head.load(SeqCst) => {
                    self.chains.fetch_add(1, SeqCst);
                    kept.push(r)
                }
                b"chain" => again = true,
                _ => {}
            }
        }
        (kept, again)
    }
    fn all(&self) -> Vec<Vec<u8>> {
        vec![]
    }
    fn for_device(&self, _: &Key) -> Vec<Vec<u8>> {
        vec![]
    }
}

// A box that holds a head and a chain, but had none when the link began
#[derive(Default)]
struct Source {
    ready: std::sync::atomic::AtomicBool,
    alls: std::sync::atomic::AtomicUsize,
}

impl commonty_feed::hub::Carry for Source {
    fn take(&self, recs: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        recs
    }
    fn all(&self) -> Vec<Vec<u8>> {
        self.alls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.ready.load(std::sync::atomic::Ordering::SeqCst) {
            vec![b"head".to_vec(), b"chain".to_vec()]
        } else {
            vec![]
        }
    }
    fn for_device(&self, _: &Key) -> Vec<Vec<u8>> {
        vec![]
    }
}

// A record a linked box passed on before what it needs (its chain before its
// head, as a box's concurrent takes forwarded them on 2026-12-22) is not lost:
// the box that could not take it asks for everything again, and gets the
// head and the chain in order, within seconds, with the link kept
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_box_that_got_a_record_too_early_asks_for_everything_again() {
    let w = World::new();
    let keys = [key(1), key(2)];
    let addrs: Vec<NodeAddr> = keys.iter().map(|k| NodeAddr::new(nk(k))).collect();
    let boxes: Vec<BoxNode> = keys.iter().map(|k| w.boxed(k, addrs.clone())).collect();
    let lacks = Arc::new(NeedsHead::default());
    let source = Arc::new(Source::default());
    boxes[0].hub.set_carry(lacks.clone());
    boxes[1].hub.set_carry(source.clone());
    tokio::time::sleep(Duration::from_millis(500)).await;
    // the chain alone, passed on before the head
    source.ready.store(true, std::sync::atomic::Ordering::SeqCst);
    let h = boxes[1].hub.clone();
    tokio::task::spawn_blocking(move || h.offer(vec![b"chain".to_vec()])).await.unwrap();
    let t = std::time::Instant::now();
    while lacks.chains.load(std::sync::atomic::Ordering::SeqCst) == 0 && t.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(lacks.chains.load(std::sync::atomic::Ordering::SeqCst) >= 1, "the chain never came again");
    assert!(t.elapsed() < commonty_feed::hub::AGAIN_EVERY * 2, "{:?}", t.elapsed());
    assert!(lacks.head.load(std::sync::atomic::Ordering::SeqCst));
}

/// UDP between a device and a box, which can be made to drop every packet:
/// a cable out or a box without power, nothing refused or closed. The device
/// must have no other way to the box: a box tells each device its addresses,
/// and one that is faster than this by 5 ms takes its place
struct Wire {
    at: std::net::SocketAddr,
    cut: Arc<std::sync::atomic::AtomicBool>,
    // this many of the box's next datagrams are lost
    lose: Arc<std::sync::atomic::AtomicUsize>,
}

async fn wire_to(to: std::net::SocketAddr) -> Wire {
    use std::sync::atomic::Ordering;
    let near = Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let far = Arc::new(tokio::net::UdpSocket::bind(if to.is_ipv6() { "[::1]:0" } else { "127.0.0.1:0" }).await.unwrap());
    let at = near.local_addr().unwrap();
    let cut = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let from: Arc<Mutex<Option<std::net::SocketAddr>>> = Arc::default();
    let (n, f, c, back) = (near.clone(), far.clone(), cut.clone(), from.clone());
    tokio::spawn(async move {
        let mut buf = vec![0; 65536];
        while let Ok((len, device)) = n.recv_from(&mut buf).await {
            *back.lock().unwrap() = Some(device);
            if !c.load(Ordering::SeqCst) {
                let _ = f.send_to(&buf[..len], to).await;
            }
        }
    });
    let lose = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (c, l) = (cut.clone(), lose.clone());
    tokio::spawn(async move {
        let mut buf = vec![0; 65536];
        while let Ok((len, _)) = far.recv_from(&mut buf).await {
            let device = *from.lock().unwrap();
            #[allow(deprecated)] // fetch_update, as the oldest Rust we build with has it
            let lost = l.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok();
            if let Some(device) = device.filter(|_| !lost && !c.load(Ordering::SeqCst)) {
                let _ = near.send_to(&buf[..len], device).await;
            }
        }
    });
    Wire { at, cut, lose }
}

// The box followed goes silent, its packets dropped: the device follows the
// other box within seconds, is told to look at what it may have missed, and
// did not leave the first while it was only quiet
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_box_that_goes_silent_is_left_for_another_within_seconds() {
    use commonty_transport::iroh::{Config, IrohTransport};
    let (k1, k2, alice) = (key(1), key(2), key(10));
    let roster = Roster::new();
    for k in [&k1, &k2] {
        roster.set(nk(k), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
    }
    roster.set(nk(&alice), Peer { kind: Kind::Device, name: "phone".into(), owner: String::new() });
    let rules = Arc::new(Rules::default());
    let mine = space(1);
    rules.allow(&alice, &mine);
    let mut boxes = Vec::new();
    // the phone has IPv4 only, so the first box is reached by the wire alone
    for (k, bind) in [(&k1, "[::1]:0"), (&k2, "127.0.0.1:0")] {
        let mut c = Config::new(k.to_bytes(), roster.clone());
        c.alpns = vec![ALPN.to_vec()];
        c.bind = vec![bind.parse().unwrap()];
        let t = IrohTransport::bind(c).await.unwrap();
        let hub = Hub::new(nk(k), rules.clone(), None, None);
        let (h, t2) = (hub.clone(), t.clone());
        tokio::spawn(async move {
            while let Some(c) = t2.accept().await {
                tokio::spawn(h.clone().handle(c));
            }
        });
        boxes.push((t, hub));
    }
    let wire = wire_to(boxes[0].0.addr().direct[0]).await;
    let mut first = NodeAddr::new(nk(&k1));
    first.direct = vec![wire.at];
    let mut c = Config::new(alice.to_bytes(), roster.clone());
    c.bind = vec!["127.0.0.1:0".parse().unwrap()];
    let phone = IrohTransport::bind(c).await.unwrap();
    let (tx, mut r) = mpsc::unbounded_channel();
    let dk = alice.clone();
    let cfg = FollowerConfig {
        me: alice.verifying_key().to_bytes(),
        seal: [0; 32],
        push: vec![],
        sign: Arc::new(move |m| dk.sign(m).to_bytes()),
        readers: Arc::new(|_, _| None),
    };
    let f = Follower::start(&tokio::runtime::Handle::current(), phone, vec![first, boxes[1].0.addr()], own(&mine), cfg, Arc::new(move |e| {
        let _ = tx.send((Instant::now(), e));
    }));
    connected(&f, &mine).await;
    assert_eq!(f.connected(), Some(nk(&k1)));
    // quiet, one datagram of the box's lost on the way: still on it
    tokio::time::sleep(Duration::from_secs(2)).await;
    wire.lose.store(1, std::sync::atomic::Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(14)).await;
    assert_eq!(wire.lose.load(std::sync::atomic::Ordering::SeqCst), 0, "none of the box's datagrams came by the wire");
    while let Ok((_, e)) = r.try_recv() {
        assert_ne!(e, Event::Lost, "left a box that was only quiet");
    }
    let cut = Instant::now();
    wire.cut.store(true, std::sync::atomic::Ordering::SeqCst);
    boxes[1].1.stored(&format!("{mine}index/laptop.1"), b"x");
    let gap = next_change(&mut r, Duration::from_secs(20)).await;
    let took = cut.elapsed();
    eprintln!("on the other box {took:?} after the first went silent");
    assert_eq!(gap.map(|(_, e)| e), Some(Event::Gap { prefix: mine.clone() }));
    assert_eq!(f.connected(), Some(nk(&k2)));
    assert!(took < Duration::from_secs(9), "{took:?}");
}
