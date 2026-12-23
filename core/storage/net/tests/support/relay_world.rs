//! Boxes that only the Cloudflare relay joins, each with its own repair,
//! server and budget (relay_budget::BOX), on a clock that is moved on instead
//! of waited for. A test says what becomes of each frame (`Way`); every frame
//! is kept, with what became of it.
#![allow(dead_code)]
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage::keys::Keys;
use commonty_storage::repair::{good_piece, Arbiter, LocalArbiter, Report};
use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
use commonty_storage::{erasure, piece};
use commonty_storage_core::durable::Holder;
use commonty_storage_net::arbiter::FleetBox;
use commonty_storage_net::config::{place_id, BoxConfig};
use commonty_storage_net::listed::Listed;
use commonty_storage_net::relay_budget::{RelayBudget, BOX};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::Repairer;
use commonty_storage_net::wire::{hex, now, skip, Op, Request};
use ed25519_dalek::SigningKey;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tempfile::TempDir;

pub const ROUND: u64 = 900;
pub const DAY: u64 = 86_400;

/// A frame at the relay: when, by the boxes' clock, from and to which box
#[derive(Clone, Debug)]
pub struct Frame {
    pub at: u64,
    pub from: usize,
    pub to: usize,
    pub op: Op,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    Through,
    // the box did it, its answer was lost
    AnswerLost,
    // the Worker's refusal: seconds to wait, about whom ("box", "sender" or
    // "", this sender everywhere), and its quiet word
    Refused { wait: u64, spent: &'static str, quiet: Option<u64> },
    // no socket of that box
    Away,
}

pub type Policy = Arc<dyn Fn(&Frame) -> Way + Send + Sync>;

pub struct Box_ {
    pub disk: Arc<DirStore>,
    pub space: Scoped,
    pub up: Arc<AtomicBool>,
    pub repair: Repairer,
    pub budget: Arc<RelayBudget>,
}

/// What a test may set besides the boxes and their stripes
pub struct Setting {
    pub m: usize,
    pub staged: u64,
    // told of each frame that came on a box's direct way; None, no such way
    pub direct: Option<Arc<dyn Fn(&Frame) + Send + Sync>>,
}
impl Default for Setting {
    fn default() -> Setting {
        Setting { m: 1, staged: 1 << 30, direct: None }
    }
}

pub struct World {
    _dir: TempDir,
    m: usize,
    again: Vec<(BoxConfig, SigningKey)>,
    arbiter: Arc<dyn Arbiter>,
    ends: Arc<OnceLock<Ends>>,
    url: String,
    prefix: String,
    /// whether the direct ways work now
    pub near: Arc<AtomicBool>,
    _run: Option<tokio::runtime::Runtime>,
    pub boxes: Vec<Box_>,
    pub listed: Arc<Listed>,
    pub stripes: Vec<Stripe>,
    pub log: Arc<Mutex<Vec<(Frame, Way)>>>,
}

type Ends = HashMap<String, (usize, PieceServer, Arc<AtomicBool>)>;
type Log = Arc<Mutex<Vec<(Frame, Way)>>>;

fn relay(ends: Arc<OnceLock<Ends>>, policy: Policy, log: Log) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (ends, policy, log) = (ends.clone(), policy.clone(), log.clone());
            std::thread::spawn(move || {
                s.set_nodelay(true).unwrap();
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
                    let ends = ends.get().unwrap();
                    let (req, _) = Request::open(&body).unwrap();
                    let (index, server, up) = &ends[&to];
                    let frame = Frame { at: now(), from: ends[&hex(&req.from)].0, to: *index, op: req.op, name: req.name };
                    let way = if up.load(Ordering::SeqCst) { policy(&frame) } else { Way::Away };
                    log.lock().unwrap().push((frame, way.clone()));
                    let (status, more, answer) = match way {
                        Way::Through => ("200 OK", String::new(), server.handle(&body)),
                        Way::AnswerLost => {
                            server.handle(&body);
                            ("504 Gateway Timeout", String::new(), vec![])
                        }
                        Way::Away => ("502 Bad Gateway", String::new(), vec![]),
                        Way::Refused { wait, spent, quiet } => {
                            let mut h = format!("retry-after: {wait}\r\n");
                            if !spent.is_empty() {
                                h += &format!("x-commonty-spent: {spent}\r\n");
                            }
                            if let Some(until) = quiet {
                                h += &format!("x-commonty-budget: quiet {until}\r\n");
                            }
                            ("429 Too Many Requests", h, vec![])
                        }
                    };
                    let mut all = format!("HTTP/1.1 {status}\r\n{more}content-length: {}\r\n\r\n", answer.len()).into_bytes();
                    all.extend(answer);
                    (&s).write_all(&all).unwrap();
                }
            });
        }
    });
    url
}

