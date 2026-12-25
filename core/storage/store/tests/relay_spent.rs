//! Boxes with no direct path between their houses, on the Cloudflare relay's
//! allowance of a box (relay_budget::BOX): 10 frames a minute, 200 a day. A
//! round that may not ask says nothing of the other boxes. Found on
//! 2026-12-23: in a healthy fleet every round of every box said "stuck", and
//! with three boxes in one house its pieces elsewhere were rebuilt there
use commonty_storage::boxes::{not_asked, unasked, MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::repair::{good_piece, run_box_batch, Asked, Fleet, Frames, FullCheck, Helpers, LocalArbiter, Quiet, Report, Silences, Throttle, Unmetered, WEEK};
use commonty_storage::round::Round;
use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
use commonty_storage::{erasure, piece};
use commonty_storage_core::durable::Holder;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const ROUND: u64 = 300;
const T0: u64 = 1_800_000_000 / 86_400 * 86_400;

#[derive(Default)]
struct Allowance {
    now: u64,
    minute: (u64, u32),
    day: (u64, u32),
}

impl Allowance {
    fn take(&mut self) -> io::Result<()> {
        if self.minute.0 != self.now / 60 {
            self.minute = (self.now / 60, 0);
        }
        if self.day.0 != self.now / 86_400 {
            self.day = (self.now / 86_400, 0);
        }
        if self.minute.1 >= 10 || self.day.1 >= 200 {
            return Err(unasked("relay budget".into()));
        }
        self.minute.1 += 1;
        self.day.1 += 1;
        Ok(())
    }
}

struct Relayed(Arc<MemStore>, Arc<Mutex<Allowance>>);

impl Relayed {
    fn asked(&self) -> io::Result<&MemStore> {
        self.1.lock().unwrap().take()?;
        Ok(&self.0)
    }
}

impl PieceStore for Relayed {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.asked()?.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.asked()?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.asked()?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.asked()?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.asked()?.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.asked()?.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.asked()?.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { self.asked()?.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.asked()?.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.asked()?.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

struct World {
    _dir: TempDir,
    c: Client,
    houses: Vec<u8>,
    boxes: Vec<Arc<MemStore>>,
    stripes: Vec<Stripe>,
}

fn world(houses: &[u8], n: u32, (k, m): (u32, u32)) -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    let boxes: Vec<_> = houses.iter().map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, s) in boxes.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{}", houses[i]), &format!("h{}", houses[i]), &format!("b{i}"), s.clone());
    }
    let mut stripes = Vec::new();
    for x in 0..n {
        let data: Vec<u8> = x.to_le_bytes().repeat(100);
        let bundle = *blake3::hash(&data).as_bytes();
        let (len, pieces) = erasure::split(&data, k as usize, m as usize).unwrap();
        let mut st = Stripe {
            bundle, k, m,
            piece_len: len as u64,
            len: data.len() as u64,
            fingerprints: vec![], roots: vec![], signer: [0; 32], signature: [0; 64], rev: 1, holders: vec![],
        };
        for (j, p) in pieces.iter().enumerate() {
            let at = (j + x as usize) % boxes.len();
            let (file, fp) = piece::make(&bundle, j as u32, k, m, p);
            st.fingerprints.push(fp);
            st.roots.push(fp);
            st.holders.push(Holder { piece: j as u64, place: at as u64 + 1, gen: 0 });
            boxes[at].put(&piece_name(&bundle, k, m, j as u32), &file).unwrap();
        }
        st.sign(c.device_key().as_ref());
        for h in &st.holders {
            boxes[h.place as usize - 1].put(&stripe_name(&bundle, k, m), &st.encode()).unwrap();
        }
        stripes.push(st);
    }
    World { _dir: dir, c, houses: houses.to_vec(), boxes, stripes }
}

impl World {
    fn run(&self, rounds: u64, gone: Option<usize>) -> Report {
        self.run_with(rounds, gone, None, None)
    }

