//! The threats a public bucket meets (docs/design/buckets.md): a box that
//! alters files, an old or unsigned list, private again, a page attacking
//! others, too many requests, and takedown.

use commonty_buckets::http::public_router;
use commonty_buckets::public::*;
use ed25519_dalek::SigningKey;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};

const NOW: u64 = 1_800_000_000;
const HOST: &str = "photos--ada.sites.test";

#[derive(Default)]
struct Held(Mutex<HashMap<String, Vec<u8>>>);

impl Chunks for Held {
    fn chunk(&self, chunk: &Chunk) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(&chunk.hash).cloned()
    }
}

struct Box_ {
    public: Arc<Public>,
    chunks: Arc<Held>,
    order: Arc<Mutex<Option<Order>>>,
    member: SigningKey,
    admin: SigningKey,
}

fn file(chunks: &Held, kind: &str, data: &[u8]) -> File {
    let parts = data
        .chunks(4)
        .map(|c| {
            let hash = hex::encode(Sha256::digest(c));
            chunks.0.lock().unwrap().insert(hash.clone(), c.to_vec());
            Chunk { hash, len: c.len() as u64, key: String::new() }
        })
        .collect();
    File { size: data.len() as u64, etag: hex::encode(&Sha256::digest(data)[..16]), modified: NOW - 60, kind: kind.into(), chunks: parts }
}

fn new() -> Box_ {
    let member = SigningKey::from_bytes(&[1; 32]);
    let admin = SigningKey::from_bytes(&[2; 32]);
    let order: Arc<Mutex<Option<Order>>> = Arc::default();
    let said = order.clone();
    let public = Arc::new(Public::new(vec![admin.verifying_key().to_bytes()], move |_| *said.lock().unwrap()));
    public.add(HOST, member.verifying_key().to_bytes(), 0);
    Box_ { public, chunks: Arc::default(), order, member, admin }
}

impl Box_ {
    fn list(&self, number: u64, listing: bool) -> List {
        let mut files = BTreeMap::new();
        files.insert("index.html".into(), file(&self.chunks, "text/html", b"<script>1</script>"));
        files.insert("a/b c.txt".into(), file(&self.chunks, "text/plain", b"0123456789"));
        files.insert("empty".into(), file(&self.chunks, "", b""));
        List { bucket: "b1".into(), number, listing, immutable: false, files }
    }

    fn publish(&self, list: &List) -> Signed {
        let signed = list.sign(&self.member);
        assert!(self.public.take(HOST, &signed));
        *self.order.lock().unwrap() = Some(Order { public: true, number: list.number, digest: signed.digest(), at: NOW });
        signed
    }

    fn ask_at(&self, time: u64, method: &str, path: &str, query: &str, headers: &[(&str, &str)]) -> Answer {
        let headers: Vec<(String, String)> = headers.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let req = Request { method, host: HOST, path, query, headers: &headers, address: IpAddr::V4(Ipv4Addr::LOCALHOST) };
        self.public.serve(&req, time)
    }

    fn get(&self, path: &str) -> Answer {
        self.ask_at(NOW, "GET", path, "", &[])
    }

    fn body(&self, a: &Answer) -> Option<Vec<u8>> {
        match &a.body {
            Body::Bytes(b) => Some(b.clone()),
            Body::Chunks(parts) => {
                let mut all = Vec::new();
                for (c, from, to) in parts {
                    all.extend(checked(&*self.chunks, c, *from, *to)?);
                }
                Some(all)
            }
        }
    }
}

fn header<'a>(a: &'a Answer, name: &str) -> Option<&'a str> {
    a.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

#[test]
fn files_are_served_with_ranges_and_conditions() {
    let b = new();
    b.publish(&b.list(1, false));
    let a = b.get("/a/b%20c.txt");
    assert_eq!((a.status, b.body(&a).unwrap()), (200, b"0123456789".to_vec()));
    assert_eq!(header(&a, "content-type"), Some("text/plain"));
    assert_eq!(header(&a, "cache-control"), Some("public, max-age=60"));
    for (range, want, part) in [("bytes=2-6", &b"23456"[..], "bytes 2-6/10"), ("bytes=-3", b"789", "bytes 7-9/10"), ("bytes=8-", b"89", "bytes 8-9/10")] {
        let a = b.ask_at(NOW, "GET", "/a/b%20c.txt", "", &[("range", range)]);
        assert_eq!((a.status, b.body(&a).unwrap().as_slice()), (206, want));
        assert_eq!(header(&a, "content-range"), Some(part));
    }
    assert_eq!(b.ask_at(NOW, "GET", "/a/b%20c.txt", "", &[("range", "bytes=10-")]).status, 416);
    let etag = header(&a, "etag").unwrap().to_string();
    assert_eq!(b.ask_at(NOW, "GET", "/a/b%20c.txt", "", &[("if-none-match", &etag)]).status, 304);
    let empty = b.get("/empty");
    assert_eq!((empty.status, b.body(&empty).unwrap().len()), (200, 0));
    assert_eq!(header(&empty, "content-type"), Some("application/octet-stream"));
    assert_eq!(b.get("/nothing").status, 404);
    assert_eq!(b.ask_at(NOW, "PUT", "/x", "", &[]).status, 405);
}

#[test]
fn an_uploaded_page_gets_no_origin_and_no_cookie() {
    let b = new();
    b.publish(&b.list(1, true));
    for a in [b.get("/"), b.get("/nothing"), b.ask_at(NOW, "GET", "/", "list-type=2", &[])] {
        assert_eq!(header(&a, "content-security-policy"), Some("sandbox allow-scripts allow-forms"));
        assert_eq!(header(&a, "x-content-type-options"), Some("nosniff"));
        assert!(a.headers.iter().all(|(n, _)| !n.to_ascii_lowercase().contains("cookie")));
        assert_eq!(header(&a, "service-worker-allowed"), None);
    }
}

