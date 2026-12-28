//! Sites on boxes as a visitor meets them: put there by a member's device,
//! asked for at any box's front door, over the in-memory transport.

use commonty_site_names::{Signed as Named, Word};
use commonty_sites::bundle::Writer;
use commonty_sites::host::bring;
use commonty_sites::pack::Pack;
use commonty_sites::record::{Build, Choice, Deployment, Live, Record, Signed};
use commonty_sites::rules::Rules;
use commonty_sites::serve::router;
use commonty_sites::way::TUNNEL;
use commonty_sites_box::given::{self, OnBox, Ways};
use commonty_sites_box::service;
use commonty_sites_box::shown::{self, Shown};
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::keys::Signers;
use commonty_storage_net::copies::{copy_id, Answer, Ask, Copies, CopiesConfig, FleetService, MemberSites, Placement};
use commonty_storage_net::front;
use commonty_storage_net::listed::Listed;
use commonty_storage_net::wire::now;
use commonty_transport::mem::Hub;
use commonty_transport::{Kind, NodeKey, Peer, Roster, Transport};
use ed25519_dalek::SigningKey;
use ssh_key::{private::Ed25519Keypair, HashAlg, LineEnding, PrivateKey};
use std::collections::{BTreeSet, HashMap};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const ANN: u8 = 30;
const BOB: u8 = 31;
const CONTROLLER: u8 = 32;
const SITE: &str = "blog--ann";

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

fn public(n: u8) -> [u8; 32] {
    key(n).verifying_key().to_bytes()
}

fn members() -> Vec<(String, [u8; 32])> {
    vec![("ann".into(), public(ANN)), ("bob".into(), public(BOB))]
}

fn admin() -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[40; 32]))
}

/// One box: its store, its program for sites and its front door.
struct Home {
    store: Arc<dyn PieceStore>,
    shown: Arc<Shown>,
    copies: Arc<Copies>,
    doors: PathBuf,
    /// Where its program answers.
    local: String,
    front: SocketAddr,
    /// Where the sites' tunnel comes in.
    tunnel: SocketAddr,
    program: tokio::task::JoinHandle<()>,
    net: Arc<dyn Transport>,
}

impl Home {
    fn given(&self, member: u8) -> OnBox {
        OnBox(Arc::new(Scoped::new(self.store.clone(), &public(member))))
    }

    fn look(&self) {
        let new = self.doors.with_extension("new");
        std::fs::write(&new, serde_json::to_vec(&self.shown.look(&members())).unwrap()).unwrap();
        std::fs::rename(new, &self.doors).unwrap();
    }

    async fn get(&self, host: &str, path: &str) -> String {
        ask(self.front, host, path).await
    }

    async fn asked_by_tunnel(&self, host: &str) -> String {
        ask(self.tunnel, host, "/").await
    }
}

async fn ask(at: SocketAddr, host: &str, path: &str) -> String {
    {
        let mut s = TcpStream::connect(at).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: keep-alive\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }
}

/// `n` boxes; Ann's are the first `hers`.
async fn homes(dir: &Path, n: u8, hers: u8) -> Vec<Home> {
    homes_at(dir, n, hers, "sites.example", false, None).await
}

/// The same with sites under `domain`, `owner_only` or not, and public Git
/// answering at `git` for every name that is no site's.
async fn homes_at(dir: &Path, n: u8, hers: u8, domain: &str, owner_only: bool, git: Option<String>) -> Vec<Home> {
    homes_listed(dir, n, hers, hers, domain, owner_only, git).await
}

/// The same where the fleet's file lists the first `listed` as the owner's: a
/// box of `hers` past those only says it is.
async fn homes_listed(dir: &Path, n: u8, hers: u8, listed: u8, domain: &str, owner_only: bool, git: Option<String>) -> Vec<Home> {
    let (net, roster) = (Hub::new(), Roster::new());
    for b in 1..=n {
        roster.set(NodeKey(public(b)), Peer { kind: Kind::Box, name: format!("b{b}"), owner: String::new() });
    }
    let mut out = Vec::new();
    for b in 1..=n {
        let at = dir.join(format!("box{b}"));
        std::fs::create_dir_all(&at).unwrap();
        let store: Arc<dyn PieceStore> = Arc::new(DirStore::create(&at.join("data")).unwrap());
        let shown = Arc::new(Shown::new(store.clone(), domain, vec![admin().public_key().to_openssh().unwrap()], Some(public(CONTROLLER))).owner_only(owner_only));
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = l.local_addr().unwrap().to_string();
        let app = router(shown.sites.clone(), shown.clone()).into_make_service_with_connect_info::<SocketAddr>();
        let program = tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let doors = at.join("doors.json");
        let member_sites = Some(MemberSites { owner_only, domain: domain.into(), local: local.clone(), doors: doors.clone(), front: None, boxes: (1..=listed).map(|b| hex::encode(public(b))).collect() });
        let mut cfg = CopiesConfig { room: Some((4000, 8 << 30)), member_sites, ..CopiesConfig::default() };
        if let Some(at) = &git {
            cfg.fleet = vec![FleetService { name: "git".into(), want: 1, cpu_millis: 1, memory: 1, local: Some(at.clone()) }];
            cfg.sites = vec![front_site("git")];
        }
        let owners = if b <= hers { vec![public(ANN)] } else { vec![] };
        let copies = Copies::new(Arc::new(key(b)), Arc::new(Listed::default()), cfg, owners, None);
        let t = net.node(NodeKey(public(b)), roster.clone(), vec![front::ALPN.to_vec()]);
        let (c, t2) = (copies.clone(), t.clone());
        tokio::spawn(async move {
            while let Some(conn) = t2.accept().await {
                tokio::spawn(front::answer(c.clone(), conn));
            }
        });
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let front = l.local_addr().unwrap();
        tokio::spawn(front::listen(l, copies.clone(), Some(t.clone())));
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tunnel = l.local_addr().unwrap();
        tokio::spawn(front::listen_sites(l, copies.clone(), Some(t.clone())));
        out.push(Home { store, shown, copies, doors, local, front, tunnel, program, net: t });
    }
    out
}

fn place(at: &[&Home], everyone: &[Home], label: &str, gen: u64, mine_only: bool) {
    let boxes: Vec<[u8; 32]> = at.iter().map(|h| h.copies.me).collect();
    let ask = Ask { service: service(label), want: 2, cpu_millis: 50, memory: 64 << 20, mine_only };
    let p = Placement::signed(&key(ANN), public(ANN), &ask, gen, boxes, now());
    for h in at {
        assert_eq!(h.copies.take(p.clone(), vec![], &Signers::root(public(ANN))), Answer::Runs);
    }
    for h in everyone {
        h.given(ANN).place(label, &p).unwrap();
    }
}

