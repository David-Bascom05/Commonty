//! Homes through the app's own start-up: a device signs up where the storage
//! Worker lists three boxes, hears from their reach book which home each is
//! in, saves a file and reaches "protected". A stand-in for the Worker signs
//! the list and carries the relay's frames; the boxes are real box servers
//! with a retention service. Nothing here hands the client a key or a home.
//! Then a house is lost and a second device reads everything.
use crate::device::Device;
use crate::signin::Config;
use crate::testing::{first_invite, ssh_key};
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{Manage, SignIn, TestedView};
use commonty_app_core::lock::Why;
use commonty_app_keystore::FileStore;
use commonty_storage::boxes::DirStore;
use commonty_storage::homes::{Kind as Said, Statement};
use commonty_storage_net::arbiter::{box_message, parse_boxes};
use commonty_storage_net::listed::Listed;
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::wire::now;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

type Box3 = [u8; 32];

fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new("654321".into()))
}

/// The storage Worker's part a device uses: the signed boxes list, where the
/// boxes are (no region), and the relay
#[derive(Default)]
struct Fleet {
    list: Mutex<String>,
    boxes: Mutex<Vec<(Box3, Arc<PieceServer>)>>,
}

fn stand_in(fleet: Arc<Fleet>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let fleet = fleet.clone();
            std::thread::spawn(move || answer(stream, &fleet));
        }
    });
    url
}

fn answer(stream: std::net::TcpStream, fleet: &Fleet) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    loop {
        let mut first = String::new();
        if reader.read_line(&mut first).ok()? == 0 {
            return None;
        }
        let path = first.split_whitespace().nth(1)?.to_string();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            let line = line.trim().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(v) = line.strip_prefix("content-length:") {
                length = v.trim().parse().ok()?;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        let (status, out) = if let Some(key) = path.strip_prefix("/relay/send/") {
            let box_ = fleet.boxes.lock().unwrap().iter().find(|(k, _)| hex::encode(k) == key).map(|b| b.1.clone());
            match box_ {
                Some(server) => ("200 OK", server.handle(&body)),
                None => ("404 Not Found", vec![]),
            }
        } else if path == "/storage/boxes" {
            ("200 OK", fleet.list.lock().unwrap().clone().into_bytes())
        } else {
            ("200 OK", json!({ "seen": [], "named": [] }).to_string().into_bytes())
        };
        let mut s = &stream;
        write!(s, "HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n", out.len()).ok()?;
        s.write_all(&out).ok()?;
    }
}

/// `homes[i]` says which house box i is in: boxes of one house are said to
/// have come from one address
fn start_boxes(dir: &std::path::Path, fleet: &Fleet, worker: &SigningKey, owner: [u8; 32], homes: &[u8]) -> Vec<Box3> {
    let keys: Vec<SigningKey> = (0..homes.len()).map(|n| SigningKey::from_bytes(&[21 + n as u8; 32])).collect();
    let public: Vec<Box3> = keys.iter().map(|k| k.verifying_key().to_bytes()).collect();
    let list = json!({ "boxes": public.iter().enumerate().map(|(n, key)| {
        let name = format!("box{n}");
        let sig = Signer::sign(worker, box_message(&name, key, 7).as_bytes());
        json!({ "name": name, "key": hex::encode(key), "at": 7, "sig": hex::encode(sig.to_bytes()) })
    }).collect::<Vec<_>>() })
    .to_string();
    let listed = parse_boxes(&list, &worker.verifying_key().to_bytes()).unwrap();
    // what the boxes saw of each other, each signed by a box that is neither
    let mut said = Vec::new();
    let n = homes.len();
    for i in 0..n {
        let by = (i + 1) % n;
        said.push(Statement::signed(Said::Saw, &public[by], public[i], None, now(), &|m| Signer::sign(&keys[by], m).to_bytes()));
        for j in i + 1..n {
            if homes[i] == homes[j] {
                let by = (0..n).find(|&o| o != i && o != j).unwrap();
                said.push(Statement::signed(Said::Same, &public[by], public[i], Some(public[j]), now(), &|m| Signer::sign(&keys[by], m).to_bytes()));
            }
        }
    }
    let mut boxes = fleet.boxes.lock().unwrap();
    for (n, key) in keys.iter().enumerate() {
        let data = dir.join(format!("box{n}"));
        let authority = Arc::new(DirStore::create_local(&data).unwrap());
        let socket = data.with_extension("sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            commonty_storage::retention_rpc::serve_listener(listener, vec![Some(Arc::new(commonty_storage::retention_rpc::Disk::new(authority, 0)))]).unwrap()
        });
        let heard = Arc::new(Listed::new(listed.clone()));
        heard.take_statements(said.clone(), Vec::new());
        let store = Arc::new(DirStore::remote(&data, &socket, 0));
        let server = PieceServer::new(store, key.clone(), &[owner], &public, &[], 1 << 30).with_listed(heard);
        boxes.push((public[n], Arc::new(server)));
    }
    *fleet.list.lock().unwrap() = list;
    public
}

