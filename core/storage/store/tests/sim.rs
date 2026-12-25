// Deterministic simulation: many boxes failing, falling silent, coming back
// empty or whole, crashing in the middle of repairs over slow links, all on
// simulated time from one seed. A failure prints its seed; SIM_SEED=<n>
// replays exactly that run.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage_core::durable::{surviving, Holder};
use commonty_storage_core::place::{choose, Place};
use commonty_storage_core::repair::{plan, Report};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

// the recovery keys of the owners these tests made, by owner key
static ROOTS: std::sync::Mutex<Vec<([u8; 32], commonty_storage::keys::Keys)>> =
    std::sync::Mutex::new(Vec::new());

fn init_client(dir: &std::path::Path, name: &str) -> (Client, String) {
    let (c, rk) = Client::init(dir, name).unwrap();
    let keys = commonty_storage::keys::Keys::from_recovery(&rk).unwrap();
    ROOTS.lock().unwrap().push((c.owner(), keys));
    (c, rk)
}

// the owner's recovery key, as its first device was given it
fn root(c: &Client) -> commonty_storage::keys::Keys {
    let roots = ROOTS.lock().unwrap();
    roots
        .iter()
        .find(|(o, _)| *o == c.owner())
        .unwrap()
        .1
        .clone()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn chance(&mut self, per_thousand: u64) -> bool {
        self.below(1000) < per_thousand
    }
}

fn seeds(default: std::ops::Range<u64>) -> Vec<u64> {
    match std::env::var("SIM_SEED").ok().and_then(|s| s.parse().ok()) {
        Some(s) => vec![s],
        None => default.collect(),
    }
}

// each seed is a world of its own: they run side by side
fn each_seed<T: Send>(seeds: Vec<u64>, run: impl Fn(u64) -> T + Sync) -> Vec<T> {
    let next = std::sync::Mutex::new(seeds.into_iter());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        let work: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let seed = next.lock().unwrap().next();
                        match seed {
                            Some(seed) => out.push(run(seed)),
                            None => return out,
                        }
                    }
                })
            })
            .collect();
        work.into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Box_ {
    Up,
    // silent since a time; `wiped` means it comes back with nothing
    Silent { since: u64, until: u64, wiped: bool },
}

struct Stripe {
    k: u64,
    m: u64,
    holders: Vec<Holder>,
}

struct Flight {
    stripe: usize,
    piece: u64,
    repairer: u64,
    target: u64,
    gen: u64,
    done_at: u64,
}

const TICK: u64 = 300;

struct World {
    rng: Rng,
    now: u64,
    places: Vec<Place>,
    state: Vec<Box_>,
    stripes: Vec<Stripe>,
    flights: Vec<Flight>,
    rebuilt: u64,
    aborted: u64,
    removed: u64,
    failures: u64,
    // thousands of boxes: bitmap counts, healthy stripes not planned
    fast: bool,
    steps: u64,
}

const CHECK_EVERY: u64 = 50;

impl World {
    fn new(seed: u64) -> World {
        let mut rng = Rng(seed);
        let count = 24 + rng.below(24);
        World::build(rng, count, 120, 4, 4)
    }

    // `count` boxes in `regions` regions of `homes` homes each, `stripes` stripes
    fn build(mut rng: Rng, count: u64, stripes: usize, regions: u64, homes: u64) -> World {
        let places: Vec<Place> = (0..count)
            .map(|i| {
                let region = rng.below(regions);
                let home = region * 100_000 + rng.below(homes);
                // some boxes have two disks
                let box_id = if i > 0 && rng.chance(200) { i - 1 } else { i };
                Place {
                    id: i,
                    region,
                    home,
                    box_id,
                    free: 1 << 40,
                    up: true,
                }
            })
            .collect();
        let count_stripes = stripes;
        let mut stripes = Vec::new();
        for _ in 0..count_stripes {
            let k = 1 + rng.below(4);
            let m = 1 + rng.below(3);
            let chosen = choose(&places, &[], k + m, 1).unwrap();
            let holders = chosen
                .iter()
                .enumerate()
                .map(|(i, &place)| Holder {
                    piece: i as u64,
                    place,
                    gen: 0,
                })
                .collect();
            stripes.push(Stripe { k, m, holders });
        }
        World {
            rng,
            now: 0,
            state: vec![Box_::Up; places.len()],
            places,
            stripes,
            flights: vec![],
            rebuilt: 0,
            aborted: 0,
            removed: 0,
            failures: 0,
            fast: false,
            steps: 0,
        }
    }