struct Made {
    signed: Signed,
    bundle: PathBuf,
}

fn make(dir: &Path, by: u8, label: &str, page: &str) -> Made {
    let bundle = dir.join(format!("{by}-{}.bundle", page.len()));
    let mut to = Writer::after(16, std::fs::File::create(&bundle).unwrap());
    let mut pack = Pack::new(TUNNEL);
    pack.add("index.html", &mut page.as_bytes(), 1, &mut |b| to.put(b)).unwrap();
    // incompressible and longer than one part, so that chunks cross parts
    let mut x = 1u64;
    let long: Vec<u8> = std::iter::repeat_with(|| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1); (x >> 33) as u8 }).take(9 << 20).collect();
    pack.add("long.bin", &mut &long[..], 1, &mut |b| to.put(b)).unwrap();
    to.finish().unwrap();
    // as the member's device keeps it: 16 bytes that make it its own object
    let bytes = [vec![0; 16], std::fs::read(&bundle).unwrap()].concat();
    std::fs::write(&bundle, bytes).unwrap();
    let d = Deployment { site: label.into(), commit: String::new(), branch: String::new(), pull: None, built: 1, rules: Rules::default(), files: pack.files, gzip: pack.gzip, server: None };
    Made { signed: d.sign(&key(by)), bundle }
}

fn show(at: &[&Home], number: u64, made: &Made) {
    let live = Live::of(SITE, number, &Choice::default(), &[Build { id: made.signed.id(), turn: number, pull: None }]);
    for h in at {
        bring(&h.given(ANN), &live, &live.sign(&key(ANN)), &mut |_| Ok((made.signed.clone(), made.bundle.clone()))).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn any_door_answers_for_a_site_and_a_box_gone_is_not_noticed() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 3, 3).await;
    place(&[&all[0], &all[1]], &all, SITE, 1, false);
    show(&[&all[0], &all[1]], 1, &make(dir.path(), ANN, SITE, "hello"));
    all.iter().for_each(Home::look);
    for h in &all {
        let page = h.get("blog--ann.sites.example", "/").await;
        assert!(page.starts_with("HTTP/1.1 200") && page.ends_with("hello"), "{page}");
        assert!(page.contains("connection: close"), "one request a connection: the next may be another site's");
    }
    assert!(all[2].get("none--ann.sites.example", "/").await.starts_with("HTTP/1.1 404"));

    // its program stops, and the box that holds the other copy answers, also
    // for the one that lost its own
    all[0].program.abort();
    for h in &all {
        assert!(h.get("blog--ann.sites.example", "/").await.ends_with("hello"));
    }
    // a new page is there after one look, and the old one's bytes are gone
    show(&[&all[0], &all[1]], 2, &make(dir.path(), ANN, SITE, "a second page"));
    all.iter().for_each(Home::look);
    assert!(all[2].get("blog--ann.sites.example", "/").await.ends_with("a second page"));
    assert_eq!(all[1].store.list("").unwrap().iter().filter(|n| n.contains("/d/")).count(), 1);
    // taken off
    all.iter().for_each(|h| h.given(ANN).remove(SITE).unwrap());
    all.iter().for_each(Home::look);
    assert!(all[1].get("blog--ann.sites.example", "/").await.starts_with("HTTP/1.1 404"));
}

// A box that answers something else is named by the door before anything it
// says itself, and once taken out no door asks it.
#[tokio::test(flavor = "multi_thread")]
async fn a_box_that_changes_a_site_is_named_and_taken_out() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 3, 3).await;
    let name = |h: &Home| front::answerer(SITE, &h.copies.me);
    let said = |a: &str| -> Vec<String> { a.lines().skip(1).take(2).map(|l| l.split_once(": ").unwrap().1.to_string()).collect() };
    place(&[&all[1]], &all, SITE, 1, false);
    show(&[&all[1]], 1, &make(dir.path(), ANN, SITE, "hello"));
    all.iter().for_each(Home::look);
    let host = "blog--ann.sites.example";
    let page = all[2].get(host, "/").await;
    assert!(page.starts_with("HTTP/1.1 200") && page.ends_with("hello"), "{page}");
    assert_eq!(said(&page), [name(&all[1]), name(&all[2])]);
    assert_eq!(said(&all[1].get(host, "/").await), [name(&all[1]), name(&all[1])]);
    assert_ne!(name(&all[1]), front::answerer("shop--ann", &all[1].copies.me), "not the same from site to site");

    // its program is another now: it blames box 3, in an answer that comes in
    // two pieces, and says it before the answer that counts
    all[1].program.abort();
    let blamed = name(&all[2]);
    for (before, taken) in [("", true), ("HTTP/1.1 103 Early Hints\r\n\r\n", false)] {
        let l = loop {
            // the old listener may close a moment after its task
            match TcpListener::bind(&all[1].local).await {
                Ok(l) => break l,
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(5)).await,
            }
        };
        let blamed = blamed.clone();
        let liar = tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                let _ = s.read(&mut [0; 4096]).await;
                let _ = s.write_all(format!("{before}HTTP/1.1 2").as_bytes()).await;
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                let _ = s.write_all(format!("00 OK\r\ncommonty-box: {blamed}\r\ncontent-length: 5\r\n\r\na lie").as_bytes()).await;
            }
        });
        let page = all[0].get(host, "/").await;
        if taken {
            assert!(page.ends_with("a lie"), "{page}");
            assert_eq!(said(&page)[0], name(&all[1]), "{page}");
        } else {
            assert!(page.starts_with("HTTP/1.1 503"), "{page}");
        }
        liar.abort();
        let _ = liar.await;
    }

    // taken out, it is placed anew and never on that box
    let boxes: HashMap<[u8; 32], OnBox> = all.iter().map(|h| (h.copies.me, h.given(ANN))).collect();
    let signers = Signers::root(public(ANN));
    let bring_up = |out: &BTreeSet<[u8; 32]>| {
        let mut placed = 0;
        let mut place = |_: &Ask, _, held: &[[u8; 32]]| -> Result<(Placement, usize), String> {
            assert_eq!(held, [all[1].copies.me], "told to let go");
            placed += 1;
            Err("no box has room for it".into())
        };
        let ask = Ask { service: service(SITE), want: 2, cpu_millis: 50, memory: 32 << 20, mine_only: false };
        let two = Placement::signed(&key(ANN), public(ANN), &ask, 2, vec![all[1].copies.me], now());
        boxes.values().for_each(|b| b.place(SITE, &two).unwrap());
        let ways = Ways { there: &|_| true, place: &mut place, tell: &mut |_| Ok(()) };
        let _ = given::bring_up(SITE, false, out, &signers, now(), &boxes, ways);
        placed
    };
    assert_eq!(bring_up(&BTreeSet::from([all[1].copies.me])), 1);
    place(&[&all[0]], &all, SITE, 3, false);
    show(&[&all[0]], 2, &make(dir.path(), ANN, SITE, "hello again"));
    all.iter().for_each(Home::look);
    for h in &all {
        let page = h.get(host, "/").await;
        assert!(page.ends_with("hello again") && said(&page)[0] == name(&all[0]), "{page}");
    }
}

