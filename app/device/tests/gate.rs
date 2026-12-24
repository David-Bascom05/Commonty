//! What each call of the gate costs an app (docs/design/layers.md, The gate),
//! beside the same bytes sealed, written and read with nothing between. Held
//! by counts of this thread's own: bytes to and from the disk, large blocks
//! of memory taken (a copy of the text or the picture each), waits for the
//! client. Times are printed, never held:
//!
//!     cargo test -p commonty-app-device --features testing --test gate -- --nocapture
#![cfg(feature = "testing")]
#![cfg(target_os = "linux")]
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::OfSitting;
use commonty_app_device::testing::{alone, with_a_sync_out, PIN};
use commonty_storage::{boxes::atomic_write, crypto, inbox, keys::seal_to};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

// blocks of LARGE and more, counted for the thread that takes them
const LARGE: usize = 32 << 10;
thread_local! { static TAKEN: Cell<u64> = const { Cell::new(0) }; }
struct Counting;
fn count(n: usize) {
    if n >= LARGE {
        let _ = TAKEN.try_with(|t| t.set(t.get() + n as u64));
    }
}
// SAFETY: the system's allocator, each call handed on as it came
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        count(l.size());
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        count(n);
        unsafe { System.realloc(p, l, n) }
    }
}
#[global_allocator]
static MEMORY: Counting = Counting;

#[derive(Clone, Copy, Debug, Default)]
struct Cost {
    read: u64,
    written: u64,
    taken: u64,
    time: Duration,
}

// this thread's bytes to and from files, as the system counts them
fn disk() -> (u64, u64) {
    let s = std::fs::read_to_string("/proc/thread-self/io").unwrap();
    let of = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)).unwrap().trim().parse().unwrap();
    (of("rchar:"), of("wchar:"))
}

fn cost(f: impl FnOnce()) -> Cost {
    let ((r, w), t, at) = (disk(), TAKEN.get(), Instant::now());
    f();
    let (time, taken, (read, written)) = (at.elapsed(), TAKEN.get() - t, disk());
    // the first look at the counters is itself read
    Cost { read: (read - r).saturating_sub(200), written: written - w, taken, time }
}

const APPS: [&str; 8] = ["mail", "photos", "movies", "pages", "git", "games", "computers", "passwords"];
struct App;
impl Service for App {
    fn forget(&self, _: &Device, _: u64) {}
}
#[derive(Default)]
struct Count(u64);
impl OfSitting for Count {
    const APP: &'static str = "mail";
}

const TEXT: usize = 100 << 10;
const FILES: usize = 1500;
const PART: usize = 4 << 20;
const FILM: usize = 16 << 20;

// bytes that no sealing makes smaller
fn noise(n: usize) -> Vec<u8> {
    let mut out = vec![0; n];
    blake3::Hasher::new().finalize_xof().fill(&mut out);
    out
}

// an unlocked device with some files, a picture and a film on it
fn device(dir: &std::path::Path) -> Device {
    for a in APPS {
        hooks::register(a, &App);
    }
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    let film = noise(FILM);
    d.with_client_mut_bg(|c| {
        for i in 0..FILES {
            c.put(&format!("notes/{i}.txt"), format!("note {i}").as_bytes()).map_err(|e| e.to_string())?;
        }
        c.put("photos/state", &film[..TEXT]).map_err(|e| e.to_string())?;
        c.put_reader("movies/o/film", &film[..]).map_err(|e| e.to_string())?;
        c.save().map_err(|e| e.to_string())
    })
    .unwrap();
    d
}

