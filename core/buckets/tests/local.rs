//! The app's S3 address: keys made, used, replaced and stopped, the state kept
//! and read again.

use commonty_accounts_limited::check::{check, Answer, Ask, Checker, No};
use commonty_accounts_limited::level::Level;
use commonty_accounts_limited::rules::{Grant, Maker, Now, Part, Reach, Refused, DEFAULT_LIFE};
use commonty_accounts_limited::services::{Actions, Place, Repository};
use commonty_accounts_limited::store::Store as Keys;
use commonty_buckets::local::{bucket_name_ok, part, Keep, Local, Made, May};
use commonty_buckets::sigv4::{hash, signing_key, Raw};
use commonty_buckets::store::{Memory, Store};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const NOW: u64 = 1_798_761_600;
const DATE: &str = "20270101T000000Z";

#[derive(Clone, Default)]
struct Held(Arc<(Mutex<Option<Vec<u8>>>, AtomicBool)>);

impl Keep for Held {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0 .0.lock().unwrap().clone())
    }
    fn save(&self, state: &[u8]) -> Result<(), String> {
        if self.0 .1.load(Ordering::SeqCst) {
            return Err("the disk is full".into());
        }
        *self.0 .0.lock().unwrap() = Some(state.to_vec());
        Ok(())
    }
}

// the buckets served and this computer's keys, each in its own file
fn open(store: Arc<dyn Store>, buckets: &Held, keys: &Held) -> Local {
    let keys = Arc::new(Keys::open(Box::new(keys.clone())).unwrap());
    Local::open(store, Box::new(buckets.clone()), keys).unwrap()
}

// a request signed with `key`, as an S3 program signs it, at `date`
fn signed_headers(key: &Made, method: &str, path: &str, host: &str, body: &[u8], date: &str) -> Vec<(String, String)> {
    use hmac::{Hmac, Mac};
    let payload = hash(body);
    let day = &date[..8];
    let canonical = format!("{method}\n{path}\n\nhost:{host}\nx-amz-content-sha256:{payload}\nx-amz-date:{date}\n\nhost;x-amz-content-sha256;x-amz-date\n{payload}");
    let scope = format!("{day}/us-east-1/s3/aws4_request");
    let string = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{}", hash(canonical.as_bytes()));
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(&signing_key(&key.secret, day, "us-east-1")).unwrap();
    mac.update(string.as_bytes());
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature={}",
        key.id,
        hex::encode(mac.finalize().into_bytes())
    );
    [
        ("host", host.to_string()),
        ("x-amz-content-sha256", payload),
        ("x-amz-date", date.to_string()),
        ("authorization", authorization),
    ]
    .into_iter()
    .map(|(n, v)| (n.to_string(), v))
    .collect()
}

fn reply(local: &Local, key: &Made, method: &str, path: &str, body: &[u8]) -> commonty_buckets::s3::Reply {
    let headers = signed_headers(key, method, path, "h", body, DATE);
    let raw = Raw { method, path, query: "", headers: &headers };
    local.server.respond(&raw, body.to_vec(), NOW)
}

// the same by the clock its address goes by (`Local::serve`): a key once used
// there is not used at an earlier time
fn reply_now(local: &Local, key: &Made, method: &str, path: &str, body: &[u8]) -> commonty_buckets::s3::Reply {
    let t = now();
    let headers = signed_headers(key, method, path, "h", body, &amz_date(t));
    let raw = Raw { method, path, query: "", headers: &headers };
    local.server.respond(&raw, body.to_vec(), t)
}

fn status(local: &Local, key: &Made, method: &str, path: &str, body: &[u8]) -> u16 {
    reply(local, key, method, path, body).status
}