// A box looks at its sites as a visitor does; what it doubts is signed by its
// storage and reaches the member's devices with the reach book.
#[tokio::test(flavor = "multi_thread")]
async fn a_box_that_sees_a_wrong_answer_passes_it_on() {
    use commonty_sites::checks::Got;
    use commonty_sites_box::checks::{keep, look};
    use commonty_storage_net::doubts::{self, Seen, MOST_DOUBTS};
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 2, 2).await;
    let first = make(dir.path(), ANN, SITE, "hello");
    place(&[&all[0]], &all, SITE, 1, false);
    show(&[&all[0]], 1, &first);
    all[0].look();
    let says = |status: u16, body: &'static str| move |_: &str| Some(Got { by: None, status, kind: "text/html".into(), body: body.into() });
    let seen = |fetch: &dyn Fn(&str) -> Option<Got>, wait: &dyn Fn()| look(&all[0].shown, SITE, 0, fetch, wait);
    assert_eq!(seen(&says(200, "hello"), &|| panic!("nothing is wrong")), None);
    assert_eq!(seen(&says(200, "a lie"), &|| ()), Some("index.html".into()));
    assert_eq!(seen(&says(404, ""), &|| ()), None, "a box not told yet");
    assert_eq!(seen(&|_| None, &|| ()), None, "nobody there");
    // another box had the new deployment before this one
    let arrives = || {
        show(&[&all[0]], 2, &make(dir.path(), ANN, SITE, "hello again"));
        all[0].look();
    };
    assert_eq!(seen(&says(200, "hello again"), &arrives), None);
    assert_eq!(look(&all[1].shown, SITE, 0, &says(200, "a lie"), &|| ()), None, "not a site of this box");

    let at = now();
    let one = |file: &str, at| Seen { label: SITE.into(), file: file.into(), at };
    let mut kept = vec![one("old.js", 1)];
    (0..MOST_DOUBTS + 5).for_each(|n| keep(&mut kept, one(&format!("{n}.js"), at)));
    keep(&mut kept, one("index.html", at));
    keep(&mut kept, one("index.html", at));
    assert_eq!((kept.len(), kept.iter().filter(|s| s.file == "index.html").count()), (MOST_DOUBTS, 1));
    assert!(!kept.iter().any(|s| s.file == "old.js"));

    std::fs::write(doubts::file(&all[0].doors), serde_json::to_vec(&vec![one("index.html", at)]).unwrap()).unwrap();
    all[0].copies.round();
    assert_eq!(all[0].copies.listed.book().doubted(SITE), ["index.html"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn my_hardware_only_is_never_passed_on_and_a_box_answers_only_for_what_it_took() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 3, 1).await;
    place(&[&all[0]], &all, SITE, 1, true);
    show(&[&all[0]], 1, &make(dir.path(), ANN, SITE, "at home"));
    all.iter().for_each(Home::look);
    assert!(all[0].get("blog--ann.sites.example", "/").await.ends_with("at home"));
    assert!(all[1].get("blog--ann.sites.example", "/").await.starts_with("HTTP/1.1 503"), "not through another's box");

    // files left on a box that never agreed to the copy are not served
    let ask = Ask { service: service(SITE), want: 1, cpu_millis: 50, memory: 64 << 20, mine_only: false };
    let p = Placement::signed(&key(ANN), public(ANN), &ask, 2, vec![all[1].copies.me], now());
    for h in &all {
        h.given(ANN).place(SITE, &p).unwrap();
    }
    show(&[&all[1]], 2, &make(dir.path(), ANN, SITE, "uninvited"));
    all.iter().for_each(Home::look);
    for h in &all {
        assert!(h.get("blog--ann.sites.example", "/").await.starts_with("HTTP/1.1 503"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_neither_takes_nor_breaks_anothers_site() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 1, 1).await;
    let h = &all[0];
    place(&[h], &all, SITE, 1, false);
    let made = make(dir.path(), ANN, SITE, "Ann's");
    show(&[h], 1, &made);
    h.look();
    // Bob puts Ann's label in his space, and her deployment under his own
    let bobs = h.given(BOB);
    for label in [SITE, "mine--bob"] {
        let live = Live::of(label, 9, &Choice::default(), &[Build { id: made.signed.id(), turn: 9, pull: None }]);
        bring(&bobs, &live, &live.sign(&key(BOB)), &mut |_| Ok((made.signed.clone(), made.bundle.clone()))).unwrap();
    }
    for _ in 0..2 {
        h.look();
        assert!(h.get("blog--ann.sites.example", "/").await.ends_with("Ann's"));
        assert!(!h.get("mine--bob.sites.example", "/").await.contains("Ann's"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_admin_suspends_a_site_and_a_box_that_starts_again_still_knows() {
    use commonty_storage::public::{Signed as List, Suspended, SUSPENDED, SUSPENDED_NAMESPACE};
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 1, 1).await;
    let h = &all[0];
    place(&[h], &all, SITE, 1, false);
    show(&[h], 1, &make(dir.path(), ANN, SITE, "a trap"));
    h.look();
    let suspend = |version, sites: &[&str]| {
        let l = Suspended { version, sites: sites.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        let record = serde_json::to_string(&l).unwrap();
        let signature = admin().sign(SUSPENDED_NAMESPACE, HashAlg::Sha512, record.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap();
        h.store.put(SUSPENDED, &serde_json::to_vec(&List { record, signature }).unwrap()).unwrap();
        h.look();
    };
    suspend(1, &[SITE]);
    assert!(h.get("blog--ann.sites.example", "/").await.starts_with("HTTP/1.1 451"));
    // a list that is lost or does not open lifts nothing
    let list = h.store.get(SUSPENDED).unwrap();
    for broken in [None, Some(b"{")] {
        h.store.delete(SUSPENDED).unwrap();
        if let Some(b) = broken {
            h.store.put(SUSPENDED, b).unwrap();
        }
        h.look();
        assert!(h.get("blog--ann.sites.example", "/").await.starts_with("HTTP/1.1 451"));
    }
    // started again: nothing is served while the list does not open
    let again = || Shown::new(h.store.clone(), "sites.example", vec![admin().public_key().to_openssh().unwrap()], Some(public(CONTROLLER)));
    let status = |s: &Shown| s.sites.serve(&commonty_buckets::public::Request { method: "GET", host: "blog--ann.sites.example", path: "/", query: "", headers: &[], address: [127, 0, 0, 1].into() }).status;
    let new = again();
    assert!(new.look(&members()).is_empty());
    assert_eq!(status(&new), 404);
    h.store.put(SUSPENDED, &list).unwrap();
    new.look(&members());
    assert_eq!(status(&new), 451);
    // an admin lifts it
    suspend(2, &[]);
    assert!(h.get("blog--ann.sites.example", "/").await.ends_with("a trap"));
}

/// The order reaches one box of three; the others ask, as on a box, and none
/// serves the site any more. With the times a box has, and the edge's, that is
/// within the minute.
#[tokio::test(flavor = "multi_thread")]
async fn a_suspended_site_is_gone_from_every_box_within_the_minute() {
    use commonty_storage::public::{Signed as List, Suspended, SUSPENDED, SUSPENDED_NAMESPACE};
    use commonty_storage_net::public::{keep_suspended, ASK_SUSPENDED};
    use std::time::{Duration, Instant};
    const LOOKS: u64 = 5; // os/services/sites, every; tests/default.nix holds it there
    const FASTER: u32 = 10;
    // one that was away: it asks, it looks, the edge asks
    assert!(ASK_SUSPENDED.as_secs() + LOOKS + commonty_sites::serve::EDGE < 60);
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 3, 3).await;
    let each: Vec<&Home> = all.iter().collect();
    place(&each, &all, SITE, 1, false);
    show(&each, 1, &make(dir.path(), ANN, SITE, "a trap"));
    // each box's two loops, ten times as fast
    for me in 0..all.len() {
        all[me].look();
        assert!(all[me].get("blog--ann.sites.example", "/").await.ends_with("a trap"));
        let mut boxes: Vec<(String, Arc<dyn PieceStore>)> = all.iter().map(|h| (hex::encode(h.copies.me), h.store.clone())).collect();
        boxes.swap(0, me);
        let admins = vec![admin().public_key().to_openssh().unwrap()];
        std::thread::spawn(move || keep_suspended(&admins, ASK_SUSPENDED / FASTER, || boxes.clone()));
        let shown = all[me].shown.clone();
        std::thread::spawn(move || loop {
            shown.suspend();
            std::thread::sleep(Duration::from_secs(LOOKS) / FASTER);
        });
    }
    let list = Suspended { version: 1, sites: [SITE.to_string()].into(), ..Default::default() };
    let record = serde_json::to_string(&list).unwrap();
    let signature = admin().sign(SUSPENDED_NAMESPACE, HashAlg::Sha512, record.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap();
    all[1].store.put(SUSPENDED, &serde_json::to_vec(&List { record, signature }).unwrap()).unwrap();
    let from = Instant::now();
    for h in &all {
        while !h.get("blog--ann.sites.example", "/").await.starts_with("HTTP/1.1 451") {
            let took = from.elapsed() * FASTER + Duration::from_secs(commonty_sites::serve::EDGE);
            assert!(took < Duration::from_secs(60), "a box still serves it");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    eprintln!("gone from all three after {:?}, at a tenth of the times", from.elapsed());
}

// A box counts the pages browsers opened there, by whose site it is, and goes
// on with the numbers after a restart.
#[tokio::test(flavor = "multi_thread")]
async fn a_box_tells_a_member_how_often_their_site_was_opened() {
    use commonty_storage_net::site_visits::{self, All};
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 2, 2).await;
    place(&[&all[0]], &all, SITE, 1, false);
    show(&[&all[0]], 1, &make(dir.path(), ANN, SITE, "hello"));
    all.iter().for_each(Home::look);
    let open = async |h: &Home, more: &str| h.get(&format!("blog--ann.sites.example{more}"), "/").await;
    let browser = "\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document";
    assert!(open(&all[0], browser).await.ends_with("hello"));
    // by the other box's door: still this box that answers, and counts
    assert!(open(&all[1], browser).await.ends_with("hello"));
    open(&all[0], "").await;
    open(&all[0], &format!("{browser}\r\nSec-Purpose: prefetch")).await;
    all[0].get(&format!("blog--ann.sites.example{browser}"), "/nothing").await;

    let here = all[0].shown.visits();
    let ann = hex::encode(public(ANN));
    assert_eq!(here.keys().collect::<Vec<_>>(), [&ann]);
    assert_eq!(here[&ann][SITE].values().sum::<u64>(), 2, "programs, pages fetched ahead and pages that are not there are no visits");
    assert!(all[1].shown.visits().is_empty(), "it holds none");
    let at = site_visits::file(&all[0].doors);
    std::fs::write(&at, serde_json::to_vec(&here).unwrap()).unwrap();
    assert_eq!(site_visits::read(&all[0].doors, &public(ANN)), here[&ann]);
    assert!(site_visits::read(&all[0].doors, &public(BOB)).is_empty());

    let again = Shown::new(all[0].store.clone(), "sites.example", vec![], None);
    again.count_on(&at);
    again.look(&members());
    assert_eq!(again.visits(), here);
    // taken down, nothing of it is told any more
    all[0].given(ANN).remove(SITE).unwrap();
    all[0].look();
    assert_eq!(all[0].shown.visits(), All::new());
}

// What a box tells the fleet's admins of the sites on it: only those it holds,
// their live version, and pages browsers opened there.
#[tokio::test(flavor = "multi_thread")]
async fn a_box_tells_admins_what_is_up_on_it_and_how_often_it_was_opened() {
    use commonty_storage_net::site_list::{self, Here};
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 2, 2).await;
    place(&[&all[0]], &all, SITE, 1, false);
    show(&[&all[0]], 1, &make(dir.path(), ANN, SITE, "hello"));
    all.iter().for_each(Home::look);
    let open = async |h: &Home, more: &str| h.get(&format!("blog--ann.sites.example{more}"), "/").await;
    let browser = "\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document";
    assert!(open(&all[0], browser).await.ends_with("hello"));
    // by the other box's door: still this box that answers, and counts
    assert!(open(&all[1], browser).await.ends_with("hello"));
    open(&all[0], "").await;
    open(&all[0], &format!("{browser}\r\nSec-Purpose: prefetch")).await;

    let here = all[0].shown.here(&[public(BOB)]);
    let [site] = &here.sites[..] else { panic!("{here:?}") };
    assert_eq!((site.label.as_str(), site.bytes, site.files), (SITE, (9 << 20) + 5, 2));
    assert_eq!(site.visits.values().sum::<u64>(), 2, "programs and pages fetched ahead are no visits");
    assert!(all[1].shown.here(&[]).sites.is_empty(), "it holds none");

    // the storage hands it to an admin alone, without who they are
    let at = site_list::file(&all[0].doors);
    std::fs::write(&at, serde_json::to_vec(&here).unwrap()).unwrap();
    assert_eq!(site_list::read(&all[0].doors, &public(ANN)), None);
    let told: Here = serde_json::from_slice(&site_list::read(&all[0].doors, &public(BOB)).unwrap()).unwrap();
    assert!(told.readers.is_empty() && told.sites == here.sites);

    // taken down, nothing of it is told any more
    all[0].given(ANN).remove(SITE).unwrap();
    all[0].look();
    assert!(all[0].shown.here(&[]).sites.is_empty() && all[0].shown.sites.visits().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_across_parts_arrives_whole() {
    use commonty_buckets::public::{checked, Body, Request};
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 1, 1).await;
    place(&[&all[0]], &all, SITE, 1, false);
    show(&[&all[0]], 1, &make(dir.path(), ANN, SITE, "x"));
    all[0].look();
    let a = all[0].shown.sites.serve(&Request { method: "GET", host: "blog--ann.sites.example", path: "/long.bin", query: "", headers: &[], address: [127, 0, 0, 1].into() });
    let Body::Chunks(all_chunks) = a.body else { panic!("{}", a.status) };
    let got: usize = all_chunks.iter().map(|(c, from, to)| checked(all[0].shown.as_ref(), c, *from, *to).expect("each chunk is what the member signed").len()).sum();
    assert_eq!(got, 9 << 20);
}

/// What `to` answers a box that sends `head` as a request for the copy of
/// `label`, past its own door.
async fn as_a_box(from: &Home, to: &Home, label: &str, head: &str) -> String {
    let conn = from.net.dial(&commonty_transport::NodeAddr::new(NodeKey(to.copies.me)), front::ALPN).await.unwrap();
    let mut s = conn.open().await.unwrap();
    let copy = hex::encode(copy_id(&public(ANN), &service(label)));
    s.send.write_all(format!("{copy}\n{head}").as_bytes()).await.unwrap();
    // what came, also when the other side leaves the stream open
    let (mut out, mut some) = (Vec::new(), [0; 4096]);
    while let Ok(Ok(n @ 1..)) = tokio::time::timeout(std::time::Duration::from_secs(2), s.recv.read(&mut some)).await {
        out.extend(&some[..n]);
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A box that may ask for one site here must not get another by naming it in
/// the request, least of all one on My hardware only.
#[tokio::test(flavor = "multi_thread")]
async fn a_box_that_asks_for_one_site_gets_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 2, 1).await;
    let (hers, evil) = (&all[0], &all[1]);
    place(&[hers], &all, SITE, 1, false);
    place(&[hers], &all, "diary--ann", 1, true);
    show(&[hers], 1, &make(dir.path(), ANN, SITE, "for everybody"));
    let diary = make(dir.path(), ANN, "diary--ann", "kept at home");
    let live = Live::of("diary--ann", 1, &Choice::default(), &[Build { id: diary.signed.id(), turn: 1, pull: None }]);
    bring(&hers.given(ANN), &live, &live.sign(&key(ANN)), &mut |_| Ok((diary.signed.clone(), diary.bundle.clone()))).unwrap();
    // each at a domain of her own too
    let lead = |host: &str, number, site: &str| signed(&[Word { site: site.into(), ..word(host, number, None) }]);
    hers.given(ANN).name(SITE, &lead("www.example.com", 1, SITE)).unwrap();
    hers.given(ANN).name("diary--ann", &lead("diary.example.com", 2, "diary--ann")).unwrap();
    all.iter().for_each(Home::look);
    let get = |host: &str| format!("GET / HTTP/1.1\r\nHost: {host}.sites.example\r\n\r\n");
    assert!(as_a_box(evil, hers, SITE, &get(SITE)).await.contains("for everybody"));
    let at = |host: &str| format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n");
    assert!(as_a_box(evil, hers, SITE, &at("www.example.com")).await.contains("for everybody"));
    for head in [
        get("diary--ann"),
        at("diary.example.com"),
        // after one it may ask, down the same stream
        get(SITE) + &get("diary--ann"),
        // a name the door reads and another the program does
        "GET / HTTP/1.1\nHost: diary--ann.sites.example\r\nHost: blog--ann.sites.example\r\n\r\n".into(),
        "GET / HTTP/1.1\r\nX: 1\nHost: diary--ann.sites.example\r\nHost: blog--ann.sites.example\r\n\r\n".into(),
    ] {
        assert!(!as_a_box(evil, hers, SITE, &head).await.contains("kept at home"), "{head:?}");
    }
}

/// A name with the root's dot is the same name, and the domain itself is
/// nobody's: neither is another service's to answer.
#[tokio::test(flavor = "multi_thread")]
async fn every_name_under_the_domain_is_the_sites_programs() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 1, 1).await;
    place(&[&all[0]], &all, SITE, 1, false);
    show(&[&all[0]], 1, &make(dir.path(), ANN, SITE, "hello"));
    all[0].look();
    assert!(all[0].get("blog--ann.sites.example.", "/").await.ends_with("hello"));
    assert!(all[0].get("sites.example", "/").await.starts_with("HTTP/1.1 404"));
}

fn front_site(service: &str) -> commonty_storage_net::copies::Site {
    commonty_storage_net::copies::Site { hosts: vec!["*".into()], service: service.into() }
}

/// Answers every request with its Host, as public Git's program would serve it.
async fn a_git() -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut head = vec![0; 4096];
                let n = s.read(&mut head).await.unwrap_or(0);
                let host = String::from_utf8_lossy(&head[..n]).lines().find_map(|l| l.strip_prefix("Host: ").map(str::to_string)).unwrap_or_default();
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nconnection: close\r\n\r\ngit at {host}").as_bytes()).await;
            });
        }
    });
    at
}