    fn up(&self, p: u64) -> bool {
        self.state[p as usize] == Box_::Up
    }

    fn missing_with(&self, s: &Stripe, extra_down: u64) -> u64 {
        let down: Vec<u64> = (0..self.places.len() as u64)
            .filter(|&p| !self.up(p) || p == extra_down)
            .collect();
        s.k + s.m - surviving(&s.holders, s.k + s.m, &down)
    }

    // the same as missing_with, counted with a bitmap: for thousands of boxes
    fn missing_fast(&self, s: &Stripe, extra_down: u64) -> u64 {
        let mut held = 0u64;
        for h in &s.holders {
            if h.piece < s.k + s.m && h.place != extra_down && self.up(h.place) {
                held |= 1 << h.piece;
            }
        }
        s.k + s.m - held.count_ones() as u64
    }

    // only failures the ratios allow: no stripe ever misses more than m pieces
    fn may_fail(&self, p: u64) -> bool {
        if self.fast {
            return self.up(p) && self.stripes.iter().all(|s| self.missing_fast(s, p) <= s.m);
        }
        self.up(p) && self.stripes.iter().all(|s| self.missing_with(s, p) <= s.m)
    }

    // every holder up, each piece once on a place of its own: planning it
    // gives nothing to do (checked in the large run every CHECK_EVERY steps)
    fn healthy(&self, si: usize) -> bool {
        let s = &self.stripes[si];
        let n = s.k + s.m;
        let mut pieces = 0u64;
        let mut places: Vec<u64> = Vec::with_capacity(s.holders.len());
        for h in &s.holders {
            if !self.up(h.place) || h.piece >= n || places.contains(&h.place) {
                return false;
            }
            places.push(h.place);
            pieces |= 1 << h.piece;
        }
        s.holders.len() as u64 == n
            && pieces.count_ones() as u64 == n
            && !self.flights.iter().any(|f| f.stripe == si)
    }

    fn reports(&self, s: &Stripe) -> Vec<Report> {
        s.holders
            .iter()
            .map(|h| match self.state[h.place as usize] {
                Box_::Up => Report {
                    holder: *h,
                    alive: true,
                    silent_for: 0,
                },
                Box_::Silent { since, .. } => Report {
                    holder: *h,
                    alive: false,
                    silent_for: self.now - since,
                },
            })
            .collect()
    }