#[test]
fn keys_are_made_used_replaced_and_stopped_and_kept() {
    let store = Arc::new(Memory::default());
    let (held, keys) = (Held::default(), Held::default());
    let local = open(store.clone(), &held, &keys);
    local.add_bucket("docs", [1; 32]).unwrap();
    assert!(local.add_bucket("docs", [2; 32]).is_err());
    assert!(local.add_bucket("again", [1; 32]).is_err());
    let add = local.make_key("uploads", "docs", "in/", May::Add, DEFAULT_LIFE, 1 << 20, NOW).unwrap();
    assert_eq!(status(&local, &add, "PUT", "/docs/in/a", b"one"), 200);
    assert_eq!(status(&local, &add, "GET", "/docs/in/a", b""), 200);
    assert_eq!(status(&local, &add, "PUT", "/docs/in/a", b"two"), 403, "it may not replace");
    assert_eq!(status(&local, &add, "PUT", "/docs/out/a", b"one"), 403, "nor write elsewhere");
    assert_eq!(status(&local, &add, "DELETE", "/docs/in/a", b""), 403);
    let shown = local.keys();
    assert_eq!((shown[0].bucket.as_deref(), shown[0].last_used), (Some("docs"), Some(NOW)));
    local.keep_used().unwrap();

    // read again, as after the app restarts
    let local = open(store.clone(), &held, &keys);
    assert_eq!(local.keys()[0].last_used, Some(NOW));
    assert_eq!(status(&local, &add, "GET", "/docs/in/a", b""), 200);
    let new = local.replace_key(&add.id, NOW).unwrap();
    assert_eq!(status(&local, &add, "GET", "/docs/in/a", b""), 403, "the old one stops at once");
    assert_eq!(status(&local, &new, "GET", "/docs/in/a", b""), 200);
    local.stop_key(&new.id, NOW).unwrap();
    assert_eq!(status(&local, &new, "GET", "/docs/in/a", b""), 403);
    assert!(local.keys().is_empty());

    // nothing changes if it cannot be saved
    keys.0 .1.store(true, Ordering::SeqCst);
    assert!(local.make_key("k", "docs", "", May::Everything, DEFAULT_LIFE, 0, NOW).is_err());
    assert!(local.keys().is_empty());
    keys.0 .1.store(false, Ordering::SeqCst);

    let all = local.make_key("all", "docs", "", May::Everything, DEFAULT_LIFE, 1 << 20, NOW).unwrap();
    assert_eq!(status(&local, &all, "DELETE", "/docs/in/a", b""), 204);
    local.remove_bucket("docs", NOW).unwrap();
    assert_eq!(status(&local, &all, "GET", "/docs/in/a", b""), 403);
    assert!(local.keys().is_empty() && local.buckets().is_empty());
}

// what a repository's checker says to the same key
fn at_git(keys: &Keys, id: &str, action: Repository) -> Result<bool, No> {
    keys.keep_fresh(NOW);
    let live = keys.live.read().unwrap();
    let checker = Checker { place: Place::Device, list: &live.list, seen: &live.seen, space: None };
    let ask = Ask { key: id, action, thing: REPO, part: "main", adds: 0, frees: 0 };
    check(&checker, &ask, &Now { time: NOW, addr: None, maker: Maker::Own, stored: 0 }).map(|a| matches!(a, Answer::Go(_)))
}

const REPO: [u8; 32] = [9; 32];

fn repository(actions: &[Repository]) -> Part {
    Part {
        reach: vec![Reach { service: "repo".into(), thing: REPO, parts: vec!["*".into()], level: None }],
        actions: actions.iter().map(|a| a.def().id.to_string()).collect(),
        level: Level::All,
        max_bytes: 1 << 20,
    }
}

