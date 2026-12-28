//! Four boxes in four houses that only the Cloudflare relay joins, at a box's
//! real allowance of it: relay_rebuild.rs and relay_cut.rs
#![allow(dead_code)]
use commonty_storage::boxes::{owner_prefix, DirStore, Faults, PieceStore, Scoped};
use commonty_storage::keys::Keys;
use commonty_storage::repair::{good_piece, Arbiter, Claim, Lease, LocalArbiter, Receipt, Report};
use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
use commonty_storage::{erasure, piece};
use commonty_storage_core::durable::Holder;
use commonty_storage_net::arbiter::FleetBox;
use commonty_storage_net::config::{place_id, BoxConfig};
use commonty_storage_net::listed::Listed;
use commonty_storage_net::relay_budget::{Caps, RelayBudget, BOX};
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
pub struct Worker {
    leases: LocalArbiter,
    last: Mutex<HashMap<[u8; 32], u64>>,
}
impl Arbiter for Worker {
    fn claim(&self, lease: &Lease, by: u64, target: u64, seen: u64, now: u64) -> Claim {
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

pub struct Box_ {
    pub start: Box<dyn Fn() -> (PieceServer, Repairer)>,
    pub disk: Arc<DirStore>,
    pub space: Scoped,
    pub up: Arc<AtomicBool>,
    // does what it is asked, and answers after the relay gave up on it
    pub late: Arc<AtomicBool>,
    pub repair: Repairer,
    pub budget: Arc<RelayBudget>,
}

// the clock is the process's: one test at a time moves it
pub static CLOCK: Mutex<()> = Mutex::new(());

pub struct World {
    // every disk write and every frame, both ways, is a step power can go at
    pub power: Arc<Faults>,
    _dir: TempDir,
    pub boxes: Vec<Box_>,
    pub listed: Arc<Listed>,
    pub stripes: Vec<Stripe>,
    // each member's; the first is `owner` with `stripes`
    pub members: Vec<([u8; 32], Vec<Stripe>)>,
    pub keys: Vec<[u8; 32]>,
    pub ends: Arc<std::sync::OnceLock<Ends>>,
    pub owner: [u8; 32],
}

pub type Ends = HashMap<String, (Mutex<Arc<PieceServer>>, Arc<AtomicBool>, Arc<AtomicBool>)>;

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
                    let end = ends.get().and_then(|e| e.get(&to));
                    let late = end.is_some_and(|(_, _, late)| late.load(Ordering::SeqCst));
                    let answer = end.filter(|(_, up, _)| up.load(Ordering::SeqCst) && power.step().is_ok())
                        .map(|(s, ..)| s.lock().unwrap().clone()).map(|s| s.handle(&body)).filter(|_| power.step().is_ok());
                    let (status, answer) = match answer {
                        Some(_) if late => ("504 Gateway Timeout", vec![]),
                        Some(a) => ("200 OK", a),
                        None => ("502 Bad Gateway", vec![]),
                    };
                    // in one piece: in two, each frame waits 40 ms for an ACK
                    let mut whole = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n", answer.len()).into_bytes();
                    whole.extend(answer);
                    (&s).write_all(&whole).unwrap();
                }
            });
        }
    });
    url
}

pub fn world(n: usize, stripes: u32) -> World {
    laid(n, stripes, &|x, j| (j + x) % n)
}

// the same boxes for each stripe, which of its pieces each has going round
pub fn mixed(n: usize, stripes: u32) -> World {
    laid(n, stripes, &|x, j| ((j + x / n) % 3 + x) % n)
}

// piece `j` of stripe `x` on box `at(x, j)`
pub fn laid(n: usize, stripes: u32, at_box: &dyn Fn(usize, usize) -> usize) -> World {
    shared(n, BOX, &[(stripes, 2, 1)], &|_, x, j| at_box(x, j))
}

// the same for several members, each with so many stripes of k and m, piece `j`
// of its stripe `x` on box `at(member, x, j)`: in the order their keys sort
pub fn shared(n: usize, caps: Caps, members: &[(u32, u32, u32)], at_box: &dyn Fn(usize, usize, usize) -> usize) -> World {
    // power is cut by Faults, not by the disk: no need to wait for its flushes
    let memory = std::path::Path::new("/dev/shm");
    let dir = if memory.is_dir() { TempDir::new_in(memory) } else { TempDir::new() }.unwrap();
    let mut of: Vec<Keys> = members.iter().map(|_| Keys::generate().unwrap()).collect();
    of.sort_by_key(|k| k.owner());
    let owners: Vec<[u8; 32]> = of.iter().map(|k| k.owner()).collect();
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
        let (up, late) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(false)));
        let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
            "listen": "127.0.0.1:0", "data": at, "key_file": dir.path().join(format!("box{i}.key")),
            "owners": owners.iter().map(|o| hex(o)).collect::<Vec<_>>(), "name": format!("box{i}"), "relay": url,
        })).unwrap();
        let budget = Arc::new(RelayBudget::new(caps));
        let start = {
            let (disk, key, owners, arbiter, listed, budget) = (disk.clone(), key.clone(), owners.clone(), arbiter.clone(), listed.clone(), budget.clone());
            Box::new(move || {
                let server = PieceServer::new(disk.clone(), key.clone(), &owners, &[], &[], 1 << 30)
                    .with_arbiter(arbiter.leases.key()).with_listed(listed.clone());
                let mut repair = Repairer::new(&cfg, &key, disk.clone()).unwrap().with_listed(listed.clone()).with_relay_budget(budget.clone());
                repair.arbiter = arbiter.clone();
                (server, repair)
            })
        };
        let (server, repair) = start();
        served.insert(hex(&public[i]), (Mutex::new(Arc::new(server)), up.clone(), late.clone()));
        boxes.push(Box_ { start, space: Scoped::new(disk.clone(), &owners[0]), disk, up, late, repair, budget });
    }
    assert!(ends.set(served).is_ok());
    let mut made = Vec::new();
    for (who, (keys, (stripes, k, m))) in of.iter().zip(members).enumerate() {
        let space = |at: usize| Scoped::new(boxes[at].disk.clone(), &owners[who]);
        let mut all = Vec::new();
        for x in 0..*stripes {
            let data: Vec<u8> = x.to_le_bytes().repeat(100);
            let bundle = *blake3::hash(&data).as_bytes();
            let (len, pieces) = erasure::split(&data, *k as usize, *m as usize).unwrap();
            let mut st = Stripe {
                bundle, k: *k, m: *m, piece_len: len as u64, len: data.len() as u64,
                fingerprints: vec![], roots: vec![], signer: [0; 32], signature: [0; 64], rev: 1, holders: vec![],
            };
            for (j, p) in pieces.iter().enumerate() {
                let at = at_box(who, x as usize, j);
                let (file, fp) = piece::make(&bundle, j as u32, *k, *m, p);
                st.fingerprints.push(fp);
                st.roots.push(fp);
                st.holders.push(Holder { piece: j as u64, place: place_id(&public[at]), gen: 0 });
                space(at).put(&piece_name(&bundle, *k, *m, j as u32), &file).unwrap();
            }
            st.sign(keys.signer());
            for j in 0..pieces.len() {
                space(at_box(who, x as usize, j)).put(&stripe_name(&bundle, *k, *m), &st.encode()).unwrap();
            }
            all.push(st);
        }
        made.push(all);
    }
    // a box takes nothing signed in the second it started
    skip(2);
    World { power, ends, _dir: dir, boxes, listed, stripes: made[0].clone(), members: owners.iter().copied().zip(made).collect(), keys: public, owner: owners[0] }
}