    fn step(&mut self, settling: bool) {
        self.now += TICK;
        // boxes fall silent and come back
        for p in 0..self.places.len() as u64 {
            match self.state[p as usize] {
                Box_::Up => {
                    if !settling && self.rng.chance(4) && self.may_fail(p) {
                        let length = TICK * (1 + self.rng.below(700));
                        let wiped = self.rng.chance(400);
                        self.state[p as usize] = Box_::Silent {
                            since: self.now,
                            until: self.now + length,
                            wiped,
                        };
                        self.failures += 1;
                    }
                }
                Box_::Silent { until, wiped, .. } => {
                    if settling || self.now >= until {
                        self.state[p as usize] = Box_::Up;
                        if wiped {
                            for s in &mut self.stripes {
                                s.holders.retain(|h| h.place != p);
                            }
                        }
                    }
                }
            }
        }
        for (i, pl) in self.places.iter_mut().enumerate() {
            pl.up = self.state[i] == Box_::Up;
        }
        // slow transfers land, or die with their repairer or target
        let mut still = Vec::new();
        for f in std::mem::take(&mut self.flights) {
            if !self.up(f.repairer) || !self.up(f.target) || self.rng.chance(5) {
                self.aborted += 1;
            } else if self.now >= f.done_at {
                self.stripes[f.stripe].holders.push(Holder {
                    piece: f.piece,
                    place: f.target,
                    gen: f.gen,
                });
                self.rebuilt += 1;
            } else {
                still.push(f);
            }
        }
        self.flights = still;
        // every stripe planned by the core, as its boxes would; the large run
        // skips healthy stripes, and checks now and then that it may
        self.steps += 1;
        let audit = self.fast && self.steps % CHECK_EVERY == 0;
        let in_flight: BTreeSet<usize> = self.flights.iter().map(|f| f.stripe).collect();
        for si in 0..self.stripes.len() {
            let skip = self.fast && !in_flight.contains(&si) && self.healthy(si);
            if skip && !audit {
                continue;
            }
            let reports = self.reports(&self.stripes[si]);
            let (k, m) = (self.stripes[si].k, self.stripes[si].m);
            let reserved: Vec<u64> = self
                .flights
                .iter()
                .filter(|f| f.stripe == si)
                .map(|f| f.target)
                .collect();
            let p = plan(k, m, &reports, &self.places, 1, &reserved).unwrap();
            if skip {
                assert!(
                    p.tasks.is_empty() && p.remove.is_empty(),
                    "a healthy stripe had work"
                );
                continue;
            }
            let mut starts = Vec::new();
            for t in &p.tasks {
                // one claim per piece: a rebuild already under way is not started twice
                if self
                    .flights
                    .iter()
                    .any(|f| f.stripe == si && f.piece == t.piece)
                {
                    continue;
                }
                assert!(self.up(t.repairer), "repairer {} is not up", t.repairer);
                starts.push(Flight {
                    stripe: si,
                    piece: t.piece,
                    repairer: t.repairer,
                    target: t.target,
                    gen: t.gen,
                    done_at: self.now + TICK * self.rng.below(12),
                });
            }
            self.flights.extend(starts);
            for r in &p.remove {
                if self.up(r.place) {
                    let before = surviving(&self.stripes[si].holders, k + m, &[]);
                    self.stripes[si].holders.retain(|h| h != r);
                    assert_eq!(surviving(&self.stripes[si].holders, k + m, &[]), before);
                    self.removed += 1;
                }
            }
        }
    }

    fn check_nothing_lost(&self, seed: u64, step: u64) {
        if self.fast {
            for (i, s) in self.stripes.iter().enumerate() {
                let alive = s.k + s.m - self.missing_fast(s, u64::MAX);
                assert!(
                    alive >= s.k,
                    "seed {seed} step {step}: stripe {i} has {alive} live pieces"
                );
            }
            return;
        }
        let down: Vec<u64> = (0..self.places.len() as u64)
            .filter(|&p| !self.up(p))
            .collect();
        for (i, s) in self.stripes.iter().enumerate() {
            let alive = surviving(&s.holders, s.k + s.m, &down);
            assert!(
                alive >= s.k,
                "seed {seed} step {step}: stripe {i} ({}+{}) has {alive} live pieces",
                s.k,
                s.m
            );
        }
    }

    // never two different pieces of one stripe on one disk
    fn check_one_piece_per_disk(&self, seed: u64, step: u64) {
        for (i, s) in self.stripes.iter().enumerate() {
            for a in &s.holders {
                for b in &s.holders {
                    assert!(
                        a.place != b.place || a.piece == b.piece,
                        "seed {seed} step {step}: stripe {i} has pieces {} and {} on disk {}",
                        a.piece,
                        b.piece,
                        a.place
                    );
                }
            }
        }
    }