pub fn world(n: usize, stripes: u32, policy: Policy) -> World {
    world_with(n, stripes, policy, Arc::new(LocalArbiter::from_seed([42; 32])))
}

pub fn world_with(n: usize, stripes: u32, policy: Policy, arbiter: Arc<dyn Arbiter>) -> World {
    laid(n, stripes, policy, arbiter, &|x, j| (j + x) % n)
}

/// piece `j` of stripe `x` on box `at(x, j)`
pub fn laid(n: usize, stripes: u32, policy: Policy, arbiter: Arc<dyn Arbiter>, at_box: &dyn Fn(usize, usize) -> usize) -> World {
    set(n, stripes, policy, arbiter, at_box, Setting::default())
}

pub fn set(n: usize, stripes: u32, policy: Policy, arbiter: Arc<dyn Arbiter>, at_box: &dyn Fn(usize, usize) -> usize, setting: Setting) -> World {
    let m = setting.m;
    let near = Arc::new(AtomicBool::new(true));
    let run = setting.direct.is_some().then(|| tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap());
    let dir = TempDir::new().unwrap();
    let keys = Keys::from_master([7; 32]);
    let box_keys: Vec<SigningKey> = (0..n).map(|i| SigningKey::from_bytes(&[i as u8 + 1; 32])).collect();
    let public: Vec<[u8; 32]> = box_keys.iter().map(|k| k.verifying_key().to_bytes()).collect();
    let ways: Vec<_> = (0..n).map(|_| run.as_ref().map(|r| r.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap())).collect();
    let listed = Arc::new(Listed::new(public.iter().zip(&ways).enumerate().map(|(i, (k, way))| FleetBox {
        name: format!("box{i}"), key: *k, at: 0, tpm_sig: None, relay: None,
        addrs: way.iter().map(|l| format!("http://{}", l.local_addr().unwrap())).collect(),
    }).collect()));
    let ends = Arc::new(OnceLock::new());
    let log: Log = Arc::default();
    let url = relay(ends.clone(), policy, log.clone());
    let (mut boxes, mut served, mut again) = (vec![], HashMap::new(), vec![]);
    for (i, key) in box_keys.iter().enumerate() {
        let at = dir.path().join(format!("box{i}"));
        let disk = Arc::new(DirStore::create_local(&at).unwrap());
        let up = Arc::new(AtomicBool::new(true));
        let server = PieceServer::new(disk.clone(), key.clone(), &[keys.owner()], &[], &[], setting.staged)
            .with_arbiter(LocalArbiter::from_seed([42; 32]).key()).with_listed(listed.clone());
        served.insert(hex(&public[i]), (i, server, up.clone()));
        let cfg: BoxConfig = serde_json::from_value(serde_json::json!({
            "listen": "127.0.0.1:0", "data": at, "key_file": dir.path().join(format!("box{i}.key")),
            "owners": [hex(&keys.owner())], "name": format!("box{i}"), "relay": url,
        })).unwrap();
        let budget = Arc::new(RelayBudget::new(BOX));
        let mut repair = Repairer::new(&cfg, key, disk.clone()).unwrap().with_listed(listed.clone()).with_relay_budget(budget.clone());
        repair.arbiter = arbiter.clone();
        again.push((cfg, key.clone()));
        boxes.push(Box_ { space: Scoped::new(disk.clone(), &keys.owner()), disk, up, repair, budget });
    }
    assert!(ends.set(served).is_ok());
    for (i, way) in ways.into_iter().enumerate().filter_map(|(i, w)| Some((i, w?))) {
        let (ends, near, seen) = (ends.clone(), near.clone(), setting.direct.clone().unwrap());
        let key = box_keys[i].clone();
        run.as_ref().unwrap().spawn(commonty_storage_net::noise::serve(way, key.clone(), Arc::new(move |frame: &[u8]| {
            let ends: &Ends = ends.get().unwrap();
            let (_, server, up) = &ends[&hex(&key.verifying_key().to_bytes())];
            // a way that is gone: nothing a box signed comes back
            if !near.load(Ordering::SeqCst) || !up.load(Ordering::SeqCst) {
                return vec![0];
            }
            let answer = server.handle(frame);
            let (req, _) = Request::open(frame).unwrap();
            seen(&Frame { at: now(), from: ends[&hex(&req.from)].0, to: i, op: req.op, name: req.name });
            answer
        })));
    }
    let mut made = Vec::new();
    for x in 0..stripes {
        let data: Vec<u8> = x.to_le_bytes().repeat(100);
        let bundle = *blake3::hash(&data).as_bytes();
        let (len, pieces) = erasure::split(&data, 2, m).unwrap();
        let mut st = Stripe {
            bundle, k: 2, m: m as u32, piece_len: len as u64, len: data.len() as u64,
            fingerprints: vec![], roots: vec![], signer: [0; 32], signature: [0; 64], rev: 1, holders: vec![],
        };
        for (j, p) in pieces.iter().enumerate() {
            let at = at_box(x as usize, j);
            let (file, fp) = piece::make(&bundle, j as u32, 2, m as u32, p);
            st.fingerprints.push(fp);
            st.roots.push(fp);
            st.holders.push(Holder { piece: j as u64, place: place_id(&public[at]), gen: 0 });
            boxes[at].space.put(&piece_name(&bundle, 2, m as u32, j as u32), &file).unwrap();
        }
        st.sign(keys.signer());
        for j in 0..2 + m {
            boxes[at_box(x as usize, j)].space.put(&stripe_name(&bundle, 2, m as u32), &st.encode()).unwrap();
        }
        made.push(st);
    }
    // a box takes nothing signed in the second it started
    skip(2);
    World { _dir: dir, m, again, arbiter, ends, url, prefix: commonty_storage::boxes::owner_prefix(&keys.owner()), near, _run: run, boxes, listed, stripes: made, log }
}

