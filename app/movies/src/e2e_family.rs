//! A family library's film converted on a member's own box, headless: the
//! users service, two members' devices and three boxes behind its gate. The
//! box reads the film with what the member's device sends it, writes nothing,
//! and once the member is out of the family it is given nothing.
use crate::movies::MoviesExt;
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
use commonty_movies_convert::order::{self, Kind, Order};
use commonty_storage::boxes::DirStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage_net::convert::{Convert, Others, Stores};
use commonty_storage_net::remote::{parse_spec, spec, RemoteStore, Route};
use commonty_storage_net::server::PieceServer;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::Arc;

fn files(dir: &Path) -> Vec<(std::path::PathBuf, u64)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()) {
        if e.path().is_dir() { out.extend(files(&e.path())) } else { out.push((e.path(), e.metadata().unwrap().len())) }
    }
    out.sort();
    out
}

#[test]
fn a_family_film_is_read_on_a_members_own_box_until_they_leave() {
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
            transport: Arc::new(Http::new(&url)),
            owner: Some(owner_key),
            admins: vec![admin_public.clone()],
            boxes: vec![],
            mail_url: None,
            mail_keys: vec![],
            names_key: Some(names_key),
            users_url: None,
            storage_url: None,
            storage_key: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        }, None, None);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        d
    };
    let (ann, ravi) = (signed_up("ann"), signed_up("ravi"));

    // three boxes, both people's storage on them, each behind the gate
    let mut servers = Vec::new();
    let boxes: Vec<BoxRec> = (1..=3u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let store = Arc::new(DirStore::create(&tmp.path().join(format!("box{n}"))).unwrap());
        let server = Arc::new(PieceServer::new(store, key.clone(), &[ann.test_storage_root(), ravi.test_storage_root()], &[], &[], 1 << 30)
            .with_shared(Arc::new(box_gate(public, owner_key, names_key, &url))));
        servers.push(server.clone());
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let addr = listener.local_addr().unwrap();
        rt.spawn(commonty_storage_net::service::direct(listener, server, key));
        BoxRec { place: place_id(&public), path: spec(&public, &[Route::Direct(format!("http://{addr}"))]), region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for d in [&ann, &ravi] {
        d.with_client_mut(|c| {
            for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            c.sync().map(|_| ()).map_err(|e| e.to_string())
        }).unwrap();
    }

    // ann's family, ravi in it, and a film of three chunks added by her
    let org = |d: &Device, v: Value| d.org(&serde_json::from_value::<Org>(v).unwrap());
    let family = org(&ann, json!({ "do": "found", "name": "acme", "kind": "family" })).unwrap()["id"].as_str().unwrap().to_string();
    let v = org(&ann, json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN })).unwrap();
    let ravi_key = v["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap()["key"].as_str().unwrap().to_string();
    ann.movies(&json!({ "do": "setUp", "space": family })).unwrap();
    // ravi's first look: from it on he can be given the library's keys
    let _ = ravi.movies(&json!({ "do": "refresh", "space": family }));
    let film = tmp.path().join("Quiet Test (2024).mkv");
    let bytes: Vec<u8> = (0..2_500_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    std::fs::write(&film, &bytes).unwrap();
    ann.movies_import_picked(vec![film], false).unwrap();
    ann.movies_import_run(&json!({ "titles": [{ "at": 0 }], "space": family })).unwrap();
    let st = ann.movies_import_state();
    assert_eq!((st["done"].as_u64(), st["errors"].as_array().map(Vec::len)), (Some(1), Some(0)), "{st}");

    // ravi's device finds it, and makes the order for his box
    let home = ravi.movies(&json!({ "do": "refresh", "space": family })).unwrap();
    let title = home["films"][0].as_str().unwrap_or_else(|| panic!("{home}"));
    let video = home["film"][title]["id"].as_str().unwrap().to_string();
    let (name, skip, total, container) = ravi.movie_stored(&video).unwrap();
    assert_eq!((total, container.as_str()), (bytes.len() as u64, "mkv"));
    let me = parse_spec(&boxes[0].path).unwrap().0;
    let wire = |nonce: u8, file: Vec<u8>| ravi.with_client(|c| {
        let key = c.device_key();
        let o = Order { to: me, owner: c.access().owner.unwrap(), device: key.public(), at: commonty_app_device::device::now(), nonce: [nonce; 16],
            container: container.clone(), from_ms: 0, height: 720, kbps: 2500, copy: 0, burn: order::NO_BURN, skip, total, space: true, file };
        Ok(o.encode(&key.sign(&o.signed_bytes())))
    }).unwrap();
    let file = ravi.movie_for_a_box(&family, &name).unwrap();

    // his box: it reads the others as the service has them, and hands the
    // film to a converter that gives it back as it came
    let sock = tmp.path().join("convert.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    std::thread::spawn(move || for s in listener.incoming() {
        let mut r = std::io::BufReader::new(s.as_ref().unwrap().try_clone().unwrap());
        let mut w = s.unwrap();
        let _ = order::read_frame(&mut r);
        let mut at = 0u64;
        while at < total {
            order::write_frame(&mut w, Kind::Range, &order::range_body(1, at, 1 << 20)).unwrap();
            match order::read_frame(&mut r) {
                Ok(Some((Kind::Bytes, b))) => {
                    let got = order::split_id(&b).unwrap().1;
                    at += got.len() as u64;
                    order::write_frame(&mut w, Kind::Piece, got).unwrap();
                }
                Ok(Some((_, b))) => { let _ = order::write_frame(&mut w, Kind::Fail, &b[4..]); break; }
                _ => break,
            }
        }
        if at == total { let _ = order::write_frame(&mut w, Kind::End, b""); }
    });
    let ways: Vec<_> = boxes[1..].iter().map(|b| parse_spec(&b.path).unwrap()).collect();
    let others: Others = Arc::new(move |signer| ways.iter().map(|(k, r)| (*k, Arc::new(RemoteStore::new(*k, signer.clone(), r.clone())) as _)).collect());
    let stores: Stores = Arc::new(|_| panic!("the person's own storage is not read for a family film"));
    let conv = Convert::new(me, sock.clone(), vec![servers[0].clone()], stores.clone(), others);
    // the same with one other box, and that one behind no gate: a chunk takes
    // two boxes, so this box's own disk has to give its piece
    let two = parse_spec(&boxes[1].path).unwrap().0;
    let bare = servers[1].store.clone();
    let alone = Convert::new(me, sock, vec![servers[0].clone()], stores, Arc::new(move |_| vec![(two, bare.clone() as _)]));
    let run = |conv: &Arc<Convert>, wire: Vec<u8>| {
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let c = conv.clone();
        let work = std::thread::spawn(move || c.serve_order(&wire, commonty_app_device::device::now(), &tx));
        let mut out = Vec::new();
        let mut last = None;
        while let Some((k, b)) = rx.blocking_recv() {
            if k == Kind::Piece { out.extend_from_slice(&b) } else { last = Some((k, String::from_utf8_lossy(&b).into_owned())) }
        }
        (work.join().unwrap(), out, last)
    };
    let before: Vec<_> = (1..=3).map(|n| files(&tmp.path().join(format!("box{n}")))).collect();
    let (ok, out, last) = run(&conv, wire(1, file.clone()));
    ok.unwrap();
    assert_eq!(last, Some((Kind::End, String::new())));
    assert!(out == bytes, "the box read another film than was added");
    assert!(run(&alone, wire(2, file.clone())).1 == bytes, "two boxes give the film");
    let after: Vec<_> = (1..=3).map(|n| files(&tmp.path().join(format!("box{n}")))).collect();
    assert_eq!(before, after, "converting changed what the boxes hold");

    // out of the family: his device has nothing to send, and what it sent
    // before opens nothing now, on his own box's disk either
    org(&ann, json!({ "do": "remove", "id": family, "person": ravi_key, "pin": PIN })).unwrap();
    assert!(ravi.movie_for_a_box(&family, &name).is_err());
    for (n, conv) in [(3, &conv), (4, &alone)] {
        let (_, out, last) = run(conv, wire(n, file.clone()));
        assert!(out.is_empty(), "{} bytes of the film after he left", out.len());
        assert_eq!(last.map(|l| l.0), Some(Kind::Fail));
    }
}