    fn converged(&self) -> bool {
        self.flights.is_empty()
            && self.stripes.iter().all(|s| {
                let n = s.k + s.m;
                let places: BTreeSet<u64> = s.holders.iter().map(|h| h.place).collect();
                surviving(&s.holders, n, &[]) == n
                    && s.holders.len() as u64 == n
                    && places.len() as u64 == n
            })
    }
}

fn run_fleet(
    seeds: Vec<u64>,
    steps: u64,
    make: &(dyn Fn(u64) -> World + Sync),
) -> (u64, u64, u64, u64, u64) {
    let each = each_seed(seeds, |seed| {
        let mut w = make(seed);
        for step in 0..steps {
            w.step(false);
            w.check_nothing_lost(seed, step);
            w.check_one_piece_per_disk(seed, step);
        }
        let mut settle = 0;
        while !w.converged() {
            w.step(true);
            w.check_nothing_lost(seed, steps + settle);
            settle += 1;
            assert!(settle < 100, "seed {seed}: repair did not converge");
        }
        (w.failures, w.rebuilt, w.aborted, w.removed, steps + settle)
    });
    each.into_iter().fold((0, 0, 0, 0, 0), |t, e| {
        (t.0 + e.0, t.1 + e.1, t.2 + e.2, t.3 + e.3, t.4 + e.4)
    })
}

#[test]
fn simulated_fleet_never_loses_a_stripe_and_repair_converges() {
    let totals = run_fleet(seeds(0..12), 1500, &World::new);
    eprintln!(
        "simulated {} steps: {} failures, {} pieces rebuilt, {} transfers cut off, {} stale copies removed",
        totals.4, totals.0, totals.1, totals.2, totals.3
    );
    assert!(
        totals.0 > 100 && totals.1 > 100,
        "the simulation did not exercise repair"
    );
}

// a fleet of one to five thousand boxes in 8 regions, 4000 stripes
fn large_world(seed: u64) -> World {
    let mut rng = Rng(seed ^ 0x5eed_1000);
    let count = 1000 + rng.below(4000);
    let mut w = World::build(rng, count, 4000, 8, count / 16);
    w.fast = true;
    w
}

// Thousands of boxes (docs/design/storage.md, What is proved: "Deterministic
// simulation: thousands of boxes"): three seeded fleets in every check; more
// with the ignored test below and SIM_LARGE_SEEDS=<n> (SIM_SEED=<n> replays one).
#[test]
fn simulated_thousand_box_fleet_never_loses_a_stripe() {
    let start = std::time::Instant::now();
    let totals = run_fleet(seeds(0..3), 1500, &large_world);
    eprintln!(
        "thousands of boxes: {} steps, {} failures, {} pieces rebuilt, {} transfers cut off, {} stale copies removed, {:?}",
        totals.4, totals.0, totals.1, totals.2, totals.3, start.elapsed()
    );
    assert!(
        totals.0 > 100 && totals.1 > 100,
        "the simulation did not exercise repair"
    );
}

