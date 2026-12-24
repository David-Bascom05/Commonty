//! A box that goes while another's round runs. Asking one that has gone takes
//! 23 s on a house's network (two dials of the transport, then TCP), and the
//! round asked it again for every stripe: storage-mixed, 2026-12-23, a round
//! of six stripes took over five minutes, and the piece whose turn was that
//! box's was not rebuilt meanwhile, nor counted by any other
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::round::Round;
use commonty_storage::repair::{run_box, run_box_batch, Fleet, FullCheck, Helpers, LocalArbiter, Quiet, Report, Throttle, Unmetered, WEEK};
use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
use commonty_storage::{erasure, piece};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::repair::{RELAXED_AFTER, URGENT_AFTER};
use std::io;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

#[derive(Clone, Default)]
struct Clock(Arc<Mutex<Duration>>);
impl Clock {
    fn pass(&self, d: Duration) { *self.0.lock().unwrap() += d; }
    fn at(&self) -> Duration { *self.0.lock().unwrap() }
    fn round(&self) -> Round {
        let (c, start) = (self.clone(), self.at());
        Round::timed(Round::MOST, Arc::new(move || c.at() - start))
    }
}

// what an ask takes of a box that has gone, and at most of one that takes
// the connection and never answers (link.rs, noise.rs, the relay)
const GONE: Duration = Duration::from_secs(23);
const HANG: Duration = Duration::from_secs(360);

// a box as another reaches it: each answer takes `takes`, and after `answers`
// of them each ask takes `hang` and has none. It may still say how much room
// it has. `asked` counts the asks in vain, `heard` the pieces it answered for
struct Way {
    to: Arc<MemStore>,
    clock: Clock,
    takes: Duration,
    hang: Duration,
    says_free: bool,
    // a line too slow for a whole piece
    small_only: bool,
    answers: AtomicUsize,
    in_vain: AtomicUsize,
    heard: Mutex<BTreeSet<String>>,
}

impl Way {
    fn to(w: &World, b: usize, answers: usize, hang: Duration) -> Way {
        Way {
            to: w.boxes[b].clone(), clock: w.clock.clone(), takes: Duration::ZERO, hang, says_free: false, small_only: false,
            answers: answers.into(), in_vain: 0.into(), heard: Mutex::default(),
        }
    }

    fn asked(&self) -> io::Result<&MemStore> {
        if self.answers.load(SeqCst) == 0 {
            self.in_vain.fetch_add(1, SeqCst);
            self.clock.pass(self.hang);
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no connection"));
        }
        self.answers.fetch_sub(1, SeqCst);
        self.clock.pass(self.takes);
        Ok(&self.to)
    }
}

impl PieceStore for Way {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.asked()?.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> {
        if self.small_only && n.starts_with("pieces/") {
            self.in_vain.fetch_add(1, SeqCst);
            self.clock.pass(self.hang);
            return Err(io::Error::new(io::ErrorKind::TimedOut, "frame read deadline"));
        }
        self.asked()?.get(n)
    }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> {
        let to = self.asked()?;
        self.heard.lock().unwrap().insert(n.to_string());
        to.get_range(n, o, l)
    }
    fn exists(&self, n: &str) -> io::Result<bool> { self.asked()?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.asked()?.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.asked()?.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.asked()?.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { if self.says_free { self.to.free() } else { self.asked()?.free() } }
    fn space(&self) -> io::Result<(u64, u64)> { self.asked()?.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.asked()?.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

const STRIPES: u32 = 20;

struct World {
    // whether a block of every piece is read too
    spots: u32,
    clock: Clock,
    _dir: TempDir,
    c: Client,
    boxes: Vec<Arc<MemStore>>,
    arbiter: LocalArbiter,
    throttle: Throttle,
    quiet: Quiet,
}

// four boxes, 2+1: every stripe on boxes 1, 2 and 3
fn world() -> World {
    world_of(STRIPES)
}

fn world_of(stripes: u32) -> World {
    world_on(4, stripes, |_| [0, 1, 2])
}

// `n` boxes; which of them hold the pieces of stripe x
fn world_on(n: usize, stripes: u32, on: fn(u32) -> [usize; 3]) -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    let boxes: Vec<_> = (0..n).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, s) in boxes.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), s.clone());
    }
    for x in 0..stripes {
        let data: Vec<u8> = x.to_le_bytes().repeat(100);
        let bundle = *blake3::hash(&data).as_bytes();
        let (len, pieces) = erasure::split(&data, 2, 1).unwrap();
        let mut st = Stripe {
            bundle, k: 2, m: 1, piece_len: len as u64, len: data.len() as u64,
            fingerprints: vec![], roots: vec![], signer: [0; 32], signature: [0; 64], rev: 1, holders: vec![],
        };
        for (j, p) in pieces.iter().enumerate() {
            let (file, fp) = piece::make(&bundle, j as u32, 2, 1, p);
            st.fingerprints.push(fp);
            st.roots.push(fp);
            st.holders.push(Holder { piece: j as u64, place: on(x)[j] as u64 + 1, gen: 0 });
            boxes[on(x)[j]].put(&piece_name(&bundle, 2, 1, j as u32), &file).unwrap();
        }
        st.sign(c.device_key().as_ref());
        for b in on(x) {
            boxes[b].put(&stripe_name(&bundle, 2, 1), &st.encode()).unwrap();
        }
    }
    World { spots: 0, clock: Clock::default(), _dir: dir, c, boxes, arbiter: LocalArbiter::from_seed([5; 32]), throttle: Throttle::new(1 << 30), quiet: Quiet::default() }
}