    // every box's rounds for `rounds` times five minutes, as the service
    // builds them (Repairer::fleet); `gone` answers nobody from the start,
    // `left` is on no box's list from the round given, though it is up, and
    // every box starts again in round `restart`
    fn run_with(&self, rounds: u64, gone: Option<usize>, left: Option<(usize, u64)>, restart: Option<u64>) -> Report {
        if let Some(g) = gone {
            self.boxes[g].offline.store(true, SeqCst);
        }
        let owner = self.c.signers();
        let known = self.c.fleet().places;
        let arbiter = LocalArbiter::from_seed([5; 32]);
        let mut own: Vec<_> = (0..self.boxes.len())
            .map(|_| (Arc::new(Mutex::new(Allowance::default())), Throttle::new(1 << 30), Quiet::default(), Silences::new(T0), String::new()))
            .collect();
        let mut total = Report::default();
        for r in 0..rounds {
            let now = T0 + r * ROUND;
            for (me, (allowance, throttle, quiet, silences, after)) in own.iter_mut().enumerate() {
                let out = |i: usize| left.is_some_and(|(b, from)| b == i && r >= from);
                if gone == Some(me) || out(me) {
                    continue;
                }
                if restart == Some(r) {
                    *silences = Silences::new(now);
                }
                allowance.lock().unwrap().now = now;
                silences.begin();
                let (mut places, mut stores) = (vec![], vec![]);
                for i in std::iter::once(me).chain((0..self.boxes.len()).filter(|i| *i != me && !out(*i))) {
                    let s: Arc<dyn PieceStore> = if self.houses[i] == self.houses[me] {
                        self.boxes[i].clone()
                    } else {
                        Arc::new(Relayed(self.boxes[i].clone(), allowance.clone()))
                    };
                    let id = i as u64 + 1;
                    let free = s.free();
                    let asked = match &free {
                        Ok(_) => Asked::Answered,
                        Err(e) if not_asked(e) => Asked::NotAsked,
                        Err(_) => Asked::Silent,
                    };
                    silences.note(id, asked, now);
                    let _ = s.disks();
                    let mut p = known.iter().find(|p| p.id == id).copied().unwrap();
                    p.up = asked == Asked::Answered || (asked == Asked::NotAsked && silences.of(id, now) == 0);
                    p.free = 1 << 40;
                    places.push(p);
                    stores.push(Some(s));
                }
                let h = Helpers { spots: 8, arbiter: &arbiter, throttle, now, full: FullCheck { since: now, every: WEEK }, quiet, frames: &Unmetered };
                let (rep, next, done, _, _) =
                    run_box_batch(&Fleet { places, stores }, 0, &owner, &|p| silences.of(p, now), &h, after, 32, u64::MAX).unwrap();
                *after = if done { String::new() } else { next };
                total.add(&rep);
            }
        }
        total
    }

    // copies of each piece on the boxes that answer: the most and the least
    fn copies(&self) -> (usize, usize) {
        let counts = self.stripes.iter().flat_map(|st| {
            (0..st.k + st.m).map(move |p| self.boxes.iter().filter(|b| good_piece(b.as_ref(), st, p).is_some()).count())
        });
        counts.fold((0, usize::MAX), |(a, z), n| (a.max(n), z.min(n)))
    }
}

#[test]
fn a_healthy_fleet_on_the_relay_never_says_stuck() {
    let w = world(&[1, 2, 3, 4], 100, (2, 1));
    // past the day's frames, spent in the first 100 minutes, and into the next
    let r = w.run(300, None);
    assert_eq!((r.stuck, r.missing_pieces, r.short_stripes, r.waiting, r.no_room, r.rebuilt), (0, 0, 0, 0, 0, 0), "{r:?}");
    assert!(r.not_asked > 0, "the allowance was never spent: {r:?}");
    assert_eq!(w.copies(), (1, 1));
}

#[test]
fn a_house_does_not_rebuild_what_a_box_elsewhere_holds() {
    for ratio in [(2, 1), (1, 1)] {
        let w = world(&[1, 1, 1, 2], 40, ratio);
        let r = w.run(300, None);
        assert_eq!((r.rebuilt, r.stuck, r.missing_pieces), (0, 0, 0), "{ratio:?} {r:?}");
        assert!(r.not_asked > 0, "{r:?}");
        assert_eq!(w.copies(), (1, 1), "{ratio:?}");
    }
}

// The same house, the box elsewhere really gone: asked in vain while there
// are frames, so its pieces come back in the house, which needs no relay
#[test]
fn a_box_that_is_gone_is_still_found_out() {
    let w = world(&[1, 1, 1, 2], 40, (2, 1));
    let r = w.run(20, Some(3));
    assert_eq!(r.rebuilt, 30, "{r:?}");
    assert_eq!(w.copies(), (1, 1));
}