impl World {
    /// box `from` puts `body` as the owner's `name` on box `to`, over the relay
    pub fn send(&self, from: usize, to: usize, name: &str, body: &[u8], budget: &Arc<RelayBudget>) -> std::io::Result<()> {
        use commonty_storage_net::remote::{RemoteStore, Route};
        let key = |i: usize| self.again[i].1.clone();
        RemoteStore::new(key(to).verifying_key().to_bytes(), Arc::new(key(from)), vec![Route::Relay(self.url.clone())])
            .with_budget(budget.clone()).put(&format!("{}{name}", self.prefix), body)
    }

    /// what box `i` does with pieces that wait for a record before each round
    pub fn expire(&self, i: usize) -> usize {
        self.ends.get().unwrap()[&hex(&self.again[i].1.verifying_key().to_bytes())].1.expire_staged()
    }

    /// box `i` started again: its budget and what it knew of the others gone
    pub fn restart(&mut self, i: usize) {
        let (cfg, key) = &self.again[i];
        let b = &mut self.boxes[i];
        b.budget = Arc::new(RelayBudget::new(BOX));
        b.repair = Repairer::new(cfg, key, b.disk.clone()).unwrap().with_listed(self.listed.clone()).with_relay_budget(b.budget.clone());
        b.repair.arbiter = self.arbiter.clone();
    }

    /// `days` of rounds from a day's first second on, until `done`; the
    /// boxes' reports added up, and the rounds run
    pub fn days(&self, days: u64, done: impl Fn(&World) -> bool) -> (Vec<Report>, usize) {
        self.days_from(0, days, done)
    }

    /// the first round `phase` seconds into the day
    pub fn days_from(&self, phase: u64, days: u64, done: impl Fn(&World) -> bool) -> (Vec<Report>, usize) {
        self.days_every(ROUND, phase, days, done)
    }

    /// a round every `every` seconds
    pub fn days_every(&self, every: u64, phase: u64, days: u64, done: impl Fn(&World) -> bool) -> (Vec<Report>, usize) {
        let boxes = self.listed.boxes();
        skip(DAY - now() % DAY + phase);
        self.listed.replace(boxes);
        self.on(every, now() + days * DAY - every, done)
    }