// `call` by `apps` at once, `rounds` times each: the middle one's cost
fn by(apps: usize, rounds: usize, call: impl Fn(&'static str, usize) + Sync) -> Cost {
    let start = std::sync::Barrier::new(apps);
    let mut all: Vec<Cost> = std::thread::scope(|s| {
        let runs: Vec<_> = APPS[..apps].iter().map(|a| {
            let (start, call) = (&start, &call);
            s.spawn(move || {
                start.wait();
                (0..rounds).map(|i| cost(|| call(a, i))).collect::<Vec<_>>()
            })
        }).collect();
        runs.into_iter().flat_map(|r| r.join().unwrap()).collect()
    });
    all.sort_by_key(|c| c.time);
    all[all.len() / 2]
}

#[test]
fn what_each_call_costs() {
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let text = noise(TEXT);
    let storage = d.storage_dir();
    let raw = tempfile::tempdir().unwrap();
    let key = [7u8; 32];
    let sealed = crypto::seal(&key, b"", &text).unwrap();
    std::fs::write(raw.path().join("small"), &sealed).unwrap();
    let part = crypto::seal(&key, b"", &noise(PART)).unwrap();
    std::fs::write(raw.path().join("part"), &part).unwrap();
    let put = |name: &str| {
        let (_, public) = inbox::locked_key(&storage).unwrap();
        atomic_write(raw.path(), name, &seal_to(&public, &text).unwrap(), None).unwrap();
    };
    let got = |name: &str| {
        assert!(!crypto::open(&key, b"", &std::fs::read(raw.path().join(name)).unwrap()).unwrap().is_empty());
    };
    // what waits for the boxes already, of every app
    for a in APPS {
        for i in 0..8 {
            d.saves(a).save(&format!("{a}/waits/{i}"), &text, None).unwrap();
        }
    }
    type Call<'a> = (&'a str, usize, usize, Box<dyn Fn(&'static str, usize) + Sync + 'a>);
    let n = std::sync::atomic::AtomicUsize::new(0);
    let new = || n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let calls: Vec<Call> = vec![
        ("directly: a text sealed, written, flushed", TEXT, 9, Box::new(|a, i| put(&format!("{a}{i}")))),
        ("saves.save, a new name", TEXT, 9, Box::new(|a, _| { d.saves(a).save(&format!("{a}/new/{}", new()), &text, None).unwrap(); })),
        ("save_file, a screen's state", TEXT, 9, Box::new(|_, i| d.save_file("photos/settings", &text[i..]).unwrap())),
        ("directly: a text read, opened", TEXT, 200, Box::new(|_, _| got("small"))),
        ("saves.read", TEXT, 200, Box::new(|a, _| { d.saves(a).read(&format!("{a}/waits/1")).unwrap().unwrap(); })),
        ("get_file, on this device", TEXT, 200, Box::new(|_, _| { d.get_file("photos/state").unwrap(); })),
        ("directly: 4 MiB read, opened", PART, 20, Box::new(|_, _| got("part"))),
        ("a film's 4 MiB (plans::read)", PART, 20, Box::new(|_, i| { commonty_app_device::plans::read(&d, "movies/o/film", (i % 3 * PART) as u64, PART as u64).unwrap(); })),
        ("with_client, nothing done", 0, 2000, Box::new(|_, _| d.with_client(|_| Ok(())).unwrap())),
        ("this_sitting, now", 0, 2000, Box::new(|_, _| assert!(d.this_sitting().unwrap().now()))),
        ("sitting.memory", 0, 2000, Box::new(|_, _| { d.this_sitting().unwrap().memory(|c: &mut Count| c.0 += 1).unwrap(); })),
        ("behind, begun", 0, 50, Box::new(|a, _| assert!(d.behind(a, |_| {})))),
    ];
    println!("| call | 1 app | 8 apps | 1, a sync out | 8, a sync out | read | written | copies |");
    println!("|---|---|---|---|---|---|---|---|");
    let mut found = std::collections::BTreeMap::new();
    for (name, size, rounds, call) in &calls {
        let one = by(1, *rounds, call);
        let eight = by(8, *rounds, call);
        let (one_out, eight_out) = with_a_sync_out(&d, || (by(1, *rounds, call), by(8, *rounds, call))).0;
        let copies = if *size == 0 { 0.0 } else { one.taken as f64 / *size as f64 };
        println!("| {name} | {:.1?} | {:.1?} | {:.1?} | {:.1?} | {} | {} | {copies:.1} |", one.time, eight.time, one_out.time, eight_out.time, one.read, one.written);
        found.insert(*name, one);
    }
    let text = TEXT as u64;
    // no save reads what waits, of its own app or another's (64 texts do here)
    let c = found["saves.save, a new name"];
    assert!(c.read < 8 << 10 && c.written < text + (8 << 10) && c.taken <= 6 * text, "{c:?}");
    // its own bytes go to the disk, not the list of all files; the copies are
    // the list's, once in memory
    let c = found["save_file, a screen's state"];
    assert!(c.read < 8 << 10 && c.written < text + (16 << 10), "{c:?}");
    // read once
    for name in ["saves.read", "get_file, on this device"] {
        let c = found[name];
        assert!(c.read < text + (8 << 10) && c.taken <= 4 * text + (8 << 10), "{name}: {c:?}");
    }
    // large data: as it is on the disk and as it is shown, no copy between
    // (a part's two ends are chunks wanted in part, so the whole is counted)
    let c = cost(|| assert_eq!(commonty_app_device::plans::read(&d, "movies/o/film", 0, FILM as u64).unwrap().len(), FILM));
    assert!(c.taken <= c.read + FILM as u64 + (64 << 10), "{c:?}");
    for name in ["with_client, nothing done", "this_sitting, now", "sitting.memory", "behind, begun"] {
        let c = found[name];
        assert_eq!((c.read, c.written, c.taken), (0, 0, 0), "{name}");
    }
    d.lock(Why::Asked);
}

// Whoever holds the client, a sync or another app with a long change, holds up
// none of what an app calls while someone is using it
#[test]
fn reads_and_saves_wait_for_no_change_under_way() {
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let (begun_tx, begun) = std::sync::mpsc::channel();
    let (end, ended) = std::sync::mpsc::channel::<()>();
    let change = std::thread::spawn({
        let d = d.clone();
        move || d.with_client_mut(|_| {
            begun_tx.send(()).unwrap();
            // the backstop: by then a call that waited has failed the test
            Ok(ended.recv_timeout(Duration::from_secs(30)).is_ok())
        })
    });
    begun.recv().unwrap();
    d.with_client(|_| Ok(())).unwrap();
    assert_eq!(d.get_file("notes/3.txt").unwrap(), b"note 3");
    assert_eq!(commonty_app_device::plans::read(&d, "movies/o/film", 5, 1 << 20).unwrap().len(), 1 << 20);
    let stamp = d.saves("mail").save("mail/a", b"typed", None).unwrap();
    assert_eq!(d.saves("mail").read("mail/a").unwrap().unwrap().stamp, stamp);
    assert_eq!(d.saves_waiting().len(), 1);
    d.saves("mail").remove("mail/a", stamp).unwrap();
    let sitting = d.this_sitting().unwrap();
    assert_eq!(sitting.memory(|c: &mut Count| { c.0 += 1; c.0 }), Some(1));
    let (tx, ran) = std::sync::mpsc::channel();
    assert!(d.behind("mail", move |s| tx.send(s.now()).unwrap()));
    assert!(ran.recv().unwrap());
    end.send(()).unwrap();
    assert_eq!(change.join().unwrap(), Ok(true), "one of them waited for the change");
    d.lock(Why::Asked);
}

#[test]
fn a_name_no_app_has_saves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let err = d.saves("mial").save("mial/a", b"typed", None).unwrap_err();
    assert_eq!(err.to_string(), "no app is named mial");
    assert!(d.saves_waiting().is_empty());
    d.lock(Why::Asked);
}

