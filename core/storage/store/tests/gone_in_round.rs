//! A box that goes while another's round runs. Asking one that has gone takes
//! 23 s on a house's network (two dials of the transport, then TCP), and the
//! round asked it again for every stripe: storage-mixed, 2026-12-23, a round
//! of six stripes took over five minutes, and the piece whose turn was that
//! box's was not rebuilt meanwhile, nor counted by any other
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::round::Round;
use commonty_storage::repair::{run_box, Fleet, FullCheck, Helpers, LocalArbiter, Quiet, Report, Throttle};
use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
use commonty_storage::{erasure, piece};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::repair::{RELAXED_AFTER, URGENT_AFTER};
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

// a box as another reaches it: gone after `answers` more answers, and how
// often it was asked since. One that hangs takes `hang` to not answer, and
// may still say how much room it has
struct Way {
    to: Arc<MemStore>,
    answers: AtomicUsize,
    in_vain: AtomicUsize,
    hang: Duration,
    says_free: bool,
}

impl Way {
    fn to(b: &Arc<MemStore>, answers: usize) -> Way {
        Way { to: b.clone(), answers: answers.into(), in_vain: 0.into(), hang: Duration::ZERO, says_free: false }
    }

    fn asked(&self) -> io::Result<&MemStore> {
        if self.answers.fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1)).is_err() {
            self.in_vain.fetch_add(1, SeqCst);
            std::thread::sleep(self.hang);
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no connection"));
        }
        Ok(&self.to)
    }
}

impl PieceStore for Way {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.asked()?.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.asked()?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.asked()?.get_range(n, o, l) }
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
    _dir: TempDir,
    c: Client,
    boxes: Vec<Arc<MemStore>>,
    arbiter: LocalArbiter,
    throttle: Throttle,
    quiet: Quiet,
}

// four boxes, 2+1: every stripe on boxes 1, 2 and 3
fn world() -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    let boxes: Vec<_> = (0..4).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, s) in boxes.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), s.clone());
    }
    for x in 0..STRIPES {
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
            st.holders.push(Holder { piece: j as u64, place: j as u64 + 1, gen: 0 });
            boxes[j].put(&piece_name(&bundle, 2, 1, j as u32), &file).unwrap();
        }
        st.sign(c.device_key().as_ref());
        for s in &boxes[..3] {
            s.put(&stripe_name(&bundle, 2, 1), &st.encode()).unwrap();
        }
    }
    World { _dir: dir, c, boxes, arbiter: LocalArbiter::from_seed([5; 32]), throttle: Throttle::new(1 << 30), quiet: Quiet::default() }
}

impl World {
    // a round of the box at `me`, with these ways to others in place of
    // theirs, for `most`; `silent` for how long box 1 has been
    fn round(&self, me: u64, now: u64, ways: &[(u64, &Arc<Way>)], silent: u64, most: Duration) -> Report {
        let mut fleet: Fleet = self.c.fleet();
        let asks = Round::new(most);
        for (p, s) in fleet.places.iter_mut().zip(&mut fleet.stores).filter(|(p, _)| p.id != me) {
            if let Some((_, w)) = ways.iter().find(|(id, _)| *id == p.id) {
                *s = Some((*w).clone());
            }
            p.up &= p.id != 1 || silent == 0;
            *s = s.take().map(|s| asks.watch(s));
        }
        let h = Helpers {
            spots: 0, arbiter: &self.arbiter, throttle: &self.throttle, now, full: FullCheck::ALWAYS, quiet: &self.quiet,
        };
        let me = fleet.places.iter().position(|p| p.id == me).unwrap();
        run_box(&fleet, me, &self.c.signers(), &|p| if p == 1 { silent } else { 0 }, &h)
    }
}

const LONG: Duration = Duration::from_secs(60);

