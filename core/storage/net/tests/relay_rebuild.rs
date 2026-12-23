//! Four boxes in four houses that only the Cloudflare relay joins, at a box's
//! real allowance of it (relay_budget::BOX), over days: the boxes' own repair,
//! servers and budget, the process's clock moved on instead of waited for. On
//! 2026-12-23 a box lost there was never rebuilt: a round spent its frames
//! asking for free space and looking after pieces nobody missed
use commonty_storage::boxes::{owner_prefix, DirStore, Faults, PieceStore, Scoped};
use commonty_storage::keys::Keys;
use commonty_storage::repair::{good_piece, Arbiter, Lease, LocalArbiter, Receipt, Report};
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
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const ROUND: u64 = 900;
const DAY: u64 = 86_400;

// Leases as the storage Worker keeps them: a rebuild a claim does not know of
// refuses it for an hour (workers/storage/worker.js, SEEN_WITHIN), not for good
struct Worker {
    leases: LocalArbiter,
    last: Mutex<HashMap<[u8; 32], u64>>,
}
impl Arbiter for Worker {
    fn claim(&self, lease: &Lease, by: u64, target: u64, seen: u64, now: u64) -> bool {
        let long = self.last.lock().unwrap().get(&lease.id).is_some_and(|at| now >= at + 3600);
        self.leases.claim(lease, by, target, if long { u64::MAX } else { seen }, now)
    }
    fn commit(&self, lease: &Lease, by: u64, now: u64) -> Option<Receipt> {
        let r = self.leases.commit(lease, by, now)?;
        self.last.lock().unwrap().insert(lease.id, now);
        Some(r)
    }
    fn trusts(&self, r: &Receipt) -> bool {
        self.leases.trusts(r)
    }
}

struct Box_ {
    start: Box<dyn Fn() -> (PieceServer, Repairer)>,
    disk: Arc<DirStore>,
    space: Scoped,
    up: Arc<AtomicBool>,
    repair: Repairer,
    budget: Arc<RelayBudget>,
}

// the clock is the process's: one test at a time moves it
static CLOCK: Mutex<()> = Mutex::new(());

struct World {
    // every disk write and every frame, both ways, is a step power can go at
    power: Arc<Faults>,
    _dir: TempDir,
    boxes: Vec<Box_>,
    listed: Arc<Listed>,
    stripes: Vec<Stripe>,
    keys: Vec<[u8; 32]>,
    ends: Arc<std::sync::OnceLock<Ends>>,
    owner: [u8; 32],
}

type Ends = HashMap<String, (Mutex<Arc<PieceServer>>, Arc<AtomicBool>)>;

// the relay: a frame posted to a box answered by it, or 502 while it is off
fn relay(ends: Arc<std::sync::OnceLock<Ends>>, power: Arc<Faults>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (ends, power) = (ends.clone(), power.clone());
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
                    let answer = ends.get().and_then(|e| e.get(&to)).filter(|(_, up)| up.load(Ordering::SeqCst) && power.step().is_ok())
                        .map(|(s, _)| s.lock().unwrap().clone()).map(|s| s.handle(&body)).filter(|_| power.step().is_ok());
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
    let power = Arc::new(Faults::default());
    let url = relay(ends.clone(), power.clone());
    // the leases of all, as the storage Worker keeps them
    let arbiter = Arc::new(Worker { leases: LocalArbiter::from_seed([42; 32]), last: Mutex::default() });
    let (mut boxes, mut served) = (vec![], HashMap::new());
    for (i, key) in box_keys.iter().enumerate() {
        let at = dir.path().join(format!("box{i}"));
        let disk = Arc::new(DirStore::create_local(&at).unwrap().with_faults(power.clone()));
        let up = Arc::new(AtomicBool::new(true));
        let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
            "listen": "127.0.0.1:0", "data": at, "key_file": dir.path().join(format!("box{i}.key")),
            "owners": [hex(&keys.owner())], "name": format!("box{i}"), "relay": url,
        })).unwrap();
        let budget = Arc::new(RelayBudget::new(BOX));
        let start = {
            let (disk, key, owner, arbiter, listed, budget) = (disk.clone(), key.clone(), keys.owner(), arbiter.clone(), listed.clone(), budget.clone());
            Box::new(move || {
                let server = PieceServer::new(disk.clone(), key.clone(), &[owner], &[], &[], 1 << 30)
                    .with_arbiter(arbiter.leases.key()).with_listed(listed.clone());
                let mut repair = Repairer::new(&cfg, &key, disk.clone()).unwrap().with_listed(listed.clone()).with_relay_budget(budget.clone());
                repair.arbiter = arbiter.clone();
                (server, repair)
            })
        };
        let (server, repair) = start();
        served.insert(hex(&public[i]), (Mutex::new(Arc::new(server)), up.clone()));
        boxes.push(Box_ { start, space: Scoped::new(disk.clone(), &keys.owner()), disk, up, repair, budget });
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
    World { power, ends, _dir: dir, boxes, listed, stripes: made, keys: public, owner: keys.owner() }
}