// A round's watch on the others (round.rs) lets this box's own refusal
// through as it is: the box is not asked besides whether it is there, loses
// no time by it, and is asked again when there are frames
#[test]
fn a_refusal_of_our_own_makes_no_box_away_for_the_round() {
    struct Spent(AtomicUsize, Mutex<Vec<&'static str>>);
    impl Spent {
        fn ask<T>(&self, op: &'static str, v: T) -> io::Result<T> {
            self.1.lock().unwrap().push(op);
            if self.0.load(SeqCst) == 0 { Ok(v) } else { self.0.fetch_sub(1, SeqCst); Err(unasked("relay budget".into())) }
        }
    }
    impl PieceStore for Spent {
        fn put(&self, _: &str, _: &[u8]) -> io::Result<()> { self.ask("put", ()) }
        fn get(&self, _: &str) -> io::Result<Vec<u8>> { self.ask("get", vec![1]) }
        fn get_range(&self, _: &str, _: u64, _: u64) -> io::Result<Vec<u8>> { self.ask("get_range", vec![1]) }
        fn exists(&self, _: &str) -> io::Result<bool> { self.ask("exists", true) }
        fn delete(&self, _: &str) -> io::Result<()> { self.ask("delete", ()) }
        fn list(&self, _: &str) -> io::Result<Vec<String>> { self.ask("list", vec![]) }
        fn list_page(&self, _: &str, _: &str, _: usize) -> io::Result<Vec<String>> { self.ask("list_page", vec![]) }
        fn free(&self) -> io::Result<u64> { self.ask("free", 1) }
        fn space(&self) -> io::Result<(u64, u64)> { self.ask("space", (1, 1)) }
        fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.ask("disks", vec![]) }
        fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
        commonty_storage::no_retention!();
    }
    let s = Arc::new(Spent(3.into(), Mutex::default()));
    let time = Arc::new(Mutex::new(std::time::Duration::ZERO));
    let clock = time.clone();
    // half of what a box may cost in vain passes at every look at the clock
    let round = Round::timed(Round::MOST, Arc::new(move || {
        let mut t = clock.lock().unwrap();
        *t += Round::VAIN / 2;
        *t
    }));
    let w = round.watch(s.clone());
    assert!(not_asked(&w.get_range("pieces/a", 0, 1).unwrap_err()));
    assert!(not_asked(&w.get("pieces/a").unwrap_err()));
    assert!(not_asked(&w.put("pieces/a", &[]).unwrap_err()));
    assert_eq!(w.get("pieces/a").unwrap(), [1]);
    assert_eq!(*s.1.lock().unwrap(), ["get_range", "get", "put", "get"], "asked besides");
}

// A box taken off the list answered to the last: its pieces come back though
// nobody asks for it again, and also when the others start again meanwhile
#[test]
fn a_box_no_longer_on_the_list_is_silent_from_then() {
    for restart in [None, Some(4)] {
        let w = world(&[1, 1, 1, 1], 40, (2, 1));
        let r = w.run_with(4, None, Some((3, 3)), restart);
        assert_eq!(r.rebuilt, 0, "{restart:?}: not due yet: {r:?}");
        let w = world(&[1, 1, 1, 1], 40, (2, 1));
        let r = w.run_with(20, None, Some((3, 3)), restart);
        assert_eq!(r.rebuilt, 30, "{restart:?}: {r:?}");
    }
}

#[test]
fn time_nobody_asked_is_no_silence() {
    let mut s = Silences::new(100);
    let mut round = |asked: Option<Asked>, now: u64| {
        s.begin();
        if let Some(a) = asked {
            s.note(1, a, now);
        }
        s.of(1, now)
    };
    assert_eq!(round(None, 400), 300, "a place no one names");
    assert_eq!(round(Some(Asked::NotAsked), 700), 0);
    assert_eq!(round(Some(Asked::NotAsked), 90_000), 0);
    // asked in vain once after a day without asking: silent from there
    assert_eq!(round(Some(Asked::Silent), 90_300), 300);
    // and no more by the clock alone while it may not ask
    assert_eq!(round(Some(Asked::NotAsked), 170_000), 300);
    assert_eq!(round(Some(Asked::Silent), 170_300), 80_300);
    assert_eq!(round(Some(Asked::Answered), 170_600), 0);
    // named no more: not asked for either, and no refusal of ours
    assert_eq!(round(None, 170_900), 300);
    assert_eq!(round(None, 260_000), 89_400);
    // nor does a refusal hold the clock past its round
    assert_eq!(round(Some(Asked::NotAsked), 260_300), 0);
    assert_eq!(round(None, 260_900), 600);
}