#[test]
fn a_box_that_goes_during_a_round_is_not_asked_for_every_stripe() {
    // at once, and after some stripes
    for answers in [0, 17] {
        let w = world();
        let way = Arc::new(Way::to(&w.boxes[0], answers));
        let r = w.round(2, 1_000_000, &[(1, &way)], 0, LONG);
        assert_eq!((r.stripes, r.rebuilt, r.stuck, r.no_room, r.missing_pieces), (STRIPES as usize, 0, 0, 0, 0), "{r:?}");
        // the ask that failed, and whether it is there at all
        assert_eq!(way.in_vain.load(SeqCst), 2);
        // its pieces are due when they were due before, and no sooner
        assert_eq!(w.round(2, 1_000_010, &[], URGENT_AFTER - 1, LONG).rebuilt, 0);
        assert!(w.round(2, 1_000_020, &[], URGENT_AFTER, LONG).rebuilt > 0);
    }
}

// Back in the same round: nothing but that round is lost by it. However
// long until its stripes are looked at again, one more answer missed then is
// the first
#[test]
fn a_box_that_restarts_during_a_round_loses_only_the_round() {
    let w = world();
    w.round(2, 1_000_000, &[(1, &Arc::new(Way::to(&w.boxes[0], 17)))], 0, LONG);
    let flaky = Way { says_free: true, ..Way::to(&w.boxes[0], 0) };
    let r = w.round(2, 1_000_000 + 10 * RELAXED_AFTER, &[(1, &Arc::new(flaky))], 0, LONG);
    assert_eq!(r.rebuilt, 0, "{r:?}");
    let r = w.round(2, 1_000_300 + 10 * RELAXED_AFTER, &[], 0, LONG);
    assert_eq!((r.rebuilt, r.missing_pieces, r.waiting), (0, 0, 0), "{r:?}");
}

// Box 1 is lost and its pieces are due, turns shared by boxes 2 and 3. Box 3
// goes for box 2 alone during its round: box 2 does not take box 3's turns
#[test]
fn a_box_away_for_one_round_keeps_its_turns() {
    let w = world();
    let r = w.round(2, 1_000_000, &[(3, &Arc::new(Way::to(&w.boxes[2], 0)))], URGENT_AFTER, LONG);
    assert_eq!(r.rebuilt, 0, "{r:?}");
    let mut by = [0, 0];
    for now in [1_000_001, 1_000_002] {
        for me in [2, 3] {
            let r = w.round(me, now, &[], URGENT_AFTER, LONG);
            assert_eq!(r.lease_refused, 0, "{r:?}");
            by[me as usize - 2] += r.rebuilt;
        }
    }
    assert_eq!(by[0] + by[1], STRIPES as usize, "{by:?}: once each");
    assert_eq!(w.boxes[3].list("pieces/").unwrap().len(), STRIPES as usize);
}

// The others take every connection and answer nothing: the round ends all
// the same, after its time and the ask it is in, and the next one works
#[test]
fn a_round_ends_whatever_the_others_do() {
    let hang = Duration::from_millis(100);
    for says_free in [false, true] {
        let w = world();
        let ways: Vec<Arc<Way>> = [0, 2, 3].iter().map(|i| Arc::new(Way { hang, says_free, ..Way::to(&w.boxes[*i], 5) })).collect();
        let r = w.round(2, 1_000_000, &[(1, &ways[0]), (3, &ways[1]), (4, &ways[2])], 0, 5 * hang);
        assert_eq!((r.stripes, r.rebuilt), (STRIPES as usize, 0), "{r:?}");
        // each vain ask took `hang` of its time, one after the other
        let vain: usize = ways.iter().map(|w| w.in_vain.load(SeqCst)).sum();
        assert!(vain <= if says_free { 5 + 1 } else { 2 * 3 }, "{vain} asks in vain");
        let r = w.round(2, 1_000_300, &[], 0, LONG);
        assert_eq!((r.rebuilt, r.missing_pieces, r.waiting), (0, 0, 0), "{r:?}");
    }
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
    fleet.stores[at] = Some(Round::new(LONG).watch(once.clone()));
    let me = fleet.places.iter().position(|p| p.id == 2).unwrap();
    let h = Helpers { spots: 0, arbiter: &w.arbiter, throttle: &w.throttle, now: 1_000_000, full: FullCheck::ALWAYS, quiet: &w.quiet };
    let r = run_box(&fleet, me, &w.c.signers(), &|_| 0, &h);
    assert_eq!((r.rebuilt, r.missing_pieces), (0, 1), "{r:?}");
    assert_eq!(once.1.load(SeqCst), STRIPES as usize);
}
