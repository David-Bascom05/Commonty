// Signing in with no answer (accounts.md, Signing in: No answer): a service
// that takes the request and says nothing, and a way there that never comes
// back, as a name that is never looked up does. The person is told in the
// time set, and signs in once the service answers

use crate::account::NO_ANSWER;
use crate::testing::*;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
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
    assert!(said == NO_ANSWER || took < WAIT, "after {took:?}: {said}");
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
    assert_ne!(said, NO_ANSWER);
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
    assert_eq!(device.sign_in(&password()).err().as_deref(), Some(NO_ANSWER));
    assert!(began.elapsed() < WAIT + Duration::from_secs(5));
    drop(kept);
}