#[test]
fn a_key_for_a_repository_opens_no_bucket_and_a_mixed_one_is_held_to_each_part() {
    let keys = Arc::new(Keys::open(Box::new(Held::default())).unwrap());
    let local = Local::open(Arc::new(Memory::default()), Box::new(Held::default()), keys.clone()).unwrap();
    // a bucket whose id is the repository's own: the service still parts them
    for (name, thing) in [("docs", [1; 32]), ("other", [2; 32]), ("twin", REPO)] {
        local.add_bucket(name, thing).unwrap();
    }
    let make = |parts| keys.make(Grant::of("k", parts, DEFAULT_LIFE, NOW), NOW).unwrap();
    let force = [Repository::Fetch, Repository::ForcePush];

    let git = make(vec![repository(&force)]);
    for bucket in ["docs", "other", "twin"] {
        assert_eq!(status(&local, &git, "GET", &format!("/{bucket}/a"), b""), 403, "{bucket}");
        assert_eq!(status(&local, &git, "PUT", &format!("/{bucket}/a"), b"x"), 403, "{bucket}");
    }
    assert_eq!(at_git(&keys, &git.id, Repository::ForcePush), Ok(true));

    let s3 = make(vec![part(&[[1; 32]], "", May::Everything, false, 1 << 20)]);
    assert_eq!(status(&local, &s3, "PUT", "/docs/a", b"x"), 200);
    assert_eq!(at_git(&keys, &s3.id, Repository::Fetch), Err(No::Refused(Refused::Action)));

    // deletes ask in the bucket; the repository's risky step goes on unasked
    let both = make(vec![part(&[[1; 32]], "in/", May::Everything, true, 1 << 20), repository(&force)]);
    assert_eq!(status(&local, &both, "PUT", "/docs/in/a", b"x"), 200);
    assert_eq!(status(&local, &both, "PUT", "/docs/out", b"x"), 403);
    assert_eq!(status(&local, &both, "GET", "/other/a", b""), 403);
    assert_eq!(status(&local, &both, "GET", "/twin/in/a", b""), 403);
    assert_eq!(status(&local, &both, "DELETE", "/docs/in/a", b""), 503, "waits for a yes");
    assert_eq!(local.waiting(NOW).len(), 1);
    assert_eq!(at_git(&keys, &both.id, Repository::ForcePush), Ok(true));
    assert_eq!(at_git(&keys, &both.id, Repository::Push), Err(No::Refused(Refused::Action)));

    keys.stop(&both.id, NOW).unwrap();
    local.drop_questions();
    assert!(local.waiting(NOW).is_empty());
    assert_eq!(status(&local, &both, "GET", "/docs/in/a", b""), 403);
    assert_eq!(at_git(&keys, &both.id, Repository::Fetch), Err(No::Unknown));
}

#[test]
fn a_bucket_that_goes_is_taken_out_of_its_keys_and_its_name_brings_nothing_back() {
    let (buckets, kept) = (Held::default(), Held::default());
    let store = Arc::new(Memory::default());
    let keys = Arc::new(Keys::open(Box::new(kept.clone())).unwrap());
    let local = Local::open(store.clone(), Box::new(buckets.clone()), keys.clone()).unwrap();
    local.add_bucket("docs", [1; 32]).unwrap();
    local.add_bucket("other", [2; 32]).unwrap();
    let make = |parts| keys.make(Grant::of("k", parts, DEFAULT_LIFE, NOW), NOW).unwrap();
    let only = make(vec![part(&[[1; 32]], "", May::Everything, false, 1 << 20)]);
    let two = make(vec![part(&[[1; 32], [2; 32]], "", May::Everything, false, 1 << 20)]);
    let both = make(vec![part(&[[1; 32]], "", May::Everything, true, 1 << 20), repository(&[Repository::Fetch, Repository::ForcePush])]);
    assert_eq!(status(&local, &both, "PUT", "/docs/a", b"x"), 200);
    assert_eq!(status(&local, &both, "DELETE", "/docs/a", b""), 503);

    local.remove_bucket("docs", NOW).unwrap();
    assert!(local.waiting(NOW).is_empty(), "nothing is asked about a bucket that is gone");
    // another bucket under the name, now and after a restart
    local.add_bucket("docs", [3; 32]).unwrap();
    let all = make(vec![part(&[[3; 32]], "", May::Everything, false, 1 << 20)]);
    assert_eq!(status(&local, &all, "PUT", "/docs/a", b"new"), 200);
    let again = Arc::new(Keys::open(Box::new(kept.clone())).unwrap());
    let reopened = Local::open(store, Box::new(buckets), again.clone()).unwrap();
    for (local, keys) in [(&local, &keys), (&reopened, &again)] {
        for old in [&only, &two, &both] {
            assert_eq!(status(local, old, "GET", "/docs/a", b""), 403);
            assert_eq!(status(local, old, "PUT", "/docs/b", b"x"), 403);
        }
        assert_eq!(status(local, &two, "GET", "/other/none", b""), 404, "it keeps its other bucket");
        assert_eq!(at_git(keys, &both.id, Repository::ForcePush), Ok(true), "and its repository");
        assert!(!keys.keys().iter().any(|(id, ..)| *id == only.id), "left with nothing, it is gone");
    }
}

