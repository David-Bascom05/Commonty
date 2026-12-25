//! Two devices add boxes and spread the same files at the same moment. Each
//! has its own list of boxes, so neither need have heard what the other did.
//! A seeded turnstile lets one device at a time through to the boxes and may
//! change over between any two calls, so a seed is one exact interleaving.

use commonty_sim::{gate_seeds, Rng};
use commonty_storage::boxes::MemStore;
use commonty_storage::Client;
use commonty_storage_sim::real::Reached;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};

// the client's clock, so that a seed does not depend on the day it runs
const NOW: u64 = 1_800_000_000;

// The order a map is walked in comes from its hash keys, which the standard
// library asks of the `getrandom` symbol, once a thread. This answers for it
// on a seed's threads, so that a client visits its boxes in the seed's order
mod hash_keys {
    use std::cell::Cell;

    thread_local!(static SEED: Cell<Option<u64>> = const { Cell::new(None) });

    pub fn seed(seed: u64) {
        SEED.with(|s| s.set(Some(seed)));
    }

    extern "C" {
        fn syscall(number: i64, ...) -> i64;
    }

    #[no_mangle]
    unsafe extern "C" fn getrandom(buf: *mut u8, len: usize, flags: u32) -> isize {
        let Some(seed) = SEED.with(Cell::get) else {
            // SYS_getrandom
            #[cfg(target_arch = "x86_64")]
            const CALL: i64 = 318;
            #[cfg(not(target_arch = "x86_64"))]
            const CALL: i64 = 278;
            return syscall(CALL, buf, len, flags) as isize;
        };
        let out = std::slice::from_raw_parts_mut(buf, len);
        let mut r = commonty_sim::Rng(seed ^ 0x6861_7368);
        out.iter_mut().for_each(|b| *b = r.next_u64() as u8);
        len as isize
    }
}

// a thread of its own with everything chosen at random taken from the seed
fn seeded<T: Send>(seed: u64, f: impl FnOnce() -> T + Send) -> T {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().expect("a thread");
    pool.install(|| {
        hash_keys::seed(seed);
        commonty_storage::crypto::seeded::seed(seed);
        f()
    })
}

struct Turns {
    state: Mutex<State>,
    moved: Condvar,
}

struct State {
    turn: usize,
    done: [bool; 2],
    rng: Rng,
    // a change of device once in this many calls
    every: u64,
    calls: u64,
    changes: u64,
}

impl Turns {
    fn new(seed: u64, every: u64) -> Arc<Turns> {
        let mut rng = Rng(seed ^ 0x7475_726e);
        let turn = rng.below(2) as usize;
        Arc::new(Turns { state: Mutex::new(State { turn, done: [false; 2], rng, every, calls: 0, changes: 0 }), moved: Condvar::new() })
    }

    // before a call of device `d`: perhaps the other goes first
    fn call(&self, d: usize) {
        let mut s = self.state.lock().unwrap();
        s = self.moved.wait_while(s, |s| s.turn != d && !s.done[1 - d]).unwrap();
        s.calls += 1;
        let every = s.every;
        if !s.done[1 - d] && s.rng.below(every) == 0 {
            s.turn = 1 - d;
            s.changes += 1;
            self.moved.notify_all();
            drop(self.moved.wait_while(s, |s| s.turn != d && !s.done[1 - d]).unwrap());
        }
    }

    fn finish(&self, d: usize) {
        let mut s = self.state.lock().unwrap();
        s.done[d] = true;
        s.turn = 1 - d;
        self.moved.notify_all();
    }
}

struct Dev {
    client: Client,
    _dir: tempfile::TempDir,
}

fn folder() -> tempfile::TempDir {
    let shm = std::path::Path::new("/dev/shm");
    if shm.is_dir() { tempfile::tempdir_in(shm) } else { tempfile::tempdir() }.expect("a temporary folder")
}

fn attach(c: &mut Client, on: usize, store: Arc<Reached>) {
    c.attach(100 + on as u64, "r", &format!("h{on}"), &format!("b{on}"), store);
}

fn plain(b: &Arc<MemStore>) -> Arc<Reached> {
    Arc::new(Reached::through(b.clone(), Box::new(|| {})))
}

// a device that joins now, with every box
fn newcomer(recovery: &str, boxes: &[Arc<MemStore>], name: &str) -> Result<Dev, String> {
    let dir = folder();
    let mut client = Client::recover(dir.path(), name, recovery).map_err(|e| e.to_string())?;
    for (i, b) in boxes.iter().enumerate() {
        attach(&mut client, i, plain(b));
    }
    client.clock = Some(NOW);
    client.sync().map_err(|e| e.to_string())?;
    Ok(Dev { client, _dir: dir })
}