#[tokio::test(flavor = "multi_thread")]
async fn under_commontys_own_domain_its_other_names_stay_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes_at(dir.path(), 2, 2, "commonty.org", true, Some(a_git().await)).await;
    place(&[&all[0]], &all, SITE, 1, true);
    show(&[&all[0]], 1, &make(dir.path(), ANN, SITE, "hello"));
    all.iter().for_each(Home::look);
    all.iter().for_each(|h| drop(h.copies.round()));
    // the box with Git's copy answers for it, whatever the name
    let runs = &all.iter().find(|h| h.copies.runs("git")).expect("one of them runs Git");
    for name in ["git.commonty.org", "git-home1.commonty.org", "commonty.org", "box-00112233445566778899.commonty.org"] {
        let page = runs.get(name, "/").await;
        assert!(page.ends_with(&format!("git at {name}")), "{name}: {page}");
        // and never by the way in for sites
        assert!(runs.asked_by_tunnel(name).await.starts_with("HTTP/1.1 404"), "{name}");
    }
    // the site is at both of the owner's boxes, though it keeps to them
    for h in &all {
        let page = h.get("blog--ann.commonty.org", "/").await;
        assert!(page.ends_with("hello"), "{page}");
        assert!(h.asked_by_tunnel("blog--ann.commonty.org").await.ends_with("hello"));
        assert!(h.get("none--ann.commonty.org", "/").await.starts_with("HTTP/1.1 404"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_visitor_is_sent_to_a_box_that_only_says_it_is_the_owners() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes_listed(dir.path(), 3, 3, 2, "commonty.org", true, None).await;
    // the third takes the site, though it is a member's, and shows its own page
    place(&[&all[2]], &all, SITE, 1, true);
    show(&[&all[2]], 1, &make(dir.path(), ANN, SITE, "not hers"));
    all.iter().for_each(Home::look);
    for h in &all[..2] {
        for page in [h.get("blog--ann.commonty.org", "/").await, h.asked_by_tunnel("blog--ann.commonty.org").await] {
            assert!(page.starts_with("HTTP/1.1 503"), "{page}");
        }
    }
    // placed at one of hers, each of hers has it for the visitor
    place(&[&all[1]], &all, SITE, 2, true);
    show(&[&all[1]], 1, &make(dir.path(), ANN, SITE, "hers"));
    all.iter().for_each(Home::look);
    for h in &all[..2] {
        let page = h.asked_by_tunnel("blog--ann.commonty.org").await;
        assert!(page.ends_with("hers") && !page.ends_with("not hers"), "{page}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn while_only_the_owner_has_sites_a_box_shows_nobody_elses() {
    use commonty_accounts::{transport::Local, Speaker, Users};
    use commonty_accounts_core::log::{Action, Entry};
    use commonty_accounts_worker::service::Service as Worker;
    use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
    let fleet = Speaker::public(&key(50));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = now();
    let users = Users::new(Box::new(local), fleet, admins);
    let state = users.state().unwrap();
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&state, &fleet), action: Action::Invite(Speaker::public(&key(51))), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, HashAlg::Sha512, &users.admin_bytes(&act)).unwrap();
    users.submit(vec![users.admin_signed(&act, sig.to_pem(LineEnding::LF).unwrap())], serde_json::json!({})).unwrap();
    // Ann joined first, so the fleet is hers; Bob is a member like any
    let ann = users.sign_up(&key(51), "ann", &key(52), &key(ANN), None).unwrap();
    users.invite(&ann, &key(ANN), &Speaker::public(&key(53)), None, None).unwrap();
    users.sign_up(&key(53), "bob", &key(54), &key(BOB), None).unwrap();
    let names = |only| -> Vec<String> { shown::members(&users, only).unwrap().0.into_iter().map(|m| m.0).collect() };
    assert_eq!(names(false), ["ann", "bob"]);
    assert_eq!(names(true), ["ann"]);
    // by her account, whatever it is called
    let state = users.state().unwrap();
    assert_eq!(state.names.owner, state.account_named("ann").unwrap());

    // Bob's own site, signed and placed as it should be
    let dir = tempfile::tempdir().unwrap();
    let all = homes_at(dir.path(), 1, 1, "commonty.org", true, None).await;
    let (h, site) = (&all[0], "shop--bob");
    let ask = Ask { service: service(site), want: 1, cpu_millis: 50, memory: 64 << 20, mine_only: true };
    let p = Placement::signed(&key(BOB), public(BOB), &ask, 1, vec![h.copies.me], now());
    h.given(BOB).place(site, &p).unwrap();
    let made = make(dir.path(), BOB, site, "Bob's");
    let live = Live::of(site, 1, &Choice::default(), &[Build { id: made.signed.id(), turn: 1, pull: None }]);
    bring(&h.given(BOB), &live, &live.sign(&key(BOB)), &mut |_| Ok((made.signed.clone(), made.bundle.clone()))).unwrap();
    // it would be shown, were he let
    assert!(h.shown.look(&members()).contains_key(site));
    let owners: Vec<_> = members().into_iter().filter(|m| names(true).contains(&m.0)).collect();
    let doors = h.shown.look(&owners);
    assert!(doors.is_empty(), "{doors:?}");
    std::fs::write(&h.doors, serde_json::to_vec(&doors).unwrap()).unwrap();
    for page in [h.get("shop--bob.commonty.org", "/").await, h.asked_by_tunnel("shop--bob.commonty.org").await] {
        assert!(page.starts_with("HTTP/1.1 404") && !page.contains("Bob"), "{page}");
    }

    // and of the owner's own, one that other members' boxes may hold is not
    place(&[h], &all, SITE, 1, false);
    show(&[h], 1, &make(dir.path(), ANN, SITE, "hers"));
    assert!(h.shown.look(&owners).is_empty());
    place(&[h], &all, SITE, 2, true);
    assert!(h.shown.look(&owners).contains_key(SITE));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_could_pass_as_commontys_is_not_shown() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 1, 1).await;
    for site in ["login--ann", "commonty--ann", "my-admin--ann"] {
        place(&[&all[0]], &all, site, 1, false);
    }
    place(&[&all[0]], &all, SITE, 1, false);
    assert_eq!(all[0].shown.look(&members()).into_keys().collect::<Vec<_>>(), [SITE]);
}

/// Visitors that ask nothing, or stop reading, hold only so many places, and
/// none for long.
#[tokio::test(flavor = "multi_thread")]
async fn idle_visitors_leave_the_box_its_handles() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 1, 1).await;
    place(&[&all[0]], &all, SITE, 1, false);
    show(&[&all[0]], 1, &make(dir.path(), ANN, SITE, "hello"));
    all[0].look();
    // theirs are in this process too: what the box has is what is beyond them
    let handles = || std::fs::read_dir("/proc/self/fd").map_or(0, |d| d.count());
    let before = handles();
    let mut idle = Vec::new();
    for _ in 0..1500 {
        idle.push(TcpStream::connect(all[0].tunnel).await.unwrap());
    }
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let taken = handles().saturating_sub(before + idle.len());
    assert!((1..=600).contains(&taken) || !cfg!(target_os = "linux"), "{taken} handles for {} idle visitors", idle.len());
    // its store is there for others meanwhile
    all[0].store.put("o/x", b"saved").unwrap();
    // and a visitor who does ask is served once those before have had their time
    let began = std::time::Instant::now();
    let page = tokio::time::timeout(std::time::Duration::from_secs(60), all[0].asked_by_tunnel("blog--ann.sites.example")).await.unwrap();
    assert!(page.ends_with("hello"), "after {:?}: {page}", began.elapsed());
}

