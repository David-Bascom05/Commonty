//! A photo stored before chunk keys, put into an album through the app's own
//! path: a users service, two boxes, the person's devices and another member's.
use crate::prelude::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::*;
use commonty_app_keystore::FileStore;
use commonty_app_org::prelude::*;
use commonty_storage::{catalog::BoxRec, client::Client, crypto, stripe::hex};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use zeroize::Zeroizing;

// every chunk sealed under the generation's key, as it was before chunk keys
fn before_chunk_keys(c: &mut Client, cache: &Path) {
    let gen = c.ring().current().1.data;
    let naming = *c.ring().naming();
    for (&b, rec) in &c.cat.bundles.clone() {
        let (old, mut new) = (std::fs::read(cache.join(hex(&b))).unwrap(), Vec::new());
        for (n, r) in rec.chunks.iter().enumerate() {
            let mut loc = c.cat.chunks[&r.id];
            let mut sealed = old[loc.offset as usize..][..loc.sealed as usize].to_vec();
            let mut plain = vec![0; loc.plain as usize];
            crypto::open_chunk(&loc.key.unwrap(), &naming, &r.id, &mut sealed, &mut plain).unwrap();
            let sealed = crypto::seal_chunk(&gen, &r.id, &plain).unwrap();
            (loc.key, loc.offset, loc.sealed) = (None, new.len() as u64, sealed.len() as u32);
            new.extend_from_slice(&sealed);
            c.cat.chunks.insert(r.id, loc);
            c.cat.bundles.get_mut(&b).unwrap().chunks[n].len = sealed.len() as u64;
        }
        std::fs::write(cache.join(hex(&b)), &new).unwrap();
        c.cat.bundles.get_mut(&b).unwrap().len = new.len() as u64;
    }
    c.save().unwrap();
}

// whether the boxes take pieces; everything else they take
fn takes_pieces(dir: &Path, yes: bool) {
    for e in std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.path().is_dir()) {
        let p = e.path();
        if p.components().any(|c| c.as_os_str() == "pieces") {
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(if yes { 0o755 } else { 0o555 })).unwrap();
        }
        takes_pieces(&p, yes);
    }
}

// a folder of a box's pieces
fn pieces_folder(dir: &Path) -> Option<std::path::PathBuf> {
    std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).find_map(|p| {
        if p.file_name().is_some_and(|n| n == "pieces") { Some(p) } else { pieces_folder(&p) }
    })
}

