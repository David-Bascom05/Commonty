//! A box the storage Worker's relay alone reaches, and a device that joins
//! with another's code, as the tests of a new device away from home have them
use super::*;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{Manage, SignIn, Step};
use commonty_storage::account::Account;
use commonty_storage::boxes::DirStore;
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::server::PieceServer;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// The storage Worker as the relay of one box: it passes on what a device of
/// the account it was told of signs, and refuses everyone else
#[derive(Default)]
pub struct Relay {
    pub known: Mutex<Vec<Key>>,
    pub deaf: AtomicBool,
    /// how many of each request came, by the device that signed it
    pub asked: Mutex<BTreeMap<Key, BTreeMap<String, u32>>>,
}

impl Relay {
    fn answer(&self, server: &PieceServer, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
        let (who, what) = match commonty_storage_net::wire::Request::open(body) {
            Ok((r, _)) => (r.from, format!("{:?} {}", r.op, r.name.rsplit_once('/').map_or("", |(folder, _)| folder))),
            // the account told, or nobody's
            Err(_) => (Key::default(), path.into()),
        };
        *self.asked.lock().unwrap().entry(who).or_default().entry(what).or_default() += 1;
        if path == "/storage/account" {
            if self.deaf.load(Ordering::SeqCst) {
                return (503, b"away".to_vec());
            }
            let v: serde_json::Value = serde_json::from_slice(body).unwrap();
            let account = Account::decode(&hex::decode(v["account"].as_str().unwrap()).unwrap()).unwrap();
            *self.known.lock().unwrap() = account.devices().iter().map(|d| d.sign).chain([account.root()]).collect();
            return (200, b"{}".to_vec());
        }
        match commonty_storage_net::wire::Request::open(body) {
            Ok((r, _)) if self.known.lock().unwrap().contains(&r.from) => (200, commonty_storage_net::disks::Handle::handle(server, body)),
            _ => (403, b"not a signed request for a box of the fleet".to_vec()),
        }
    }
}

/// The box at `dir` with the key `seed`, reached through the relay alone: its
/// address
pub fn relayed(dir: &Path, owner: Key, seed: u8) -> (Arc<Relay>, String) {
    let key = ed25519_dalek::SigningKey::from_bytes(&[seed; 32]);
    let server = Arc::new(PieceServer::new(Arc::new(DirStore::create(dir).unwrap()), key.clone(), &[owner], &[], &[], 1 << 30));
    let relay = Arc::new(Relay::default());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = spec(&key.verifying_key().to_bytes(), &[Route::Relay(format!("http://{}", listener.local_addr().unwrap()))]);
    let passes = relay.clone();
    std::thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            let (relay, server) = (passes.clone(), server.clone());
            std::thread::spawn(move || {
                let (mut head, mut b) = (Vec::new(), [0u8; 1]);
                while !head.ends_with(b"\r\n\r\n") && c.read(&mut b).unwrap_or(0) == 1 {
                    head.push(b[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse().ok()));
                let mut body = Vec::new();
                let _ = (&mut c).take(length.unwrap_or(0)).read_to_end(&mut body);
                let (status, said) = relay.answer(&server, head.split(' ').nth(1).unwrap_or_default(), &body);
                let _ = write!(c, "HTTP/1.1 {status} -\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", said.len());
                let _ = c.write_all(&said);
            });
        }
    });
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    (relay, at)
}

/// david signed up on his laptop, the users service at `w.url`
pub fn signed_up() -> (World, Device) {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32])), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    (w, laptop)
}

pub fn poll(d: &Device) -> Result<Step, String> {
    d.sign_in(&SignIn::Poll { pin: None })
}

/// The phone asks with the laptop's code, up to the press of Approve
pub fn asks(laptop: &Device, phone: &Device) {
    let code = laptop.manage(&Manage::Offer).unwrap().adding.unwrap().code;
    phone.sign_in(&SignIn::Add { code: Some(code), pin: pin() }).unwrap();
    laptop.manage(&Manage::Watch).unwrap();
    poll(phone).unwrap();
    assert_eq!(laptop.manage(&Manage::Watch).unwrap().adding.unwrap().state, "ready");
}
