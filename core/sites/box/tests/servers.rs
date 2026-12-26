//! A site with a server as a visitor meets it: files from the box, the rest
//! from the server, which is taken for a stranger's program.

use commonty_buckets::public::{Chunk, Chunks};
use commonty_sites::pack::Pack;
use commonty_sites::pass::Passed;
use commonty_sites::record::{Build, Choice, Deployment, Live, Record, Server, Start};
use commonty_sites::rules::Rules;
use commonty_sites::serve::{Sites, Taken};
use commonty_sites::way::TUNNEL;
use commonty_sites_box::forward::{with_servers, Connecting, Servers, Stream, AT_ONCE};
use ed25519_dalek::SigningKey;
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const DOMAIN: &str = "sites.example";

struct Page;
impl Chunks for Page {
    fn chunk(&self, _: &Chunk) -> Option<Vec<u8>> {
        Some(b"a file".to_vec())
    }
}

/// Deployments' servers, by id.
#[derive(Default)]
struct Running(Mutex<HashMap<String, SocketAddr>>);
impl Servers for Running {
    fn connect(&self, to: &Passed) -> Connecting {
        let at = self.0.lock().unwrap().get(&to.deployment).copied();
        Box::pin(async move {
            let at = at.ok_or(io::ErrorKind::NotFound)?;
            Ok(Box::new(TcpStream::connect(at).await?) as Box<dyn Stream>)
        })
    }
}

fn key() -> SigningKey {
    SigningKey::from_bytes(&[1; 32])
}

/// `label` with production and one preview, each with a server; their ids.
fn site(sites: &Sites, label: &str) -> [String; 2] {
    let one = |n: u8| {
        let mut p = Pack::new(TUNNEL);
        p.add("index.html", &mut &b"a file"[..], 1, &mut |_| Ok("k".into())).unwrap();
        p.add_server(&mut &[n][..], 1, &mut |_| Ok("k".into())).unwrap();
        let start = Start { folder: String::new(), command: "npm start".into() };
        let server = p.server.map(|archive| Server { archive, start });
        let d = Deployment { site: label.into(), commit: String::new(), branch: String::new(), pull: None, built: 1, rules: Rules::default(), files: p.files, gzip: p.gzip, server };
        d.sign(&key())
    };
    let all = [one(1), one(2)];
    let build = |n: usize, pull| Build { id: all[n].id(), turn: n as u64 + 1, pull };
    let live = Live::of(label, 1, &Choice::default(), &[build(0, None), build(1, Some(7))]);
    sites.add(label, [9; 32], vec![key().verifying_key().to_bytes()]);
    assert_eq!(sites.switch(label, &live.sign(&key()), &mut |id| all.iter().find(|d| d.id() == id).cloned()), Taken::Yes);
    all.map(|d| d.id())
}

struct World {
    front: SocketAddr,
    running: Arc<Running>,
    ids: [String; 2],
}

async fn world() -> World {
    let sites = Sites::new(DOMAIN);
    let ids = site(&sites, "shop--ann");
    site(&sites, "blog--ann");
    let running = Arc::new(Running::default());
    let app = with_servers(Arc::new(sites), Arc::new(Page), running.clone(), Duration::from_millis(700));
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let front = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app.into_make_service_with_connect_info::<SocketAddr>()).await });
    World { front, running, ids }
}

/// A server that answers every connection with `says`, once it has read as
/// much as `until`, and gives back what it was asked.
async fn server(says: &'static str, until: &'static str) -> (SocketAddr, tokio::sync::mpsc::UnboundedReceiver<String>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    let (tell, told) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let tell = tell.clone();
            tokio::spawn(async move {
                let (mut got, mut b) = (String::new(), [0; 4096]);
                while !got.contains(until) {
                    match s.read(&mut b).await {
                        Ok(n) if n > 0 => got += &String::from_utf8_lossy(&b[..n]),
                        _ => break,
                    }
                }
                let _ = tell.send(got);
                let _ = s.write_all(says.as_bytes()).await;
                // an answer without an end stays open till the box hangs up
                if says.contains("chunked") {
                    let _ = s.read(&mut b).await;
                }
            });
        }
    });
    (at, told)
}

