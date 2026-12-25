//! A box is added and two devices widen the same bundle. One stops part way:
//! what it wrote has the names of the other's pieces, and stays
use commonty_storage::boxes::{Faults, MemStore, PieceStore};
use commonty_storage::catalog::{BoxRec, Stray};
use commonty_storage::client::{finish_join, request_join, Client};
use commonty_storage::keys::Keys;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

#[path = "support/first_past.rs"]
mod first_past;
use first_past::first_past;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stop {
    // the new box answers no more
    Away,
    // the new box has no room for a piece
    Full,
    // the device is killed; at its next start the new box is away, or back
    Killed { back: bool },
    // the new box takes pieces again, and the next try picks other boxes
    Again,
}

#[derive(Default)]
struct World {
    // the laptop's calls to the boxes, and what happens before this one
    calls: AtomicUsize,
    at: AtomicUsize,
    then: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    // the new box takes no piece from now on; it answers nothing; it is full
    stops: AtomicBool,
    away: AtomicBool,
    full: AtomicBool,
    // the first box has less room than the others
    other: AtomicBool,
    // all have the same room, whatever they hold: each try picks as the last
    even: AtomicBool,
    copy: Mutex<Option<(PathBuf, PathBuf)>>,
}

struct Laptops(Arc<MemStore>, usize, Arc<World>);

impl Laptops {
    fn call(&self) -> Result<&MemStore> {
        let w = &self.2;
        if w.calls.fetch_add(1, SeqCst) + 1 == w.at.load(SeqCst) {
            let then = w.then.lock().unwrap().take();
            if let Some(f) = then {
                f();
            }
        }
        if self.1 == 2 && w.away.load(SeqCst) {
            return Err(Error::new(ErrorKind::TimedOut, "away"));
        }
        Ok(&self.0)
    }
}