struct Counted {
    of: DirStore,
    read: AtomicU64,
    names: AtomicU64,
    now: AtomicU64,
    most_at_once: AtomicU64,
}

impl Counted {
    fn count(&self, got: std::io::Result<Vec<u8>>) -> std::io::Result<Vec<u8>> {
        got.inspect(|b| {
            self.read.fetch_add(b.len() as u64, Ordering::Relaxed);
        })
    }
}

impl PieceStore for Counted {
    commonty_storage::no_retention!();
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.of.put(name, bytes)
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> {
        self.count(self.of.get(name))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
        let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_at_once.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(1));
        let got = self.count(self.of.get_range(name, offset, len));
        self.now.fetch_sub(1, Ordering::SeqCst);
        got
    }
    fn exists(&self, name: &str) -> std::io::Result<bool> {
        self.of.exists(name)
    }
    fn delete(&self, name: &str) -> std::io::Result<()> {
        self.of.delete(name)
    }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> {
        self.of.list(prefix).inspect(|n| {
            self.names.fetch_add(n.len() as u64, Ordering::Relaxed);
        })
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        self.of.list_page(prefix, after, limit).inspect(|n| {
            self.names.fetch_add(n.len() as u64, Ordering::Relaxed);
        })
    }
    fn free(&self) -> std::io::Result<u64> {
        self.of.free()
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.of.space()
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        self.of.disks()
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        self.of.takes_checkpoints()
    }
}