// The one stripe of a round looked after over the relay: every holder was
// asked, the rebuild's own frames are refused, and some for looking are left.
// Begun on those, it sent the piece and not the record (2026-12-23)
#[test]
fn a_rebuild_refused_its_frames_does_not_begin_on_those_for_looking() {
    struct Looking { left: Arc<Mutex<Allowance>>, frames: u32, grants: bool }
    impl Frames for Looking {
        // the day's 200, all but `frames` gone
        fn look(&self) {
            *self.left.lock().unwrap() = Allowance { now: T0, minute: (T0 / 60, 0), day: (T0 / 86_400, 200 - self.frames) };
        }
        fn rebuild(&self, _: u32) -> bool { self.grants }
        fn looked(&self) -> bool { self.left.lock().unwrap().minute.1 > 0 }
    }
    let rebuild = |frames: u32, grants: bool| {
        let w = world(&[1, 2, 3, 4], 1, (2, 1));
        w.boxes[2].offline.store(true, SeqCst);
        let st = &w.stripes[0];
        let (arbiter, throttle, quiet) = (LocalArbiter::from_seed([5; 32]), Throttle::new(1 << 30), Quiet::default());
        for me in 0..2 {
            let left = Arc::new(Mutex::new(Allowance::default()));
            let others = std::iter::once(me).chain((0..4).filter(|i| *i != me));
            let known = w.c.fleet().places;
            let (places, stores) = others.map(|i| {
                let mut p = known.iter().find(|p| p.id == i as u64 + 1).copied().unwrap();
                (p.up, p.free) = (i != 2, 1 << 40);
                let s: Arc<dyn PieceStore> = if i == me { w.boxes[i].clone() } else { Arc::new(Relayed(w.boxes[i].clone(), left.clone())) };
                (p, Some(s))
            }).unzip();
            let frames = Looking { left, frames, grants };
            let h = Helpers { spots: 0, arbiter: &arbiter, throttle: &throttle, now: T0, full: FullCheck { since: T0, every: WEEK }, quiet: &quiet, frames: &frames };
            run_box_batch(&Fleet { places, stores }, 0, &w.c.signers(), &|p| if p == 3 { 10 * WEEK } else { 0 }, &h, "", 32, u64::MAX).unwrap();
        }
        (w.boxes[3].exists(&piece_name(&st.bundle, 2, 1, 2)).unwrap(), w.boxes[3].exists(&stripe_name(&st.bundle, 2, 1)).unwrap())
    };
    assert_eq!(rebuild(200, true), (true, true), "with its frames it is done");
    for frames in 0..=10 {
        assert_eq!(rebuild(frames, false), (false, false), "{frames} frames for looking: (piece, record)");
    }
}