#[test]
fn memory_that_panics_holds_no_lock_up() {
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let sitting = d.this_sitting().unwrap();
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sitting.memory(|_: &mut Count| panic!("the app's own mistake"))));
    assert!(failed.is_err());
    assert_eq!(sitting.memory(|c: &mut Count| c.0), Some(0));
    d.lock(Why::Asked);
    assert_eq!(sitting.memory(|c: &mut Count| c.0), None);
}

// The catalog is not written with each small file: the log has it
#[test]
fn a_small_file_is_there_when_storage_is_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    for text in ["one", "two", "three"] {
        d.save_file("photos/settings", text.as_bytes()).unwrap();
    }
    d.save_file("photos/other", b"kept").unwrap();
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(d.get_file("photos/settings").unwrap(), b"three");
    assert_eq!(d.get_file("photos/other").unwrap(), b"kept");
    d.lock(Why::Asked);
}

// Every way to change a file tells the other apps, never the one whose it is,
// and many changes are told together
#[test]
fn an_app_is_told_what_another_changed_on_this_device() {
    use std::collections::BTreeSet;
    static TOLD: std::sync::Mutex<Vec<(&str, BTreeSet<&'static str>)>> = std::sync::Mutex::new(Vec::new());
    struct Listens(&'static str);
    impl Service for Listens {
        fn forget(&self, _: &Device, _: u64) {}
        fn synced(&self, _: &Device, apps: &BTreeSet<&'static str>) {
            TOLD.lock().unwrap().push((self.0, apps.clone()));
        }
    }
    hooks::register("told-one", &Listens("told-one"));
    hooks::register("told-two", &Listens("told-two"));
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let of_one = |t: &(&str, BTreeSet<&'static str>)| t.0 == "told-two" && t.1.contains("told-one");
    let told = || {
        // another test's device tells these too, of other apps
        while !TOLD.lock().unwrap().iter().any(of_one) {
            std::thread::sleep(Duration::from_millis(5));
        }
        // the round it was told in is over before the next change
        std::thread::sleep(Duration::from_millis(600));
        let all = std::mem::take(&mut *TOLD.lock().unwrap());
        assert!(!all.iter().any(|t| t.1.contains(t.0)), "told of its own: {all:?}");
        all.iter().filter(|t| of_one(t)).count()
    };
    let saves = d.saves("told-one");
    let stamp = saves.save("told-one/a", b"1", None).unwrap();
    told();
    let (stamp, _) = saves.later("told-one/a", b"12".to_vec(), Some(stamp)).unwrap();
    told();
    saves.grow("told-one/log-1", b"1".to_vec(), None).unwrap();
    told();
    saves.update_joined("told-one/list", |_, mine, _| Some(mine.to_vec()), &mut |_| Ok(Some(b"1".to_vec()))).unwrap();
    told();
    // read, or given to storage: nothing new to tell
    saves.update_joined("told-one/list", |_, mine, _| Some(mine.to_vec()), &mut |_| Ok(None)).unwrap();
    d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    assert!(!TOLD.lock().unwrap().iter().any(of_one));
    saves.remove("told-one/a", stamp).unwrap();
    told();
    d.save_file("told-one/b", b"1").unwrap();
    told();
    d.with_client_mut(|c| c.put("told-one/c", b"1").map_err(|e| e.to_string())).unwrap();
    told();
    d.with_client_lent(|c| c.delete("told-one/c").map_err(|e| e.to_string())).unwrap();
    told();
    // many at once: a few rounds, not one each
    let begun = Instant::now();
    for i in 0..200 {
        d.save_file("told-one/b", format!("{i}").as_bytes()).unwrap();
    }
    let rounds = begun.elapsed().as_millis() / 250 + 3;
    let n = told();
    assert!(n as u128 <= rounds, "{n} rounds for 200 changes");
    d.lock(Why::Asked);
}

// What a small save copies and writes does not grow with the library. Its time
// still does a little: a new version moves those after it in the list aside
#[test]
fn a_small_save_costs_the_same_beside_a_hundred_thousand_files() {
    use commonty_storage::catalog::{BundleRec, BundleState, ChunkLoc, ChunkRef};
    let costs = [1000u32, 100_000].map(|files| {
        let dir = tempfile::tempdir().unwrap();
        let d = alone(dir.path());
        d.unlock(Some(PIN)).unwrap();
        // files of one chunk each, half of them saved twice, as records only
        d.with_client_mut(|c| {
            c.put("photos/o/like", b"one of them").map_err(|e| e.to_string())?;
            let mut versions = c.cat.index.versions.clone();
            let like = versions.pop().ok_or("not there")?;
            for i in 0..files {
                let id = *blake3::hash(&i.to_le_bytes()).as_bytes();
                let bundle = *blake3::hash(&(i / 256).to_be_bytes()).as_bytes();
                c.cat.chunks.insert(id, ChunkLoc { bundle, offset: (i % 256) as u64 * 1000, sealed: 1000, plain: 900, key: Some(id) });
                let b = c.cat.bundles.entry(bundle).or_insert_with(|| BundleRec { id: bundle, len: 0, state: BundleState::Sealed, chunks: vec![], stripe: None, old: None, gen: 0 });
                b.len += 1000;
                b.chunks.push(ChunkRef { id, len: 1000 });
                c.cat.manifests.insert(id, vec![ChunkRef { id, len: 900 }]);
                let mut parent = None;
                for _ in 0..1 + i % 2 {
                    let mut v = like.clone();
                    (v.id, v.path, v.parent, v.content) = (c.cat.next_id(), format!("photos/o/{i:06}").into_bytes(), parent, id);
                    parent = Some(v.id);
                    versions.push(v);
                }
            }
            versions.sort_by(|a, b| a.path.cmp(&b.path).then(a.id.device.cmp(&b.id.device)).then(a.id.seq.cmp(&b.id.seq)));
            c.cat.index.versions = versions;
            c.save().map_err(|e| e.to_string())
        })
        .unwrap();
        d.lock(Why::Asked);
        d.unlock(Some(PIN)).unwrap();
        assert_eq!(d.with_client(|c| Ok(c.list().len())).unwrap(), files as usize);
        // the first after an unlock or a sync makes the second catalog
        let first = cost(|| d.save_file("movies/prefs", b"0").unwrap());
        d.save_file("movies/prefs", b"1").unwrap();
        // its name comes before every photo's: the most to move aside
        let mut all: Vec<Cost> = (0..31).map(|i| cost(|| d.save_file("movies/prefs", format!("{i}").as_bytes()).unwrap())).collect();
        assert_eq!(d.get_file("movies/prefs").unwrap(), b"30");
        all.sort_by_key(|c| c.time);
        let (c, most) = (all[15], all.iter().map(|c| c.taken).max().unwrap());
        println!("{files} files: the first {:.1?}, {} bytes of memory; then {:.1?}, {most} at most, {} written", first.time, first.taken, c.time, c.written);
        let mut last: Vec<Duration> = (0..31).map(|i| cost(|| d.save_file("photos/settings", format!("{i}").as_bytes()).unwrap()).time).collect();
        last.sort();
        println!("{files} files: a name after all others {:.1?}", last[15]);
        d.lock(Why::Asked);
        (most, all.iter().map(|c| c.written).max().unwrap(), all.iter().map(|c| c.read).max().unwrap())
    });
    // no large block of memory, and the same bytes to the disk
    assert_eq!(costs[1].0, 0, "{costs:?}");
    assert!(costs[1].1 <= costs[0].1 + 4096 && costs[1].2 <= costs[0].2 + 4096, "{costs:?}");
}