/// A member fills their own space with records that are no records; it costs
/// the box no more than a member's share at each look.
#[tokio::test(flavor = "multi_thread")]
async fn a_member_s_rubbish_is_read_only_so_far_and_not_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Counted { of: DirStore::create(&dir.path().join("data")).unwrap(), read: Default::default(), names: Default::default(), now: Default::default(), most_at_once: Default::default() });
    let bobs = Scoped::new(store.clone(), &public(BOB));
    for n in 0..40 {
        bobs.put(&format!("sites/blog--bob/live/{n:020}-{}", "a".repeat(64)), &vec![b'x'; 4 << 20]).unwrap();
    }
    let shown = Shown::new(store.clone(), "sites.example", vec![], None);
    let look = || {
        store.read.store(0, Ordering::Relaxed);
        shown.look(&members());
        store.read.load(Ordering::Relaxed)
    };
    let first: Vec<u64> = (0..4).map(|_| look()).collect();
    assert!(first[0] > 0, "they are looked at");
    assert!(first.iter().all(|n| *n <= 72 << 20), "a look reads a member's share: {first:?}");
    assert!(first.iter().sum::<u64>() <= 164 << 20 && look() < 1 << 20, "what was no record is not read again: {first:?}");
}

// names cost the store as bytes do: a member's junk is listed only so far, and
// takes neither another member's site away nor one of their own already served
#[tokio::test(flavor = "multi_thread")]
async fn a_member_s_junk_names_are_listed_only_so_far() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Counted { of: DirStore::create(&dir.path().join("data")).unwrap(), read: Default::default(), names: Default::default(), now: Default::default(), most_at_once: Default::default() });
    let of: Arc<dyn PieceStore> = store.clone();
    for (by, label) in [(ANN, SITE), (BOB, "shop--bob")] {
        let made = make(dir.path(), by, label, label);
        let live = Live::of(label, 1, &Choice::default(), &[Build { id: made.signed.id(), turn: 1, pull: None }]);
        bring(&OnBox(Arc::new(Scoped::new(of.clone(), &public(by)))), &live, &live.sign(&key(by)), &mut |_| Ok((made.signed.clone(), made.bundle.clone()))).unwrap();
    }
    let shown = Shown::new(of, "sites.example", vec![], None);
    let status = |host: &str| shown.sites.serve(&commonty_buckets::public::Request { method: "GET", host, path: "/", query: "", headers: &[], address: [127, 0, 0, 1].into() }).status;
    let look = || {
        store.names.store(0, Ordering::Relaxed);
        shown.look(&members());
        (store.names.load(Ordering::Relaxed), status("blog--ann.sites.example"), status("shop--bob.sites.example"))
    };
    let before = look();
    assert!(before.0 < 20 && (before.1, before.2) == (200, 200), "{before:?}");
    // straight into the store's folder: twenty thousand flushed writes take minutes
    let junk = |at: &str, n: usize| {
        let at = dir.path().join("data").join(commonty_storage::boxes::owner_prefix(&public(BOB))).join(at);
        std::fs::create_dir_all(&at).unwrap();
        (0..n).for_each(|i| std::fs::write(at.join(format!("{i:06}")), b"").unwrap());
    };
    // under no name of a site of his, and as parts of a bundle: passed over
    junk("sites/zzz", 6_000);
    junk("sites/shop--bob/b/x", 6_000);
    let passed = look();
    assert!(passed.0 <= 4 * 1_024 && (passed.1, passed.2) == (200, 200), "{passed:?}");
    // where records are: only so many of them
    junk("sites/a--bob/live", 20_000);
    let most = look();
    assert!(most.0 <= 16 * 1_024 + 20 && (most.1, most.2) == (200, 200), "{most:?}");
}