#[test]
#[ignore]
fn simulated_thousand_box_fleets_many_seeds() {
    let n = std::env::var("SIM_LARGE_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);
    let totals = run_fleet(seeds(0..n), 1500, &large_world);
    eprintln!(
        "{n} fleets of a thousand boxes: {} steps, {} failures, {} rebuilt",
        totals.4, totals.0, totals.1
    );
}

// The same with real pieces: a client, boxes in memory, and the box-side
// repair rounds, with boxes going silent, coming back, losing everything or
// having bytes changed, one at a time as a 2+1 ratio allows.
#[test]
fn simulated_boxes_with_real_pieces_keep_every_file() {
    each_seed(seeds(100..106), |seed| {
        let mut rng = Rng(seed);
        let tmp = TempDir::new().unwrap();
        let (mut c, _) = init_client(&tmp.path().join("dev"), "laptop");
        let mut now = 1_000_000u64;
        c.clock = Some(now);
        let boxes: Vec<Arc<MemStore>> = (0..7).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        for (i, b) in boxes.iter().enumerate() {
            c.attach(
                i as u64 + 1,
                &format!("r{}", i % 3),
                &format!("h{i}"),
                &format!("b{i}"),
                b.clone(),
            );
        }
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for i in 0..24 {
            let len = 1000 + rng.below(1_500_000) as usize;
            let bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
            let name = format!("dir{}/f{i}", i % 4);
            c.put(&name, &bytes).unwrap();
            files.insert(name, bytes);
        }
        c.sync().unwrap();
        let keys = root(&c);
        let mut down: Option<usize> = None;
        for step in 0..60 {
            now += 120 + rng.below(4000);
            c.clock = Some(now);
            match (down, rng.below(6)) {
                (None, 0) => {
                    let b = rng.below(7) as usize;
                    if std::env::var("SIM_DEBUG").is_ok() {
                        eprintln!("offline {b}");
                    }
                    boxes[b].offline.store(true, Ordering::SeqCst);
                    down = Some(b);
                }
                (None, 1) => {
                    let b = rng.below(7) as usize;
                    if std::env::var("SIM_DEBUG").is_ok() {
                        eprintln!("wipe {b}");
                    }
                    boxes[b].wipe();
                    down = Some(b);
                }
                (None, 2) => {
                    let b = rng.below(7) as usize;
                    if std::env::var("SIM_DEBUG").is_ok() {
                        eprintln!("tamper {b}");
                    }
                    for n in boxes[b].list("pieces/").unwrap() {
                        boxes[b].tamper(&n, 5000);
                    }
                    down = Some(b);
                }
                (Some(b), _) if rng.chance(300) => boxes[b].offline.store(false, Ordering::SeqCst),
                _ => {}
            }
            let r = c.repair(false).unwrap();
            if std::env::var("SIM_DEBUG").is_ok() {
                eprintln!("step {step} t={now} down={down:?} {r:?}");
            }
            if r.stuck != 0 {
                for (i, b) in boxes.iter().enumerate() {
                    let pieces = b.list("pieces/").unwrap_or_default();
                    for name in b.list("stripes/").unwrap_or_default() {
                        let st = commonty_storage::stripe::Stripe::decode(&b.get(&name).unwrap())
                            .unwrap();
                        eprintln!(
                            "box {} {name} rev {} holders {:?}",
                            i + 1,
                            st.rev,
                            st.holders
                                .iter()
                                .map(|h| (h.piece, h.place, h.gen))
                                .collect::<Vec<_>>()
                        );
                    }
                    eprintln!(
                        "box {} pieces {:?}",
                        i + 1,
                        pieces
                            .iter()
                            .map(|p| &p[p.len() - 12..])
                            .collect::<Vec<_>>()
                    );
                }
            }
            assert_eq!(r.stuck, 0, "seed {seed} step {step}: a stripe is stuck");
            // the failed box is healthy again once nothing waits on it
            if let Some(b) = down {
                if !boxes[b].offline.load(Ordering::SeqCst) && r.waiting == 0 {
                    down = None;
                }
            }
            if step % 15 == 14 {
                let mut reader = Client::create(
                    &tmp.path().join(format!("reader{step}")),
                    "reader",
                    Keys::from_master(*keys.master()),
                )
                .unwrap();
                for (i, b) in boxes.iter().enumerate() {
                    reader.attach(
                        i as u64 + 1,
                        &format!("r{}", i % 3),
                        &format!("h{i}"),
                        &format!("b{i}"),
                        b.clone(),
                    );
                }
                reader.sync().unwrap();
                for (name, bytes) in &files {
                    assert_eq!(
                        &reader.get(name).unwrap(),
                        bytes,
                        "seed {seed} step {step}: {name}"
                    );
                }
            }
        }
    });
}

// Growing from one disk to many: a 3+2 folder starts as one whole sealed copy
// (1+0) and is re-encoded as disks arrive, never two pieces on a disk, every
// file readable after every step, until it reaches 3+2.
#[test]
fn growing_from_one_disk_reaches_the_target_with_no_loss() {
    use commonty_storage::stripe::piece_name;
    use commonty_storage_core::ratio::effective_ratio;
    each_seed(seeds(200..203), |seed| {
        let mut rng = Rng(seed);
        let tmp = TempDir::new().unwrap();
        let (mut c, _) = init_client(&tmp.path().join("dev"), "laptop");
        c.clock = Some(1_000_000);
        c.set_ratio("/", 3, 2).unwrap();
        let mut boxes: Vec<Arc<MemStore>> = vec![];
        let add = |c: &mut Client, boxes: &mut Vec<Arc<MemStore>>, rng: &mut Rng| {
            let b = Arc::new(MemStore::new(1 << 40));
            let i = boxes.len();
            c.attach(
                i as u64 + 1,
                &format!("r{}", rng.below(3)),
                &format!("h{i}"),
                &format!("b{i}"),
                b.clone(),
            );
            boxes.push(b);
        };
        add(&mut c, &mut boxes, &mut rng);
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for i in 0..10 {
            let len = 1000 + rng.below(900_000) as usize;
            let bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
            files.insert(format!("f{i}"), bytes.clone());
            c.put(&format!("f{i}"), &bytes).unwrap();
        }
        c.sync().unwrap();
        let keys = root(&c);
        let mut step = 0;
        while boxes.len() < 7 {
            for _ in 0..1 + rng.below(2) {
                if boxes.len() < 7 {
                    add(&mut c, &mut boxes, &mut rng);
                }
            }
            c.sync().unwrap();
            let want = effective_ratio(3, 2, boxes.len() as u64).unwrap();
            for b in c.cat.bundles.values() {
                let st = b.stripe.as_ref().unwrap();
                assert_eq!(
                    (st.k as u64, st.m as u64),
                    want,
                    "seed {seed}: {} boxes",
                    boxes.len()
                );
                assert!(b.old.is_none());
                for box_ in &boxes {
                    let mine = (0..st.n())
                        .filter(|i| {
                            box_.exists(&piece_name(&st.bundle, st.k, st.m, *i))
                                .unwrap()
                        })
                        .count();
                    assert!(mine <= 1, "seed {seed}: two pieces of a stripe on one disk");
                }
            }
            // nothing of an old ratio is left behind
            for box_ in &boxes {
                for name in box_.list("pieces/").unwrap() {
                    assert!(
                        name.contains(&format!(".{}-{}.", want.0, want.1)),
                        "seed {seed}: left over {name}"
                    );
                }
            }
            let mut reader = Client::create(
                &tmp.path().join(format!("reader{step}")),
                "reader",
                Keys::from_master(*keys.master()),
            )
            .unwrap();
            for (i, b) in boxes.iter().enumerate() {
                reader.attach(
                    i as u64 + 1,
                    "r",
                    &format!("h{i}"),
                    &format!("b{i}"),
                    b.clone(),
                );
            }
            reader.sync().unwrap();
            for (name, bytes) in &files {
                assert_eq!(
                    &reader.get(name).unwrap(),
                    bytes,
                    "seed {seed} with {} boxes: {name}",
                    boxes.len()
                );
            }
            step += 1;
        }
        let st = c
            .cat
            .bundles
            .values()
            .next()
            .unwrap()
            .stripe
            .clone()
            .unwrap();
        assert_eq!((st.k, st.m), (3, 2));
        assert!(c
            .status()
            .ratios
            .iter()
            .all(|r| r.effective == vec![((3, 2), r.effective[0].1)]));
    });
}