type Ways<'a> = &'a [(u64, &'a Arc<Way>)];

impl World {
    // the round of the box at `me` from `after`, as the service runs it, with
    // these ways to others in place of theirs; `silent` for how long box 1
    // was at its start. Its report, and how many stripes it looked at
    fn page(&self, me: u64, now: u64, ways: Ways, silent: u64, after: &mut String, limit: usize) -> (Report, usize) {
        let mut fleet: Fleet = self.c.fleet();
        let asks = self.clock.round();
        for (p, s) in fleet.places.iter_mut().zip(&mut fleet.stores).filter(|(p, _)| p.id != me) {
            if let Some((_, w)) = ways.iter().find(|(id, _)| *id == p.id) {
                *s = Some((*w).clone());
            }
            p.up &= p.id != 1 || silent == 0;
            *s = s.take().map(|s| asks.watch(s));
        }
        let h = Helpers {
            spots: self.spots, arbiter: &self.arbiter, throttle: &self.throttle, now, full: FullCheck { since: now, every: WEEK }, quiet: &self.quiet, frames: &Unmetered,
        };
        let me = fleet.places.iter().position(|p| p.id == me).unwrap();
        let silence = |p| if p == 1 { silent } else { 0 };
        let (r, next, done, _, looked) = run_box_batch(&fleet, me, &self.c.signers(), &silence, &h, after, limit, u64::MAX).unwrap();
        *after = if done { String::new() } else { next };
        (r, looked)
    }

    fn round(&self, me: u64, now: u64, ways: Ways, silent: u64) -> Report {
        self.page(me, now, ways, silent, &mut String::new(), 32).0
    }

    fn copies(&self, b: usize) -> usize {
        self.boxes[b].list("pieces/").unwrap().len()
    }
}

const T: u64 = 1_000_000;

#[test]
fn a_box_that_goes_during_a_round_is_not_asked_for_every_stripe() {
    // at once, and after some stripes
    for answers in [0, 17] {
        let w = world();
        let way = Arc::new(Way::to(&w, 0, answers, GONE));
        let r = w.round(2, T, &[(1, &way)], 0);
        assert_eq!((r.stripes, r.rebuilt, r.stuck, r.no_room), (STRIPES as usize, 0, 0, 0), "{r:?}");
        // the ask that failed, and whether it is there at all
        assert_eq!(way.in_vain.load(SeqCst), 2);
        // its pieces are due when they were due before, and no sooner
        assert_eq!(w.round(2, T + 10, &[], URGENT_AFTER - 1).rebuilt, 0);
        assert!(w.round(2, T + 20, &[], URGENT_AFTER).rebuilt > 0);
    }
}

// Back in the same round: nothing but that round is lost by it, however long
// until the box misses an answer again
#[test]
fn a_box_that_restarts_during_a_round_loses_only_the_round() {
    for answers in [0, 17] {
        for later in [URGENT_AFTER, 10 * RELAXED_AFTER] {
            let w = world();
            w.round(2, T, &[(1, &Arc::new(Way::to(&w, 0, answers, GONE)))], 0);
            let r = w.round(2, T + 300, &[], 0);
            assert_eq!((r.rebuilt, r.missing_pieces, r.waiting), (0, 0, 0), "{r:?}");
            let r = w.round(2, T + later, &[(1, &Arc::new(Way::to(&w, 0, answers, GONE)))], 0);
            assert_eq!(r.rebuilt, 0, "{r:?}");
        }
    }
}

// The others take every connection and answer nothing, or answer everything
// so late that it is as good as nothing: the round ends in time, and the
// next one works
#[test]
fn a_round_ends_whatever_the_others_do() {
    for (says_free, answers) in [(false, 0), (true, 0), (false, 5), (false, usize::MAX)] {
        let w = world();
        let ways = [0, 2, 3].map(|i| Arc::new(Way { says_free, takes: HANG, ..Way::to(&w, i, answers, HANG) }));
        let r = w.round(2, T, &[(1, &ways[0]), (3, &ways[1]), (4, &ways[2])], 0);
        assert_eq!(r.rebuilt, 0, "{r:?}");
        // the round, 10 minutes; 7 for each other box, and one last answer
        let most = Round::MOST + 3 * (Round::VAIN + HANG) + HANG;
        assert!(w.clock.at() <= most, "{:?}, at most {most:?}", w.clock.at());
        let r = w.round(2, T + 300, &[], 0);
        assert_eq!((r.rebuilt, r.missing_pieces, r.waiting), (0, 0, 0), "{r:?}");
    }
}

// A dying disk: the box says how much room it has at every start and hangs
// on every piece. Served nothing for that long, it counts as gone; its pieces
// come back, and none is given to it
#[test]
fn a_box_that_answers_but_serves_no_piece_is_gone_in_time() {
    // more than a round looks at
    let w = world_of(80);
    let mut after = [String::new(), String::new()];
    let mut now = T;
    while w.copies(3) < 80 {
        assert!(now < T + 2 * RELAXED_AFTER, "{} of 80 rebuilt", w.copies(3));
        for (i, me) in [2, 3].into_iter().enumerate() {
            let way = Arc::new(Way { says_free: true, ..Way::to(&w, 0, 0, HANG) });
            let (r, looked) = w.page(me, now, &[(1, &way)], 0, &mut after[i], 32);
            assert!(r.rebuilt == 0 || now >= T + URGENT_AFTER, "rebuilt after {} s", now - T);
            assert!(looked > 0 && way.in_vain.load(SeqCst) == 1);
        }
        now += 300;
    }
    assert_eq!((w.copies(0), w.copies(3)), (80, 80));
}

// More stripes than a round gets to, beside a box that hangs: the next goes
// on where it stopped, each is looked at in its turn, and it says so while
// some were not got to
#[test]
fn a_round_cut_short_goes_on_where_it_stopped() {
    let w = world_of(70);
    // 3 asks a stripe, a minute each: a few stripes in ten minutes
    let well = Arc::new(Way { takes: Duration::from_secs(60), ..Way::to(&w, 2, usize::MAX, HANG) });
    let mut after = String::new();
    let (mut looked, mut rounds) = (0, 0);
    while looked < 70 {
        rounds += 1;
        let hangs = Arc::new(Way { says_free: true, ..Way::to(&w, 0, 0, HANG) });
        let (r, n) = w.page(2, T, &[(1, &hangs), (3, &well)], 0, &mut after, 32);
        assert!((2..32).contains(&n), "{n} stripes");
        assert_eq!(r.stripes, n);
        // in each looked at, the piece of the box that hangs, and no more
        assert_eq!(r.waiting, n, "{r:?}");
        assert!(r.scrub_pending || n == 32.min(70 - looked), "{r:?}");
        looked += n;
        assert_eq!(after.is_empty(), looked == 70);
        assert!(well.heard.lock().unwrap().len() >= looked, "passed one over");
    }
    assert_eq!((looked, well.heard.lock().unwrap().len()), (70, 70));
    assert!(rounds > 3, "{rounds}");
}

// Boxes that answer each small question just in time: one stripe takes a
// whole round, and yet those after it are reached
#[test]
fn a_stripe_that_takes_the_round_alone_does_not_hold_up_the_rest() {
    let w = World { spots: 1, ..world_of(40) };
    let mut after = String::new();
    for i in 0..40 {
        let late = [0, 2].map(|b| Arc::new(Way { takes: HANG, ..Way::to(&w, b, usize::MAX, HANG) }));
        let (r, n) = w.page(2, T, &[(1, &late[0]), (3, &late[1])], 0, &mut after, 32);
        assert_eq!((n, r.waiting, r.rebuilt), (1, 1, 0), "{r:?}");
        assert!(r.scrub_pending, "passed unlooked at, and the cycle counts as whole");
        assert_eq!(after.is_empty(), i == 39);
    }
}

// Asks that fail sooner than in a minute, of a box that says it is there:
// they add up, and at a minute it is given up on
#[test]
fn a_box_that_fails_again_and_again_costs_a_round_a_minute() {
    let w = world();
    let way = Arc::new(Way { says_free: true, ..Way::to(&w, 0, 0, GONE) });
    let (_, n) = w.page(2, T, &[(1, &way)], 0, &mut String::new(), 32);
    assert_eq!((n, way.in_vain.load(SeqCst)), (STRIPES as usize, 3));
}

// Two that hang cost the round one ask each, and none of its own time: every
// stripe is looked at with the box that is well
#[test]
fn boxes_that_hang_do_not_use_up_the_time_of_the_others() {
    let w = world_of(32);
    let hangs = [0, 3].map(|b| Arc::new(Way { says_free: true, ..Way::to(&w, b, 0, HANG) }));
    let well = Arc::new(Way { takes: Duration::from_secs(5), ..Way::to(&w, 2, usize::MAX, HANG) });
    let (_, n) = w.page(2, T, &[(1, &hangs[0]), (3, &well), (4, &hangs[1])], 0, &mut String::new(), 32);
    assert_eq!((n, well.heard.lock().unwrap().len()), (32, 32));
    assert!(hangs.iter().all(|w| w.in_vain.load(SeqCst) <= 1), "asked on and on");
}

// A line so slow that no whole piece gets through in time, and every round
// tries one: box 1 is lost, and what it held needs box 3's. Box 3 answers for
// every header, so it is there, and nothing of it is rebuilt elsewhere
#[test]
fn a_box_on_a_slow_line_never_counts_as_gone() {
    let w = world_on(5, 80, |x| if x % 2 == 0 { [0, 1, 2] } else { [2, 1, 3] });
    let mut after = String::new();
    let mut tried = 0;
    for i in 0..60 {
        let slow = Arc::new(Way { small_only: true, ..Way::to(&w, 2, usize::MAX, Duration::from_secs(180)) });
        w.page(2, T + i * 300, &[(3, &slow)], URGENT_AFTER, &mut after, 32);
        tried += slow.in_vain.load(SeqCst);
        assert_eq!(w.copies(4), 0, "round {i}: pieces of a box that is there were rebuilt");
    }
    assert!(tried >= 20, "{tried}");
}

// One answer that does not come says nothing of the box while it answers
// others: every other stripe is looked after
#[test]
fn a_box_that_misses_one_answer_is_asked_on() {
    struct Once(Arc<MemStore>, AtomicUsize);
    impl PieceStore for Once {
        fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.0.put(n, b) }
        fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.0.get(n) }
        fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> {
            if self.1.fetch_add(1, SeqCst) == 3 { return Err(io::ErrorKind::TimedOut.into()); }
            self.0.get_range(n, o, l)
        }
        fn exists(&self, n: &str) -> io::Result<bool> { self.0.exists(n) }
        fn delete(&self, n: &str) -> io::Result<()> { self.0.delete(n) }
        fn list(&self, p: &str) -> io::Result<Vec<String>> { self.0.list(p) }
        fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.0.list_page(p, a, l) }
        fn free(&self) -> io::Result<u64> { self.0.free() }
        fn space(&self) -> io::Result<(u64, u64)> { self.0.space() }
        fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
        fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
        commonty_storage::no_retention!();
    }
    let w = world();
    let once = Arc::new(Once(w.boxes[0].clone(), 0.into()));
    let mut fleet = w.c.fleet();
    let at = fleet.places.iter().position(|p| p.id == 1).unwrap();
    fleet.stores[at] = Some(Round::new(Round::MOST).watch(once.clone()));
    let me = fleet.places.iter().position(|p| p.id == 2).unwrap();
    let h = Helpers { spots: 0, arbiter: &w.arbiter, throttle: &w.throttle, now: 1_000_000, full: FullCheck::ALWAYS, quiet: &w.quiet, frames: &Unmetered };
    let r = run_box(&fleet, me, &w.c.signers(), &|_| 0, &h);
    assert_eq!((r.rebuilt, r.missing_pieces), (0, 1), "{r:?}");
    assert_eq!(once.1.load(SeqCst), STRIPES as usize);
}

// The records a round did not come to are no pieces waiting: the next round
// goes on with them
#[test]
fn records_a_round_did_not_reach_are_not_waiting() {
    let w = world();
    // healthy boxes, each answer late: the round is over before the records are
    let ways = [0, 2, 3].map(|i| Arc::new(Way { takes: HANG, ..Way::to(&w, i, usize::MAX, HANG) }));
    let mut after = String::new();
    let (r, looked) = w.page(2, T, &[(1, &ways[0]), (3, &ways[1]), (4, &ways[2])], 0, &mut after, 32);
    assert!(looked < STRIPES as usize, "{looked}");
    assert_eq!((r.waiting, r.stuck, r.no_room, r.rebuilt), (0, 0, 0, 0), "{r:?}");
    // and it is said that not all were seen
    assert!(r.scrub_pending && !after.is_empty(), "{r:?}");
}