impl World {
    // a day of rounds from its first second on: each box's reports added up
    fn day(&self) -> Vec<Report> {
        self.midnight();
        self.rounds((DAY / ROUND - 1) as usize)
    }

    // power is back: every box starts anew
    fn restart(&mut self) {
        self.power.disarm();
        for (b, k) in self.boxes.iter_mut().zip(&self.keys) {
            let (server, repair) = (b.start)();
            *self.ends.get().unwrap()[&hex(k)].0.lock().unwrap() = Arc::new(server);
            b.repair = repair;
        }
        let boxes = self.listed.boxes();
        skip(2);
        self.listed.replace(boxes);
    }

    fn midnight(&self) {
        let boxes = self.listed.boxes();
        skip(DAY - now() % DAY);
        self.listed.replace(boxes);
    }

    fn rounds(&self, n: usize) -> Vec<Report> {
        let mut out = vec![Report::default(); self.boxes.len()];
        for _ in 0..n {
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
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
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

fn note(place: u64, st: &Stripe) -> String {
    format!("unsent/{place}/{}", stripe_name(&st.bundle, st.k, st.m).strip_prefix("stripes/").unwrap())
}

impl World {
    fn place(&self, i: usize) -> u64 {
        place_id(&self.keys[i])
    }

    // pieces waiting for a record, and notes, on the boxes that are up
    fn waiting(&self) -> (usize, usize) {
        let up = || self.boxes.iter().filter(|b| b.up.load(Ordering::SeqCst));
        (up().map(|b| b.disk.list("incoming/").unwrap().len()).sum(), up().map(|b| b.space.list("unsent/").unwrap().len()).sum())
    }

    // Box 3 is gone. Of each stripe it held (or those whose free box is `to`)
    // a sender has put the piece on the free box and was cut off after its
    // note and its own record: how many
    fn cut_off(&self, to: Option<usize>) -> usize {
        self.boxes[3].up.store(false, Ordering::SeqCst);
        let mut cut = 0;
        for (x, st) in self.stripes.iter().enumerate() {
            let Some(lost) = st.holders.iter().position(|h| h.place == self.place(3)) else { continue };
            let free = (0..3).find(|i| st.holders.iter().all(|h| h.place != self.place(*i))).unwrap();
            if to.is_some_and(|t| t != free) { continue; }
            let sender = (0..3).find(|i| *i != free).unwrap();
            let k = st.holders[lost].piece as u32;
            let (_, pieces) = erasure::split(&(x as u32).to_le_bytes().repeat(100), 2, 1).unwrap();
            let name = format!("{}{}", owner_prefix(&self.owner), piece_name(&st.bundle, 2, 1, k));
            self.boxes[free].disk.put(&format!("incoming/{}", name.replace('/', "_")), &piece::make(&st.bundle, k, 2, 1, &pieces[k as usize]).0).unwrap();
            let mut new = st.clone();
            new.rev += 1;
            new.holders.push(Holder { piece: k as u64, place: self.place(free), gen: 1 });
            self.boxes[sender].space.put(&note(self.place(free), st), b"1").unwrap();
            self.boxes[sender].space.put(&stripe_name(&st.bundle, 2, 1), &new.encode()).unwrap();
            cut += 1;
        }
        cut
    }
}

#[test]
fn records_that_did_not_arrive_go_first_in_the_next_round() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 40);
    assert_eq!(w.cut_off(None), 30);
    assert_eq!(w.waiting(), (30, 30));
    w.midnight();
    w.rounds(1);
    assert_eq!((w.waiting(), w.missing()), ((0, 0), 0));
}

#[test]
fn a_box_away_for_a_day_gets_its_records_when_it_is_back() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 40);
    let n = w.cut_off(Some(0));
    w.boxes[0].up.store(false, Ordering::SeqCst);
    w.day();
    assert_eq!(w.waiting(), (0, n), "a note goes only when its box has the record");
    w.boxes[0].up.store(true, Ordering::SeqCst);
    w.midnight();
    w.rounds(1);
    assert_eq!(w.waiting(), (0, 0));
}

