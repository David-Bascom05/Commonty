// Signing in with no answer (accounts.md, Signing in: No answer): a service
// that takes the request and says nothing, and a way there that never comes
// back, as a name that is never looked up does. The person is told in the
// time set, and signs in once the service answers

use crate::account::NO_ANSWER;
use crate::away;
use crate::testing::*;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::{Authenticator, Fake};
use commonty_app_core::commands::SignIn;
use commonty_accounts::transport::{Answer, Http, Transport};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const WAIT: Duration = Duration::from_millis(600);

// a fleet with its users service on this machine
fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let (_, admin_public) = ssh_key(tmp.path());
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    World { url: format!("http://{addr}"), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32])), tmp }
}

// stands before the service: while `away`, a call never comes back
struct Hangs {
    away: AtomicBool,
    there: Http,
}

impl Transport for Hangs {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if self.away.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(3600));
        }
        self.there.call(method, path, body)
    }
}

fn password() -> SignIn {
    SignIn::Password { name: "nobody".into(), password: Zeroizing::new("not a real password".into()), pin: Some(Zeroizing::new("123456".into())) }
}

fn ways() -> Vec<SignIn> {
    let pin = || Some(Zeroizing::new("123456".to_string()));
    vec![
        password(),
        SignIn::Add { code: None, pin: pin() },
        SignIn::Recovery { name: "nobody".into(), key: Zeroizing::new("CRK1-AAAAA".into()), pin: pin() },
        SignIn::Hold { invite: "K7D2P-4X9M2-C8QRT".into(), name: "nobody".into() },
    ]
}

fn told_in_time(device: &crate::device::Device, way: &SignIn) {
    let began = Instant::now();
    let said = device.sign_in(way).expect_err("no answer, so no sign-in");
    let took = began.elapsed();
    assert!(took < WAIT + Duration::from_secs(5), "{said}: after {took:?}");
    // a way refused before it asks anything says why itself
    assert!(said == away::no_answer(NO_ANSWER) || took < WAIT, "after {took:?}: {said}");
}

#[test]
fn a_call_that_never_comes_back_is_told_in_time_and_tried_again() {
    let world = world();
    let hangs = Arc::new(Hangs { away: AtomicBool::new(true), there: Http::new(&world.url) });
    let device = world.device_over("phone", hangs.clone());
    device.set_sign_in_wait(WAIT);
    for way in &ways() {
        told_in_time(&device, way);
    }
    // the password's own answer, once there is one
    hangs.away.store(false, Ordering::SeqCst);
    let said = device.sign_in(&password()).expect_err("no such account");
    assert_ne!(away::words(&said), NO_ANSWER);
}

#[test]
fn a_server_that_says_nothing_is_told_in_time() {
    let world = world();
    // takes connections and never writes
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", silent.local_addr().unwrap());
    let kept = std::thread::spawn(move || {
        let mut open = Vec::new();
        while let Ok((c, _)) = silent.accept() {
            open.push(c);
        }
    });
    let device = world.device_over("phone", Arc::new(Http::new(&url)));
    device.set_sign_in_wait(WAIT);
    let began = Instant::now();
    assert_eq!(device.sign_in(&password()).err(), Some(away::no_answer(NO_ANSWER)));
    assert!(began.elapsed() < WAIT + Duration::from_secs(5));
    drop(kept);
}