impl World {
    fn runs(&self, n: usize, at: SocketAddr) {
        self.running.0.lock().unwrap().insert(self.ids[n].clone(), at);
    }

    async fn send(&self, host: &str, asked: &str) -> TcpStream {
        let (first, rest) = asked.split_once("\r\n").unwrap_or((asked, "\r\n"));
        let mut s = TcpStream::connect(self.front).await.unwrap();
        s.write_all(format!("{first} HTTP/1.1\r\nhost: {host}.{DOMAIN}\r\nconnection: close\r\n{rest}").as_bytes()).await.unwrap();
        s
    }

    async fn ask(&self, host: &str, asked: &str) -> String {
        let mut out = String::new();
        let mut s = self.send(host, asked).await;
        tokio::time::timeout(Duration::from_secs(10), s.read_to_string(&mut out)).await.expect("an answer").unwrap();
        out
    }
}

const OK: &str = "HTTP/1.1 200 OK\r\ncontent-length: 4\r\n\r\nmade";

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_the_boxs_and_the_rest_the_servers_who_is_told_who_asks_by_the_box() {
    let w = world().await;
    let (at, mut told) = server(OK, "name=ann").await;
    w.runs(0, at);
    assert!(w.ask("shop--ann", "GET /").await.ends_with("a file"));
    assert!(told.try_recv().is_err(), "the server is not asked for a file");
    let asked = "POST /cart?a=%2F1\r\ncontent-length: 8\r\ncookie: s=1\r\nx-forwarded-for: 10.0.0.1\r\nX-Forwarded-Host: evil.example\r\nforwarded: for=10.0.0.1\r\ncf-connecting-ip: 203.0.113.9\r\nx-secret: hop\r\nconnection: x-secret\r\n\r\nname=ann";
    assert!(w.ask("shop--ann", asked).await.ends_with("made"));
    let got = told.recv().await.unwrap().to_lowercase();
    assert!(got.starts_with("post /cart?a=%2f1 http/1.1\r\n") && got.contains("cookie: s=1\r\n"), "{got}");
    // the tunnel's word, which reaches the box on this machine
    for one in ["x-forwarded-for: 203.0.113.9\r\n", "x-forwarded-host: shop--ann.sites.example\r\n", "x-forwarded-proto: https\r\n"] {
        assert_eq!(got.matches(one.split(' ').next().unwrap()).count(), 1, "{got}");
        assert!(got.contains(one), "{one} in {got}");
    }
    for not in ["10.0.0.1", "evil.example", "cf-connecting-ip", "x-secret"] {
        assert!(!got.contains(not), "{not} in {got}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_cannot_reach_the_sites_beside_it_or_stay_at_the_edge() {
    let w = world().await;
    let says = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nset-cookie: s=1; Path=/; DOMAIN = .sites.example; HttpOnly\r\nset-cookie: t=2; domain=sites.example\r\nclear-site-data: \"cookies\"\r\ncache-control: public, max-age=9999\r\ncloudflare-cdn-cache-control: max-age=9999\r\nalt-svc: h3=\"evil.example:443\"\r\norigin-agent-cluster: ?0\r\n\r\nok";
    w.runs(0, server(says, "\r\n\r\n").await.0);
    let got = w.ask("shop--ann", "GET /login").await.to_lowercase();
    assert!(got.contains("set-cookie: s=1; path=/; httponly\r\n") && got.contains("set-cookie: t=2\r\n"), "{got}");
    assert!(got.contains("cloudflare-cdn-cache-control: no-store\r\n") && got.contains("origin-agent-cluster: ?1\r\n"), "{got}");
    for not in ["origin-agent-cluster: ?0", "sites.example", "clear-site-data", "alt-svc", "cloudflare-cdn-cache-control: max-age"] {
        assert!(!got.contains(not), "{not} in {got}");
    }
    // without a cookie, and said to be for everyone: as short as a file
    w.runs(0, server("HTTP/1.1 200 OK\r\ncontent-length: 2\r\ncache-control: public, max-age=9999\r\n\r\nok", "\r\n\r\n").await.0);
    assert!(w.ask("shop--ann", "GET /all").await.contains("cloudflare-cdn-cache-control: public, max-age=20\r\n"));
    w.runs(0, server(OK, "\r\n\r\n").await.0);
    assert!(w.ask("shop--ann", "GET /mine").await.contains("cloudflare-cdn-cache-control: no-store\r\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_preview_has_its_own_server_and_another_site_none_of_them() {
    let w = world().await;
    let (live, mut asked) = server(OK, "\r\n\r\n").await;
    w.runs(0, live);
    assert!(w.ask("pr-7--shop--ann", "GET /x").await.starts_with("HTTP/1.1 503"), "not the live one");
    assert!(w.ask("blog--ann", "GET /x").await.starts_with("HTTP/1.1 503"));
    assert!(asked.try_recv().is_err());
    w.runs(1, server("HTTP/1.1 200 OK\r\ncontent-length: 7\r\n\r\npreview", "\r\n\r\n").await.0);
    let got = w.ask("pr-7--shop--ann", "GET /x").await;
    assert!(got.ends_with("preview") && got.contains("x-robots-tag: noindex\r\n"), "{got}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_hangs_breaks_or_is_sent_too_much_is_answered_for() {
    let w = world().await;
    w.runs(0, server("", "never").await.0);
    assert!(w.ask("shop--ann", "GET /x").await.starts_with("HTTP/1.1 504"));
    for broken in ["", "rubbish\r\n\r\n"] {
        w.runs(0, server(broken, "\r\n\r\n").await.0);
        assert!(w.ask("shop--ann", "GET /x").await.starts_with("HTTP/1.1 502"), "{broken:?}");
    }
    let (at, mut told) = server(OK, "\r\n\r\n").await;
    w.runs(0, at);
    assert!(w.ask("shop--ann", "POST /x\r\ncontent-length: 104857601\r\n\r\n").await.starts_with("HTTP/1.1 413"));
    assert!(told.try_recv().is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_is_sent_as_it_comes_and_a_full_site_leaves_the_others_theirs() {
    let w = world().await;
    let endless = server("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\nfirst\r\n", "\r\n\r\n").await.0;
    w.runs(0, endless);
    let mut open = Vec::new();
    for _ in 0..AT_ONCE {
        let mut s = w.send("shop--ann", "GET /events").await;
        let (mut got, mut b) = (String::new(), [0; 1024]);
        // before the answer ends, which it never does
        while !got.contains("first") {
            let n = tokio::time::timeout(Duration::from_secs(10), s.read(&mut b)).await.expect("the first part").unwrap();
            assert!(n > 0, "{got}");
            got += &String::from_utf8_lossy(&b[..n]);
        }
        open.push(s);
    }
    assert!(w.ask("shop--ann", "GET /events").await.starts_with("HTTP/1.1 429"));
    assert!(w.ask("shop--ann", "GET /").await.ends_with("a file"), "files are not the server's");
    assert!(w.ask("blog--ann", "GET /x").await.starts_with("HTTP/1.1 503"), "another site's own answer");
    // visitors who leave give their places back
    drop(open);
    w.runs(0, server(OK, "\r\n\r\n").await.0);
    let mut last = String::new();
    for _ in 0..100 {
        last = w.ask("shop--ann", "GET /x").await;
        if last.ends_with("made") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no place given back: {last}");
}