#[test]
fn a_box_taken_off_the_list_leaves_no_note() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 40);
    assert!(w.cut_off(Some(0)) > 0);
    w.boxes[0].up.store(false, Ordering::SeqCst);
    let all = w.listed.boxes();
    // a list a day old names nobody, which says nothing
    w.listed.replace(vec![]);
    w.boxes[1].repair.round();
    assert!(w.waiting().1 > 0);
    w.listed.replace(all.into_iter().filter(|b| b.key != w.keys[0]).collect());
    w.rounds(1);
    assert_eq!(w.waiting().1, 0);
}

// Power goes at every step of a rebuild in turn, on every disk and in every
// frame. No record then names a box that has not got it without a note, and
// the next rounds bring all to one record, with the piece in place
#[test]
fn a_rebuild_cut_at_any_step_ends_in_one_record() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut at = 0;
    let mut noted = 0;
    loop {
        let mut w = world(4, 1);
        let st = &w.stripes[0].clone();
        let name = stripe_name(&st.bundle, 2, 1);
        let gone = (0..4).find(|i| w.place(*i) == st.holders[2].place).unwrap();
        w.boxes[gone].up.store(false, Ordering::SeqCst);
        w.midnight();
        w.power.crash_after(at);
        w.rounds(1);
        let done = !w.power.crashed();
        w.restart();
        let up: Vec<&Box_> = w.boxes.iter().filter(|b| b.up.load(Ordering::SeqCst)).collect();
        let record = |b: &Box_| b.space.get(&name).ok().map(|r| Stripe::decode(&r).unwrap());
        let target = (0..4).find(|i| st.holders.iter().all(|h| h.place != w.place(*i))).unwrap();
        let names = |r: &Stripe| r.holders.iter().any(|h| h.place == w.place(target));
        if up.iter().any(|b| record(b).is_some_and(|r| names(&r))) && record(&w.boxes[target]).is_none() {
            assert!(up.iter().any(|b| record(b).is_some_and(|r| names(&r)) && b.space.exists(&note(w.place(target), st)).unwrap()), "step {at}: a record without its note");
            noted += 1;
        }
        // a commit whose receipt was lost refuses the next claim for an hour
        w.rounds(1);
        let boxes = w.listed.boxes();
        skip(3600);
        w.listed.replace(boxes);
        let sum = w.rounds(2);
        assert_eq!((w.waiting(), w.missing()), ((0, 0), 0), "step {at}: {sum:?}");
        let mut forms: Vec<_> = up.iter().map(|b| record(b).map(|mut r| { r.holders.sort_by_key(|h| (h.piece, h.place)); (r.rev, r.holders) })).collect();
        forms.dedup();
        assert_eq!(forms.len(), 1, "step {at}: {forms:?}");
        if done { break; }
        at += 1;
    }
    println!("{at} steps, {noted} with the record noted and not there");
    assert!(noted > 0);
}