impl World {
    // a day of rounds from its first second on: each box's reports added up
    pub fn day(&self) -> Vec<Report> {
        self.midnight();
        self.rounds((DAY / ROUND - 1) as usize)
    }

    // one box starts anew, and is up
    pub fn restart_one(&mut self, i: usize) {
        let b = &mut self.boxes[i];
        let (server, repair) = (b.start)();
        *self.ends.get().unwrap()[&hex(&self.keys[i])].0.lock().unwrap() = Arc::new(server);
        b.repair = repair;
        b.up.store(true, Ordering::SeqCst);
        let boxes = self.listed.boxes();
        skip(2);
        self.listed.replace(boxes);
    }

    // power is back: every box starts anew
    pub fn restart(&mut self) {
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

    pub fn midnight(&self) {
        let boxes = self.listed.boxes();
        skip(DAY - now() % DAY);
        self.listed.replace(boxes);
    }

    pub fn rounds(&self, n: usize) -> Vec<Report> {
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

    // the pieces of one member that no box which is up has
    pub fn lacks(&self, member: usize) -> usize {
        let (owner, stripes) = &self.members[member];
        let up: Vec<Scoped> = self.boxes.iter().filter(|b| b.up.load(Ordering::SeqCst)).map(|b| Scoped::new(b.disk.clone(), owner)).collect();
        stripes.iter().map(|st| (0..st.n()).filter(|p| !up.iter().any(|b| good_piece(b, st, *p).is_some())).count()).sum()
    }

    pub fn missing(&self) -> usize {
        self.stripes.iter().map(|st| (0..3).filter(|p| {
            !self.boxes.iter().any(|b| b.up.load(Ordering::SeqCst) && good_piece(&b.space, st, *p).is_some())
        }).count()).sum()
    }
}

pub fn note(place: u64, st: &Stripe) -> String {
    format!("unsent/{place}/{}", stripe_name(&st.bundle, st.k, st.m).strip_prefix("stripes/").unwrap())
}

impl World {
    // Every copy rebuilt for a piece box `of` holds goes, from its disk and
    // from the records on all boxes; how many
    pub fn let_go(&self, of: usize) -> usize {
        let mut gone = 0;
        for st in &self.stripes {
            let name = stripe_name(&st.bundle, st.k, st.m);
            let Some(theirs) = st.holders.iter().find(|h| h.place == self.place(of)) else { continue };
            let extra = |h: &Holder| h.piece == theirs.piece && h.place != theirs.place;
            for b in &self.boxes {
                let Some(mut now) = b.space.get(&name).ok().and_then(|x| Stripe::decode(&x).ok()) else { continue };
                if !now.holders.iter().any(extra) {
                    continue;
                }
                for h in now.holders.iter().filter(|h| extra(h)) {
                    let at = self.keys.iter().position(|k| place_id(k) == h.place).unwrap();
                    gone += self.boxes[at].space.delete(&piece_name(&st.bundle, st.k, st.m, h.piece as u32)).is_ok() as usize;
                }
                now.holders.retain(|h| !extra(h));
                now.rev += 1;
                b.space.put(&name, &now.encode()).unwrap();
            }
        }
        gone
    }

    pub fn place(&self, i: usize) -> u64 {
        place_id(&self.keys[i])
    }

    // pieces waiting for a record, and notes, on the boxes that are up
    pub fn waiting(&self) -> (usize, usize) {
        let up = || self.boxes.iter().filter(|b| b.up.load(Ordering::SeqCst));
        (up().map(|b| b.disk.list("incoming/").unwrap().len()).sum(), up().map(|b| b.space.list("unsent/").unwrap().len()).sum())
    }

    // Box 3 is gone. Of each stripe it held (or those whose free box is `to`)
    // a sender has put the piece on the free box and was cut off after its
    // note and its own record: how many
    pub fn cut_off(&self, to: Option<usize>) -> usize {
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
