//! Sites on boxes as a visitor meets them: put there by a member's device,
//! asked for at any box's front door, over the in-memory transport.

use commonty_sites::bundle::Writer;
use commonty_sites::host::bring;
use commonty_sites::pack::Pack;
use commonty_sites::record::{Build, Choice, Deployment, Live, Record, Signed};
use commonty_sites::rules::Rules;
use commonty_sites::serve::router;
use commonty_sites::way::TUNNEL;
use commonty_sites_box::given::OnBox;
use commonty_sites_box::service;
use commonty_sites_box::shown::Shown;
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::keys::Signers;
use commonty_storage_net::copies::{Answer, Ask, Copies, CopiesConfig, MemberSites, Placement};
use commonty_storage_net::front;
use commonty_storage_net::listed::Listed;
use commonty_storage_net::wire::now;
use commonty_transport::mem::Hub;
use commonty_transport::{Kind, NodeKey, Peer, Roster, Transport};
use ed25519_dalek::SigningKey;
use ssh_key::{private::Ed25519Keypair, HashAlg, LineEnding, PrivateKey};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const ANN: u8 = 30;
const BOB: u8 = 31;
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
    front: SocketAddr,
    program: tokio::task::JoinHandle<()>,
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
        let mut s = TcpStream::connect(self.front).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: keep-alive\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }
}

/// `n` boxes; Ann's are the first `hers`.
async fn homes(dir: &Path, n: u8, hers: u8) -> Vec<Home> {
    let (net, roster) = (Hub::new(), Roster::new());
    for b in 1..=n {
        roster.set(NodeKey(public(b)), Peer { kind: Kind::Box, name: format!("b{b}"), owner: String::new() });
    }
    let mut out = Vec::new();
    for b in 1..=n {
        let at = dir.join(format!("box{b}"));
        std::fs::create_dir_all(&at).unwrap();
        let store: Arc<dyn PieceStore> = Arc::new(DirStore::create(&at.join("data")).unwrap());
        let shown = Arc::new(Shown::new(store.clone(), "sites.example", vec![admin().public_key().to_openssh().unwrap()]));
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = l.local_addr().unwrap().to_string();
        let app = router(shown.sites.clone(), shown.clone()).into_make_service_with_connect_info::<SocketAddr>();
        let program = tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let doors = at.join("doors.json");
        let member_sites = Some(MemberSites { domain: "sites.example".into(), local, doors: doors.clone() });
        let cfg = CopiesConfig { room: Some((4000, 8 << 30)), member_sites, ..CopiesConfig::default() };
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
        tokio::spawn(front::listen(l, copies.clone(), Some(t)));
        out.push(Home { store, shown, copies, doors, front, program });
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
    let d = Deployment { site: label.into(), commit: String::new(), branch: String::new(), pull: None, built: 1, rules: Rules::default(), files: pack.files, gzip: pack.gzip };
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
    let again = || Shown::new(h.store.clone(), "sites.example", vec![admin().public_key().to_openssh().unwrap()]);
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