// A box that once did not serve a piece, and is written that piece again, has
// it: the old clock does not stand while nobody may ask
#[test]
fn a_piece_just_written_is_not_counted_silent() {
    // the day's 200 gone but for those of a rebuild
    struct Spending<'a>(Arc<Mutex<Allowance>>, &'a AtomicUsize);
    impl Frames for Spending<'_> {
        fn look(&self) {
            *self.0.lock().unwrap() = Allowance { now: T0, minute: (T0 / 60, 0), day: (T0 / 86_400, 200) };
        }
        fn rebuild(&self, _: u32) -> bool {
            self.1.fetch_add(1, SeqCst);
            *self.0.lock().unwrap() = Allowance { now: T0, minute: (T0 / 60, 0), day: (T0 / 86_400, 0) };
            true
        }
    }
    let w = world(&[1, 2, 3, 4, 5], 1, (2, 1));
    w.boxes[2].offline.store(true, SeqCst);
    let (st, owner) = (&w.stripes[0], w.c.signers());
    let dir = TempDir::new().unwrap();
    let hex: String = owner.owner.iter().map(|b| format!("{b:02x}")).collect();
    // each of the two free boxes once left this piece unserved for a day
    let old: Vec<String> = [4, 5].map(|at| format!("\"{hex}/{at}/{}/2\":[0,90000]", stripe_name(&st.bundle, st.k, st.m))).into();
    std::fs::write(dir.path().join("quiet"), format!("{{{}}}", old.join(","))).unwrap();
    let (arbiter, throttle, quiet) = (LocalArbiter::from_seed([5; 32]), Throttle::new(1 << 30), Quiet::open(dir.path(), "quiet", 1));
    let round = |me: usize, frames: &dyn Frames, left: &Arc<Mutex<Allowance>>| {
        let known = w.c.fleet().places;
        let (places, stores) = std::iter::once(me).chain((0..5).filter(|i| *i != me)).map(|i| {
            let mut p = known.iter().find(|p| p.id == i as u64 + 1).copied().unwrap();
            (p.up, p.free) = (i != 2, 1 << 40);
            let s: Arc<dyn PieceStore> = if i == me { w.boxes[i].clone() } else { Arc::new(Relayed(w.boxes[i].clone(), left.clone())) };
            (p, Some(s))
        }).unzip();
        let h = Helpers { spots: 0, arbiter: &arbiter, throttle: &throttle, now: T0, full: FullCheck { since: T0, every: WEEK }, quiet: &quiet, frames };
        let silence = |p| if p == 3 { 90_000 } else { 0 };
        run_box_batch(&Fleet { places, stores }, 0, &owner, &silence, &h, "", 32, u64::MAX).unwrap().0
    };
    // the piece of the box that is gone goes to a free one
    let (first, later) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let rebuilt: usize = (0..2).map(|me| {
        let left = Arc::new(Mutex::new(Allowance::default()));
        round(me, &Spending(left.clone(), &first), &left).rebuilt
    }).sum();
    assert_eq!(rebuilt, 1);
    assert!(w.boxes[3..].iter().any(|b| good_piece(b.as_ref(), st, 2).is_some()));
    // and stays there, round after round that may not ask
    let again: usize = (0..6).map(|r| {
        let left = Arc::new(Mutex::new(Allowance::default()));
        round([0, 1, 3][r % 3], &Spending(left.clone(), &later), &left).rebuilt
    }).sum();
    // nothing is written again, and no round even sets out to
    assert_eq!((again, later.load(SeqCst)), (0, 0));
}

// A box that answers, and may not be asked about a piece now, is not counted
// as lacking it for the time it once was away: it is asked before the piece is
// sent again
#[test]
fn a_returned_box_is_asked_before_its_piece_is_sent_again() {
    // none for looking; the rebuild itself would be paid
    struct Later(Arc<Mutex<Allowance>>);
    impl Frames for Later {
        fn look(&self) {
            *self.0.lock().unwrap() = Allowance { now: T0, minute: (T0 / 60, 0), day: (T0 / 86_400, 200) };
        }
        fn rebuild(&self, _: u32) -> bool {
            *self.0.lock().unwrap() = Allowance { now: T0, minute: (T0 / 60, 0), day: (T0 / 86_400, 0) };
            true
        }
    }
    let w = world(&[1, 2, 3, 4], 1, (2, 1));
    let (st, owner) = (&w.stripes[0], w.c.signers());
    let dir = TempDir::new().unwrap();
    let hex: String = owner.owner.iter().map(|b| format!("{b:02x}")).collect();
    // the third box once left its piece unserved for a day, and is back
    let key = format!("{hex}/3/{}/2", stripe_name(&st.bundle, st.k, st.m));
    std::fs::write(dir.path().join("quiet"), format!("{{\"{key}\":[0,90000]}}")).unwrap();
    let (arbiter, throttle, quiet) = (LocalArbiter::from_seed([5; 32]), Throttle::new(1 << 30), Quiet::open(dir.path(), "quiet", 1));
    let rebuilt: usize = (0..2).map(|me| {
        let left = Arc::new(Mutex::new(Allowance::default()));
        let known = w.c.fleet().places;
        let (places, stores) = std::iter::once(me).chain((0..4).filter(|i| *i != me)).map(|i| {
            let mut p = known.iter().find(|p| p.id == i as u64 + 1).copied().unwrap();
            (p.up, p.free) = (true, 1 << 40);
            let s: Arc<dyn PieceStore> = if i == me { w.boxes[i].clone() } else { Arc::new(Relayed(w.boxes[i].clone(), left.clone())) };
            (p, Some(s))
        }).unzip();
        let frames = Later(left);
        let h = Helpers { spots: 0, arbiter: &arbiter, throttle: &throttle, now: T0, full: FullCheck { since: T0, every: WEEK }, quiet: &quiet, frames: &frames };
        run_box_batch(&Fleet { places, stores }, 0, &owner, &|_| 0, &h, "", 32, u64::MAX).unwrap().0.rebuilt
    }).sum();
    assert_eq!(rebuilt, 0);
}
