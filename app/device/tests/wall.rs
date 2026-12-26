//! What the gate adds to a save, a read and a change's notice, with 1, 1,000
//! and 100,000 files in the library and as many saves waiting for the boxes:
//! each call beside the same work with nothing between. The time on the
//! processor is held, which the disk and other programs do not change; the
//! times are printed.
//!
//!     cargo test -p commonty-app-device --features testing --test wall -- --nocapture
#![cfg(feature = "testing")]
#![cfg(target_os = "linux")]
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::testing::{alone, PIN};
use commonty_storage::{boxes::atomic_write, inbox, keys::seal_to};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant};
mod library;

// the app that saves, the one whose saves wait, one that is slow to take a
// notice in, and the one told
struct Quiet;
impl Service for Quiet {
    fn forget(&self, _: &Device, _: u64) {}
}
static SLOW: AtomicBool = AtomicBool::new(false);
struct Slow;
impl Service for Slow {
    fn forget(&self, _: &Device, _: u64) {}
    fn synced(&self, _: &Device, _: &BTreeSet<&'static str>) {
        if SLOW.load(SeqCst) {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}
static TOLD: Mutex<Option<Instant>> = Mutex::new(None);
struct Listens;
impl Service for Listens {
    fn forget(&self, _: &Device, _: u64) {}
    fn synced(&self, _: &Device, _: &BTreeSet<&'static str>) {
        TOLD.lock().unwrap().get_or_insert_with(Instant::now);
    }
}

#[derive(Clone, Copy, Debug)]
struct Cost {
    time: Duration,
    // of this thread, on the processor
    work: Duration,
}

fn on_processor() -> Duration {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the clock is this thread's own, `t` ours to be written
    assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) }, 0);
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

// the middle one's, each of the two by itself
fn cost(rounds: usize, mut f: impl FnMut(usize)) -> Cost {
    let (mut times, mut work) = (Vec::new(), Vec::new());
    for i in 0..rounds {
        let (cpu, at) = (on_processor(), Instant::now());
        f(i);
        times.push(at.elapsed());
        work.push(on_processor() - cpu);
    }
    times.sort();
    work.sort();
    Cost { time: times[rounds / 2], work: work[rounds / 2] }
}

fn told_after(at: Instant) -> Duration {
    loop {
        if let Some(t) = *TOLD.lock().unwrap() {
            return t - at;
        }
        std::thread::sleep(Duration::from_micros(20));
    }
}

const TEXT: usize = 2 << 10;

