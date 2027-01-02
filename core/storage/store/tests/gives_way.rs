//! A sync that gives way: from any one of its calls to a box on, the boxes
//! are "not asked" (boxes.rs, `unasked`), and a write under way may still
//! land after it was left. The device then stops and starts again. No file is
//! lost, doubled or hidden, on it or on the owner's other device, no device
//! takes itself for removed, and the next sync ends the work.
use commonty_storage::boxes::{giving_way, MemStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use commonty_storage::keys::Keys;
use commonty_storage::recovery_list::ListRef;
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// When the write under way as a sync gave way reaches its box: never, while
/// the device is down, or after it started again and synced
#[derive(Clone, Copy, PartialEq, Debug)]
enum Lands {
    Never,
    Down,
    Later,
}

/// a write that lands after the pass
type Late = Box<dyn FnOnce() + Send>;

/// The calls of a pass, counted over all boxes: from `from` on none is asked
#[derive(Default)]
struct Turn {
    calls: AtomicUsize,
    from: AtomicUsize,
    // the write under way when it gave way lands after the pass, or never
    lands: AtomicUsize,
    late: Mutex<Vec<Late>>,
}

impl Turn {
    fn begin(&self, from: usize, lands: Lands) {
        self.calls.store(0, SeqCst);
        self.from.store(from, SeqCst);
        self.lands.store((lands != Lands::Never) as usize, SeqCst);
    }
    // whether a call was left
    fn end(&self) -> bool {
        self.calls.load(SeqCst) >= self.from.swap(usize::MAX, SeqCst)
    }
    fn land(&self) {
        let late = std::mem::take(&mut *self.late.lock().unwrap());
        late.into_iter().for_each(|write| write());
    }
}

struct Giving(Arc<MemStore>, Arc<Turn>);

impl Giving {
    fn asked(&self) -> io::Result<&MemStore> {
        if self.1.calls.fetch_add(1, SeqCst) + 1 < self.1.from.load(SeqCst) { Ok(&self.0) } else { Err(giving_way()) }
    }
    fn write<T>(&self, write: impl FnOnce(&MemStore) -> io::Result<T> + Send + 'static) -> io::Result<T> {
        let (n, from) = (self.1.calls.fetch_add(1, SeqCst) + 1, self.1.from.load(SeqCst));
        if n < from {
            return write(&self.0);
        }
        if n == from && self.1.lands.load(SeqCst) == 1 {
            let at = self.0.clone();
            // one that comes too late may be refused: a commit whose piece
            // went meanwhile, a delete of what is gone
            self.1.late.lock().unwrap().push(Box::new(move || drop(write(&at))));
        }
        Err(giving_way())
    }
}

impl PieceStore for Giving {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { let (n, b) = (n.to_string(), b.to_vec()); self.write(move |s| { s.put(&n, &b).unwrap(); Ok(()) }) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.asked()?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.asked()?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.asked()?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { let n = n.to_string(); self.write(move |s| s.delete(&n)) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.asked()?.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.asked()?.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { self.asked()?.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.asked()?.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.asked()?.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    fn retention_capability(&self) -> io::Result<bool> { self.asked()?.retention_capability() }
    fn commit_recovery(&self, n: &str, b: &[u8], d: &[(String, [u8; 32])]) -> io::Result<()> {
        let (n, b, d) = (n.to_string(), b.to_vec(), d.to_vec());
        self.write(move |s| s.commit_recovery(&n, &b, &d))
    }
    fn commit_recovery_listed(&self, n: &str, b: &[u8], l: &ListRef) -> io::Result<()> {
        let (n, b, l) = (n.to_string(), b.to_vec(), l.clone());
        self.write(move |s| s.commit_recovery_listed(&n, &b, &l))
    }
    fn admit_recovery_certificate(&self, n: &str, b: &[u8]) -> io::Result<()> {
        let (n, b) = (n.to_string(), b.to_vec());
        self.write(move |s| s.admit_recovery_certificate(&n, &b))
    }
    fn latch_protection(&self, n: &str) -> io::Result<()> { let n = n.to_string(); self.write(move |s| s.latch_protection(&n)) }
    fn recovery_receipt(&self, n: &str, e: u64) -> io::Result<Vec<u8>> { let n = n.to_string(); self.write(move |s| s.recovery_receipt(&n, e)) }
    fn reserve_capacity(&self, n: &str, b: u64) -> io::Result<u64> { let n = n.to_string(); self.write(move |s| s.reserve_capacity(&n, b)) }
    fn retention_protected(&self, n: &str) -> io::Result<bool> { self.asked()?.retention_protected(n) }
    fn protection_receipt(&self, n: &str) -> io::Result<Vec<u8>> { self.asked()?.protection_receipt(n) }
    fn authority_key(&self) -> io::Result<[u8; 32]> { self.asked()?.authority_key() }
    fn shared_challenge(&self, n: &str) -> io::Result<[u8; 32]> { self.asked()?.shared_challenge(n) }
    fn authorize_shared(&self, n: &str, c: [u8; 32], a: &[u8]) -> io::Result<()> { self.asked()?.authorize_shared(n, c, a) }
    fn retirement_proof(&self, n: &str) -> io::Result<Vec<u8>> { self.asked()?.retirement_proof(n) }
    fn capacity_grant(&self, n: &str) -> io::Result<u64> { self.asked()?.capacity_grant(n) }
    fn charged_usage(&self, n: &str) -> io::Result<u64> { self.asked()?.charged_usage(n) }
}

fn attach(c: &mut Client, bs: &[Arc<MemStore>], turn: &Arc<Turn>) {
    for (i, b) in bs.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), Arc::new(Giving(b.clone(), turn.clone())));
    }
}

fn holds(c: &Client, want: &BTreeMap<String, Vec<u8>>, when: &str) {
    let listed = c.list();
    assert!(listed.iter().all(|l| !l.conflict), "{when}: a conflict copy");
    let names: Vec<&String> = listed.iter().map(|l| &l.name).collect();
    assert_eq!(names, want.keys().collect::<Vec<_>>(), "{when}");
    for (name, bytes) in want {
        assert_eq!(&c.get(name).unwrap(), bytes, "{when}: {name}");
    }
}

/// Passes on one account, each on what the last ones left; then a new account
/// takes over at the next call. What was sent stays on the boxes, deleted or
/// not, and with protection against losing a home a sync asks for a record of
/// each bundle there: without new accounts a sync's calls grow faster than
/// `from`
const PASSES: usize = 6;

#[test]
fn a_sync_gives_way_at_any_call_and_nothing_is_lost() {
    for lands in [Lands::Never, Lands::Down, Lands::Later] {
        gives_way_at_any_call(|| MemStore::new(1 << 30), lands, 1, 1, false);
    }
}

/// The same over boxes that keep retention: a commit, its receipts and its
/// certificates are left at any call too, and the next sync has it protected.
/// Such a sync takes a second, so one call in 23 here; `EVERY=1` for each
#[cfg(target_os = "linux")]
mod protected {
    use super::*;

    fn run(lands: Lands, first: usize) {
        let every = std::env::var("EVERY").map_or(23, |n| n.parse().unwrap());
        gives_way_at_any_call(|| MemStore::retaining(1 << 30), lands, first.min(every), every, true);
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn a_sync_gives_way_and_what_was_under_way_never_lands() { run(Lands::Never, 1); }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn a_sync_gives_way_and_what_was_under_way_lands_while_it_is_down() { run(Lands::Down, 9); }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn a_sync_gives_way_and_what_was_under_way_lands_after_the_next() { run(Lands::Later, 17); }
}

// from call `first` on, each `every`th
fn gives_way_at_any_call(store: fn() -> MemStore, lands: Lands, first: usize, every: usize, protected: bool) {
    let most = if protected { 2000 } else { 400 };
    let (mut from, mut whole, mut n) = (first, 0, 1usize);
    // until a pass needs fewer calls than the turn it was given, for all
    // the passes of an account: they differ with what the last one left
    while whole < PASSES {
        whole = 0;
        let tmp = TempDir::new().unwrap();
        let bs: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(store())).collect();
        let (turn, theirs) = (Arc::new(Turn::default()), Arc::new(Turn::default()));
        turn.end();
        theirs.end();
        let dir = tmp.path().join("laptop");
        let (mut a, _) = Client::init(&dir, "laptop").unwrap();
        attach(&mut a, &bs, &turn);
        a.sync().unwrap();
        let there = tmp.path().join("phone");
        let place = BoxRec { place: 1, path: "mem:0".into(), region: "r0".into(), home: "h0".into(), name: "b0".into() };
        let code = request_join(&there, "phone", bs[0].clone(), &place).unwrap();
        a.approve(&code).unwrap();
        let (mut b, _) = finish_join(&there, bs[0].clone()).unwrap();
        attach(&mut b, &bs, &theirs);
        b.sync().unwrap();
        a.sync().unwrap();

        let mut want: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for _ in 0..PASSES {
            assert!(from < most, "a sync of {from} calls");
            let (mine, other) = (format!("a{n:04}"), format!("b{n:04}"));
            let bytes = |s: &str| s.as_bytes().repeat(200);
            a.put(&mine, &bytes(&mine)).unwrap();
            b.put(&other, &bytes(&other)).unwrap();
            // and one gone, and one changed
            let (gone, changed) = (format!("a{:04}", n.saturating_sub(3)), format!("a{:04}", n - 1));
            if want.contains_key(&gone) {
                a.delete(&gone).unwrap();
                want.remove(&gone);
                a.put(&changed, &bytes(&mine)).unwrap();
                want.insert(changed, bytes(&mine));
            }
            b.sync().unwrap();
            want.insert(mine.clone(), bytes(&mine));
            want.insert(other.clone(), bytes(&other));

            turn.begin(from, lands);
            let when = format!("given way at call {from}, landing {lands:?}");
            match a.sync() {
                Ok(_) => {}
                Err(e) => panic!("{when}: {e}"),
            }
            whole = if turn.end() { 0 } else { whole + 1 };
            // stopped there, and the write left lands while it is down
            drop(a);
            if lands == Lands::Down {
                turn.land();
            }
            a = Client::open(&dir).unwrap();
            attach(&mut a, &bs, &turn);
            for name in want.keys().filter(|n| **n != other) {
                assert!(a.get(name).is_ok(), "{when}: {name} not on the device");
            }
            // the other device meanwhile sees no harm, then all of it
            b.sync().unwrap();
            assert!(b.list().iter().all(|l| !l.conflict), "{when}: a conflict on the other");
            a.sync().unwrap();
            b.sync().unwrap();
            if lands == Lands::Later {
                turn.land();
                b.sync().unwrap();
                a.sync().unwrap();
                b.sync().unwrap();
            }
            holds(&a, &want, &when);
            holds(&b, &want, &when);
            if protected {
                for (c, who) in [(&mut a, "laptop"), (&mut b, "phone")] {
                    let s = c.commit_recovery().unwrap_or_else(|e| panic!("{when}: {who}: {e}"));
                    assert!(s.established && s.current_protected, "{when}: {who}: {s:?}");
                }
            }
            assert_eq!(a.account().devices().len(), 2, "{when}");
            from += every;
            n += 1;
        }
    }
    println!("landing {lands:?}: {} calls given way at", from - every * (PASSES + 1));
}

/// The pieces of a box taken off the account move to the others: left at any
/// call, with the app started again after, no file is ever short of its
/// pieces, and the next pass ends the move
#[test]
fn a_move_off_a_box_gives_way_at_any_call_and_no_file_is_short() {
    for lands in [Lands::Never, Lands::Down] {
        let (mut from, mut whole) = (1, false);
        while !whole {
            assert!(from < 400, "a move of {from} calls");
            let when = format!("left at call {from}, landing {lands:?}");
            let tmp = TempDir::new().unwrap();
            let bs: Vec<Arc<MemStore>> = (0..4).map(|_| Arc::new(MemStore::new(1 << 30))).collect();
            let turn = Arc::new(Turn::default());
            turn.end();
            let dir = tmp.path().join("laptop");
            let (mut a, recovery) = Client::init(&dir, "laptop").unwrap();
            let keys = Keys::from_recovery(&recovery).unwrap();
            attach(&mut a, &bs, &turn);
            a.set_ratio("/", 2, 1).unwrap();
            let mut want = BTreeMap::new();
            for i in 0..2u8 {
                let (name, bytes) = (format!("f{i}"), vec![i + 1; 9_000]);
                a.put(&name, &bytes).unwrap();
                a.flush().unwrap();
                want.insert(name, bytes);
            }
            a.sync().unwrap();
            let pieces = |i: usize| bs[i].list("pieces/").unwrap().len();
            let off = (0..4).max_by_key(|i| pieces(*i)).unwrap();
            assert!(pieces(off) > 0);
            let place = off as u64 + 1;
            a.set_drained([(place, 0)].into()).unwrap();

            turn.begin(from, lands);
            let _ = a.drain(place);
            whole = !turn.end();
            drop(a);
            turn.land();
            // someone who has only the boxes reads all of it at once
            let read = |name: &str| {
                let idle = Arc::new(Turn::default());
                idle.end();
                let mut r = Client::create(&tmp.path().join(name), name, keys.clone()).unwrap();
                attach(&mut r, &bs, &idle);
                r.sync().unwrap();
                for (n, bytes) in &want {
                    assert_eq!(&r.get(n).unwrap(), bytes, "{when}, {name}: {n}");
                }
            };
            read("meanwhile");
            let mut a = Client::open(&dir).unwrap();
            attach(&mut a, &bs, &turn);
            a.set_drained([(place, 0)].into()).unwrap();
            for _ in 0..3 {
                a.sync().unwrap();
                a.drain(place).unwrap();
            }
            assert_eq!(pieces(off), 0, "{when}: not moved off");
            read("after");
            from += 1;
        }
        assert!(from > 10, "a move of {from} calls asked next to nothing");
    }
}