#[test]
fn names_are_listed_only_when_the_member_says() {
    let b = new();
    b.publish(&b.list(1, false));
    let a = b.ask_at(NOW, "GET", "/", "list-type=2", &[]);
    assert!(!String::from_utf8(b.body(&a).unwrap()).unwrap().contains("index.html</Key>"));
    b.publish(&b.list(2, true));
    let a = b.ask_at(NOW, "GET", "/", "list-type=2&prefix=a%2F", &[]);
    let page = String::from_utf8(b.body(&a).unwrap()).unwrap();
    assert!(page.contains("<Key>a/b c.txt</Key>") && !page.contains("<Key>empty"), "{page}");
}

#[test]
fn a_box_sends_only_what_the_member_signed() {
    let b = new();
    let signed = b.publish(&b.list(5, false));
    // altered bytes are not sent
    let hash = hex::encode(Sha256::digest(b"0123"));
    b.chunks.0.lock().unwrap().insert(hash, b"evil".to_vec());
    assert_eq!(b.body(&b.get("/a/b%20c.txt")), None);
    // an altered list is not taken
    let mut altered = signed.clone();
    altered.bytes = String::from_utf8(altered.bytes).unwrap().replace("index.html", "index.htm!").into_bytes();
    assert!(!b.public.take(HOST, &altered));
    assert!(!b.public.take(HOST, &b.list(6, false).sign(&SigningKey::from_bytes(&[9; 32]))));
    // nor an older one
    let old = b.list(4, false).sign(&b.member);
    assert!(!b.public.take(HOST, &old));
    // and a list the Worker does not name is not served
    b.public.take(HOST, &b.list(6, false).sign(&b.member));
    assert_eq!(b.get("/empty").status, 404);
}

#[test]
fn private_again_and_no_word_from_the_worker_serve_nothing() {
    let b = new();
    b.publish(&b.list(1, false));
    assert_eq!(b.ask_at(NOW + FRESH, "GET", "/empty", "", &[]).status, 200);
    assert_eq!(b.ask_at(NOW + FRESH + 1, "GET", "/empty", "", &[]).status, 404);
    let order = b.order.lock().unwrap().unwrap();
    *b.order.lock().unwrap() = Some(Order { public: false, number: 2, ..order });
    assert_eq!(b.get("/empty").status, 404);
    // the list is gone: the old order shown again brings nothing back
    *b.order.lock().unwrap() = Some(order);
    assert_eq!(b.get("/empty").status, 404);
    assert!(!b.public.take(HOST, &b.list(1, false).sign(&b.member)));
}

#[test]
fn an_admin_takes_down_a_file_or_a_bucket() {
    let b = new();
    b.publish(&b.list(1, true));
    let chunk = Takedown::Chunk(hex::encode(Sha256::digest(b"0123")));
    let (bytes, signature) = chunk.sign(&b.member);
    assert!(!b.public.take_down(&bytes, &signature), "only an admin");
    let (bytes, signature) = chunk.sign(&b.admin);
    assert!(b.public.take_down(&bytes, &signature));
    assert_eq!(b.get("/a/b%20c.txt").status, 451);
    let a = b.ask_at(NOW, "GET", "/", "list-type=2", &[]);
    assert!(!String::from_utf8(b.body(&a).unwrap()).unwrap().contains("b c.txt"));
    assert_eq!(b.get("/empty").status, 200);
    let (bytes, signature) = Takedown::Bucket("b1".into()).sign(&b.admin);
    assert!(b.public.take_down(&bytes, &signature));
    assert_eq!(b.get("/empty").status, 451);
}

#[test]
fn one_address_and_one_month_have_limits() {
    let b = new();
    b.publish(&b.list(1, false));
    for _ in 0..WINDOW_REQUESTS {
        assert_eq!(b.get("/empty").status, 200);
    }
    assert_eq!(b.get("/empty").status, 429);
    b.order.lock().unwrap().as_mut().unwrap().at = NOW + WINDOW;
    assert_eq!(b.ask_at(NOW + WINDOW, "GET", "/empty", "", &[]).status, 200);

    b.public.add(HOST, b.member.verifying_key().to_bytes(), 25);
    b.publish(&b.list(2, false));
    let statuses: Vec<u16> = (0..3).map(|_| b.get("/a/b%20c.txt").status).collect();
    assert_eq!(statuses, [200, 200, 429]);
}

#[test]
fn over_http_an_altered_chunk_cuts_the_answer_short() {
    let b = new();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let at = listener.local_addr().unwrap().to_string();
    let member = b.member.verifying_key().to_bytes();
    b.public.add(&at, member, 0);
    let signed = b.list(1, false).sign(&b.member);
    assert!(b.public.take(&at, &signed));
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    *b.order.lock().unwrap() = Some(Order { public: true, number: 1, digest: signed.digest(), at: time });
    let app = public_router(b.public.clone(), b.chunks.clone());
    runtime.spawn(async move { axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap() });
    let get = || {
        let mut s = TcpStream::connect(&at).unwrap();
        write!(s, "GET /a/b%20c.txt HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n").unwrap();
        let mut all = Vec::new();
        // a cut connection may end in a reset
        let _ = s.read_to_end(&mut all);
        all
    };
    assert!(get().ends_with(b"0123456789"));
    b.chunks.0.lock().unwrap().insert(hex::encode(Sha256::digest(b"4567")), b"evil".to_vec());
    let answer = String::from_utf8_lossy(&get()).into_owned();
    assert!(!answer.contains("evil") && !answer.ends_with("89"), "{answer}");
}
