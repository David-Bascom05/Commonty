use super::*;

#[test]
fn specs_round_trip() {
    let key = [7u8; 32];
    let routes = vec![
        Route::Net(commonty_transport::NodeAddr {
            key: commonty_transport::NodeKey(key),
            direct: vec!["10.0.0.2:7481".parse().unwrap()],
            relays: vec!["https://relay.example".into()],
        }),
        Route::Direct("http://10.0.0.2:7480".into()),
        Route::Direct("http://[fd00::2]:7480".into()),
        Route::Relay("https://relay.example".into()),
    ];
    let s = spec(&key, &routes);
    assert_eq!(parse_spec(&s), Some((key, routes)));
    assert_eq!(parse_spec("/srv/box"), None);
    assert_eq!(parse_spec(&format!("net:{}?nope=1", hex(&key))), None);
}

// A relay stand-in answering each request with the next canned answer
// for the box its path names, counting requests per box
fn canned(answers: Vec<(&'static str, String)>) -> (String, Arc<Mutex<HashMap<String, usize>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let seen: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
    let queue = Arc::new(Mutex::new(answers));
    let (counted, q) = (seen.clone(), queue.clone());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (counted, q) = (counted.clone(), q.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let to = line.split_whitespace().nth(1).unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
                    let mut len = 0;
                    loop {
                        let mut h = String::new();
                        r.read_line(&mut h).unwrap();
                        if h.trim().is_empty() {
                            break;
                        }
                        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap();
                        }
                    }
                    let mut body = vec![0; len];
                    r.read_exact(&mut body).unwrap();
                    *counted.lock().unwrap().entry(to.clone()).or_default() += 1;
                    let mut queue = q.lock().unwrap();
                    let head = match queue.iter().position(|(k, _)| to.starts_with(k)) {
                        Some(at) => queue.remove(at).1,
                        None => "HTTP/1.1 200 OK\r\n".to_string(),
                    };
                    let mut w = &s;
                    write!(w, "{head}content-length: 0\r\n\r\n").unwrap();
                }
            });
        }
    });
    (url, seen)
}

