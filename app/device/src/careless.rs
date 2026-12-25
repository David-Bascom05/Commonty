//! The client in the hands of a careless app (`with_client_lent`,
//! `with_client_away`): nothing saved is lost, and
//! nothing of a sitting that ended is written
use crate::device::{tests::unlocked_device, Device};
use commonty_app_core::lock::Why;
use commonty_storage::client::Client;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const PIN: Option<&str> = Some("654321");

fn relock(d: &Device) {
    d.lock(Why::Asked);
    d.unlock_now(PIN, &|_| Ok(())).unwrap();
}
fn save_in(c: &mut Client, name: &str, bytes: &[u8]) -> Result<(), String> {
    c.put(name, bytes).map_err(|e| e.to_string())?;
    c.save().map_err(|e| e.to_string())
}
fn restarted(d: Arc<Device>, dir: &Path) -> Arc<Device> {
    d.lock(Why::Asked);
    drop(d);
    let d = Arc::new(crate::device::tests::device(dir));
    d.unlock_now(PIN, &|_| Ok(())).unwrap();
    d
}

#[test]
fn a_panic_loses_nothing_and_keeps_nobody_out() {
    for lent in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        d.with_client_mut(|c| save_in(c, "before", b"before")).unwrap();
        let e = d.clone();
        let half = move |c: &mut Client| { c.put("half", b"half").unwrap(); panic!("on purpose") };
        assert!(std::thread::spawn(move || { if lent { let _: Result<(), String> = e.with_client_lent(half); } else { let _: Option<Result<(), String>> = e.with_client_away(half); } }).join().is_err());
        d.with_client_lent(|c| save_in(c, "after", b"after")).unwrap();
        let d = restarted(d, tmp.path());
        for n in ["before", "after", "half"] { assert_eq!(d.get_file(n).as_deref(), Ok(n.as_bytes()), "{n}"); }
        d.lock(Why::Asked);
    }
}

// a copy an app made of the lent client and kept, used beside the client
#[test]
fn a_kept_copy_of_the_client_writes_nothing() {
    for ended in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        let mut kept = d.with_client_lent(|c| Ok(c.read_copy())).unwrap();
        d.with_client_lent(|c| save_in(c, "saved", b"saved")).unwrap();
        if ended { relock(&d); }
        d.with_client_lent(|c| save_in(c, "saved2", b"saved2")).unwrap();
        let r = std::thread::spawn(move || (kept.put("old", b"old").is_ok(), kept.delete("notes.txt").is_ok(), kept.save().is_ok())).join().unwrap();
        d.with_client_lent(|c| save_in(c, "after", b"after")).unwrap();
        let d = restarted(d, tmp.path());
        for n in ["saved", "saved2", "after"] { assert_eq!(d.get_file(n).as_deref(), Ok(n.as_bytes()), "{n}, sitting ended {ended}"); }
        assert_eq!(d.get_file("notes.txt").as_deref(), Ok(&b"kept"[..]), "deleted by the copy, sitting ended {ended}");
        assert_eq!(r, (false, false, false), "sitting ended {ended}");
        d.lock(Why::Asked);
    }
}

// saved while locked; the client of the sitting before takes it in late
#[test]
fn an_older_client_leaves_what_waits_to_the_new_one() {
    for lent in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        let (go, gone) = mpsc::channel::<()>();
        let (taken, is) = mpsc::channel();
        let e = d.clone();
        let t = std::thread::spawn(move || {
            let work = |c: &mut Client| { taken.send(()).unwrap(); gone.recv().unwrap(); c.take_inbox().map_err(|e| e.to_string()) };
            if lent { e.with_client_lent(|c| Ok(work(c))).ok() } else { e.with_client_away(work) }
        });
        is.recv().unwrap();
        d.lock(Why::Asked);
        d.save_locked("locked", b"locked").unwrap();
        d.unlock_now(PIN, &|_| Ok(())).unwrap();
        go.send(()).unwrap();
        assert!(t.join().unwrap().is_some_and(|taken| taken.is_err()));
        d.with_client_away(|c| c.take_inbox().map(|_| ())).unwrap().unwrap();
        assert_eq!(d.get_file("locked").as_deref(), Ok(&b"locked"[..]));
        let d = restarted(d, tmp.path());
        assert_eq!(d.get_file("locked").as_deref(), Ok(&b"locked"[..]));
        d.lock(Why::Asked);
    }
}