impl PieceStore for Laptops {
    fn put(&self, n: &str, b: &[u8]) -> Result<()> {
        if self.1 == 2 && n.starts_with("pieces/") && self.2.stops.load(SeqCst) {
            // the other pieces go up beside this one
            std::thread::sleep(std::time::Duration::from_millis(60));
            if let Some((from, to)) = self.2.copy.lock().unwrap().take() {
                copy(&from, &to);
            }
            return Err(Error::new(ErrorKind::StorageFull, "stopped"));
        }
        self.call()?.put(n, b)
    }
    fn get(&self, n: &str) -> Result<Vec<u8>> { self.call()?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> Result<Vec<u8>> { self.call()?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> Result<bool> { self.call()?.exists(n) }
    fn delete(&self, n: &str) -> Result<()> { self.call()?.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<String>> { self.call()?.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> Result<Vec<String>> { self.call()?.list_page(p, a, l) }
    fn free(&self) -> Result<u64> { Ok(self.space()?.0) }
    fn space(&self) -> Result<(u64, u64)> {
        let (free, of) = self.call()?.space()?;
        let free = if self.2.even.load(SeqCst) { of } else { free };
        let (full, less) = (self.1 == 2 && self.2.full.load(SeqCst), self.1 == 0 && self.2.other.load(SeqCst));
        Ok((if full { 0 } else if less { free / 2 } else { free }, of))
    }
    fn disks(&self) -> Result<Vec<(u64, u64, u64, bool)>> { self.call()?.disks() }
    fn takes_checkpoints(&self) -> Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let at = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() { copy(&e.path(), &at) } else { std::fs::copy(e.path(), at).map(drop).unwrap() }
    }
}

fn rec(i: usize) -> BoxRec {
    BoxRec { place: i as u64 + 1, path: format!("mem:{i}"), region: format!("r{i}"), home: format!("h{i}"), name: format!("b{i}") }
}

fn attach(c: &mut Client, bs: &[Arc<MemStore>]) {
    for (i, b) in bs.iter().enumerate() {
        let r = rec(i);
        c.attach(r.place, &r.region, &r.home, &r.name, b.clone());
    }
}

fn attach_through(c: &mut Client, bs: &[Arc<MemStore>], w: &Arc<World>) {
    for (i, b) in bs.iter().enumerate() {
        let r = rec(i);
        c.attach(r.place, &r.region, &r.home, &r.name, Arc::new(Laptops(b.clone(), i, w.clone())));
    }
}

fn bytes() -> Vec<u8> {
    (0..50_000u32).flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()).collect()
}

// The phone finishes the wider set before the laptop's call of this number,
// in the sync after the one that stopped. False: there were fewer calls
fn widened_at(stop: Stop, at: usize) -> bool {
    let dir = TempDir::new().unwrap();
    let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
    let home = dir.path().join("laptop");
    let (mut a, recovery) = Client::init(&home, "laptop").unwrap();
    a.clock = Some(1_000_000);
    attach(&mut a, &bs[..2]);
    a.put("f", &bytes()).unwrap();
    a.sync().unwrap();
    let p = dir.path().join("phone");
    let code = request_join(&p, "phone", bs[0].clone(), &rec(0)).unwrap();
    a.approve(&code).unwrap();
    let (mut b, _) = finish_join(&p, bs[0].clone()).unwrap();
    b.clock = a.clock;
    attach(&mut b, &bs[..2]);
    b.sync().unwrap();
    a.sync().unwrap();
    let cut = |c: &Client| c.cat.bundles.values().map(|b| b.stripe.as_ref().map(|s| (s.k, s.m)).unwrap()).collect::<Vec<_>>();
    assert_eq!((cut(&a), cut(&b)), (vec![(1, 1)], vec![(1, 1)]));

    // the third box; the laptop stops part way
    let w = Arc::new(World::default());
    w.stops.store(true, SeqCst);
    let copied = dir.path().join("killed");
    if let Stop::Killed { .. } = stop {
        *w.copy.lock().unwrap() = Some((home.clone(), copied.clone()));
    }
    attach_through(&mut a, &bs, &w);
    let _ = a.sync();
    let noted: Vec<_> = a.cat.strays.iter().map(|x| (x.piece as u64, x.place)).collect();
    let wide = |b: &MemStore| b.list("pieces/").unwrap().iter().filter(|n| n.contains(".2-1.")).count();
    assert_eq!(bs.iter().map(|b| wide(b)).sum::<usize>(), 2, "two of the three pieces were written");
    match stop {
        Stop::Away => w.away.store(true, SeqCst),
        Stop::Full => w.full.store(true, SeqCst),
        Stop::Again => {
            w.stops.store(false, SeqCst);
            w.other.store(true, SeqCst);
        }
        Stop::Killed { back } => {
            drop(a);
            a = Client::open(&copied).unwrap();
            a.clock = b.clock;
            attach_through(&mut a, &bs, &w);
            w.stops.store(false, SeqCst);
            w.away.store(!back, SeqCst);
        }
    }

    let b = Arc::new(Mutex::new(b));
    let (phone, three) = (b.clone(), bs.clone());
    *w.then.lock().unwrap() = Some(Box::new(move || {
        let mut b = phone.lock().unwrap();
        attach(&mut b, &three);
        b.sync().unwrap();
        b.sync().unwrap();
    }));
    w.calls.store(0, SeqCst);
    w.at.store(at, SeqCst);
    let _ = a.sync();
    if w.then.lock().unwrap().is_some() {
        return false;
    }

    // before anything is put right again, and with any one box gone
    let new = |name: String, places: &[usize]| {
        let mut c = Client::create(&dir.path().join(name), "new", Keys::from_recovery(&recovery).unwrap()).unwrap();
        for i in places {
            let r = rec(*i);
            c.attach(r.place, &r.region, &r.home, &r.name, bs[*i].clone());
        }
        c.sync().map(|_| c)
    };
    let ok = |c: &Client| match c.get("f") {
        Ok(d) if d == bytes() => String::new(),
        Ok(_) => "other bytes".into(),
        Err(e) => format!("{e}"),
    };
    let mut wrong = Vec::new();
    for (i, places) in [&[0, 1, 2][..], &[1, 2], &[0, 2], &[0, 1]].iter().enumerate() {
        let said = new(format!("new{i}"), places).map_or_else(|e| format!("{e}"), |c| ok(&c));
        if !said.is_empty() {
            wrong.push(format!("a new device with boxes {places:?}: {said}"));
        }
    }
    // the phone's own record names the places the laptop noted
    let same = b.lock().unwrap().cat.bundles.values().next().unwrap().stripe.as_ref().is_some_and(|s| {
        (s.k, s.m) == (2, 1) && s.holders.iter().filter(|h| noted.contains(&(h.piece, h.place))).count() >= 2
    });
    if same {
        SAME.lock().unwrap().push(stop);
    }
    attach(&mut a, &bs);
    for _ in 0..2 {
        b.lock().unwrap().sync().unwrap();
        a.sync().unwrap();
    }
    for (who, said) in [("the laptop", ok(&a)), ("the phone", ok(&b.lock().unwrap()))] {
        if !said.is_empty() {
            wrong.push(format!("{who}: {said}"));
        }
    }
    let held: usize = bs.iter().map(|b| wide(b)).sum();
    assert!(wrong.is_empty() && held >= 3, "{stop:?}, call {at}: {held} pieces; {wrong:#?}");
    true
}

static SAME: Mutex<Vec<Stop>> = Mutex::new(Vec::new());

fn at_every_call(stop: Stop) {
    let failed = Mutex::new(Vec::new());
    let at = first_past(1, |at| {
        std::panic::catch_unwind(|| widened_at(stop, at)).unwrap_or_else(|_| {
            failed.lock().unwrap().push(at);
            true
        })
    });
    let failed = failed.into_inner().unwrap();
    let same = SAME.lock().unwrap().iter().filter(|s| **s == stop).count();
    println!("{stop:?}: {} calls, the same places in {same}", at - 1);
    assert!(same > 0, "the two never picked the same places");
    assert!(at > 10 && failed.is_empty(), "{stop:?}: {} of {} calls: {failed:?}", failed.len(), at - 1);
}

#[test]
fn a_box_that_stops_answering() {
    at_every_call(Stop::Away);
}

#[test]
fn a_box_with_no_room() {
    at_every_call(Stop::Full);
}

#[test]
fn a_device_killed_and_the_box_away_at_its_next_start() {
    at_every_call(Stop::Killed { back: false });
}

#[test]
fn a_device_killed_and_the_box_there_at_its_next_start() {
    at_every_call(Stop::Killed { back: true });
}

// The laptop's next try is whole on other boxes, while the phone cuts the same
// set onto the boxes of the first try
#[test]
fn a_second_try_on_other_boxes() {
    at_every_call(Stop::Again);
}

// What the first try of a new file wrote goes once the file is stored another
// way: no other device can know its bundle yet. A device started again since
// does not know that of it, and leaves the pieces
#[test]
fn a_new_file_leaves_nothing_of_a_failed_try() {
    for killed in [false, true] {
        let dir = TempDir::new().unwrap();
        let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
        let w = Arc::new(World::default());
        let home = dir.path().join("laptop");
        let (mut a, recovery) = Client::init(&home, "laptop").unwrap();
        attach_through(&mut a, &bs, &w);
        a.sync().unwrap();
        w.stops.store(true, SeqCst);
        a.put("f", &bytes()).unwrap();
        let _ = a.sync();
        let held = || bs.iter().flat_map(|b| b.list("pieces/").unwrap()).collect::<Vec<_>>();
        assert_eq!(held().iter().filter(|n| n.contains(".2-1.")).count(), 2);
        w.full.store(true, SeqCst);
        if killed {
            drop(a);
            a = Client::open(&home).unwrap();
            attach_through(&mut a, &bs, &w);
        }
        a.sync().unwrap();
        let held = held();
        let count = |set: &str| held.iter().filter(|n| n.contains(set)).count();
        let left = if killed { 2 } else { 0 };
        assert_eq!((count(".1-1."), count(".2-1."), a.cat.strays.len() >= left), (2, left, true), "killed {killed}: {held:?}");
        let mut new = Client::create(&dir.path().join("new"), "new", Keys::from_recovery(&recovery).unwrap()).unwrap();
        attach(&mut new, &bs);
        new.sync().unwrap();
        assert_eq!(new.get("f").unwrap(), bytes());
    }
}

// The laptop's folder is put back from a copy made while a new file waited to
// go up. It was stored since and the phone has it: the copy stores it another
// way, and what the first try wrote stays
#[test]
fn a_folder_put_back_from_before_a_file_was_stored() {
    let dir = TempDir::new().unwrap();
    let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
    let w = Arc::new(World::default());
    w.even.store(true, SeqCst);
    let home = dir.path().join("laptop");
    let (mut a, _) = Client::init(&home, "laptop").unwrap();
    attach_through(&mut a, &bs, &w);
    a.sync().unwrap();
    let p = dir.path().join("phone");
    let code = request_join(&p, "phone", bs[0].clone(), &rec(0)).unwrap();
    a.approve(&code).unwrap();
    let (mut b, _) = finish_join(&p, bs[0].clone()).unwrap();
    attach(&mut b, &bs);
    b.sync().unwrap();
    w.stops.store(true, SeqCst);
    a.put("f", &bytes()).unwrap();
    let _ = a.sync();
    let mut noted: Vec<_> = a.cat.strays.iter().map(|x| (x.piece as u64, x.place)).collect();
    noted.sort();
    let older = dir.path().join("older");
    copy(&home, &older);
    w.stops.store(false, SeqCst);
    a.sync().unwrap();
    b.sync().unwrap();
    assert_eq!(b.get("f").unwrap(), bytes());
    let st = b.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    let mut held: Vec<_> = st.holders.iter().map(|h| (h.piece, h.place)).collect();
    held.sort();
    assert_eq!(((st.k, st.m), held), ((2, 1), noted), "stored where the first try noted its pieces");
    drop(a);

    w.full.store(true, SeqCst);
    let mut a = Client::open(&older).unwrap();
    attach_through(&mut a, &bs, &w);
    let _ = a.sync();
    let wide = bs.iter().flat_map(|b| b.list("pieces/").unwrap()).filter(|n| n.contains(".2-1.")).count();
    let _ = b.sync();
    let said = b.get("f").map(|d| d == bytes()).map_err(|e| e.to_string());
    assert_eq!((wide, said), (3, Ok(true)));
}

// A box answers and takes no piece: each try to widen writes the same notes.
// One a piece and place stays, on the disk before the piece is written
#[test]
fn a_widening_that_fails_again_and_again_keeps_one_note_a_piece() {
    let dir = TempDir::new().unwrap();
    let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
    let w = Arc::new(World::default());
    let home = dir.path().join("laptop");
    let (mut a, _) = Client::init(&home, "laptop").unwrap();
    attach(&mut a, &bs[..2]);
    a.put("f", &bytes()).unwrap();
    a.sync().unwrap();
    attach_through(&mut a, &bs, &w);
    w.stops.store(true, SeqCst);
    for _ in 0..19 {
        let _ = a.sync();
    }
    // killed while the pieces of the last try are written
    let killed = dir.path().join("killed");
    *w.copy.lock().unwrap() = Some((home.clone(), killed.clone()));
    let _ = a.sync();
    let notes = |c: &Client| c.cat.strays.iter().map(|x| (x.k, x.m, x.piece, x.place)).collect::<Vec<_>>();
    let mut noted = notes(&a);
    noted.sort();
    assert!(noted.len() == 3 && noted.iter().enumerate().all(|(i, x)| (x.0, x.1, x.2) == (2, 1, i as u32)), "{noted:?}");
    let mut after = notes(&Client::open(&killed).unwrap());
    after.sort();
    assert_eq!(after, noted, "the notes of a device killed in a try");

    // what many notes cost, printed
    let size = || std::fs::metadata(home.join("catalog")).unwrap().len();
    let timed = |a: &mut Client, what: &str| {
        let from = std::time::Instant::now();
        a.save().unwrap();
        let save = from.elapsed();
        let from = std::time::Instant::now();
        a.sync().unwrap();
        println!("{what}: the catalog {} bytes, a save {save:?}, a sync {:?}", size(), from.elapsed());
    };
    w.stops.store(false, SeqCst);
    a.sync().unwrap();
    timed(&mut a, "without the 10,000 notes");
    let bundle = *a.cat.bundles.keys().next().unwrap();
    let before = a.cat.strays.len();
    a.cat.strays.extend((0..10_000).map(|i| Stray { bundle, k: 3 + i, m: 1, piece: 0, place: 1 }));
    timed(&mut a, "with them");
    assert_eq!(a.cat.strays.len(), before + 10_000);
}

// A box takes a piece of a new file, and is away when the file is stored on
// others and the boxes are told: that one piece stays there, and goes with
// the file
#[test]
fn a_piece_on_a_box_away_at_the_next_try_goes_with_the_file() {
    let dir = TempDir::new().unwrap();
    let bs: Vec<_> = (0..4).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
    let w = Arc::new(World::default());
    let (mut a, recovery) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    attach_through(&mut a, &bs[..3], &w);
    a.sync().unwrap();
    w.stops.store(true, SeqCst);
    a.put("f", &bytes()).unwrap();
    let _ = a.sync();
    let held = |i: usize| bs[i].list("pieces/").unwrap();
    let left = held(0);
    assert_eq!((left.len(), held(1).len(), held(2).len()), (1, 1, 0));

    bs[0].offline.store(true, SeqCst);
    w.stops.store(false, SeqCst);
    attach_through(&mut a, &bs, &w);
    a.sync().unwrap();
    bs[0].offline.store(false, SeqCst);
    for _ in 0..2 {
        a.sync().unwrap();
    }
    assert_eq!(held(0), left, "the first try's piece, and no other");
    let bundle = *a.cat.bundles.keys().next().unwrap();
    let piece: u32 = left[0].rsplit('.').next().unwrap().parse().unwrap();
    assert_eq!(a.cat.strays, [Stray { bundle, k: 2, m: 1, piece, place: 1 }]);
    assert_eq!((held(1).len(), held(2).len(), held(3).len()), (1, 1, 1));
    let mut new = Client::create(&dir.path().join("new"), "new", Keys::from_recovery(&recovery).unwrap()).unwrap();
    attach(&mut new, &bs);
    new.sync().unwrap();
    assert_eq!(new.get("f").unwrap(), bytes());
    drop(new);

    a.purge("f", "f").unwrap();
    // the cleanup waits for every device that may use the bundle, once it
    // knows of them
    a.sync().unwrap();
    for d in a.cat.devices.keys().copied().collect::<Vec<_>>() {
        if d != a.cat.device {
            a.cat.retired.insert(d);
        }
    }
    a.gc().unwrap();
    assert!((0..4).all(|i| held(i).is_empty()), "{:?}", (0..4).map(held).collect::<Vec<_>>());
    assert!(a.cat.strays.is_empty());
}

// The device's own disk refuses writes from any one on, in the sync that stores
// a new file at its second try: once its pieces are on the boxes, they are told
#[test]
fn a_file_stored_is_told_of_whatever_this_devices_disk_refuses() {
    let mut told = 0;
    for step in 0.. {
        let dir = TempDir::new().unwrap();
        let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
        let w = Arc::new(World::default());
        let home = dir.path().join("laptop");
        let (mut a, recovery) = Client::init(&home, "laptop").unwrap();
        attach_through(&mut a, &bs, &w);
        a.sync().unwrap();
        w.stops.store(true, SeqCst);
        a.put("f", &bytes()).unwrap();
        let _ = a.sync();
        assert!(!a.cat.strays.is_empty());
        w.full.store(true, SeqCst);
        let faults = Arc::new(Faults::default());
        a.faults = Some(faults.clone());
        faults.crash_after(step);
        let _ = a.sync();
        let refused = faults.crashed();
        faults.disarm();
        let reads = |name: &str| {
            let mut c = Client::create(&dir.path().join(name), name, Keys::from_recovery(&recovery).unwrap()).unwrap();
            attach(&mut c, &bs);
            c.sync().unwrap();
            c.get("f").is_ok_and(|d| d == bytes())
        };
        if a.waiting_uploads() == 0 {
            assert!(reads("new"), "write {step}: stored, and no box was told");
            told += usize::from(refused);
        }
        // started again, whatever of it is on this disk
        drop(a);
        let mut a = Client::open(&home).unwrap();
        attach_through(&mut a, &bs, &w);
        a.sync().unwrap();
        a.sync().unwrap();
        assert!(a.get("f").unwrap() == bytes() && reads("newer"), "write {step}, started again");
        if !refused {
            break;
        }
    }
    assert!(told > 1, "{told}");
}

// A new file is stored at its second try and told of, and this device's disk
// keeps the first try's notes. The phone widens it onto the very boxes noted,
// before the call of this number of the device started again; `older`: then
// that same folder is put back. False: there were fewer calls
fn notes_kept_at(refused: u64, older: bool, at: usize) -> bool {
    let dir = TempDir::new().unwrap();
    let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
    let (w, even) = (Arc::new(World::default()), Arc::new(World::default()));
    w.even.store(true, SeqCst);
    even.even.store(true, SeqCst);
    let home = dir.path().join("laptop");
    let (mut a, _) = Client::init(&home, "laptop").unwrap();
    a.clock = Some(1_000_000);
    attach_through(&mut a, &bs, &w);
    a.sync().unwrap();
    let p = dir.path().join("phone");
    let code = request_join(&p, "phone", bs[0].clone(), &rec(0)).unwrap();
    a.approve(&code).unwrap();
    let (mut b, _) = finish_join(&p, bs[0].clone()).unwrap();
    b.clock = a.clock;
    attach_through(&mut b, &bs, &even);
    b.sync().unwrap();
    a.sync().unwrap();
    w.stops.store(true, SeqCst);
    a.put("f", &bytes()).unwrap();
    let _ = a.sync();
    let noted: Vec<_> = a.cat.strays.iter().map(|x| (x.piece as u64, x.place)).collect();
    w.full.store(true, SeqCst);
    let faults = Arc::new(Faults::default());
    a.faults = Some(faults.clone());
    faults.crash_after(refused);
    let _ = a.sync();
    assert!(faults.crashed() && a.waiting_uploads() == 0 && a.cat.strays.is_empty());
    drop(a);
    let kept = dir.path().join("kept");
    copy(&home, &kept);
    w.stops.store(false, SeqCst);

    let b = Arc::new(Mutex::new(b));
    let phone = b.clone();
    let then = Box::new(move || {
        let mut b = phone.lock().unwrap();
        b.sync().unwrap();
        b.sync().unwrap();
    });
    let start = |home: &Path| {
        let mut a = Client::open(home).unwrap();
        a.clock = Some(1_000_000);
        let first: Vec<_> = a.cat.strays.iter().filter(|x| x.k == 2).map(|x| (x.piece as u64, x.place)).collect();
        assert_eq!(first, noted, "the first try's notes are on the disk");
        attach_through(&mut a, &bs, &w);
        a
    };
    if older {
        let mut a = start(&home);
        a.sync().unwrap();
        a.sync().unwrap();
    }
    let mut a = start(if older { &kept } else { &home });
    *w.then.lock().unwrap() = Some(then);
    w.calls.store(0, SeqCst);
    w.at.store(at, SeqCst);
    let _ = a.sync();
    if w.then.lock().unwrap().is_some() {
        return false;
    }
    for _ in 0..2 {
        let _ = a.sync();
        b.lock().unwrap().sync().unwrap();
    }
    let b = b.lock().unwrap();
    let st = b.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    let same = st.holders.iter().filter(|h| noted.contains(&(h.piece, h.place))).count();
    assert_eq!(((st.k, st.m), same), ((2, 1), 3), "the phone's pieces are where the notes say");
    let wide = bs.iter().flat_map(|b| b.list("pieces/").unwrap()).filter(|n| n.contains(".2-1.")).count();
    assert_eq!((wide, b.get("f").is_ok_and(|d| d == bytes()), a.get("f").is_ok_and(|d| d == bytes())), (3, true, true), "write {refused}, older {older}, call {at}");
    true
}

#[test]
fn notes_kept_of_a_file_told_of_delete_nothing() {
    // the writes of that sync: from the first save after the pieces are up to
    // the last after the telling
    let writes = |stop: Option<u64>| {
        let dir = TempDir::new().unwrap();
        let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
        let w = Arc::new(World::default());
        let home = dir.path().join("laptop");
        let (mut a, _) = Client::init(&home, "laptop").unwrap();
        attach_through(&mut a, &bs, &w);
        a.sync().unwrap();
        w.stops.store(true, SeqCst);
        a.put("f", &bytes()).unwrap();
        let _ = a.sync();
        w.full.store(true, SeqCst);
        let faults = Arc::new(Faults::default());
        a.faults = Some(faults.clone());
        if let Some(n) = stop {
            faults.crash_after(n);
        }
        let _ = a.sync();
        let (gone, up) = (a.cat.strays.is_empty(), a.waiting_uploads() == 0);
        drop(a);
        let kept = Client::open(&home).unwrap();
        let known = kept.waiting_uploads() == 0;
        (faults.steps.load(SeqCst), gone && up && !kept.cat.strays.is_empty(), known)
    };
    let all = writes(None).0;
    let (waits, stored) = (Mutex::new(None), Mutex::new(None));
    first_past(0, |n| {
        if n as u64 >= all {
            return false;
        }
        let (_, kept, known) = writes(Some(n as u64));
        if kept {
            let mut last = (if known { &stored } else { &waits }).lock().unwrap();
            *last = (*last).max(Some(n as u64));
        }
        true
    });
    let (waits, stored) = (waits.into_inner().unwrap(), stored.into_inner().unwrap());
    println!("of {all} writes: {waits:?} leaves the file waiting on the disk, {stored:?} stored");
    for n in [waits.unwrap(), stored.unwrap()] {
        for older in [false, true] {
            let calls = first_past(1, |at| notes_kept_at(n, older, at)) - 1;
            assert!(calls > 10, "{calls}");
        }
    }
}
