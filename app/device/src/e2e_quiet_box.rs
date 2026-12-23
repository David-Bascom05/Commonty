//! A box that goes silent: it takes a connection and answers nothing, as
//! over a bad network. Whatever waits on it, the app locks, unlocks and
//! saves as fast as without it
use crate::device::Device;
use crate::testing::*;
use commonty_accounts_worker::{local::serve, service::Service};
use commonty_app_authn::Fake;
use commonty_app_core::{commands::SignIn, lock::Why};
use commonty_storage::{boxes::DirStore, catalog::BoxRec};
use commonty_storage_net::removed::{RootGate, UsersLog, LOG_EVERY};
use commonty_storage_net::{remote, server::PieceServer};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

#[derive(Default)]
struct Line {
    quiet: AtomicBool,
    // requests held while quiet
    held: AtomicUsize,
}

// what one side sends, passed on; while quiet, kept until it is not
fn carry(mut from: TcpStream, mut to: TcpStream, line: Arc<Line>) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 64 * 1024];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            if line.quiet.load(Ordering::SeqCst) {
                line.held.fetch_add(1, Ordering::SeqCst);
                while line.quiet.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            if to.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = to.shutdown(std::net::Shutdown::Write);
    });
}

// the address of a line to `box_at` that `line` silences
fn line_to(box_at: std::net::SocketAddr, line: Arc<Line>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for near in listener.incoming().flatten() {
            let Ok(far) = TcpStream::connect(box_at) else { continue };
            carry(near.try_clone().unwrap(), far.try_clone().unwrap(), line.clone());
            carry(far, near, line.clone());
        }
    });
    at
}

// `f` on a thread of its own, finished within 5 s, or the box is let go and
// the test fails saying what waited for it
fn at_once<T: Send + 'static>(line: &Line, what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| {
        line.quiet.store(false, Ordering::SeqCst);
        panic!("{what} waited for a silent box")
    })
}

#[test]
fn a_silent_box_holds_up_no_lock_unlock_or_save() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");

    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let key = ed25519_dalek::SigningKey::from_bytes(&[11; 32]);
    let gate = Arc::new(RootGate::new(Box::new(UsersLog::new(&url, owner, vec![admin_public.clone()])), LOG_EVERY));
    let disk = Arc::new(DirStore::create(&tmp.path().join("box")).unwrap());
    let server = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30).with_roots(gate.clone()));
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let box_at = listener.local_addr().unwrap();
    rt.spawn(commonty_storage_net::service::direct(listener, server, key.clone()));
    let line = Arc::new(Line::default());
    let public = key.verifying_key().to_bytes();
    let spec = remote::spec(&public, &[remote::Route::Direct(line_to(box_at, line.clone()))]);
    let boxes = vec![BoxRec { place: commonty_storage_net::config::place_id(&public), path: spec, region: "r".into(), home: "h".into(), name: "box".into() }];
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));

    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes,
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let d = Arc::new(w.device("phone"));
    d.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    // the box's copy of the log: read now, without the account
    gate.refresh(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs());
    d.test_sign_up(pin()).unwrap();
    let uploader = |d: &Arc<Device>| {
        let d = d.clone();
        std::thread::spawn(move || d.upload_loop());
    };
    uploader(&d);
    let stored = |d: &Device| {
        let began = std::time::Instant::now();
        while d.send_now(Duration::from_secs(1)).is_err() {
            assert!(began.elapsed() < Duration::from_secs(60), "not stored: {:?}", d.status().uploads);
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    d.save_file("first.txt", b"the first file").unwrap();
    stored(&d);

    // silent: a change saved, and its upload left waiting on the box
    line.quiet.store(true, Ordering::SeqCst);
    d.save_file("kept.txt", b"kept through a lock").unwrap();
    let began = std::time::Instant::now();
    while line.held.load(Ordering::SeqCst) == 0 {
        assert!(began.elapsed() < Duration::from_secs(30), "nothing asked the box");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(500));
    let a = d.clone();
    at_once(&line, "a save", move || a.save_file("second.txt", b"saved while it waits").unwrap());
    let a = d.clone();
    at_once(&line, "a lock", move || a.lock(Why::Asked));
    let a = d.clone();
    at_once(&line, "an unlock", move || a.unlock_now(pin().as_ref().map(|p| p.as_str()), &|_| Ok(())).unwrap());
    let a = d.clone();
    at_once(&line, "a read", move || assert_eq!(a.view("kept.txt").unwrap().text.as_deref(), Some("kept through a lock")));

    let a = d.clone();
    at_once(&line, "a save in the new sitting", move || a.save_file("third.txt", b"saved after the unlock").unwrap());

    // answering again: what waited goes up
    line.quiet.store(false, Ordering::SeqCst);
    // behind Home, as the app's unlock runs them
    let a = d.clone();
    std::thread::spawn(move || a.after_unlock());
    uploader(&d);
    stored(&d);
    assert_eq!(d.view("second.txt").unwrap().text.as_deref(), Some("saved while it waits"));
    // and the send from before the lock undid nothing saved since
    d.lock(Why::Asked);
    d.unlock(pin().as_ref().map(|p| p.as_str())).unwrap();
    assert_eq!(d.view("third.txt").unwrap().text.as_deref(), Some("saved after the unlock"));
    rt.shutdown_background();
}