// A refusal about one box (its mailbox spent, or not connected) holds
// back that box alone; one about this node (its caps at the Worker, the
// fleet quiet) holds back every box; a Retry-After counts half an hour
// at most
#[test]
fn a_refusal_about_one_box_holds_back_that_box_alone() {
    use crate::relay_budget::{Caps, RelayBudget};
    let (a, b) = ([0xaa; 32], [0xbb; 32]);
    let (ha, hb) = (hex(&a), hex(&b));
    let (url, seen) = canned(vec![
        ("aa", "HTTP/1.1 429 Too Many\r\nretry-after: 99999999\r\nx-commonty-spent: box\r\n".into()),
        ("bb", "HTTP/1.1 200 OK\r\n".into()),
        ("bb", "HTTP/1.1 502 Bad Gateway\r\n".into()),
        ("aa", "HTTP/1.1 429 Too Many\r\nretry-after: 600\r\n".into()),
    ]);
    let budget = Arc::new(RelayBudget::new(Caps { minute: 100, day: 1000 }));
    let signer: Arc<dyn KeySigner> = Arc::new(ed25519_dalek::SigningKey::from_bytes(&[5; 32]));
    let store = |k: Key| RemoteStore::new(k, signer.clone(), vec![Route::Relay(url.clone())]).with_budget(budget.clone());
    let (sa, sb) = (store(a), store(b));
    let n = |k: &str| seen.lock().unwrap().get(k).copied().unwrap_or(0);
    // box a's mailbox spent: a waits, at most CAP, b goes on
    let e = sa.free().unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
    let wait = sa.box_backoff.waiting(now()).unwrap();
    assert!(wait <= crate::backoff::CAP, "a Retry-After past the cap: {wait}");
    assert_eq!(sa.free().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    assert_eq!(n(&ha), 1, "a box held back asks the Worker nothing");
    let _ = sb.free();
    assert_eq!(n(&hb), 1, "another box goes on");
    // box b not connected: b alone waits
    let _ = sb.free();
    assert_eq!(n(&hb), 2);
    assert_eq!(sb.free().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    assert_eq!(n(&hb), 2);
    assert!(budget.take(crate::relay_budget::Urgency::Background, now()).is_ok(), "the node's own budget is not held");
    // the Worker refusing this node: a third box is held back too
    let sc = store([0xcc; 32]);
    sa.box_backoff.ok();
    assert_eq!(sa.free().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    assert_eq!(n(&ha), 2);
    assert_eq!(sc.free().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    assert_eq!(n(&hex(&[0xcc; 32])), 0, "every relay request waits when the node itself is refused");
}

// The relay's budget spent and the box out of reach otherwise: the other
// routes are tried once, not for every question of a round, nor of a
// device's sync (23 s each where the box is gone). What a person waits
// for tries them each time
#[test]
fn repair_does_not_dial_again_for_every_frame_the_budget_holds_back() {
    use crate::relay_budget::{Caps, RelayBudget};
    for (urgency, sync, dials) in [(Urgency::Background, false, 1), (Urgency::Urgent, true, 1), (Urgency::Urgent, false, 5)] {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let direct = Route::Direct(format!("http://{}", l.local_addr().unwrap()));
        let dialed = Arc::new(AtomicUsize::new(0));
        let count = dialed.clone();
        std::thread::spawn(move || l.incoming().flatten().for_each(|_| { count.fetch_add(1, Ordering::SeqCst); }));
        let signer: Arc<dyn KeySigner> = Arc::new(ed25519_dalek::SigningKey::from_bytes(&[5; 32]));
        let spent = Arc::new(RelayBudget::new(Caps { minute: 0, day: 0 }));
        let s = RemoteStore::new([0xaa; 32], signer, vec![direct, Route::Relay("http://127.0.0.1:1".into())])
            .with_budget(spent).urgency(urgency);
        for _ in 0..5 {
            let e = if sync { crate::relay_budget::background(|| s.free()) } else { s.free() };
            assert!(commonty_storage::boxes::not_asked(&e.unwrap_err()));
        }
        assert_eq!(dialed.load(Ordering::SeqCst), dials, "{urgency:?}, a sync: {sync}");
    }
}

// the other routes are not left out for their five minutes once something
// says the box may be back
#[test]
fn a_box_to_be_asked_again_is_dialled_on_every_route() {
    use crate::relay_budget::{Caps, RelayBudget};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let direct = Route::Direct(format!("http://{}", l.local_addr().unwrap()));
    let dialed = Arc::new(AtomicUsize::new(0));
    let count = dialed.clone();
    std::thread::spawn(move || l.incoming().flatten().for_each(|_| { count.fetch_add(1, Ordering::SeqCst); }));
    let signer: Arc<dyn KeySigner> = Arc::new(ed25519_dalek::SigningKey::from_bytes(&[5; 32]));
    let spent = Arc::new(RelayBudget::new(Caps { minute: 0, day: 0 }));
    let s = RemoteStore::new([0xaa; 32], signer, vec![direct, Route::Relay("http://127.0.0.1:1".into())])
        .with_budget(spent).urgency(Urgency::Background);
    assert!(s.free().is_err() && s.free().is_err());
    assert_eq!(dialed.load(Ordering::SeqCst), 1);
    s.ask_again_hourly();
    assert!(s.free().is_err());
    assert_eq!(dialed.load(Ordering::SeqCst), 2);
    // and on a guess not again within the hour
    for _ in 0..3 {
        s.ask_again_hourly();
        assert!(s.free().is_err());
    }
    assert_eq!(dialed.load(Ordering::SeqCst), 2);
    s.ask_again();
    assert!(s.free().is_err());
    assert_eq!(dialed.load(Ordering::SeqCst), 3);
}

// A computer whose clock is wrong is refused everywhere; one box with a
// wrong clock of its own is not, and is nothing to say of the computer
#[test]
fn a_wrong_clock_is_told_from_a_refusals_two_times() {
    let mut c = Clock::default();
    let words = |signed: u64, clock: u64, whose: &str| format!("stale request: signed {signed}, the {whose}'s clock {clock}");
    assert_eq!(c.off(), None);
    c.refused("stale request: repeated");
    c.refused(&words(1000, 1010, "box"));
    assert_eq!(c.off(), None, "within what a box allows");
    c.refused(&words(1000, 4600, "relay"));
    assert_eq!(c.off(), Some(3600));
    c.accepted(4605);
    assert_eq!(c.off(), None, "set right");
    c.refused(&words(4610, 1010, "box"));
    assert_eq!(c.off(), None, "another took what was signed just now: that box's clock");
    c.refused(&words(9000, 1800, "box"));
    assert_eq!(c.off(), Some(-7200));
}

// the relay's words reach the clock through a call
#[test]
fn a_stale_refusal_from_the_relay_is_noted() {
    use std::io::{Read, Write};
    let r = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let relay = Route::Relay(format!("http://{}", r.local_addr().unwrap()));
    std::thread::spawn(move || {
        for mut s in r.incoming().flatten() {
            let _ = s.read(&mut [0; 65536]);
            let body = format!("stale request: signed {}, the relay's clock {}", now(), now() + 3600);
            let _ = write!(s, "HTTP/1.1 403 Forbidden\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            // the request may come in two parts: closed with one unread, the
            // connection is reset and the refusal lost with it
            let _ = s.shutdown(std::net::Shutdown::Write);
            let _ = std::io::copy(&mut s, &mut std::io::sink());
        }
    });
    let signer: Arc<dyn KeySigner> = Arc::new(ed25519_dalek::SigningKey::from_bytes(&[5; 32]));
    let clock: &'static Mutex<Clock> = Box::leak(Box::default());
    let mut s = RemoteStore::new([0xaa; 32], signer, vec![relay]);
    s.clock = clock;
    assert!(s.free().is_err());
    assert!(clock.lock().unwrap().off().is_some_and(|off| off.abs_diff(3600) <= 1));
}

// A box behind a relay stand-in that hands each frame to `server`, and
// how many went that way
fn relay_to(server: Arc<crate::server::PieceServer>) -> (String, Arc<AtomicUsize>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() { break; }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap(); }
            }
            let mut body = vec![0; len];
            if r.read_exact(&mut body).is_err() { continue; }
            count.fetch_add(1, Ordering::SeqCst);
            let answer = server.handle(&body);
            let mut w = &s;
            let _ = write!(w, "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n", answer.len());
            let _ = w.write_all(&answer);
        }
    });
    (url, seen)
}