fn reads(dev: &Dev, held: &BTreeMap<String, Vec<u8>>, when: &str) -> Result<(), String> {
    for (name, data) in held {
        match dev.client.get(name) {
            Ok(got) if got == *data => {}
            Ok(got) => return Err(format!("{when}: {name} reads as {} other bytes, not {}", got.len(), data.len())),
            Err(e) => return Err(format!("{when}: {name} does not read: {e}")),
        }
    }
    Ok(())
}

/// What a seed did that lost nothing
struct Done {
    // store calls while both ran, and changes of device
    calls: u64,
    changes: u64,
    // what the last repair still reports, if not nothing
    unsettled: Option<String>,
}

fn run(seed: u64) -> Result<Done, String> {
    // what the process sets up on first use would move the first seed's stream
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| drop(seeded(0, || walk(0))));
    seeded(seed, || walk(seed))
}

fn walk(seed: u64) -> Result<Done, String> {
    let mut rng = Rng(seed);
    let total = 3 + rng.below(2) as usize;
    let start = 1 + rng.below(total as u64 - 1) as usize;
    let boxes: Vec<Arc<MemStore>> = (0..total).map(|_| Arc::new(MemStore::retaining(1 << 32))).collect();
    let every = [1, 2, 5, 20, 100][rng.below(5) as usize];
    // APART=1, by hand: one device runs to its end before the other begins
    let turns = Turns::new(seed, if std::env::var("APART").is_ok() { u64::MAX } else { every });

    let dir = folder();
    let (client, recovery) = Client::init(dir.path(), "d1").map_err(|e| e.to_string())?;
    let mut a = Dev { client, _dir: dir };
    for (i, b) in boxes.iter().enumerate().take(start) {
        attach(&mut a.client, i, plain(b));
    }
    a.client.clock = Some(NOW);
    let mut held = BTreeMap::new();
    for i in 0..1 + rng.below(4) {
        let data: Vec<u8> = (0..1 + rng.below(3000)).map(|_| rng.next_u64() as u8).collect();
        a.client.put(&format!("f{i}"), &data).map_err(|e| e.to_string())?;
        held.insert(format!("f{i}"), data);
    }
    a.client.flush().map_err(|e| e.to_string())?;
    a.client.sync().map_err(|e| e.to_string())?;
    let dir = folder();
    let mut client = Client::recover(dir.path(), "d2", &recovery).map_err(|e| e.to_string())?;
    for (i, b) in boxes.iter().enumerate().take(start) {
        attach(&mut client, i, plain(b));
    }
    client.clock = Some(NOW);
    client.sync().map_err(|e| e.to_string())?;
    let mut b = Dev { client, _dir: dir };

    // each adds some of the new boxes, often all, in an order of its own
    let mut plan = Vec::new();
    for _ in 0..2 {
        let mut add: Vec<usize> = (start..total).filter(|_| rng.below(4) != 0).collect();
        if add.is_empty() {
            add.push(start + rng.below((total - start) as u64) as usize);
        }
        if rng.below(2) == 0 {
            add.reverse();
        }
        plan.push((add, rng.below(4), rng.below(2) == 0));
    }
    // and one may save a file anew meanwhile
    let edit = (rng.below(3) == 0).then(|| (format!("f{}", rng.below(held.len() as u64)), (0..500).map(|_| rng.next_u64() as u8).collect::<Vec<u8>>()));
    let saved = std::thread::scope(|s| {
        let mut running = Vec::new();
        for (d, dev) in [&mut a, &mut b].into_iter().enumerate() {
            let (add, first, again) = plan[d].clone();
            let (turns, boxes, seed) = (turns.clone(), &boxes, seed);
            let edit = edit.clone().filter(|_| d == 0);
            running.push(s.spawn(move || {
                let saved = seeded(seed.wrapping_mul(31) + d as u64, || {
                    for on in add {
                        let t = turns.clone();
                        attach(&mut dev.client, on, Arc::new(Reached::through(boxes[on].clone(), Box::new(move || t.call(d)))));
                    }
                    // the boxes it had already are reached in turns too
                    for (on, store) in boxes.iter().enumerate().take(start) {
                        let t = turns.clone();
                        attach(&mut dev.client, on, Arc::new(Reached::through(store.clone(), Box::new(move || t.call(d)))));
                    }
                    // any call may fail for what the other is doing
                    if first == 0 {
                        let _ = dev.client.sync();
                    }
                    // whether the boxes were told of it: a flush uploads, a
                    // sync tells
                    let saved = edit.and_then(|(name, data)| {
                        dev.client.put(&name, &data).ok()?;
                        let told = dev.client.flush().is_ok() && dev.client.sync().is_ok();
                        Some((name, data, told))
                    });
                    let _ = dev.client.repair(false);
                    if again {
                        let _ = dev.client.sync();
                        let _ = dev.client.repair(false);
                    }
                    saved
                });
                turns.finish(d);
                saved
            }));
        }
        running.into_iter().filter_map(|t| t.join().expect("no panic")).next()
    });
    let mut may_be = held.clone();
    let mut untold = None;
    if let Some((name, data, told)) = saved {
        if !told {
            untold = Some(name.clone());
        }
        may_be.insert(name, data);
    }

    // at once, before either has put anything right. A version the boxes were
    // not told of may not be seen yet, so that file is left out here
    let mut now = may_be.clone();
    if let Some(name) = &untold {
        now.remove(name);
    }
    reads(&newcomer(&recovery, &boxes, "d3")?, &now, "right after")?;

    // then each learns every box and settles
    let mut last = String::new();
    for week in 1..=4 {
        for dev in [&mut a, &mut b] {
            // past any wait before a rebuild
            dev.client.clock = Some(NOW + week * 7 * 86_400);
            for (i, store) in boxes.iter().enumerate() {
                attach(&mut dev.client, i, plain(store));
            }
            let _ = dev.client.flush();
            dev.client.sync().map_err(|e| format!("settling: {e}"))?;
            let r = dev.client.repair(false).map_err(|e| format!("settling: {e}"))?;
            last = format!("waiting {} stuck {} no room {} short {} missing {}", r.waiting, r.stuck, r.no_room, r.short_stripes, r.missing_pieces);
        }
    }
    reads(&newcomer(&recovery, &boxes, "d4")?, &may_be, "settled")?;
    // and no file hangs on one box
    for (i, store) in boxes.iter().enumerate() {
        store.offline.store(true, Ordering::SeqCst);
        let found = newcomer(&recovery, &boxes, "d5").and_then(|d| reads(&d, &may_be, &format!("settled, box {i} off")));
        store.offline.store(false, Ordering::SeqCst);
        found?;
    }
    let s = turns.state.lock().unwrap();
    let unsettled = (last != "waiting 0 stuck 0 no room 0 short 0 missing 0").then_some(last);
    Ok(Done { calls: s.calls, changes: s.changes, unsettled })
}

