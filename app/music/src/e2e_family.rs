//! A family's library between two people: a users service, two boxes, their
//! devices, and songs that are real files.
use crate::music::{opened_in, tests::wav};
use crate::music_family::{add, change, family, not_sent, refresh, rights, rights_held, seen, send, start, Lazy};
use crate::turn_test::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::{now, Device};
use commonty_app_device::signin::Config;
use commonty_app_keystore::FileStore;
use commonty_app_org::prelude::*;
use commonty_music_store::{Music, Quality};
use commonty_shared_take::picked::Picked;
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::{Arc, RwLock};
use zeroize::Zeroizing;

/// Between a device and the users service: as it is, gone, or slow
#[derive(Default)]
struct Way(std::sync::atomic::AtomicU64);
const GONE: u64 = u64::MAX;
impl Way {
    fn to(&self, ms: u64) { self.0.store(ms, std::sync::atomic::Ordering::SeqCst); }
    fn to_service(self: &Arc<Way>, addr: std::net::SocketAddr) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let way = self.clone();
        std::thread::spawn(move || for here in l.incoming().flatten() {
            let way = way.clone();
            std::thread::spawn(move || {
                let ms = way.0.load(std::sync::atomic::Ordering::SeqCst);
                if ms == GONE { return; }
                std::thread::sleep(std::time::Duration::from_millis(ms));
                let Ok(there) = std::net::TcpStream::connect(addr) else { return };
                let (mut a, mut b, mut c, mut d) = (here.try_clone().unwrap(), there.try_clone().unwrap(), there, here);
                let up = std::thread::spawn(move || { let _ = std::io::copy(&mut a, &mut b); let _ = b.shutdown(std::net::Shutdown::Write); });
                let _ = std::io::copy(&mut c, &mut d);
                let _ = d.shutdown(std::net::Shutdown::Both);
                let _ = up.join();
            });
        });
        url
    }
}

/// ann's family with ravi in it, its library started
struct Two {
    ann: Alone<Device>, ravi: Alone<Device>, home: String, recovery: String, boxes: Vec<BoxRec>, admin: String,
    // what is between the service and ravi's device, by its url
    way: Arc<Way>, urls: [String; 2], tmp: tempfile::TempDir, _rt: tokio::runtime::Runtime, _svc: Box<dyn std::any::Any>,
}
const OWNER: [u8; 32] = [5; 32];
impl Two {
    fn device(&self, name: &str, boxes: &[BoxRec]) -> Alone<Device> { device_at(self.tmp.path(), name, &self.urls[usize::from(name == "ravi")], &self.admin, boxes) }
    fn org(&self, v: Value) -> Value { self.ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap() }
}
fn names() -> SigningKey { SigningKey::from_bytes(&[77; 32]) }
fn device_at(tmp: &std::path::Path, name: &str, url: &str, admin: &str, boxes: &[BoxRec]) -> Alone<Device> {
    let dir = tmp.join(name);
    with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
        transport: Arc::new(Http::new(url)), owner: Some(OWNER), admins: vec![admin.to_string()], boxes: boxes.to_vec(),
        mail_url: None, mail_keys: vec![], names_key: Some(Speaker::public(&names())), users_url: None, storage_url: None, storage_key: None,
        transport_relays: Vec::new(), domain: "commonty.org".into(),
    })
}

