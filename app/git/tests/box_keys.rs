//! The account's box keys from end to end (docs/design/box-keys.md): several
//! devices of one admin's account, the users service's code, a box's storage
//! and the controller's own engine behind a socket. In a process of its own,
//! since the controller's address is the process's
#![cfg(unix)]
use commonty_accounts::{codes, ownership, transport::Http, Speaker, Users};
use commonty_accounts_worker::{local::serve, service::Service};
use commonty_app_authn::Fake;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_device::control::Control;
use commonty_app_device::device::{now, Device};
use commonty_app_device::signin::{stand_in, Speak};
use commonty_app_device::testing::*;
use commonty_control_worker::{authority::ClientRequest, engine::{Config, Engine}, fleet::Lifecycle};
use ed25519_dalek::SigningKey;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const OWNER: [u8; 32] = [3; 32];

struct Controller {
    engine: Mutex<Engine>,
    users: Users,
    signer: SigningKey,
    /// answers nothing
    away: std::sync::atomic::AtomicBool,
}

impl Controller {
    fn answer(&self, body: &[u8]) -> Result<Vec<u8>, String> {
        if self.away.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("not there".into());
        }
        let req: ClientRequest = serde_json::from_slice(body).map_err(|e| e.to_string())?;
        let config = Config { fleet: hex::encode(OWNER), controller: hex::encode(self.signer.verifying_key().to_bytes()), epoch: 1 };
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let home = format!("home-{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let mut engine = self.engine.lock().unwrap();
        let st = self.users.state()?;
        let count = self.users.records().len() as u64;
        let reply = engine.client(&config, &req, Some((&st, count)), &home, now(), &self.signer)?;
        serde_json::to_vec(&reply).map_err(|e| e.to_string())
    }

    fn serve(self: &Arc<Self>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let me = self.clone();
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let (me, mut s) = (me.clone(), s.unwrap());
                std::thread::spawn(move || {
                    let mut got = Vec::new();
                    let mut buf = [0; 8192];
                    let body = loop {
                        let n = s.read(&mut buf).unwrap_or(0);
                        if n == 0 { return; }
                        got.extend_from_slice(&buf[..n]);
                        let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                        let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
                        let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).map_or(0, |v| v.trim().parse().unwrap());
                        if got.len() >= end + 4 + len { break got[end + 4..].to_vec(); }
                    };
                    let (status, out) = match me.answer(&body) {
                        Ok(b) => ("200 OK", b),
                        // the words of a refusal alone, as the Worker's glue answers
                        Err(e) => ("400 Bad Request", commonty_control_worker::admin::refusal(&e).map_or(e.as_str(), |(_, words)| words).as_bytes().to_vec()),
                    };
                    let _ = write!(s, "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", out.len());
                    let _ = s.write_all(&out);
                });
            }
        });
        url
    }

    /// the account's key as held here: its public half and its time
    fn held(&self) -> Option<(String, u64)> {
        self.engine.lock().unwrap().fleet.admin_keys.values().next().map(|k| (k.key.clone(), k.at))
    }
    fn code(&self, b: u8) -> String {
        self.engine.lock().unwrap().fleet.code_for(&box_key(b), &format!("addr-{b}"), "net", now(), &[b; 8]).unwrap().0
    }
    fn sealed_for(&self, b: u8) -> Vec<String> {
        self.engine.lock().unwrap().fleet.boxes[&box_key(b)].sealed_for.clone()
    }
}

fn box_key(b: u8) -> String {
    hex::encode(Speaker::public(&SigningKey::from_bytes(&[b; 32])))
}
fn boxes(d: &Device) -> Vec<String> {
    let mut l: Vec<String> = d.added().unwrap().into_iter().map(|a| a.box_key).collect();
    l.sort();
    l
}
fn keys(of: &[u8]) -> Vec<String> {
    let mut l: Vec<String> = of.iter().map(|b| box_key(*b)).collect();
    l.sort();
    l
}
fn synced(d: &Device) {
    assert!(d.sync_whole().unwrap(), "the sync took everything in");
}
fn until(what: &str, mut f: impl FnMut() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(20), "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn add(from: &Device, w: &World, name: &str) -> Device {
    let d = w.device(name);
    d.sign_in(&SignIn::Join { name: "david".into(), pin: pin() }).unwrap();
    let code = d.status().joining.unwrap().code;
    from.manage(&Manage::Approve { code }).unwrap();
    assert!(d.sign_in(&SignIn::Poll { pin: None }).unwrap().done);
    d.sync_now().unwrap().unwrap();
    d
}

