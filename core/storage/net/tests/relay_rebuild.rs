//! Four boxes in four houses that only the Cloudflare relay joins, at a box's
//! real allowance of it (relay_budget::BOX), over days: the boxes' own repair,
//! servers and budget, the process's clock moved on instead of waited for. On
//! 2026-12-23 a box lost there was never rebuilt: a round spent its frames
//! asking for free space and looking after pieces nobody missed
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::keys::Keys;
use commonty_storage::repair::{good_piece, LocalArbiter, Report};
use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
use commonty_storage::{erasure, piece};
use commonty_storage_core::durable::Holder;
use commonty_storage_net::arbiter::FleetBox;
use commonty_storage_net::config::{place_id, BoxConfig};
use commonty_storage_net::listed::Listed;
use commonty_storage_net::relay_budget::{RelayBudget, Urgency, BOOK, BOX, CHECKS};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::Repairer;
use commonty_storage_net::wire::{hex, now, skip};
use ed25519_dalek::SigningKey;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tempfile::TempDir;

const ROUND: u64 = 900;
const DAY: u64 = 86_400;

struct Box_ {
    disk: Arc<DirStore>,
    space: Scoped,
    up: Arc<AtomicBool>,
    repair: Repairer,
    budget: Arc<RelayBudget>,
}

struct World {
    _dir: TempDir,
    boxes: Vec<Box_>,
    listed: Arc<Listed>,
    stripes: Vec<Stripe>,
}

type Ends = HashMap<String, (PieceServer, Arc<AtomicBool>)>;

// the relay: a frame posted to a box answered by it, or 502 while it is off
fn relay(ends: Arc<std::sync::OnceLock<Ends>>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let ends = ends.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let to = line.split_whitespace().nth(1).and_then(|p| p.strip_prefix("/relay/send/")).unwrap_or("").to_string();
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
                    let answer = ends.get().and_then(|e| e.get(&to)).filter(|(_, up)| up.load(Ordering::SeqCst)).map(|(s, _)| s.handle(&body));
                    let (status, answer) = answer.map_or(("502 Bad Gateway", vec![]), |a| ("200 OK", a));
                    let mut w = &s;
                    write!(w, "HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n", answer.len()).unwrap();
                    w.write_all(&answer).unwrap();
                }
            });
        }
    });
    url
}

fn world(n: usize, stripes: u32) -> World {
    let dir = TempDir::new().unwrap();
    let keys = Keys::generate().unwrap();
    let box_keys: Vec<SigningKey> = (0..n).map(|i| SigningKey::from_bytes(&[i as u8 + 1; 32])).collect();
    let public: Vec<[u8; 32]> = box_keys.iter().map(|k| k.verifying_key().to_bytes()).collect();
    let listed = Arc::new(Listed::new(public.iter().enumerate().map(|(i, k)| FleetBox {
        name: format!("box{i}"), key: *k, at: 0, tpm_sig: None, addrs: vec![], relay: None,
    }).collect()));
    let ends = Arc::new(std::sync::OnceLock::new());
    let url = relay(ends.clone());
    // the leases of all, as the storage Worker keeps them
    let arbiter = Arc::new(LocalArbiter::from_seed([42; 32]));
    let (mut boxes, mut served) = (vec![], HashMap::new());
    for (i, key) in box_keys.iter().enumerate() {
        let at = dir.path().join(format!("box{i}"));
        let disk = Arc::new(DirStore::create_local(&at).unwrap());
        let up = Arc::new(AtomicBool::new(true));
        let server = PieceServer::new(disk.clone(), key.clone(), &[keys.owner()], &[], &[], 1 << 30)
            .with_arbiter(arbiter.key()).with_listed(listed.clone());
        served.insert(hex(&public[i]), (server, up.clone()));
        let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
            "listen": "127.0.0.1:0", "data": at, "key_file": dir.path().join(format!("box{i}.key")),
            "owners": [hex(&keys.owner())], "name": format!("box{i}"), "relay": url,
        })).unwrap();
        let budget = Arc::new(RelayBudget::new(BOX));
        let mut repair = Repairer::new(&cfg, key, disk.clone()).unwrap().with_listed(listed.clone()).with_relay_budget(budget.clone());
        repair.arbiter = arbiter.clone();
        boxes.push(Box_ { space: Scoped::new(disk.clone(), &keys.owner()), disk, up, repair, budget });
    }
    assert!(ends.set(served).is_ok());
    let mut made = Vec::new();
    for x in 0..stripes {
        let data: Vec<u8> = x.to_le_bytes().repeat(100);
        let bundle = *blake3::hash(&data).as_bytes();
        let (len, pieces) = erasure::split(&data, 2, 1).unwrap();
        let mut st = Stripe {
            bundle, k: 2, m: 1, piece_len: len as u64, len: data.len() as u64,
            fingerprints: vec![], roots: vec![], signer: [0; 32], signature: [0; 64], rev: 1, holders: vec![],
        };
        for (j, p) in pieces.iter().enumerate() {
            let at = (j + x as usize) % n;
            let (file, fp) = piece::make(&bundle, j as u32, 2, 1, p);
            st.fingerprints.push(fp);
            st.roots.push(fp);
            st.holders.push(Holder { piece: j as u64, place: place_id(&public[at]), gen: 0 });
            boxes[at].space.put(&piece_name(&bundle, 2, 1, j as u32), &file).unwrap();
        }
        st.sign(keys.signer());
        for j in 0..3 {
            boxes[(j + x as usize) % n].space.put(&stripe_name(&bundle, 2, 1), &st.encode()).unwrap();
        }
        made.push(st);
    }
    // a box takes nothing signed in the second it started
    skip(2);
    World { _dir: dir, boxes, listed, stripes: made }
}