struct World {
    tmp: tempfile::TempDir,
    url: String,
    owner: [u8; 32],
    admin: String,
    fleet: Arc<Fleet>,
    storage: String,
    worker: SigningKey,
}

impl World {
    fn device(&self, name: &str) -> Device {
            let dir = self.tmp.path().join(name);
            Device::with_parts(
                &dir,
                Box::new(FileStore::new(dir.join("keys"))),
                Config {
                    transport: Arc::new(Http::new(&self.url)),
                    owner: Some(self.owner),
                    admins: vec![self.admin.clone()],
                    boxes: vec![],
                    mail_url: None,
                    mail_keys: vec![],
                    names_key: None,
                    users_url: None,
                    storage_url: Some(self.storage.clone()),
                    storage_key: Some(self.worker.verifying_key().to_bytes()),
                    transport_relays: Vec::new(),
                    domain: "commonty.org".into(),
                },
                None,
                None,
            )
    }
}

// ann signed up on her first device, and her recovery key
fn signed_up() -> (World, Device, String) {
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let (addr, _svc) = serve(Service::new(owner_key, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();

    let fleet = Arc::new(Fleet::default());
    let storage = stand_in(fleet.clone());
    let worker = SigningKey::from_bytes(&[31; 32]);
    let w = World { tmp, url, owner: owner_key, admin: admin_public, fleet, storage, worker };
    let ann = w.device("ann");
    let secret = new_secret().unwrap();
    users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    ann.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: "ann".into() }).unwrap();
    let key = ann.test_sign_up(pin()).unwrap().recovery.unwrap();
    (w, ann, key)
}

#[test]
fn a_device_learns_its_boxes_homes_and_its_files_become_protected() {
    let (w, ann, _) = signed_up();
    // three boxes, each in a house of its own
    let public = start_boxes(w.tmp.path(), &w.fleet, &w.worker, ann.test_storage_root(), &[1, 2, 3]);
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ann.after_unlock();
    ann.save_locked("notes.txt", b"kept in three houses").unwrap();
    for _ in 0..3 {
        ann.after_unlock();
    }
    let (homes, boxes, status) = ann
        .with_client(|c| Ok((c.observed_homes().clone(), c.cat.boxes.len(), c.protection_status())))
        .unwrap();
    assert_eq!(boxes, public.len(), "the fleet's boxes");
    let distinct: std::collections::BTreeSet<&String> = homes.values().collect();
    assert_eq!(distinct.len(), 3, "a home each: {homes:?}");
    assert_eq!(status.current_protected, commonty_storage::protection::ON, "{status:?}");
    assert_eq!(ann.status().homes_short, None, "nothing to say with three homes");

    // a second device, approved by the first
    let tablet = w.device("tablet");
    let joining = tablet.sign_in(&SignIn::Join { name: "ann".into(), pin: pin() }).unwrap().joining.unwrap();
    ann.manage(&Manage::Approve { code: joining.code }).unwrap();
    assert!(tablet.sign_in(&SignIn::Poll { pin: pin() }).unwrap().done);
    ann.after_unlock();
    // one house gone, with its box and everything on it
    w.fleet.boxes.lock().unwrap().remove(0);
    tablet.after_unlock();
    assert_eq!(tablet.view("notes.txt").unwrap().text.as_deref(), Some("kept in three houses"));
}