fn two() -> Two {
    crate::register();
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = OWNER;
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = names();
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let way = Arc::new(Way::default());
    let urls = [url.clone(), way.to_service(addr)];
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let signed_up = |name: &str| {
        let d = device_at(tmp.path(), name, &urls[usize::from(name == "ravi")], &admin_public, &[]);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        let recovery = d.test_sign_up(pin()).unwrap().recovery.unwrap();
        (d, recovery)
    };
    let (ann, recovery) = signed_up("ann");
    let (ravi, _) = signed_up("ravi");
    // the first two are ann's, the third ravi's own: a device keeps its keys there before it writes
    let all: Vec<BoxRec> = (1..=3u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, if n < 3 { &ann } else { &ravi }.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    let boxes = all[..2].to_vec();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for (d, knows) in [(&ann, &boxes), (&ravi, &all)] {
        d.with_client_mut(|c| {
            for b in knows { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let home = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    org(json!({ "do": "add", "id": home, "username": "ravi", "role": "member", "pin": PIN }));
    // he says yes to it, and her app takes him in
    let his = |v: Value| ravi.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let shown = his(json!({ "do": "spaces" }))["invited"][0]["shown"].clone();
    his(json!({ "do": "answer", "id": home, "shown": shown, "yes": true }));
    let _ = ann.shared_maintenance(); // no box here: only the rest of it fails
    assert_eq!(org(json!({ "do": "read", "id": home }))["people"].as_array().unwrap().len(), 2);

    // it is offered once everybody's app knows of it, and started once
    assert_eq!(rights(&ann, &home).unwrap()["ready"], false);
    let _ = rights(&ravi, &home);
    assert_eq!(rights(&ann, &home).unwrap()["canSetUp"], true, "{}", rights(&ann, &home).unwrap());
    start(&ann, &home).unwrap();
    let of = |d: &Device| { let r = rights(d, &home).unwrap(); [&r["ready"], &r["write"], &r["empties"]].map(|v| v == true) };
    assert_eq!((of(&ann), of(&ravi)), ([true, true, true], [true, true, false]));
    Two { ann, ravi, home, recovery, boxes, admin: admin_public, way, urls, tmp, _rt: rt, _svc: Box::new(svc) }
}


#[test]
fn a_family_adds_plays_and_trashes_songs_and_only_an_owner_empties_trash() {
    let w = two();
    let (ann, ravi, home) = (&w.ann, &w.ravi, w.home.clone());
    let lib = |d: &Device| opened_in(d, &home).unwrap().lib;
    let titles = |l: &RwLock<Music>| { let mut t: Vec<String> = l.read().unwrap().tracks().map(|t| t.tags().title.unwrap_or_default()).collect(); t.sort(); t };
    let at = |name: &str, pitch: f64| {
        let p = w.tmp.path().join(name);
        std::fs::write(&p, wav(8_000, 1, pitch)).unwrap();
        Picked::at(p)
    };
    let (a, r) = (lib(ann), lib(ravi));
    let t = now() as i64;
    // what is added or changed goes out behind the one who makes it: here it is waited for
    let sent = |d: &Device| send(d, &home).unwrap();
    add(ann, &home, &a, &at("Harbour Lights.wav", 0.1), t).unwrap();
    sent(ann);
    // ravi's first look: from it on he can be given the keys, by the next who has them
    assert!(refresh(ravi, &home, &r).is_err());
    refresh(ann, &home, &a).unwrap();
    refresh(ravi, &home, &r).unwrap();
    assert_eq!(titles(&r), ["Harbour Lights"]);
    let rope = add(ravi, &home, &r, &at("Rope.wav", 0.2), t).unwrap().unwrap();
    sent(ravi);
    refresh(ann, &home, &a).unwrap();
    assert_eq!(titles(&a), ["Harbour Lights", "Rope"]);
    // the other's song read from the boxes, whole
    let (got, size) = a.read().unwrap().track_range(&Lazy { d: ann, space: &home }, &rope, Quality::Original, 0, 1 << 20).unwrap();
    assert!(got == wav(8_000, 1, 0.2) && size == got.len() as u64);

    // ravi moves ann's song to Trash and cannot empty it; ann can
    let lights = r.read().unwrap().tracks().find(|x| x.id != rope).unwrap().id.clone();
    change(ravi, &home, &r, |m, b| m.remove(b, &lights, t)).unwrap();
    sent(ravi);
    let ids = [lights.clone()];
    assert!(change(ravi, &home, &r, |m, b| m.empty_trash(b, &ids, t)).is_err());
    refresh(ann, &home, &a).unwrap();
    let trash = |l: &RwLock<Music>| l.read().unwrap().trash().len();
    assert_eq!((titles(&a), trash(&a), trash(&r)), (vec!["Rope".to_string()], 1, 1));
    // a mark ravi's device writes past its own rules empties nothing
    let raw = |d: &Device, name: &str, bytes: &[u8]| d.with_shared(family(&home).unwrap(), true, |c| { c.put(name, bytes, 1)?; c.commit().map(|_| ()) }).unwrap();
    raw(ravi, &format!("music/gone/{lights}"), format!("{t} {t} emptied").as_bytes());
    refresh(ann, &home, &a).unwrap();
    assert_eq!(trash(&a), 1);
    // nor is an entry taken that says ann wrote it
    let mut forged: Value = serde_json::from_slice(&ravi.with_shared(family(&home).unwrap(), false, |c| c.get(&format!("music/t/{rope}"))).unwrap()).unwrap();
    forged["writer"] = json!(hex::encode(ann.account_key().unwrap()));
    forged["trashed"] = json!(t);
    raw(ravi, &format!("music/t/{rope}"), &serde_json::to_vec(&forged).unwrap());
    refresh(ann, &home, &a).unwrap();
    assert_eq!(titles(&a), ["Rope"]);
    // his next real change mends it
    change(ravi, &home, &r, |m, b| m.edit(b, &rope, |x| x.edited.title = Some("Rope, again".into()))).unwrap();
    sent(ravi);
    refresh(ann, &home, &a).unwrap();
    assert_eq!(titles(&a), ["Rope, again"]);
    assert_eq!(change(ann, &home, &a, |m, b| m.empty_trash(b, &ids, t)).unwrap(), 1);
    sent(ann);
    refresh(ravi, &home, &r).unwrap();
    assert_eq!((trash(&a), trash(&r)), (0, 0));

    // a change this device does not take is not shown as made
    let out: Result<(), String> = change(ann, &home, &a, |m, b| { m.remove(b, &rope, t)?; Err("the boxes went away".into()) });
    assert!(out.is_err());
    assert_eq!(titles(&a), ["Rope, again"]);

    // who only reads adds nothing; who left takes nothing along, also for a device that never saw it
    let person = hex::encode(ravi.account_key().unwrap());
    w.org(json!({ "do": "remove", "id": home, "person": person, "pin": PIN }));
    // (his device may not know yet: then the song is taken back, and he is told)
    if add(ravi, &home, &r, &at("Late.wav", 0.3), t).is_ok() {
        sent(ravi);
        assert_eq!(not_sent(ravi)["refused"], json!([{ "song": "Late", "what": "add" }]));
    }
    assert_eq!(titles(&r), ["Rope, again"]);
    let tablet = w.device("tablet", &w.boxes);
    tablet.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(w.recovery.clone()), pin: pin() }).unwrap();
    let l = lib(&tablet);
    assert!(refresh(&tablet, &home, &l).is_err(), "it has not been given the keys");
    refresh(ann, &home, &a).unwrap();
    refresh(&tablet, &home, &l).unwrap();
    assert_eq!(titles(&l), ["Rope, again"]);

    // nothing of a family's library is in the person's own storage
    for d in [ann, ravi] { assert!(!d.with_client(|c| Ok(c.list())).unwrap().iter().any(|f| f.path.starts_with("music/t/"))); }
}

// A change in a family's library is kept and shown at once, whatever the network does, also over a lock and a
// restart; it goes out by itself, with what the others changed meanwhile left as they made it. Taken off
// in between, the person is told once, and the library is as the others have it
#[test]
fn a_change_in_a_familys_library_waits_for_nobody_and_goes_out_by_itself() {
    use std::time::{Duration, Instant};
    let mut w = two();
    let home = w.home.clone();
    let lib = |d: &Device| opened_in(d, &home).unwrap().lib;
    let title = |d: &Device, id: &str| lib(d).read().unwrap().entry(id).map(|e| (e.track.tags().title.unwrap_or_default(), e.trashed.is_some()));
    let t = now() as i64;
    let mut ids = Vec::new();
    for (i, name) in ["Rope", "Harbour", "Lantern"].iter().enumerate() {
        let p = w.tmp.path().join(format!("{name}.wav"));
        std::fs::write(&p, wav(8_000, 1, 0.1 + i as f64 / 10.0)).unwrap();
        ids.push(add(&w.ann, &home, &lib(&w.ann), &Picked::at(p), t).unwrap().unwrap());
    }
    send(&w.ann, &home).unwrap();
    let (rope, harbour, lantern) = (ids[0].clone(), ids[1].clone(), ids[2].clone());
    assert!(refresh(&w.ravi, &home, &lib(&w.ravi)).is_err());
    refresh(&w.ann, &home, &lib(&w.ann)).unwrap();
    refresh(&w.ravi, &home, &lib(&w.ravi)).unwrap();
    let named = |d: &Device, id: &str, to: &str| {
        let began = Instant::now();
        change(d, &home, &lib(d), |m, b| m.edit(b, id, |x| x.edited.title = Some(to.into()))).unwrap();
        assert!(began.elapsed() < Duration::from_millis(900), "it waited {:?}", began.elapsed());
    };
    let trashed = |d: &Device, id: &str| {
        let began = Instant::now();
        change(d, &home, &lib(d), |m, b| m.remove(b, id, t)).unwrap();
        assert!(began.elapsed() < Duration::from_millis(900), "it waited {:?}", began.elapsed());
    };
    let nothing = json!({ "refused": [], "full": false });

    // no connection: made and shown, and not said to have failed
    w.way.to(GONE);
    named(&w.ravi, &rope, "Rope, mine");
    trashed(&w.ravi, &harbour);
    assert!(send(&w.ravi, &home).is_err());
    let made = |d: &Device| (title(d, &rope).unwrap().0, title(d, &harbour).unwrap().1);
    assert_eq!((made(&w.ravi), not_sent(&w.ravi)), (("Rope, mine".into(), true), nothing.clone()));
    // a song added is there whole, and plays
    let p = w.tmp.path().join("Tide.wav");
    let bytes = wav(8_000, 3, 0.7);
    std::fs::write(&p, &bytes).unwrap();
    let tide = add(&w.ravi, &home, &lib(&w.ravi), &Picked::at(p), t).unwrap().unwrap();
    let plays = |d: &Device| crate::music::read_free(&lib(d), &Lazy { d, space: &home }, |m, b| m.track_range(b, &tide, Quality::Original, 0, 1 << 20)).is_ok_and(|(got, _)| got == bytes);
    assert!(plays(&w.ravi) && send(&w.ravi, &home).is_err() && plays(&w.ravi));
    // ann changes the other half of the same song meanwhile, and another
    trashed(&w.ann, &rope);
    named(&w.ann, &lantern, "Lantern, ann's");
    send(&w.ann, &home).unwrap();

    // a lock and a restart in between, and this device's own view of the library lost
    w.ravi.lock(commonty_app_core::lock::Why::SystemLocked);
    w.ravi.unlock(Some(PIN)).unwrap();
    assert_eq!(made(&w.ravi), ("Rope, mine".into(), true));
    w.ravi.lock(commonty_app_core::lock::Why::SystemLocked);
    std::fs::remove_dir_all(w.ravi.dir.join("music").join("s")).unwrap();
    let again = w.device("ravi", &[]);
    w.ravi = again;
    w.ravi.unlock(Some(PIN)).unwrap();
    assert_eq!(made(&w.ravi), ("Rope, mine".into(), true));
    assert!(plays(&w.ravi), "a song added is still there");
    // nor does the first change after a restart need the service
    assert_eq!(rights_held(&w.ravi, &home)["write"], true);
    named(&w.ravi, &rope, "Rope, again");
    named(&w.ravi, &rope, "Rope, mine");

    // it arrived, and the answer was lost: sent again it is the same, and ann's part stays
    const LIST: &str = ".commonty/music/families";
    w.way.to(0);
    let list = w.ravi.saves("music").read_here(LIST).unwrap().unwrap();
    for _ in 0..2 {
        w.ravi.saves("music").keep_here(LIST, &list).unwrap();
        send(&w.ravi, &home).unwrap();
        refresh(&w.ann, &home, &lib(&w.ann)).unwrap();
        assert_eq!((title(&w.ann, &rope), title(&w.ann, &harbour).unwrap().1), (Some(("Rope, mine".into(), true)), true));
    }

    // the song came whole, and no second copy of it stays on his device
    assert!(plays(&w.ann) && plays(&w.ravi));
    let left = |k: &str| std::fs::read_dir(w.ravi.dir.join("music/out").join(&home).join(k).join("files")).map_or(0, |d| d.count());
    assert_eq!((left("o"), left("c"), left("art")), (0, 0, 0));

    // a slow service: the next change waits for it no more than the first
    w.way.to(1_500);
    named(&w.ravi, &rope, "Rope, slowly");
    w.way.to(0);
    send(&w.ravi, &home).unwrap();
    refresh(&w.ann, &home, &lib(&w.ann)).unwrap();
    for d in [&w.ann, &w.ravi] {
        assert_eq!((title(d, &rope), title(d, &harbour).unwrap().1, title(d, &lantern).unwrap().0), (Some(("Rope, slowly".into(), true)), true, "Lantern, ann's".into()));
    }

    // taken off in between: told once, and nothing of it is left waiting
    w.way.to(GONE);
    named(&w.ravi, &lantern, "Lantern, ravi's");
    let person = hex::encode(w.ravi.account_key().unwrap());
    w.org(json!({ "do": "remove", "id": home, "person": person, "pin": PIN }));
    assert!(send(&w.ravi, &home).is_err());
    assert_eq!(not_sent(&w.ravi), nothing);
    w.way.to(0);
    // keys on their way are no refusal
    crate::music_family::tests::FAILS.with(|f| *f.borrow_mut() = Some(commonty_app_device::away::not_yet("the keys are on their way")));
    assert!(send(&w.ravi, &home).is_err());
    assert_eq!((not_sent(&w.ravi), title(&w.ravi, &lantern).unwrap().0), (nothing.clone(), "Lantern, ravi's".into()));
    send(&w.ravi, &home).unwrap();
    assert_eq!(not_sent(&w.ravi), json!({ "refused": [{ "song": "Lantern, ravi's", "what": "edit" }], "full": false }));
    assert_eq!(title(&w.ravi, &lantern).unwrap().0, "Lantern, ann's");
    seen(&w.ravi).unwrap();
    assert_eq!(not_sent(&w.ravi), nothing);
    refresh(&w.ann, &home, &lib(&w.ann)).unwrap();
    assert_eq!(title(&w.ann, &lantern).unwrap().0, "Lantern, ann's");
}
