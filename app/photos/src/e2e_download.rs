//! "Download everything" of a closed account with photos, a shared album and
//! files, from a device that has none of it yet: each file against what was
//! put in, by hash, and what cannot be read listed.
use crate::prelude::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::download::{MISSING, NOT_FINISHED};
use commonty_app_device::signin::Config;
use commonty_app_device::testing::*;
use commonty_app_keystore::FileStore;
use commonty_app_org::prelude::*;
use commonty_storage::{catalog::BoxRec, stripe::hex};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use zeroize::Zeroizing;

const TAKEN: i64 = 1_700_000_000;

fn jpeg(seed: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([(x + seed) as u8, (y * seed) as u8, (x * y) as u8]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}

// every file under `dir`, by its path in it: its hash
fn hashes(dir: &Path) -> BTreeMap<String, String> {
    fn walk(top: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(top, &p, out);
            } else {
                out.insert(p.strip_prefix(top).unwrap().to_str().unwrap().into(), hash(&std::fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn hash(b: &[u8]) -> String { blake3::hash(b).to_hex().to_string() }

// the pieces of these bundles gone from a box; how many
fn lose(dir: &Path, bundles: &[String]) -> usize {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).map(|p| {
        if p.is_dir() { return lose(&p, bundles); }
        let is = p.components().any(|c| c.as_os_str() == "pieces") && bundles.iter().any(|b| p.to_str().unwrap().contains(b.as_str()));
        if is { std::fs::remove_file(&p).unwrap(); }
        usize::from(is)
    }).sum()
}

#[test]
fn everything_is_downloaded_as_it_was_given_and_what_is_missing_is_listed() {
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
        Device::with_parts(&dir, Box::new(FileStore::new(dir.join("keys"))), Config {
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
    let boxes: Vec<BoxRec> = (1..=2u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box_for(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, &[ann.test_storage_root(), ravi.test_storage_root()], gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    for d in [&ann, &ravi] {
        d.with_client_mut(|c| {
            for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }
    let sync = |d: &Device| d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
    let add = |d: &Device, name: &str, b: &[u8]| {
        let added = d.photos_add(vec![(name.into(), b.to_vec(), TAKEN)]).unwrap();
        added[0]["id"].as_str().unwrap_or_else(|| panic!("{name}: {added}")).to_string()
    };

    // the photo that will not read, in a bundle its record is not in
    let hurt = add(&ann, "hurt.jpg", &jpeg(9));
    sync(&ann);
    let bundles: Vec<String> = ann.with_client(|c| {
        let l = c.list().into_iter().find(|l| l.name.starts_with("photos/o/")).unwrap();
        let v = c.cat.index.versions.iter().find(|v| v.id == l.version).unwrap();
        Ok(c.cat.manifests[&v.content].iter().map(|r| hex(&c.cat.chunks[&r.id].bundle)).collect())
    }).unwrap();
    ann.photos(&json!({ "do": "caption", "id": hurt, "text": "the lake" })).unwrap();

    let (lake, again, dinner, turned, theirs) = (jpeg(1), jpeg(2), jpeg(3), jpeg(4), jpeg(5));
    let lake_id = add(&ann, "lake.jpg", &lake);
    add(&ann, "lake.jpg", &again);
    add(&ann, "dinner 19:30.jpg", &dinner);
    let turned_id = add(&ann, "turned.jpg", &turned);
    ann.photos(&json!({ "do": "edit", "id": turned_id, "recipe": { "turns": 1 } })).unwrap();
    ann.save_locked("notes/plan 1:2.txt", b"a plan").unwrap();
    sync(&ann);

    // an album they share, with a photo of theirs and one of ravi's
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let family = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    let album = ann.photos(&json!({ "do": "sharedNew", "org": family, "name": "Lake: 2023" })).unwrap()["album"].as_str().unwrap().to_string();
    org(json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN }));
    // ravi's first look: from it on he can be given the album's keys
    assert!(ravi.photos(&json!({ "do": "sharedSync", "album": album })).is_err());
    ann.photos(&json!({ "do": "sharedAdd", "album": album, "ids": [lake_id] })).unwrap();
    ravi.photos(&json!({ "do": "sharedSync", "album": album })).unwrap();
    let theirs_id = add(&ravi, "swim.jpg", &theirs);
    sync(&ravi);
    ravi.photos(&json!({ "do": "sharedAdd", "album": album, "ids": [theirs_id] })).unwrap();
    sync(&ann);

    // another device of ann's, which has shown the album before the close
    let phone = device("phone", &boxes);
    phone.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery.clone()), pin: pin() }).unwrap();
    for d in [&phone, &ann] { let _ = d.photos(&json!({ "do": "sharedSync", "album": album })); }
    phone.photos(&json!({ "do": "sharedSync", "album": album })).unwrap();
    ann.manage(&Manage::CloseAccount { recovery: Zeroizing::new(recovery.clone()), pin: pin() }).unwrap();
    drop(ann);
    let to = tmp.path().join("to");
    std::fs::create_dir(&to).unwrap();

    // all of it: done
    let whole = phone.download_everything(&to).unwrap();
    eprintln!("{whole:#?}\n{:#?}", hashes(&whole.folder));
    assert_eq!(whole.missing, Vec::<String>::new());
    let got = hashes(&whole.folder);
    let month = "Photos/2023/2023-11";
    let shared = "Photos/Shared albums/Lake_ 2023";
    let mut want = vec![
        (format!("{month}/hurt.jpg"), hash(&jpeg(9))),
        (format!("{month}/dinner 19_30.jpg"), hash(&dinner)),
        (format!("{month}/turned.jpg"), hash(&turned)),
        (format!("{shared}/lake.jpg"), hash(&lake)),
        (format!("{shared}/{}.jpg", &theirs_id[..12]), hash(&theirs)),
        ("notes/plan 1_2.txt".into(), hash(b"a plan")),
    ];
    for (path, h) in &want { assert_eq!(got.get(path), Some(h), "{path}"); }
    // two of one name are both there
    let mut lakes = [&got[&format!("{month}/lake.jpg")], &got[&format!("{month}/lake (2).jpg")]];
    let mut both = [&hash(&lake), &hash(&again)];
    lakes.sort();
    both.sort();
    assert_eq!(lakes, both);
    // the edited picture beside its original, turned
    let edited = std::fs::read(whole.folder.join(month).join("turned (edited).jpg")).unwrap();
    let edited = image::load_from_memory(&edited).unwrap();
    assert_eq!((edited.width(), edited.height()), (240, 320));
    for f in [format!("{month}/turned.jpg"), format!("{shared}/lake.jpg")] {
        assert_eq!(std::fs::metadata(whole.folder.join(&f)).unwrap().modified().unwrap(), UNIX_EPOCH + Duration::from_secs(TAKEN as u64), "{f}");
    }
    // nothing in a form only Commonty opens stands for a photo
    assert!(!got.keys().any(|p| p.starts_with("photos/o/") || p.starts_with("photos/p/")), "{got:?}");
    let whole_folder = whole.folder.clone();
    assert!(whole.said().done);

    // one photo's pieces lost on both boxes: a device that has not read it
    drop(phone);
    let lost: usize = (1..=2).map(|n| lose(&tmp.path().join(format!("box{n}")), &bundles)).sum();
    assert!(lost >= 2, "{lost}");
    let tablet = device("tablet", &boxes);
    tablet.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    let part = tablet.download_everything(&to).unwrap();
    eprintln!("{part:#?}");
    assert_ne!(part.folder, whole_folder, "beside the first");
    let got = hashes(&part.folder);
    want.remove(0);
    assert!(!got.contains_key(&format!("{month}/hurt.jpg")));
    // signed in after the close: it is given no shared keys, and says so
    want.retain(|(p, _)| !p.starts_with(shared));
    assert!(part.missing.iter().any(|m| m.starts_with("A shared album of family: ")), "{:?}", part.missing);
    for (path, h) in &want { assert_eq!(got.get(path), Some(h), "{path}"); }
    assert!(part.missing.iter().any(|m| m.starts_with(&format!("{month}/hurt.jpg: "))), "{:?}", part.missing);
    let list = std::fs::read_to_string(part.folder.join(MISSING)).unwrap();
    assert!(part.missing.iter().all(|m| list.contains(m.as_str())), "{list}");
    assert!(!part.folder.join(NOT_FINISHED).exists());
    let said = part.said();
    assert!(!said.done && said.pending.unwrap().starts_with("Not everything was saved") && !said.missing.is_empty());
    // not waiting for the devices' connections to end
    rt.shutdown_background();
}