// a test of the recovery key, to its end
fn tested(d: &Device, key: &str) -> TestedView {
    d.manage(&Manage::TestRecovery { key: Zeroizing::new(key.into()) }).unwrap();
    ended(d).expect("a result")
}

fn ended(d: &Device) -> Option<TestedView> {
    for _ in 0..600 {
        let t = d.status().account.unwrap().recovery_test;
        if !t.running {
            return t.last;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("the test does not end");
}

/// "Test my recovery" on the real path: behind the window, from the key and
/// the boxes alone
#[test]
fn the_recovery_key_is_tested_behind_the_window() {
    let (w, ann, key) = signed_up();
    start_boxes(w.tmp.path(), &w.fleet, &w.worker, ann.test_storage_root(), &[1, 2, 3]);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ann.after_unlock();
    ann.save_locked("private-notes.txt", b"kept in three houses").unwrap();
    for _ in 0..3 {
        ann.after_unlock();
    }
    let test = |key: &str| ann.manage(&Manage::TestRecovery { key: Zeroizing::new(key.into()) });
    assert!(test("CRK1-00000").unwrap_err().contains("not a recovery key"));
    let other = commonty_storage::keys::Keys::generate().unwrap().recovery_key();
    assert!(test(&other).unwrap_err().contains("not your current recovery key"));
    assert_eq!(ann.status().account.unwrap().recovery_test, Default::default());

    // it runs behind: what a person saves meanwhile goes on, and a second
    // click begins no second one
    test(&key).unwrap();
    test(&key).unwrap();
    ann.save_locked("meanwhile.txt", b"not held up").unwrap();
    let good = ended(&ann).expect("a result");
    assert_eq!((good.outcome.as_str(), good.faults.len(), good.failed.len()), ("good", 0, 0), "{good:?}");
    assert!(good.restored >= 1 && good.bytes >= 20 && good.at > 0, "{good:?}");
    assert!(good.not_proved.iter().any(|n| n.contains("loss of a home")), "{good:?}");
    ann.after_unlock();

    // kept on this device over a lock, sealed
    let kept = std::fs::read(w.tmp.path().join("ann/recovery-test")).unwrap();
    assert!(!kept.windows(4).any(|b| b == b"good"));
    ann.lock(Why::Asked);
    assert!(ann.status().account.is_none());
    ann.unlock(Some("654321")).unwrap();
    assert_eq!(ann.status().account.unwrap().recovery_test.last, Some(good.clone()));

    // a lock ends one that runs, and nothing of it is kept
    test(&key).unwrap();
    ann.lock(Why::Asked);
    ann.unlock(Some("654321")).unwrap();
    assert_eq!(ended(&ann), Some(good));

    // a box gone: named, though every file still comes back
    w.fleet.boxes.lock().unwrap().remove(0);
    let weak = tested(&ann, &key);
    assert_eq!(weak.outcome, "weakened", "{weak:?}");
    assert!(weak.faults.iter().any(|f| f.ends_with("does not answer")) && weak.restored >= 1, "{weak:?}");
    // none left: said, and no file called lost
    w.fleet.boxes.lock().unwrap().clear();
    let none = tested(&ann, &key);
    assert_eq!(none.outcome, "notTested", "{none:?}");
    assert!(none.why.is_some() && none.failed.is_empty());
}