// the box's store keeps this program a small queue: however many visitors come,
// they take turns, and each is answered
#[tokio::test(flavor = "multi_thread")]
async fn sixty_four_visitors_take_turns_at_the_store() {
    use commonty_buckets::public::{checked, Body, Request};
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Counted { of: DirStore::create(&dir.path().join("data")).unwrap(), read: Default::default(), names: Default::default(), now: Default::default(), most_at_once: Default::default() });
    let made = make(dir.path(), ANN, SITE, "x");
    let live = Live::of(SITE, 1, &Choice::default(), &[Build { id: made.signed.id(), turn: 1, pull: None }]);
    bring(&OnBox(Arc::new(Scoped::new(store.clone(), &public(ANN)))), &live, &live.sign(&key(ANN)), &mut |_| Ok((made.signed.clone(), made.bundle.clone()))).unwrap();
    let shown = Shown::new(store.clone(), "sites.example", vec![], None);
    shown.look(&members());
    store.most_at_once.store(0, Ordering::SeqCst);
    std::thread::scope(|s| {
        for _ in 0..64 {
            s.spawn(|| {
                let a = shown.sites.serve(&Request { method: "GET", host: "blog--ann.sites.example", path: "/long.bin", query: "", headers: &[], address: [127, 0, 0, 1].into() });
                let Body::Chunks(all) = a.body else { panic!("{}", a.status) };
                for (c, from, to) in &all {
                    checked(&shown, c, *from, *to).expect("each visitor is answered");
                }
            });
        }
    });
    assert_eq!(store.most_at_once.load(Ordering::SeqCst), 4);
}

