//! What commonty-storage-net promises its dependents: requests and answers
//! signed at both ends, so a changed, replayed or misdirected frame is
//! refused; a box serves an owner's space to its owner alone and answers
//! any junk with a signed refusal; a remote box is a PieceStore.

use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore, Scoped};
use commonty_storage::keys::{KeySigner, Keys};
use commonty_storage_net::config::owner_signer;
use commonty_storage_net::remote::{parse_spec, spec, RemoteStore, Route};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::direct;
use commonty_storage_net::wire::{
    hex, names_body, names_of, now, request_id, unhex32, unhex_vec, Answer, Op, Request, Status,
};
use ed25519_dalek::SigningKey;
use std::sync::Arc;

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

struct Box1 {
    _dir: tempfile::TempDir,
    keys: Keys,
    disk: Arc<DirStore>,
    server: Arc<PieceServer>,
}

fn box1() -> Box1 {
    let dir = tempfile::tempdir().unwrap();
    let keys = Keys::from_master([42; 32]);
    let disk = Arc::new(DirStore::create(&dir.path().join("box")).unwrap());
    let server = Arc::new(PieceServer::new(disk.clone(), key(10), &[keys.owner()], &[], &[], 1 << 30));
    Box1 { _dir: dir, keys, disk, server }
}

// a request as a device sends it, and the box's answer opened
fn ask(b: &Box1, signer: &dyn KeySigner, mut req: Request) -> Answer {
    // signed after the second the box started, as a fresh request is
    let frame = req.seal(signer, now() + 1).unwrap();
    let id = request_id(&frame).unwrap();
    Answer::open(&b.server.handle(&frame), &b.server.key(), &id).unwrap()
}

fn owned(b: &Box1, name: &str) -> String {
    format!("{}{name}", owner_prefix(&b.keys.owner()))
}

#[test]
fn a_sealed_request_opens_with_its_fields_and_signer() {
    let me = key(1);
    let mut req = Request::new(Op::Range, "pieces/ab/x", 5, 10, [7; 32], b"body".to_vec());
    let frame = req.seal(&me, 1_000).unwrap();
    let (back, id) = Request::open(&frame).unwrap();
    assert_eq!(back, req);
    assert_eq!(back.from, me.verifying_key().to_bytes());
    assert_eq!(back.time, 1_000);
    assert_eq!(id, request_id(&frame).unwrap());
}

#[test]
fn a_request_changed_on_the_way_is_refused_never_a_panic() {
    let mut req = Request::new(Op::Put, "index/1", 0, 0, [7; 32], b"some body".to_vec());
    let frame = req.seal(&key(1), 1_000).unwrap();
    for at in 0..frame.len() {
        let mut bent = frame.clone();
        bent[at] ^= 0x40;
        assert!(Request::open(&bent).is_err(), "byte {at}");
    }
    for n in 0..frame.len() {
        assert!(Request::open(&frame[..n]).is_err(), "{n} bytes");
    }
}

#[test]
fn an_answer_opens_only_from_its_box_for_its_request() {
    let boxk = key(2);
    let me = boxk.verifying_key().to_bytes();
    let frame = Answer::ok(b"blob".to_vec()).seal(&boxk, &[3; 32]);
    assert_eq!(Answer::open(&frame, &me, &[3; 32]).unwrap(), Answer::ok(b"blob".to_vec()));
    assert!(Answer::open(&frame, &me, &[4; 32]).is_err());
    assert!(Answer::open(&frame, &key(5).verifying_key().to_bytes(), &[3; 32]).is_err());
    for at in 0..frame.len() {
        let mut bent = frame.clone();
        bent[at] ^= 0x40;
        assert!(Answer::open(&bent, &me, &[3; 32]).is_err(), "byte {at}");
    }
    for n in 0..frame.len() {
        assert!(Answer::open(&frame[..n], &me, &[3; 32]).is_err(), "{n} bytes");
    }
}

#[test]
fn a_box_answers_any_junk_with_a_signed_refusal() {
    let b = box1();
    let me = b.server.key();
    let mut junk = vec![vec![], vec![0; 3], vec![0xff; 100], b"CSQ1".to_vec()];
    let mut s = 1u64;
    for len in [10, 77, 500, 4096] {
        junk.push((0..len).map(|_| { s = s.wrapping_mul(6364136223846793005).wrapping_add(1); (s >> 33) as u8 }).collect());
    }
    for frame in junk {
        let ans = Answer::open(&b.server.handle(&frame), &me, &[0; 32]).unwrap();
        assert_eq!(ans.status, Status::Bad);
    }
}

