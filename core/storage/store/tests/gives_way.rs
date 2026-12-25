//! A sync that gives way: from any one of its calls to a box on, the boxes
//! are "not asked" (boxes.rs, `unasked`), and a write under way may still
//! land after it was left. The device then stops and starts again. No file is
//! lost, doubled or hidden, on it or on the owner's other device, no device
//! takes itself for removed, and the next sync ends the work.
use commonty_storage::boxes::{giving_way, MemStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use commonty_storage::keys::Keys;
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

/// a write that lands after the pass: the box, the name, what is written
type Late = (Arc<MemStore>, String, Option<Vec<u8>>);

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
        for (s, name, bytes) in std::mem::take(&mut *self.late.lock().unwrap()) {
            match bytes {
                Some(b) => s.put(&name, &b).unwrap(),
                None => drop(s.delete(&name)),
            }
        }
    }
}

struct Giving(Arc<MemStore>, Arc<Turn>);

impl Giving {
    fn asked(&self) -> io::Result<&MemStore> {
        self.write("", None)
    }
    fn write(&self, name: &str, bytes: Option<&[u8]>) -> io::Result<&MemStore> {
        let (n, from) = (self.1.calls.fetch_add(1, SeqCst) + 1, self.1.from.load(SeqCst));
        if n < from {
            return Ok(&self.0);
        }
        if n == from && !name.is_empty() && self.1.lands.load(SeqCst) == 1 {
            self.1.late.lock().unwrap().push((self.0.clone(), name.into(), bytes.map(<[u8]>::to_vec)));
        }
        Err(giving_way())
    }
}

impl PieceStore for Giving {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.write(n, Some(b))?.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.asked()?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.asked()?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.asked()?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.write(n, None)?.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.asked()?.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.asked()?.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { self.asked()?.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.asked()?.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.asked()?.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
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
        let (mut from, mut whole) = (1usize, 0);
        // until a pass needs fewer calls than the turn it was given, for all
        // the passes of an account: they differ with what the last one left
        while whole < PASSES {
            whole = 0;
            let tmp = TempDir::new().unwrap();
            let bs: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 30))).collect();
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
                assert!(from < 400, "a sync of {from} calls");
                let (mine, other) = (format!("a{from:03}"), format!("b{from:03}"));
                let bytes = |s: &str| s.as_bytes().repeat(200);
                a.put(&mine, &bytes(&mine)).unwrap();
                b.put(&other, &bytes(&other)).unwrap();
                // and one gone, and one changed
                let (gone, changed) = (format!("a{:03}", from.saturating_sub(3)), format!("a{:03}", from - 1));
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
                assert_eq!(a.account().devices().len(), 2, "{when}");
                from += 1;
            }
        }
        println!("landing {lands:?}: {} calls given way at", from - 1 - PASSES);
    }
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