// every service a press can reach says nothing: each way in is told within
// the one limit of the whole press, whichever services it asks in turn
#[test]
fn with_every_service_silent_each_way_in_is_told_within_one_limit() {
    let tmp = tempfile::tempdir().unwrap();
    // takes connections and never writes; for each, when it was taken and
    // when the client let go of it. That is the waiting a press does, seen
    // from the server, whoever made the call and under whatever limit
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", silent.local_addr().unwrap());
    type Held = Vec<(Instant, Option<Instant>)>;
    let held: Arc<std::sync::Mutex<Held>> = Arc::default();
    let log = held.clone();
    std::thread::spawn(move || {
        while let Ok((mut c, _)) = silent.accept() {
            let at = {
                let mut l = log.lock().unwrap();
                l.push((Instant::now(), None));
                l.len() - 1
            };
            let log = log.clone();
            std::thread::spawn(move || {
                use std::io::Read;
                let mut buf = [0u8; 4096];
                while matches!(c.read(&mut buf), Ok(n) if n > 0) {}
                log.lock().unwrap()[at].1 = Some(Instant::now());
            });
        }
    });
    // the time a press [from, to] had at least one of its own connections
    // open: those taken during it, each cut to the press
    let waited = |from: Instant, to: Instant| {
        let mut spans: Vec<(Instant, Instant)> = held.lock().unwrap().iter()
            .filter(|(taken, _)| *taken >= from && *taken <= to)
            .map(|(taken, gone)| (*taken, gone.unwrap_or(to).min(to)))
            .collect();
        spans.sort();
        let (mut total, mut end) = (Duration::ZERO, from);
        for (a, b) in spans {
            let a = a.max(end);
            if b > a {
                total += b - a;
                end = b;
            }
        }
        total
    };
    let config = crate::signin::Config {
        transport: Arc::new(Http::new(&url)),
        owner: Some([3; 32]),
        admins: vec![],
        boxes: vec![],
        mail_url: Some(url.clone()),
        mail_keys: vec![],
        names_key: None,
        users_url: Some(url.clone()),
        storage_url: Some(url),
        storage_key: Some([4; 32]),
        transport_relays: Vec::new(),
        domain: "commonty.org".into(),
    };
    let store = commonty_app_keystore::FileStore::with_cost(tmp.path().join("keys"), 8 * 1024, 1);
    let security = Box::new(Fake::new("securityKey", [9; 32]).with_pin("2468"));
    let passkey = Box::new(Fake::new("nativePasskey", [8; 32]).with_builtin_uv());
    // each holds a sign-in, so that it gets as far as asking for the account
    security.enroll(b"nobody", "nobody", &[0; 32], Some("2468")).unwrap();
    passkey.enroll(b"nobody", "nobody", &[0; 32], None).unwrap();
    let device = crate::device::Device::with_parts(tmp.path(), Box::new(store), config, Some(security), Some(passkey));
    device.set_sign_in_wait(WAIT);
    let recovery = commonty_storage::keys::Keys::generate().unwrap().recovery_key();
    let pin = || Some(Zeroizing::new("123456".to_string()));
    let name = || "nobody".to_string();
    let ways = [
        ("a code shown", SignIn::Add { code: None, pin: pin() }),
        ("a code typed", SignIn::Add { code: Some(commonty_storage::adding::new_short_code().unwrap()), pin: pin() }),
        ("a code shown, the username typed", SignIn::Join { name: name(), pin: pin() }),
        ("a password", password()),
        ("a passkey", SignIn::NativePasskey { name: name(), pin: pin() }),
        ("a security key", SignIn::SecurityKey { name: name(), pin: pin(), key_pin: Some(Zeroizing::new("2468".into())) }),
        ("a recovery key", SignIn::Recovery { name: name(), key: Zeroizing::new(recovery.to_string()), pin: pin() }),
        ("an invite", SignIn::Hold { invite: commonty_accounts::codes::invite_code(&[7; 16]), name: name() }),
    ];
    let mut wrong = Vec::new();
    // what is bounded is the waiting for answers, not the device's own work
    // (the PIN stretched into a key: budget.rs), whose length is the machine's
    for (way, ask) in ways {
        let began = Instant::now();
        let said = device.sign_in(&ask).err().unwrap_or_default();
        let ended = Instant::now();
        let waiting = waited(began, ended);
        // every way asks a service: a press that reached none proves nothing here
        if said != away::no_answer(NO_ANSWER) || waiting.is_zero() || waiting > WAIT + Duration::from_secs(2) {
            wrong.push(format!("{way}: {said:?}, waiting {waiting:?} of {:?}", ended - began));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