    /// rounds from this moment until `end`, with no gap before the first
    pub fn on(&self, every: u64, end: u64, done: impl Fn(&World) -> bool) -> (Vec<Report>, usize) {
        let (mut out, mut rounds) = (vec![Report::default(); self.boxes.len()], 0);
        while now() < end && !done(self) {
            let next = now() + every;
            self.listed.replace(self.listed.boxes());
            for (b, sum) in self.boxes.iter().zip(&mut out).filter(|(b, _)| b.up.load(Ordering::SeqCst)) {
                b.repair.peers.forget();
                sum.add(&b.repair.round());
            }
            rounds += 1;
            skip(next.saturating_sub(now()));
        }
        (out, rounds)
    }

    pub fn missing(&self) -> usize {
        self.stripes.iter().map(|st| (0..2 + self.m as u32).filter(|p| {
            !self.boxes.iter().any(|b| b.up.load(Ordering::SeqCst) && good_piece(&b.space, st, *p).is_some())
        }).count()).sum()
    }

    /// pieces no box holds whole and names itself for in its own record
    pub fn unlisted(&self) -> usize {
        self.stripes.iter().map(|st| (0..2 + self.m as u32).filter(|p| {
            !self.boxes.iter().filter(|b| b.up.load(Ordering::SeqCst)).any(|b| {
                let held = b.space.get(&stripe_name(&st.bundle, 2, st.m)).ok().and_then(|r| Stripe::decode(&r).ok());
                let me = b.repair.my_place();
                held.is_some_and(|r| r.holders.iter().any(|h| h.piece == *p as u64 && h.place == me)) && good_piece(&b.space, st, *p).is_some()
            })
        }).count()).sum()
    }

    /// pieces sent without their record, on the boxes that are up
    pub fn waiting(&self) -> usize {
        self.boxes.iter().filter(|b| b.up.load(Ordering::SeqCst)).map(|b| b.disk.list("incoming/").unwrap().len()).sum()
    }

    /// the frames that were not let through, each with the few before it
    pub fn cut(&self) -> String {
        let log = self.log.lock().unwrap();
        let up = |f: &Frame| self.boxes[f.to].up.load(Ordering::SeqCst);
        let mut out = String::new();
        for (i, _) in log.iter().enumerate().filter(|(_, (f, w))| *w != Way::Through && up(f)).take(3) {
            for (f, w) in &log[i.saturating_sub(9)..=i] {
                let name = f.name.split('/').skip(2).collect::<Vec<_>>().join("/");
                out += &format!("  {}:{:02} box{}->box{} {:?} {:.24} {w:?}\n", f.at % DAY / 60, f.at % 60, f.from, f.to, f.op, name);
            }
            out += "  --\n";
        }
        out
    }
}

/// The Worker's own limits (support/relay_rules.mjs), its clock `ahead` seconds before
/// the boxes'; quiet until the time in `quiet`
pub fn workers_rules(ahead: u64, quiet: Arc<std::sync::atomic::AtomicU64>) -> Policy {
    workers_rules_with(ahead, quiet, 0)
}

/// the same, with `members` frames of members' devices before each of a box's
pub fn workers_rules_with(ahead: u64, quiet: Arc<std::sync::atomic::AtomicU64>, members: u32) -> Policy {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/relay_rules.mjs");
    let mut child = std::process::Command::new("node").arg(script)
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().expect("node runs the Worker's own limits");
    let io = Mutex::new((child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap())));
    Arc::new(move |f| {
        let mut io = io.lock().unwrap();
        let until = quiet.load(Ordering::SeqCst);
        writeln!(io.0, "{}", serde_json::json!({ "t": f.at + ahead, "from": format!("{:064x}", f.from), "box": format!("{:064x}", f.to), "urgent": false, "quiet": until, "members": members })).unwrap();
        let mut line = String::new();
        io.1.read_line(&mut line).unwrap();
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        if v["status"] == 200 {
            return Way::Through;
        }
        let spent = match v["spent"].as_str() { Some("box") => "box", Some("sender") => "sender", _ => "" };
        Way::Refused { wait: v["wait"].as_u64().unwrap(), spent, quiet: (until > f.at + ahead).then_some(until) }
    })
}