fn costs(items: u32) -> Vec<(&'static str, Cost, Cost)> {
    let dir = tempfile::tempdir().unwrap();
    let d = alone(dir.path());
    d.unlock(Some(PIN)).unwrap();
    library::fill(&d, items);
    let text: Vec<u8> = (0..TEXT).map(|i| i as u8).collect();
    let begun = Instant::now();
    let next = AtomicU64::new(0);
    std::thread::scope(|s| {
        for _ in 0..32 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, SeqCst);
                if i >= items as u64 {
                    return;
                }
                d.saves("pages").save(&format!("pages/{i}"), b"waits", None).unwrap();
            });
        }
    });
    println!("{items} saved, and wait: {:.1?}", begun.elapsed());
    assert_eq!(d.saves("pages").waits(), items > 0);
    std::thread::sleep(Duration::from_millis(600));

    let (mail, storage) = (d.saves("mail"), d.storage_dir());
    let raw = tempfile::tempdir().unwrap();
    let write = |name: &str| {
        let (_, public) = inbox::locked_key(&storage).unwrap();
        atomic_write(raw.path(), name, &seal_to(&public, &text).unwrap(), None).unwrap();
    };
    let mut out = Vec::new();
    let mut row = |what, direct, gate| out.push((what, direct, gate));

    row("a save, a new name", cost(51, |i| write(&format!("new{i}"))), cost(51, |i| {
        mail.save(&format!("mail/new/{i}"), &text, None).unwrap();
    }));
    let mut stamp = None;
    row("a save, typed on", cost(51, |_| write("typed")), cost(51, |_| {
        stamp = Some(mail.save("mail/typed", &text, stamp).unwrap());
    }));
    // the call alone; written behind it
    let mut stamp = None;
    row("`later`, until it is back", cost(51, |_| write("typed")), cost(51, |_| {
        stamp = Some(mail.later("mail/later", text.clone(), stamp).unwrap().0);
    }));
    row("a record changed", cost(31, |i| {
        d.save_file("mail/direct", &[&text[..], &i.to_le_bytes()].concat()).unwrap();
    }), cost(31, |i| {
        mail.update_joined("mail/record", |_, mine, _| Some(mine.to_vec()), &mut |_| Ok(Some([&text[..], &i.to_le_bytes()].concat()))).unwrap();
    }));

    // sealed as a save is
    let c = d.read_copy().unwrap();
    write("kept");
    let open = |name: &str| c.ring().current().1.inbox_open(&std::fs::read(raw.path().join(name)).unwrap()).unwrap();
    row("a read, of what waits", cost(201, |_| assert_eq!(open("kept").len(), TEXT)), cost(201, |_| {
        assert_eq!(mail.read("mail/typed").unwrap().unwrap().bytes.len(), TEXT);
    }));
    row("a read, of what is in storage", cost(201, |_| assert_eq!(c.get("mail/direct").unwrap().len(), TEXT + 8)), cost(201, |_| {
        assert_eq!(mail.read("mail/direct").unwrap().unwrap().bytes.len(), TEXT + 8);
    }));
    row("the names of an app", cost(11, |_| {
        assert!(!c.list().into_iter().map(|l| l.path).filter(|n| n.starts_with("mail/")).collect::<BTreeSet<_>>().is_empty());
    }), cost(11, |_| assert!(mail.names("mail/").unwrap().len() >= 51)));
    drop(c);

    // from the save's end to the other app's call: a thread begun for it, and
    // through the gate; then with an app before it that takes a second
    let direct = || {
        *TOLD.lock().unwrap() = None;
        let (at, d) = (Instant::now(), d.clone());
        std::thread::spawn(move || Listens.synced(&d, &BTreeSet::from(["mail"])));
        told_after(at)
    };
    let mut stamp = None;
    let mut gate = || {
        // the last round is over
        std::thread::sleep(Duration::from_millis(if SLOW.load(SeqCst) { 1500 } else { 400 }));
        *TOLD.lock().unwrap() = None;
        stamp = Some(mail.save("mail/told", b"x", stamp).unwrap());
        told_after(Instant::now())
    };
    let middle = |mut all: Vec<Duration>| {
        all.sort();
        Cost { time: all[all.len() / 2], work: Duration::ZERO }
    };
    let alone = middle((0..15).map(|_| direct()).collect());
    row("a notice", alone, middle((0..15).map(|_| gate()).collect()));
    SLOW.store(true, SeqCst);
    row("a notice, beside a slow app", alone, middle((0..3).map(|_| gate()).collect()));
    SLOW.store(false, SeqCst);
    // a person's own change in storage: what waits goes in before it, each
    // flushed by itself. 100,000 take minutes
    if items <= 1000 {
        let at = Instant::now();
        d.with_client_mut(|c| c.delete("mail/direct").map_err(|e| e.to_string())).unwrap();
        println!("a delete, with all that waits given to storage first: {:.1?}", at.elapsed());
    }
    d.lock(Why::Asked);
    out
}

#[test]
fn the_gate_is_not_the_slower_part() {
    hooks::register("mail", &Quiet);
    hooks::register("pages", &Quiet);
    hooks::register("slow", &Slow);
    hooks::register("listens", &Listens);
    let all = [1u32, 1000, 100_000].map(|items| {
        let begun = Instant::now();
        let costs = costs(items);
        println!("| {items} items | directly | through the gate | work, directly | through the gate |\n|---|---|---|---|---|");
        for (what, direct, gate) in &costs {
            println!("| {what} | {:.1?} | {:.1?} | {:.1?} | {:.1?} |", direct.time, gate.time, direct.work, gate.work);
        }
        println!("({:.0?})", begun.elapsed());
        costs
    });
    let of = |i: usize, what: &str| *all[i].iter().find(|c| c.0 == what).unwrap();
    for i in 0..3 {
        for what in ["a save, a new name", "a save, typed on", "`later`, until it is back", "a record changed", "a read, of what waits", "a read, of what is in storage"] {
            let ((_, direct, gate), (_, then, few)) = (of(i, what), of(0, what));
            // a busy machine takes longer over the same work: as much as the direct call beside it did
            let pace = (direct.work.as_secs_f64() / then.work.as_secs_f64()).max(1.0);
            let most = Duration::from_micros(300);
            assert!(gate.work < direct.work * 2 + most, "{what}: {gate:?}, directly {direct:?}");
            assert!(gate.work < few.work.mul_f64(1.5 * pace) + most, "{what}: {gate:?} of many, of one {few:?}, the direct call {pace:.1} times");
        }
        let (_, _, slow) = of(i, "a notice, beside a slow app");
        assert!(slow.time < Duration::from_millis(500), "an app was told after a slow one was done: {slow:?}");
    }
}