impl World {
    // a day of rounds from its first second on: each box's reports added up
    fn day(&self) -> Vec<Report> {
        let boxes = self.listed.boxes();
        skip(DAY - now() % DAY);
        self.listed.replace(boxes);
        let end = now() + DAY - ROUND;
        let mut out = vec![Report::default(); self.boxes.len()];
        while now() < end {
            let next = now() + ROUND;
            // the signed list is read again every hour; one a day old names nobody
            self.listed.replace(self.listed.boxes());
            for (b, sum) in self.boxes.iter().zip(&mut out).filter(|(b, _)| b.up.load(Ordering::SeqCst)) {
                b.repair.peers.forget();
                let r = b.repair.round();
                sum.add(&r);
            }
            skip(next.saturating_sub(now()));
        }
        out
    }

    fn missing(&self) -> usize {
        self.stripes.iter().map(|st| (0..3).filter(|p| {
            !self.boxes.iter().any(|b| b.up.load(Ordering::SeqCst) && good_piece(&b.space, st, *p).is_some())
        }).count()).sum()
    }
}

#[test]
fn a_box_lost_behind_the_relay_is_rebuilt_and_pieces_are_looked_after() {
    let w = world(4, 40);
    // healthy: looked after, every frame of a check's
    let sum = w.day();
    for (b, r) in w.boxes.iter().zip(&sum) {
        assert_eq!((r.stuck, r.missing_pieces, r.rebuilt, r.no_room, r.behind), (0, 0, 0, 0, 0), "{r:?}");
        let (sent, _) = b.budget.counts();
        println!("a healthy day: {sent} frames");
        assert!(sent as u32 > CHECKS / 2, "{sent}: nothing looked after");
        assert!((sent as u32) < BOX.day - BOOK.day, "{sent}: no frame left for a loss");
    }
    // one goes, for good
    w.boxes[3].up.store(false, Ordering::SeqCst);
    let lost = w.missing();
    assert_eq!(lost, 30);
    let before: Vec<u64> = w.boxes.iter().map(|b| b.budget.counts().0).collect();
    let sum = w.day();
    let rebuilt: Vec<usize> = sum.iter().map(|r| r.rebuilt).collect();
    let frames: Vec<u64> = w.boxes.iter().zip(&before).map(|(b, n)| b.budget.counts().0 - n).collect();
    println!("the day after: {rebuilt:?} of {lost} rebuilt, {frames:?} frames");
    let waiting: usize = w.boxes.iter().map(|b| b.disk.list("incoming/").unwrap().len()).sum();
    assert_eq!(waiting, 0, "pieces sent without their record");
    assert_eq!((rebuilt.iter().sum::<usize>(), w.missing()), (lost, 0), "{sum:?}");
    // nor a frame of the book's
    for b in &w.boxes[..3] {
        assert!((0..BOOK.day).all(|i| b.budget.take(Urgency::Urgent, now() + 60 * u64::from(i / 2)).is_ok()));
        assert!(b.disk.list("").unwrap().iter().all(|n| !n.contains("rebuild/")), "a piece read stays");
    }
}