#[test]
fn a_photo_from_before_chunk_keys_goes_into_an_album() {
    crate::register();
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let device = |name: &str, boxes: &[BoxRec]| {
        let dir = tmp.path().join(name);
        Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Http::new(&url)),
            owner: Some(owner_key),
            admins: vec![admin_public.clone()],
            boxes: boxes.to_vec(),
            mail_url: None,
            mail_keys: vec![],
            names_key: Some(names_key),
            users_url: None,
            storage_url: None,
            storage_key: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        }, None, None)
    };
    let signed_up = |name: &str| {
        let d = device(name, &[]);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        let recovery = d.test_sign_up(pin()).unwrap().recovery.unwrap();
        (d, recovery)
    };
    let (ann, recovery) = signed_up("ann");
    let (ravi, _) = signed_up("ravi");

    // the photo, before a box is known: nothing of it has gone up yet
    let img = image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([x as u8, y as u8, (x * y) as u8]));
    let mut photo = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut photo).encode_image(&img).unwrap();
    let id = ann.photos_add(vec![("lake.jpg".into(), photo.clone(), 1_700_000_000)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    let cache = tmp.path().join("ann").join(commonty_app_device::device::STORAGE).join("cache");
    ann.with_client_mut(|c| { before_chunk_keys(c, &cache); Ok(()) }).unwrap();

    // two boxes of ann's; ravi's device knows them as the album names them
    let boxes: Vec<BoxRec> = (1..=2u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, ann.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for d in [&ann, &ravi] {
        d.with_client_mut(|c| {
            for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }
    let sync = |d: &Device| d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string()));
    sync(&ann).unwrap();
    let on_boxes = |yes: bool| {
        for n in 1..=2 { takes_pieces(&tmp.path().join(format!("box{n}")), yes) }
        // the refusal is the folders' modes, which root does not meet: said
        // here, not as some later step that does not hold
        if !yes {
            let probe = pieces_folder(&tmp.path().join("box1")).expect("a box with pieces").join(".probe");
            if std::fs::write(&probe, b"").is_ok() {
                let _ = std::fs::remove_file(&probe);
                panic!("the boxes still take pieces: this test makes them refuse with folder modes, which root ignores; run it as an ordinary user");
            }
        }
    };
    // as stored (an original is kept packed)
    let read = |d: &Device| d.with_client(|c| {
        let name = c.list().into_iter().map(|f| f.path).find(|p| p.starts_with("photos/o/")).ok_or("not listed")?;
        c.get(&name).map_err(|e| e.to_string())
    });
    let stored = read(&ann).unwrap();
    let reads = |d: &Device| read(d).map(|b| b == stored);
    let another = |name: &str| {
        let d = device(name, &boxes);
        d.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery.clone()), pin: pin() }).unwrap();
        d
    };

    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let family = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    let album = ann.photos(&json!({ "do": "sharedNew", "org": family, "name": "Lake" })).unwrap()["album"].as_str().unwrap().to_string();
    let people = org(json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN }));
    assert_eq!(people["people"].as_array().unwrap().len(), 2);
    let add = |d: &Device| d.photos(&json!({ "do": "sharedAdd", "album": album, "ids": [id] }));

    // ravi's first look: from it on he can be given the album's keys
    assert!(ravi.photos(&json!({ "do": "sharedSync", "album": album })).is_err());

    // the boxes take no pieces: not in the album, and where it was
    on_boxes(false);
    assert!(add(&ann).is_err());
    let _ = sync(&ann);
    assert_eq!(reads(&another("tablet")), Ok(true));
    // the app stopped there and started again
    drop(ann);
    let ann = device("ann", &boxes);
    ann.unlock(Some(PIN)).unwrap();
    on_boxes(true);
    let shown = add(&ann).unwrap();
    assert_eq!(shown["entries"].as_array().unwrap().len(), 1);
    ann.with_client(|c| {
        let name = c.list().into_iter().map(|f| f.path).find(|p| p.starts_with("photos/o/")).unwrap();
        assert!(c.own_keys(&name, &mut Default::default()).unwrap().is_none());
        Ok(())
    }).unwrap();
    drop(ann);

    // without that device: its person's other one, and the album's member
    assert_eq!(reads(&another("phone")), Ok(true));
    let seen = ravi.photos(&json!({ "do": "sharedSync", "album": album })).unwrap();
    assert_eq!(seen["entries"][0]["id"], id);
    let token = ravi.photos(&json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    assert!(ravi.photo_bytes(&format!("/{token}/a/{album}/o/{id}")).unwrap().0 == photo);

    // and that device with no box in reach
    rt.shutdown_background();
    let ann = device("ann", &boxes);
    ann.unlock(Some(PIN)).unwrap();
    assert_eq!(reads(&ann), Ok(true));
}