// Two apps save, a sync goes on, small files are kept, and the app is locked
// and unlocked under all of them: what was answered as saved is there. On a
// slow disk no save may fit between two locks: after them it goes on until each
// app has saved
#[test]
fn two_apps_a_sync_and_locks_at_once_lose_nothing() {
    let secs = std::env::var("CARELESS_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked_device(tmp.path());
    let stop = Arc::new(AtomicBool::new(false));
    let locks = AtomicU64::new(0);
    let saved: [AtomicU64; 4] = Default::default();
    let (began, least) = (Instant::now(), Duration::from_secs(secs));
    let roll = |n: u64, x: u64| (n.wrapping_mul(2_654_435_761) >> 7) % x;
    let kept: Vec<(String, u64)> = std::thread::scope(|s| {
        let apps: Vec<_> = (0..4u64).map(|app| { let (d, stop, saved) = (&d, &stop, &saved); s.spawn(move || {
            let (mut last, mut n, mut each) = (0u64, 0u64, vec![]);
            while !stop.load(SeqCst) {
                n += 1;
                let (own, all) = (format!("app{app}/n{}", n % 50), format!("app{app}/count"));
                let bytes = n.to_string();
                let work = |c: &mut Client| {
                    save_in(c, &own, bytes.as_bytes())?;
                    std::thread::sleep(Duration::from_micros(roll(n + app, 3000)));
                    save_in(c, &all, bytes.as_bytes())?;
                    if roll(n + app, 29) == 0 { panic!("careless") }
                    Ok(())
                };
                let did = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match app {
                    0 | 1 => d.with_client_lent(work).is_ok(),
                    2 => d.with_client_away(work).is_some_and(|r| r.is_ok()),
                    _ => d.with_client_mut(|c| { save_in(c, &own, bytes.as_bytes())?; save_in(c, &all, bytes.as_bytes()) }).is_ok(),
                })).unwrap_or(false);
                if did { last = n; each.push((own, n)); saved[app as usize].fetch_add(1, SeqCst); }
            }
            if last > 0 { each.push((format!("app{app}/count"), last)); }
            each
        }) }).collect();
        let locker = s.spawn(|| { let mut n = 0; while began.elapsed() < least {
            n += 1;
            std::thread::sleep(Duration::from_millis(roll(n, 40)));
            for _ in 0..1 + roll(n, 3) { relock(&d); locks.fetch_add(1, SeqCst); }
        } });
        let each_saved = || saved.iter().all(|n| n.load(SeqCst) > 0);
        while began.elapsed() < least || !each_saved() && began.elapsed() < least + Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, SeqCst);
        locker.join().unwrap();
        apps.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(locks.load(SeqCst) > 0 && saved.iter().all(|n| n.load(SeqCst) > 0), "nothing happened: {saved:?}");
    let d = restarted(d, tmp.path());
    let mut newest = std::collections::BTreeMap::new();
    for (name, n) in kept { let e = newest.entry(name).or_insert(0); *e = n.max(*e); }
    let lost: Vec<_> = newest.iter().filter_map(|(name, n)| {
        let got = d.get_file(name).ok().and_then(|b| String::from_utf8(b).ok()?.parse::<u64>().ok());
        // a later try that was told no may still be there
        (got < Some(*n)).then(|| format!("{name}: saved {n}, found {got:?}"))
    }).collect();
    assert!(lost.is_empty(), "{lost:#?}");
}

// The client is lent while the device is set up again: the new storage takes
// the old one's place in the steps of `again_taken` (account.rs)
#[test]
fn a_client_lent_while_the_device_is_set_up_again_writes_nothing_into_the_new_storage() {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().map(|e| e.unwrap()) {
            let to = to.join(e.file_name());
            if e.path().is_dir() { copy(&e.path(), &to) } else { std::fs::copy(e.path(), to).map(|_| ()).unwrap() }
        }
    }
    for lent in [true, false] {
        for before in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let d = unlocked_device(tmp.path());
            let (go, gone) = mpsc::channel::<()>();
            let (taken, is) = mpsc::channel();
            let e = d.clone();
            let t = std::thread::spawn(move || {
                let work = |c: &mut Client| { taken.send(()).unwrap(); gone.recv().unwrap(); (save_in(c, "old", b"old").is_ok(), c.save().is_ok()) };
                if lent { e.with_client_lent(|c| Ok(work(c))).unwrap() } else { e.with_client_away(work).unwrap() }
            });
            is.recv().unwrap();
            d.lock(Why::Asked);
            let (live, staged) = (d.storage_dir(), tmp.path().join("staged"));
            copy(&live, &staged);
            drop(commonty_storage::folder::hold(&live).unwrap());
            std::fs::rename(&live, tmp.path().join("before")).unwrap();
            std::fs::rename(&staged, &live).unwrap();
            // it writes before the new storage is opened, or after
            let mut said = None;
            if before { go.send(()).unwrap(); }
            let mut t = Some(t);
            if before { said = Some(t.take().unwrap().join().unwrap()); }
            d.unlock_now(PIN, &|_| Ok(())).unwrap();
            d.with_client_lent(|c| save_in(c, "new", b"new")).unwrap();
            if let Some(t) = t { go.send(()).unwrap(); said = Some(t.join().unwrap()); }
            assert_eq!(said, Some((false, false)));
            let d = restarted(d, tmp.path());
            assert_eq!(d.get_file("new").as_deref(), Ok(&b"new"[..]));
            assert!(d.get_file("old").is_err());
            d.lock(Why::Asked);
        }
    }
}