#[test]
fn two_devices_spreading_at_once_lose_nothing() {
    let (mut calls, mut changes) = (0, 0);
    for range in gate_seeds(60) {
        for seed in range {
            let done = run(seed).unwrap_or_else(|e| panic!("SIM_SEED={seed}: {e}"));
            calls += done.calls;
            changes += done.changes;
            // every file reads with any box off on any seed; a repair with
            // nothing left to report is held on the fixed ones
            if seed < 60 {
                assert_eq!(done.unsettled, None, "SIM_SEED={seed}");
            }
        }
    }
    assert!(changes >= 500 && calls > changes, "the two hardly crossed: {changes} changes in {calls} calls");
}

#[test]
#[ignore = "by hand: SEEDS=20000 cargo test --release -p commonty-storage-sim --test together -- --ignored --nocapture"]
fn two_devices_many_seeds() {
    let env = |k: &str, or: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let (from, seeds) = (env("FROM", 0), env("SEEDS", 2000));
    let t = std::time::Instant::now();
    let bad = Mutex::new(BTreeMap::<String, Vec<u64>>::new());
    let next = std::sync::atomic::AtomicU64::new(from);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::SeqCst);
                if seed >= from + seeds {
                    break;
                }
                if let Err(e) = run(seed).and_then(|d| d.unsettled.map_or(Ok(()), |why| Err(format!("never settles: {why}")))) {
                    bad.lock().unwrap().entry(e).or_default().push(seed);
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    for (why, at) in &bad {
        println!("{} seeds, first {:?}: {why}", at.len(), &at[..at.len().min(5)]);
    }
    println!("{seeds} seeds in {:.0} s", t.elapsed().as_secs_f64());
    assert!(bad.is_empty());
}