#[test]
fn the_address_is_loopback_and_wants_a_signature() {
    use std::io::{Read, Write};
    let local = open(Arc::new(Memory::default()), &Held::default(), &Held::default());
    local.add_bucket("docs", [1; 32]).unwrap();
    let running = local.serve(0).unwrap();
    let address = running.address;
    assert!(address.ip().is_loopback());
    let mut s = std::net::TcpStream::connect(address).unwrap();
    write!(s, "GET /docs/a HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n").unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
}

#[test]
fn bucket_names() {
    assert!(bucket_name_ok("my-site-2"));
    for bad in ["ab", "a--b", "-ab", "ab-", "Abc", "a_b"] {
        assert!(!bucket_name_ok(bad), "{bad}");
    }
}

// a window's command runs inside one already
#[tokio::test]
async fn it_starts_and_stops_inside_a_runtime() {
    let local = open(Arc::new(Memory::default()), &Held::default(), &Held::default());
    let running = local.serve(0).unwrap();
    let address = running.address;
    drop(running);
    for _ in 0..200 {
        if std::net::TcpStream::connect(address).is_err() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("still listening");
}

// A browser's request, on this computer: what a web page could send
// with no key's secret (nothing signed, or signed wrongly) and its
// preflight. None is answered with what was asked, and no answer, a
// signed one's included, lets another origin read it.
#[test]
fn a_page_in_a_browser_gets_nothing_without_a_signature() {
    use std::io::{Read, Write};
    let local = open(Arc::new(Memory::default()), &Held::default(), &Held::default());
    local.add_bucket("docs", [1; 32]).unwrap();
    let key = local.make_key("all", "docs", "", May::Everything, DEFAULT_LIFE, 1 << 20, now()).unwrap();
    assert_eq!(reply_now(&local, &key, "PUT", "/docs/secret.txt", b"only for the key").status, 200);
    let signed = reply_now(&local, &key, "GET", "/docs/secret.txt", b"");
    assert_eq!(signed.status, 200);
    assert!(no_cross_origin(&signed.headers), "{:?}", signed.headers);
    let running = local.serve(0).unwrap();
    let address = running.address;
    let forged = format!(
        "AWS4-HMAC-SHA256 Credential={}/20270101/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-date, Signature={}",
        key.id,
        "0".repeat(64)
    );
    let page = "Origin: https://a-page.example\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Site: cross-site\r\n";
    for request in [
        format!("GET /docs/secret.txt HTTP/1.1\r\nHost: {address}\r\n{page}Connection: close\r\n\r\n"),
        format!("OPTIONS /docs/secret.txt HTTP/1.1\r\nHost: {address}\r\n{page}Access-Control-Request-Method: GET\r\nAccess-Control-Request-Headers: authorization\r\nConnection: close\r\n\r\n"),
        format!("GET /docs/secret.txt HTTP/1.1\r\nHost: {address}\r\n{page}x-amz-date: {DATE}\r\nAuthorization: {forged}\r\nConnection: close\r\n\r\n"),
        format!("GET /docs?list-type=2 HTTP/1.1\r\nHost: {address}\r\n{page}Connection: close\r\n\r\n"),
        format!("PUT /docs/new.txt HTTP/1.1\r\nHost: {address}\r\n{page}Content-Length: 3\r\nConnection: close\r\n\r\nnew"),
    ] {
        let mut s = std::net::TcpStream::connect(address).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).unwrap();
        let line = request.lines().next().unwrap();
        // refused: as unsigned (403) or as not well signed (400)
        assert!(answer.starts_with("HTTP/1.1 403") || answer.starts_with("HTTP/1.1 400"), "{line}: {answer}");
        assert!(!answer.contains("only for the key") && !answer.contains("secret.txt</Key>"), "{line}: {answer}");
        let headers: Vec<(String, String)> = answer
            .split("\r\n\r\n")
            .next()
            .unwrap()
            .lines()
            .skip(1)
            .filter_map(|l| l.split_once(':'))
            .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
            .collect();
        assert!(no_cross_origin(&headers), "{line}: {answer}");
    }
    assert_eq!(reply_now(&local, &key, "GET", "/docs/new.txt", b"").status, 404, "nothing was written");
}