fn a_box(dir: &std::path::Path) -> (ed25519_dalek::SigningKey, Arc<dyn KeySigner>, Arc<crate::server::PieceServer>) {
    let key = ed25519_dalek::SigningKey::from_bytes(&[11; 32]);
    let owner = ed25519_dalek::SigningKey::from_bytes(&[5; 32]);
    let disk = Arc::new(commonty_storage::boxes::DirStore::create(dir).unwrap());
    let server = Arc::new(crate::server::PieceServer::new(disk, key.clone(), &[owner.verifying_key().to_bytes()], &[], &[], 1 << 30));
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    (key, Arc::new(owner), server)
}

// Away from home the box's own address swallows every packet: the relay
// answers at once, also when that address is due to be tried again. Once
// it answers, the next request leaves the relay
#[test]
fn a_device_asks_the_relay_while_the_other_routes_are_dialled() {
    let tmp = tempfile::tempdir().unwrap();
    let (key, signer, server) = a_box(&tmp.path().join("box"));
    let (relay, relayed) = relay_to(server.clone());
    // takes the call, says nothing until it is served
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = silent.local_addr().unwrap();
    let s = RemoteStore::new(key.verifying_key().to_bytes(), signer, vec![Route::Direct(format!("http://{at}")), Route::Relay(relay)]).urgency(Urgency::Urgent);
    let ask = || s.call(Op::Free, "", 0, 0, vec![]).unwrap();
    let began = Instant::now();
    ask();
    assert!(began.elapsed() < Duration::from_secs(2), "the first took {:?}", began.elapsed());
    for due in [false, true] {
        if due { s.probed.store(0, Ordering::Relaxed); }
        let began = Instant::now();
        ask();
        assert!(began.elapsed() < Duration::from_secs(2), "the next, tried again {due}: {:?}", began.elapsed());
    }
    assert_eq!(relayed.load(Ordering::SeqCst), 3);

    // home again
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    silent.set_nonblocking(true).unwrap();
    let listener = { let _in = rt.enter(); tokio::net::TcpListener::from_std(silent).unwrap() };
    rt.spawn(crate::service::direct(listener, server, key));
    let began = Instant::now();
    while !s.ready(0) {
        assert!(began.elapsed() < Duration::from_secs(5), "no connection opened behind");
        std::thread::sleep(Duration::from_millis(20));
    }
    for _ in 0..3 { ask(); }
    assert_eq!(relayed.load(Ordering::SeqCst), 3, "the relay is left");
    assert_eq!(s.route_used(), Some(&s.routes[0]));
}