// What members see is never said to have failed: whichever write on this
// device finds no room, a shared change either fails with nothing changed, or
// succeeds and says when this device could not keep its copy
#[test]
fn a_shared_change_members_see_is_never_said_to_have_failed() {
    crate::register();
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let dir = tmp.path().join("ann");
    let ann = Device::with_parts(&dir, Box::new(FileStore::new(dir.join("keys"))), Config {
        transport: Arc::new(Http::new(&url)), owner: Some(owner_key), admins: vec![admin_public.clone()], boxes: vec![],
        mail_url: None, mail_keys: vec![], names_key: Some(names_key), users_url: None, storage_url: None, storage_key: None,
        transport_relays: Vec::new(), domain: "commonty.org".into(),
    }, None, None);
    let secret = new_secret().unwrap();
    users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    ann.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: "ann".into() }).unwrap();
    ann.test_sign_up(pin()).unwrap();
    let boxes: Vec<BoxRec> = (1..=2u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, ann.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ann.with_client_mut(|c| {
        for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
        ann.net.connect(c);
        Ok(())
    }).unwrap();
    let img = image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8, y as u8, 3]));
    let mut photo = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut photo).encode_image(&img).unwrap();
    let id = ann.photos_add(vec![("lake.jpg".into(), photo, 1_700_000_000)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let family = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    let album = ann.photos(&json!({ "do": "sharedNew", "org": family, "name": "Lake" })).unwrap()["album"].as_str().unwrap().to_string();
    let count = || ann.photos(&json!({ "do": "sharedSync", "album": album })).unwrap()["entries"].as_array().unwrap().len();
    let ask = |v: Value| ann.photos(&v);
    // something blurred in it: asked first, as members see it whole
    let blur = json!({ "markup": [{ "kind": "blur", "rect": { "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5 }, "size": 0.02 }] });
    ask(json!({ "do": "edit", "id": id, "recipe": blur })).unwrap();
    assert_eq!(ask(json!({ "do": "sharedAdd", "album": album, "ids": [id] })).unwrap(), json!({ "blurred": 1 }));
    assert_eq!(count(), 0);
    ask(json!({ "do": "sharedAdd", "album": album, "ids": [id], "whole": true })).unwrap();
    assert_eq!(count(), 1);
    ask(json!({ "do": "sharedRemove", "album": album, "ids": [id] })).unwrap();
    ask(json!({ "do": "edit", "id": id, "recipe": null, "over": blur, "seen": [blur] })).unwrap();
    // once with room, so what goes up once has gone up
    ask(json!({ "do": "sharedAdd", "album": album, "ids": [id] })).unwrap();
    ask(json!({ "do": "sharedRemove", "album": album, "ids": [id] })).unwrap();

    let full = Arc::new(commonty_storage::boxes::Faults::default());
    let filled = |n: u64, v: Value| {
        ann.with_client_mut(|c| { c.faults = Some(full.clone()); Ok(()) }).unwrap();
        full.crash_after(n);
        let r = ask(v);
        full.disarm();
        ann.with_client_mut(|c| { c.faults = None; Ok(()) }).unwrap();
        r
    };
    let mut told = 0;
    for n in 0..200 {
        let r = filled(n, json!({ "do": "sharedAdd", "album": album, "ids": [id] }));
        let seen = count();
        match &r {
            Err(e) => assert_eq!(seen, 0, "members see it and it was said to have failed, write {n}: {e}"),
            Ok(v) => assert_eq!(seen, 1, "write {n}: {v}"),
        }
        if seen == 1 { ask(json!({ "do": "sharedRemove", "album": album, "ids": [id] })).unwrap(); }
        match r {
            Ok(v) if v["unkept"].is_string() => told += 1,
            Ok(_) => break,
            Err(_) => {}
        }
    }
    assert!(told > 0, "no write failed after the change was made");
}

// The users service as it is, but one record's changes hold one that this
// version cannot read
struct Newer {
    http: Http,
    record: Arc<std::sync::Mutex<String>>,
}

impl commonty_accounts::transport::Transport for Newer {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<commonty_accounts::transport::Answer, String> {
        let mut answer = self.http.call(method, path, body)?;
        let of = serde_json::from_slice::<Value>(body).ok().and_then(|b| b["record"].as_str().map(String::from)).unwrap_or_default();
        if path == "/v1/access/read" && of == *self.record.lock().unwrap() {
            let mut v: Value = serde_json::from_slice(&answer.body).unwrap();
            for c in v["changes"].as_array_mut().unwrap() {
                c["op"] = json!(r#"{"do":"somethingNew"}"#);
            }
            answer.body = v.to_string().into_bytes();
        }
        Ok(answer)
    }
}

// Two families, and the record of one cannot be read here: the other's album
// is still looked after and its live feed followed, whichever is listed first;
// and the upkeep says what it could not do
#[test]
fn a_space_that_cannot_be_read_never_stops_the_others_upkeep() {
    crate::register();
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let newer = Arc::new(std::sync::Mutex::new(String::new()));
    let device = |boxes: &[BoxRec]| {
        let dir = tmp.path().join("ann");
        Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Newer { http: Http::new(&url), record: newer.clone() }), owner: Some(owner_key), admins: vec![admin_public.clone()], boxes: boxes.to_vec(),
            mail_url: None, mail_keys: vec![], names_key: Some(names_key), users_url: None, storage_url: None, storage_key: None,
            transport_relays: Vec::new(), domain: "commonty.org".into(),
        }, None, None)
    };
    let ann = device(&[]);
    let secret = new_secret().unwrap();
    users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    ann.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: "ann".into() }).unwrap();
    ann.test_sign_up(pin()).unwrap();
    let boxes: Vec<BoxRec> = (1..=2u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, ann.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ann.with_client_mut(|c| {
        for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
        ann.net.connect(c);
        Ok(())
    }).unwrap();
    let family = |name: &str| {
        let id = ann.org(&serde_json::from_value::<Org>(json!({ "do": "found", "name": name, "kind": "family" })).unwrap()).unwrap()["id"].as_str().unwrap().to_string();
        ann.photos(&json!({ "do": "sharedNew", "org": id, "name": "Lake" })).unwrap();
        id
    };
    let both = [family("oaks"), family("elms")];
    drop(ann);
    for (bad, good) in [(0, 1), (1, 0)] {
        // a start with nothing in hand, and the pass due at once
        *newer.lock().unwrap() = String::new();
        let ann = device(&boxes);
        ann.unlock(Some(PIN)).unwrap();
        *newer.lock().unwrap() = both[bad].clone();
        ann.feed.set_shared(Default::default());
        let _ = std::fs::remove_file(ann.dir.join("shared/maintenance-cycle.json"));
        let said = ann.shared_maintenance();
        let followed = |id: &str| ann.feed.readers().keys().any(|p| p.starts_with(&format!("s/{id}/")));
        assert!(followed(&both[good]), "the readable one: {said:?}");
        assert!(!followed(&both[bad]));
        assert!(said.is_err_and(|e| e.contains("access record")), "what could not be done is said");
    }
}

// An album somebody else shares is new to a member once; one's own, and what
// was there before this device had a list of them, never
#[test]
fn an_album_shared_with_somebody_is_new_to_them_once() {
    crate::register();
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let signed_up = |name: &str| {
        let dir = tmp.path().join(name);
        let d = Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Http::new(&url)), owner: Some(owner_key), admins: vec![admin_public.clone()], boxes: vec![],
            mail_url: None, mail_keys: vec![], names_key: Some(names_key), users_url: None, storage_url: None, storage_key: None,
            transport_relays: Vec::new(), domain: "commonty.org".into(),
        }, None, None);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        d
    };
    let (ann, ravi) = (signed_up("ann"), signed_up("ravi"));
    let boxes: Vec<BoxRec> = (1..=2u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, ann.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for d in [&ann, &ravi] {
        d.with_client_mut(|c| {
            for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let family = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    let share = |name: &str| ann.photos(&json!({ "do": "sharedNew", "org": family, "name": name })).unwrap()["album"].as_str().unwrap().to_string();
    let old = share("Old");
    org(json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN }));
    // what a sync does with shared spaces, on both, until ravi reads `album`
    let reads = |album: &str| {
        for _ in 0..20 {
            for d in [&ravi, &ann, &ravi] { let _ = d.shared_maintenance(); }
            if ravi.photos(&json!({ "do": "sharedSync", "album": album })).is_ok() { return; }
            let _ = ann.photos(&json!({ "do": "sharedSync", "album": album }));
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("ravi never read the album");
    };
    reads(&old);
    assert_eq!(ravi.shared_new().unwrap(), [], "there before the first list");
    let lake = share("Lake");
    reads(&lake);
    let new = crate::photos_albums::NewAlbum { album: lake, name: "Lake".into(), by: ann.account_key().unwrap() };
    assert_eq!(ravi.shared_new().unwrap(), [new]);
    assert_eq!(ravi.shared_new().unwrap(), []);
    assert_eq!(ann.shared_new().unwrap(), [], "one's own");
}