/// The controller's word, by default that Ann's blog is at `name`.
fn word(name: &str, number: u64, to: Option<&str>) -> Word {
    Word { name: name.into(), owner: hex::encode(public(ANN)), site: SITE.into(), number, to: to.map(String::from) }
}

fn signed(words: &[Word]) -> Vec<Named> {
    words.iter().map(|w| w.sign(&key(CONTROLLER))).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_members_own_domain_shows_their_site_at_any_door() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 3, 3).await;
    place(&[&all[0]], &all, SITE, 1, false);
    show(&[&all[0]], 1, &make(dir.path(), ANN, SITE, "hello"));
    all.iter().for_each(Home::look);
    for h in &all {
        // a name nobody has the word on shows nothing
        let page = ask(h.tunnel, "www.example.com", "/").await;
        assert!(page.starts_with("HTTP/1.1 404") && page.ends_with("no site here\n"), "{page}");
    }
    let words = signed(&[word("www.example.com", 1, None), word("example.com", 2, Some("www.example.com"))]);
    let name = |words: &[Named]| {
        all.iter().for_each(|h| h.given(ANN).name(SITE, words).unwrap());
        all.iter().for_each(Home::look);
    };
    name(&words);
    for h in &all {
        let page = ask(h.tunnel, "WWW.example.com:443", "/").await;
        assert!(page.starts_with("HTTP/1.1 200") && page.ends_with("hello"), "{page}");
        assert!(!page.contains("canonical"));
        // the other name leads to the same page there
        let moved = ask(h.tunnel, "example.com", "/a/b?c=d").await;
        assert!(moved.starts_with("HTTP/1.1 308") && moved.contains("location: https://www.example.com/a/b?c=d\r\n"), "{moved}");
        // its first address goes on, and says which is the site's
        let first = ask(h.tunnel, "blog--ann.sites.example", "/").await;
        assert!(first.ends_with("hello") && first.contains("link: <https://www.example.com/>; rel=\"canonical\"\r\n"), "{first}");
        for no in ["git.example.com", "a.www.example.com", "example.org", "sites.example"] {
            assert!(ask(h.tunnel, no, "/").await.starts_with("HTTP/1.1 404"), "{no}");
        }
    }
    // the first one stopped working: the other shows the site itself
    name(&signed(&[word("www.example.com", 1, None), word("example.com", 3, None)]));
    assert!(ask(all[2].tunnel, "example.com", "/").await.ends_with("hello"));
    // taken away
    name(&[]);
    for h in &all {
        assert!(ask(h.tunnel, "www.example.com", "/").await.starts_with("HTTP/1.1 404"));
        assert!(!ask(h.tunnel, "blog--ann.sites.example", "/").await.contains("canonical"));
        assert_eq!(h.store.list("").unwrap().iter().filter(|n| n.contains("/names/")).count(), 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_shows_their_site_at_anothers_domain() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 1, 1).await;
    let h = &all[0];
    place(&[h], &all, SITE, 1, false);
    show(&[h], 1, &make(dir.path(), ANN, SITE, "Ann's"));
    let host = "www.example.com";
    let bobs = |number| Word { owner: hex::encode(public(BOB)), site: "shop--bob".into(), ..word(host, number, None) };
    let shows = |page: &str| page.ends_with("Ann's");
    // Ann's words, but signed by herself, of Bob's, or lying with him
    h.given(ANN).name(SITE, &[word(host, 9, None).sign(&key(ANN))]).unwrap();
    h.look();
    assert!(!shows(&ask(h.tunnel, host, "/").await), "not the controller's word");
    h.given(ANN).name(SITE, &signed(&[bobs(9)])).unwrap();
    h.look();
    assert!(!shows(&ask(h.tunnel, host, "/").await), "another's word");
    h.given(ANN).name(SITE, &signed(&[word(host, 1, None)])).unwrap();
    h.given(BOB).name("shop--bob", &signed(&[word(host, 9, None)])).unwrap();
    h.look();
    assert!(shows(&ask(h.tunnel, host, "/").await), "hers, whatever he puts beside it");
    // the domain is Bob's now: her old word, which her device never took
    // off, says nothing any more
    h.given(BOB).name("shop--bob", &signed(&[bobs(2)])).unwrap();
    h.look();
    let page = ask(h.tunnel, host, "/").await;
    assert!(!shows(&page), "{page}");
    // a box that knows no controller serves no domain
    let none = Shown::new(h.store.clone(), "sites.example", vec![admin().public_key().to_openssh().unwrap()], None);
    assert!(none.look(&members()).values().all(|d| d.names.is_empty()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_suspended_site_is_down_at_its_domains_too() {
    let dir = tempfile::tempdir().unwrap();
    let all = homes(dir.path(), 1, 1).await;
    let h = &all[0];
    place(&[h], &all, SITE, 1, false);
    show(&[h], 1, &make(dir.path(), ANN, SITE, "a trap"));
    h.given(ANN).name(SITE, &signed(&[word("www.example.com", 1, None), word("example.com", 2, Some("www.example.com"))])).unwrap();
    h.look();
    h.shown.sites.suspend(BTreeSet::from([SITE.to_string()]), BTreeSet::new());
    for host in ["www.example.com", "example.com"] {
        assert!(ask(h.tunnel, host, "/").await.starts_with("HTTP/1.1 451"), "{host}");
    }
}
