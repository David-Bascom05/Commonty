//! The app's S3 address: keys made, used, replaced and stopped, the state kept
//! and read again.

use commonty_accounts_limited::rules::DEFAULT_LIFE;
use commonty_accounts_limited::store::Store as Keys;
use commonty_buckets::local::{bucket_name_ok, Keep, Local, Made, May};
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

fn status(local: &Local, key: &Made, method: &str, path: &str, body: &[u8]) -> u16 {
    use hmac::{Hmac, Mac};
    let payload = hash(body);
    let canonical = format!("{method}\n{path}\n\nhost:h\nx-amz-content-sha256:{payload}\nx-amz-date:{DATE}\n\nhost;x-amz-content-sha256;x-amz-date\n{payload}");
    let scope = "20270101/us-east-1/s3/aws4_request";
    let string = format!("AWS4-HMAC-SHA256\n{DATE}\n{scope}\n{}", hash(canonical.as_bytes()));
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(&signing_key(&key.secret, "20270101", "us-east-1")).unwrap();
    mac.update(string.as_bytes());
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature={}",
        key.id,
        hex::encode(mac.finalize().into_bytes())
    );
    let headers: Vec<(String, String)> = [
        ("host", "h".to_string()),
        ("x-amz-content-sha256", payload),
        ("x-amz-date", DATE.to_string()),
        ("authorization", authorization),
    ]
    .into_iter()
    .map(|(n, v)| (n.to_string(), v))
    .collect();
    let raw = Raw { method, path, query: "", headers: &headers };
    local.server.respond(&raw, body.to_vec(), NOW).status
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