#[test]
fn the_accounts_box_keys_outlive_a_lost_device() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    let (addr, _service) = serve(Service::new(OWNER, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let signer = SigningKey::from_bytes(&[250; 32]);
    let users = || Users::new(Box::new(Http::new(&url)), OWNER, vec![admin_public.clone()]);
    let c = Arc::new(Controller { engine: Mutex::new(Engine::new(1, now()).unwrap()), users: users(), signer: signer.clone(), away: Default::default() });
    let at: &'static str = Box::leak(c.serve().into_boxed_str());
    stand_in("controlUrl", at);
    stand_in("usersOwner", Box::leak(hex::encode(OWNER).into_boxed_str()));
    stand_in("controlKey", Box::leak(hex::encode(signer.verifying_key().to_bytes()).into_boxed_str()));

    first_invite(&users(), &admin, Speaker::public(&codes::invite_key(&[1; 16])));
    let box_dir = tmp.path().join("box");
    let w = World { url: url.clone(), owner: OWNER, admins: vec![admin_public.clone()], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32])), tmp };
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: codes::invite_code(&[1; 16]), name: "david".into() }).unwrap();
    let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
    laptop.test_add_box(&box_dir).unwrap();
    synced(&laptop);
    let phone = add(&laptop, &w, "phone");

    // nobody asked for a key: a look makes none
    let v = laptop.admin_boxes().unwrap();
    assert_eq!((v["published"].as_bool(), v["publishing"].as_bool()), (Some(false), Some(false)));
    assert!(c.held().is_none());
    // asked for: on a box first, and only then published, with nobody asking again
    assert!(!laptop.publish_admin_key().unwrap(), "not while only this device has it");
    assert!(c.held().is_none());
    assert_eq!(laptop.admin_boxes().unwrap()["publishing"], true);
    synced(&laptop);
    until("the key published after the sync", || c.held().is_some());
    let first = c.held().unwrap().0;

    // a box added on the laptop is the phone's too: its state, pause, resume,
    // and whose it is
    laptop.claim_box(&c.code(21)).unwrap();
    synced(&laptop);
    synced(&phone);
    assert_eq!(boxes(&phone), keys(&[21]));
    assert_eq!(phone.joined_boxes().unwrap()[0].lifecycle, "active");
    assert_eq!(phone.change_box(&box_key(21), "pause").unwrap().lifecycle, "paused");
    assert_eq!(phone.change_box(&box_key(21), "resume").unwrap().lifecycle, "active");
    let v = phone.admin_boxes().unwrap();
    assert_eq!((v["published"].as_bool(), v["boxes"][0]["owner"].as_str()), (Some(true), Some("david")), "{v}");
    assert_eq!(c.held().unwrap().0, first, "the shared one, not one of its own");

    // both add one at once: neither is lost, and one file is left
    laptop.claim_box(&c.code(22)).unwrap();
    phone.claim_box(&c.code(23)).unwrap();
    for d in [&laptop, &phone, &laptop, &phone] {
        synced(d);
    }
    for d in [&laptop, &phone] {
        assert_eq!(boxes(d), keys(&[21, 22, 23]));
        let files = d.with_client(|c| Ok(c.list_under(commonty_app_device::box_keys::FILE).len())).unwrap();
        assert_eq!(files, 1);
    }

    // a damaged file, an empty one and another account's take nothing away
    let theirs = serde_json::json!({ "version": 1, "account": "ab".repeat(32), "boxes": {}, "admin": {}, "gone": [], "replace": [] }).to_string();
    for bad in [&b"{"[..], b"", theirs.as_bytes()] {
        typed_elsewhere(&phone, commonty_app_device::box_keys::FILE, bad);
        for d in [&phone, &laptop, &phone] {
            synced(d);
            assert_eq!(boxes(d), keys(&[21, 22, 23]));
        }
        let file = laptop.with_client(|c| c.get(commonty_app_device::box_keys::FILE).map_err(|e| e.to_string())).unwrap();
        let file: serde_json::Value = serde_json::from_slice(&file).unwrap();
        assert_eq!(file["boxes"].as_object().unwrap().len(), 3, "the file is whole again");
    }

    // an earlier version's admin secret that storage has already is still
    // written to this device's own copy, with the generation it was made under
    let kept = |d: &Device| {
        let key = d.device_signer().unwrap().0;
        d.ownership_open(key.as_ref(), "box-keys").unwrap().map(|b| serde_json::from_slice::<serde_json::Value>(&b).unwrap())
    };
    let own = kept(&phone).unwrap();
    let key = phone.device_signer().unwrap().0;
    let old = hex::decode(own["admin"][&first]["secret"].as_str().unwrap()).unwrap();
    phone.ownership_save(key.as_ref(), "control-admin-key", &old).unwrap();
    std::fs::remove_file(phone.dir.join(format!("ownership-{}-box-keys", hex::encode(key.public())))).unwrap();
    assert!(kept(&phone).is_none());
    synced(&phone);
    assert_eq!(kept(&phone).unwrap(), own);

    // a box whose claim was refused: said as what it is on every device, off
    // the list on every one once taken off, and never while it is the account's
    let code = c.code(25);
    let before = c.engine.lock().unwrap().fleet.clone();
    laptop.claim_box(&code).unwrap();
    let joined = std::mem::replace(&mut c.engine.lock().unwrap().fleet, before);
    synced(&laptop);
    synced(&phone);
    let shown = |d: &Device| d.joined_boxes().unwrap().into_iter().find(|b| b.key == box_key(25)).map(|b| b.lifecycle);
    assert_eq!(shown(&phone).as_deref(), Some("gone"));
    assert!(phone.change_box(&box_key(21), "takeOff").is_err(), "it is the account's");
    phone.change_box(&box_key(25), "takeOff").unwrap();
    synced(&phone);
    synced(&laptop);
    assert_eq!((shown(&phone), shown(&laptop)), (None, None));
    // the claim arrived after all: the box is there again, and its key works
    let without = std::mem::replace(&mut c.engine.lock().unwrap().fleet, joined);
    assert_eq!((shown(&phone).as_deref(), shown(&laptop).as_deref()), (Some("active"), Some("active")));
    // retired, so that what follows has the boxes it had
    phone.change_box(&box_key(25), "retire").unwrap();
    c.engine.lock().unwrap().fleet = without;
    synced(&phone);
    synced(&laptop);

    // taken off, then added again without a code (a pinned box, as one from a
    // stick): on the list on every device, also while the controller is away
    let before = c.engine.lock().unwrap().fleet.clone();
    laptop.claim_box(&c.code(25)).unwrap();
    c.engine.lock().unwrap().fleet = before.clone();
    laptop.change_box(&box_key(25), "takeOff").unwrap();
    synced(&laptop);
    synced(&phone);
    c.engine.lock().unwrap().pinned.insert(box_key(25));
    assert_eq!(laptop.claim_pinned().unwrap(), [box_key(25)]);
    synced(&laptop);
    synced(&phone);
    c.away.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!((shown(&phone).as_deref(), shown(&laptop).as_deref()), (Some("unknown"), Some("unknown")));
    c.away.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!((shown(&phone).as_deref(), shown(&laptop).as_deref()), (Some("active"), Some("active")));
    phone.change_box(&box_key(25), "retire").unwrap();
    c.engine.lock().unwrap().pinned.clear();
    c.engine.lock().unwrap().fleet = before;
    synced(&phone);
    synced(&laptop);

    // two keys for one box: the controller names the earlier one, the later
    // is refused, and the request goes through on both devices
    let code = c.code(24);
    let before = c.engine.lock().unwrap().fleet.clone();
    laptop.claim_box(&code).unwrap();
    let after = std::mem::replace(&mut c.engine.lock().unwrap().fleet, before);
    std::thread::sleep(Duration::from_millis(1100));
    laptop.claim_box(&code).unwrap();
    {
        let mut e = c.engine.lock().unwrap();
        assert_ne!(e.fleet.boxes[&box_key(24)].owner_key, after.boxes[&box_key(24)].owner_key);
        e.fleet.boxes = after.boxes;
    }
    synced(&laptop);
    synced(&phone);
    for d in [&phone, &laptop] {
        assert_eq!(boxes(d), keys(&[21, 22, 23, 24]), "listed once");
        assert_eq!(d.change_box(&box_key(24), "pause").unwrap().lifecycle, "paused");
        assert_eq!(d.change_box(&box_key(24), "resume").unwrap().lifecycle, "active");
    }

    // the laptop is lost, and removed with the recovery key
    let lost = laptop.test_device_key();
    phone.manage(&Manage::Revoke { key: lost.clone(), pin: pin() }).unwrap();
    phone.manage(&Manage::DecideRemoval { key: lost, recovery: Zeroizing::new(recovery), remove: true, pin: pin() }).unwrap();
    // a new secret by itself: on a box, published, every record sealed to it
    // alone, and the one the laptop has gone from the file
    until("the secret replaced after a removal", || {
        synced(&phone);
        c.held().is_some_and(|(k, _)| k != first)
    });
    let second = c.held().unwrap().0;
    until("every record sealed to the new one", || {
        phone.admin_boxes().is_ok() && [21, 22, 23, 24].iter().all(|b| c.sealed_for(*b) == [second.clone()])
    });
    synced(&phone);
    let file = phone.with_client(|c| c.get(commonty_app_device::box_keys::FILE).map_err(|e| e.to_string())).unwrap();
    let file: serde_json::Value = serde_json::from_slice(&file).unwrap();
    assert_eq!(file["admin"].as_object().unwrap().keys().collect::<Vec<_>>(), [&second]);
    // what the laptop still holds does nothing: the keys of the boxes at
    // every owner's request, and the admin's
    let control = Control::from_fleet().unwrap();
    let before = c.engine.lock().unwrap().fleet.boxes.clone();
    for a in laptop.added().unwrap() {
        for (op, body) in [
            ("box-status", serde_json::json!(a.box_key)),
            ("box-owner", serde_json::json!({ "box_key": a.box_key, "change": "pause" })),
            ("box-owner", serde_json::json!({ "box_key": a.box_key, "change": "retire" })),
            ("job-status", serde_json::json!(a.box_key)),
            ("job-stop", serde_json::json!([a.box_key, "00"])),
        ] {
            let said = laptop.owner_call(&control, &a, op, body.to_string());
            // the controller's own refusal, not the laptop's
            assert!(said.as_ref().is_err_and(|e| e.starts_with("device-removed")), "{op}: {said:?}");
        }
    }
    assert!(laptop.admin_boxes().is_err());
    assert!(laptop.publish_admin_key().is_err());
    let e = c.engine.lock().unwrap();
    assert!(before.iter().all(|(k, b)| e.fleet.boxes[k].lifecycle == b.lifecycle));
    assert_eq!(e.fleet.admin_keys.values().next().unwrap().key, second);
    drop(e);

    // a new device, with nothing of the laptop's: whose every box is
    let tablet = add(&phone, &w, "tablet");
    synced(&tablet);
    let v = tablet.admin_boxes().unwrap();
    assert_eq!(v["boxes"].as_array().unwrap().len(), 4);
    assert!(v["boxes"].as_array().unwrap().iter().all(|b| b["owner"] == "david"), "{v}");
    assert_eq!(boxes(&tablet), keys(&[21, 22, 23, 24]));

    // retired on the tablet while the phone still has its key: gone on both
    assert_eq!(tablet.change_box(&box_key(21), "retire").unwrap().lifecycle, "retired");
    assert!(c.engine.lock().unwrap().fleet.boxes[&box_key(21)].lifecycle == Lifecycle::Retired);
    for d in [&tablet, &phone, &tablet] {
        synced(d);
    }
    for d in [&tablet, &phone] {
        assert_eq!(boxes(d), keys(&[22, 23, 24]));
    }
    // one whose retiring was done there and its answer lost: the next look
    // at the list lets go of it
    c.engine.lock().unwrap().fleet.boxes.get_mut(&box_key(22)).unwrap().lifecycle = Lifecycle::Retired;
    assert_eq!(phone.joined_boxes().unwrap().len(), 2);
    for d in [&phone, &tablet] {
        synced(d);
        assert_eq!(boxes(d), keys(&[23, 24]));
    }
    // the same box, forgotten there and added again
    c.engine.lock().unwrap().fleet.boxes.remove(&box_key(21));
    phone.claim_box(&c.code(21)).unwrap();
    for d in [&phone, &tablet] {
        synced(d);
        assert_eq!(boxes(d), keys(&[21, 23, 24]));
    }

    // an older app on another device publishes a secret of its own, by a clock
    // far ahead: said once a whole sync has not brought it, nothing sealed to it
    let account = tablet.account_key().unwrap();
    let theirs = *crypto_box_public(&[77; 32]);
    let (key, _) = tablet.device_signer().unwrap();
    let ahead = now() + 400 * 86_400;
    let k = ownership::sign_admin_key(&OWNER, &account, &Speak(key.as_ref()), &theirs, ahead);
    let st = users().state().unwrap();
    c.engine.lock().unwrap().fleet.publish_admin_key(&k, &st, &OWNER).unwrap();
    assert_eq!(phone.admin_boxes().unwrap()["olderApp"], false, "it may be on its way");
    synced(&phone);
    let v = phone.admin_boxes().unwrap();
    assert_eq!((v["olderApp"].as_bool(), v["published"].as_bool()), (Some(true), Some(false)), "{v}");
    assert!([21, 22, 23, 24].iter().all(|b| c.sealed_for(*b) == [second.clone()]), "nothing sealed to it");
    assert!(v["boxes"].as_array().unwrap().iter().all(|b| b["owner"] == "david"), "still read");
    // asked for: the shared one again, later than the wrong clock's
    assert!(phone.publish_admin_key().unwrap());
    assert_eq!(c.held().unwrap(), (second, ahead + 1));
    assert_eq!(phone.admin_boxes().unwrap()["published"], true);
}

fn crypto_box_public(secret: &[u8; 32]) -> Box<[u8; 32]> {
    // any key not in the file will do: nothing here opens anything with it
    Box::new(SigningKey::from_bytes(secret).verifying_key().to_montgomery().to_bytes())
}