fn no_cross_origin(headers: &[(String, String)]) -> bool {
    !headers.iter().any(|(n, _)| n.to_ascii_lowercase().starts_with("access-control-"))
}

// What a lock does to the address (Device::lock drops it, e2e.rs): an
// upload under way when it stops leaves no object, not part of one
#[test]
fn an_upload_cut_off_by_a_stop_leaves_no_object() {
    use std::io::{Read, Write};
    let local = open(Arc::new(Memory::default()), &Held::default(), &Held::default());
    local.add_bucket("docs", [1; 32]).unwrap();
    let key = local.make_key("all", "docs", "", May::Everything, DEFAULT_LIFE, 8 << 20, now()).unwrap();
    let running = local.serve(0).unwrap();
    let address = running.address;
    let body = vec![7u8; 4 << 20];
    let host = address.to_string();
    let headers = signed_headers(&key, "PUT", "/docs/big.bin", &host, &body, &amz_date(now()));
    let mut s = std::net::TcpStream::connect(address).unwrap();
    write!(s, "PUT /docs/big.bin HTTP/1.1\r\nContent-Length: {}\r\nConnection: close\r\n", body.len()).unwrap();
    for (n, v) in &headers {
        write!(s, "{n}: {v}\r\n").unwrap();
    }
    write!(s, "\r\n").unwrap();
    s.write_all(&body[..body.len() / 2]).unwrap();
    s.flush().unwrap();
    // the half is in; then the address stops, as at a lock
    std::thread::sleep(std::time::Duration::from_millis(300));
    drop(running);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::net::TcpStream::connect(address).is_ok() {
        assert!(std::time::Instant::now() < until, "still listening after a stop");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // the rest finds nobody, or is never answered
    s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let _ = s.write_all(&body[body.len() / 2..]);
    let mut answer = Vec::new();
    let _ = s.read_to_end(&mut answer);
    assert!(!String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 200"), "{}", String::from_utf8_lossy(&answer));
    assert_eq!(reply_now(&local, &key, "GET", "/docs/big.bin", b"").status, 404, "no object, whole or part");
    assert_eq!(reply_now(&local, &key, "HEAD", "/docs/big.bin", b"").status, 404);
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

// YYYYMMDDTHHMMSSZ of a time
fn amz_date(t: u64) -> String {
    let (days, secs) = ((t / 86_400) as i64, t % 86_400);
    // civil from days (Howard Hinnant's)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", secs / 3600, secs / 60 % 60, secs % 60)
}

#[test]
fn amz_dates() {
    assert_eq!(amz_date(NOW), DATE);
    assert_eq!(amz_date(951_782_400 + 3_723), "20000229T010203Z");
}