#[test]
fn the_owner_stores_and_reads_back_in_its_own_space() {
    let b = box1();
    let owner = owner_signer(&b.keys);
    let me = b.server.key();
    let name = owned(&b, "index/1");
    let put = ask(&b, &owner, Request::new(Op::Put, &name, 0, 0, me, b"sealed index".to_vec()));
    assert_eq!(put.status, Status::Ok);
    let got = ask(&b, &owner, Request::new(Op::Get, &name, 0, 0, me, vec![]));
    assert_eq!(got, Answer::ok(b"sealed index".to_vec()));
    let space = Scoped::new(b.disk.clone(), &b.keys.owner());
    assert_eq!(space.get("index/1").unwrap(), b"sealed index");
}

#[test]
fn a_stranger_a_replay_and_a_frame_for_another_box_are_refused() {
    let b = box1();
    let owner = owner_signer(&b.keys);
    let me = b.server.key();
    let name = owned(&b, "index/2");
    let stranger = ask(&b, &key(50), Request::new(Op::Put, &name, 0, 0, me, b"x".to_vec()));
    assert_eq!(stranger.status, Status::Refused);
    let peek = ask(&b, &key(50), Request::new(Op::Get, &owned(&b, "index/1"), 0, 0, me, vec![]));
    assert_ne!(peek.status, Status::Ok);

    let mut req = Request::new(Op::Put, &name, 0, 0, me, b"x".to_vec());
    let frame = req.seal(&owner, now() + 1).unwrap();
    let id = request_id(&frame).unwrap();
    assert_eq!(Answer::open(&b.server.handle(&frame), &me, &id).unwrap().status, Status::Ok);
    assert_eq!(Answer::open(&b.server.handle(&frame), &me, &id).unwrap().status, Status::Stale);

    let elsewhere = ask(&b, &owner, Request::new(Op::Put, &owned(&b, "index/3"), 0, 0, [1; 32], b"x".to_vec()));
    assert_eq!(elsewhere.status, Status::Refused);
    assert!(!Scoped::new(b.disk.clone(), &b.keys.owner()).exists("index/3").unwrap());
}

#[test]
fn a_remote_box_is_a_piece_store_over_the_network() {
    let b = box1();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    rt.spawn(direct(listener, b.server.clone(), key(10)));
    let remote = RemoteStore::new(
        b.server.key(),
        Arc::new(owner_signer(&b.keys)),
        vec![Route::Direct(format!("http://{addr}"))],
    );
    let space = Scoped::new(Arc::new(remote), &b.keys.owner());
    space.put("index/r", b"over the wire").unwrap();
    assert_eq!(space.get("index/r").unwrap(), b"over the wire");
    assert_eq!(space.get_range("index/r", 5, 3).unwrap(), b"the");
    assert!(space.exists("index/r").unwrap());
    assert_eq!(space.list("index/").unwrap(), vec!["index/r".to_string()]);
    space.delete("index/r").unwrap();
    assert!(!space.exists("index/r").unwrap());
    // another key at that address cannot answer for this box
    let liar = RemoteStore::new(
        key(11).verifying_key().to_bytes(),
        Arc::new(owner_signer(&b.keys)),
        vec![Route::Direct(format!("http://{addr}"))],
    );
    assert!(liar.exists("index/r").is_err());
    rt.shutdown_background();
}

#[test]
fn box_specs_round_trip_and_junk_is_refused() {
    let k = [9; 32];
    let routes = vec![
        Route::Direct("http://10.0.0.2:7000".into()),
        Route::Relay("https://relay.example".into()),
    ];
    assert_eq!(parse_spec(&spec(&k, &routes)), Some((k, routes)));
    for bad in ["", "/srv/box", "net:", "net:zz", &format!("net:{}?nope=1", hex(&k)), &format!("net:{}", hex(&k))] {
        assert_eq!(parse_spec(bad), None, "{bad}");
    }
}

#[test]
fn hex_and_name_lists_round_trip() {
    let k = [0x5a; 32];
    assert_eq!(unhex32(&format!(" {} ", hex(&k))), Some(k));
    assert_eq!(unhex32("abc"), None);
    assert_eq!(unhex_vec(&hex(b"\x00\x01\xff")), Some(vec![0, 1, 0xff]));
    assert_eq!(unhex_vec("abc"), None);
    assert_eq!(unhex_vec("zz"), None);
    let names = vec!["stripes/a".to_string(), "stripes/b".to_string()];
    assert_eq!(names_of(&names_body(&names)), names);
    assert!(names_of(&names_body(&[])).is_empty());
}