// At home nothing goes through the relay; and a relay that is down costs
// no request where the box answers a little late
#[test]
fn a_device_near_its_box_never_asks_the_relay_and_waits_for_the_box_without_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (key, signer, server) = a_box(&tmp.path().join("box"));
    let (relay, relayed) = relay_to(server.clone());
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let near = Route::Direct(format!("http://{}", listener.local_addr().unwrap()));
    rt.spawn(crate::service::direct(listener, server.clone(), key.clone()));
    let k = key.verifying_key().to_bytes();
    let s = RemoteStore::new(k, signer.clone(), vec![near, Route::Relay(relay)]).urgency(Urgency::Urgent);
    for _ in 0..4 { s.free().unwrap(); }
    assert_eq!(relayed.load(Ordering::SeqCst), 0);

    let late = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let far = Route::Direct(format!("http://{}", late.local_addr().unwrap()));
    let s = RemoteStore::new(k, signer, vec![far, Route::Relay("http://127.0.0.1:1".into())]).urgency(Urgency::Urgent);
    let h = rt.handle().clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        late.set_nonblocking(true).unwrap();
        let listener = { let _in = h.enter(); tokio::net::TcpListener::from_std(late).unwrap() };
        h.spawn(crate::service::direct(listener, server, key));
    });
    s.free().unwrap();
}

// Through the relay one answer of a box's room stands for two minutes, until
// the box refuses something or does not answer. Near it, it is asked each time
#[test]
fn a_box_is_asked_for_its_room_once_in_a_while_through_the_relay() {
    let tmp = tempfile::tempdir().unwrap();
    let (key, signer, server) = a_box(tmp.path());
    let k = key.verifying_key().to_bytes();
    let (relay, asked) = relay_to(server.clone());
    let far = RemoteStore::new(k, signer.clone(), vec![Route::Relay(relay.clone())]).keeping_room();
    for _ in 0..3 {
        assert!(far.free().unwrap() > 0 && far.space().unwrap().0 > 0 && far.takes_checkpoints().unwrap());
    }
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    far.exists(&format!("o/{}/nothing", hex(&signer.public()))).unwrap();
    far.free().unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 2, "only the other request");
    // a refusal may be for its room
    far.exists("nothing").unwrap_err();
    far.free().unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 4);
    far.forget_room(&Err(io::Error::other("no answer")));
    far.free().unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 5);
    let a_boxs = RemoteStore::new(k, signer.clone(), vec![Route::Relay(relay)]);
    a_boxs.free().unwrap();
    a_boxs.free().unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 7);

    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let near = RemoteStore::new(k, signer, vec![Route::Direct(format!("http://{}", listener.local_addr().unwrap()))]).keeping_room();
    rt.spawn(crate::service::direct(listener, server, key));
    *near.room.lock().unwrap() = Some((Instant::now(), vec![0; 24]));
    assert!(near.free().unwrap() > 0, "the kept answer stood for a box near it");
}
