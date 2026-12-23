//! A file saved while one of three boxes is off, cut anew by another device
//! later, and opened on every device after every step: the real client, boxes
//! in memory, never more than one off at a time.
//!
//!     SIM_SEED=<n>    one schedule, its steps printed
//!     SIM_SEEDS=<n>   how many (60)

use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const DEVICES: usize = 3;

struct World {
    _dir: tempfile::TempDir,
    devices: Vec<Client>,
    boxes: Vec<Arc<MemStore>>,
    now: u64,
    off: Option<usize>,
    // opens that failed until the device synced
    stale: usize,
}

fn next(seed: &mut u64, n: u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed % n
}

fn data(name: &str, version: usize) -> Vec<u8> {
    // some one chunk, some several
    let len = if version % 7 == 3 { 3 << 20 } else { 40 + version };
    name.bytes().chain((version as u64).to_le_bytes()).cycle().take(len).collect()
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

impl World {
    fn new() -> World {
        let shm = std::path::Path::new("/dev/shm");
        let dir = if shm.is_dir() { tempfile::tempdir_in(shm) } else { tempfile::tempdir() }.unwrap();
        let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let (mut first, key) = Client::init(&dir.path().join("d0"), "d0").unwrap();
        first.clock = Some(1_000_000);
        attach(&mut first, &boxes);
        first.sync().unwrap();
        let master = *Keys::from_recovery(&key).unwrap().master();
        let mut devices = vec![first];
        for i in 1..DEVICES {
            let mut c = Client::create(&dir.path().join(format!("d{i}")), &format!("d{i}"), Keys::from_master(master)).unwrap();
            c.clock = Some(1_000_000);
            attach(&mut c, &boxes);
            c.sync().unwrap();
            devices.push(c);
        }
        World { _dir: dir, devices, boxes, now: 1_000_000, off: None, stale: 0 }
    }

    fn set_off(&mut self, off: Option<usize>) {
        self.off = off;
        for (i, b) in self.boxes.iter().enumerate() {
            b.offline.store(off == Some(i), Ordering::SeqCst);
        }
    }

    fn tick(&mut self, secs: u64) {
        self.now += secs;
        for d in &mut self.devices {
            d.clock = Some(self.now);
        }
    }

    // the shapes of the stripes device `d` knows
    fn shapes(&self, d: usize) -> BTreeMap<[u8; 32], (u32, u32)> {
        self.devices[d].cat.bundles.values().filter_map(|b| b.stripe.as_ref().map(|s| (b.id, (s.k, s.m)))).collect()
    }

    // every file every device lists reads back as something saved under that
    // name; a device's own saves are listed by it
    fn check(&mut self, saved: &BTreeMap<String, Vec<usize>>) -> Option<String> {
        for (d, c) in self.devices.iter_mut().enumerate() {
            // from the boxes, not from what it kept
            c.reclaim_cache();
            // a shape another device replaced is learned at a sync
            if c.list().iter().any(|f| c.get(&f.name).is_err()) {
                self.stale += 1;
                let _ = c.sync();
                c.reclaim_cache();
            }
            for f in c.list() {
                let base = f.name.split(" (conflict from ").next().unwrap_or(&f.name);
                let base = base.split('.').next().unwrap_or(base);
                let name = format!("{base}.dat");
                match c.get(&f.name) {
                    Ok(bytes) => {
                        if !saved.get(&name).is_some_and(|v| v.iter().any(|v| data(&name, *v) == bytes)) {
                            return Some(format!("device {d}: {} reads as something never saved", f.name));
                        }
                    }
                    Err(e) => return Some(format!("device {d}: {} listed and not opened: {e}", f.name)),
                }
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Save { d: usize, name: u64 },
    /// the box put back if one is off, else this one off
    Box(usize),
    Sync { d: usize },
    CleanUp { d: usize },
    Pass(u64),
    Thin { d: usize },
}

fn script(start: u64) -> Vec<Step> {
    let mut seed = start.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..40)
        .map(|_| {
            let d = next(&mut seed, DEVICES as u64) as usize;
            match next(&mut seed, 12) {
                0..=2 => Step::Save { d, name: next(&mut seed, 3) },
                3 | 4 => Step::Box(next(&mut seed, 3) as usize),
                5..=8 => Step::Sync { d },
                9 => Step::CleanUp { d },
                10 => Step::Pass([60, 3600, 2 * 86_400, 40 * 86_400][next(&mut seed, 4) as usize]),
                _ => Step::Thin { d },
            }
        })
        .collect()
}

// why and what happened, if the script breaks; and how many stripes were cut anew
fn play(script: &[Step]) -> (Option<(String, Vec<String>)>, usize, usize) {
    let mut w = World::new();
    let mut saved: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut steps = Vec::new();
    let mut cut = 0;
    let mut shapes: Vec<BTreeMap<[u8; 32], (u32, u32)>> = vec![Default::default(); DEVICES];
    for (at, step) in script.iter().enumerate() {
        let (what, d) = match *step {
            Step::Save { d, name } => {
                let version = at + 1;
                let name = format!("f{name}.dat");
                match w.devices[d].put(&name, &data(&name, version)) {
                    Ok(_) => {
                        saved.entry(name.clone()).or_default().push(version);
                        (format!("device {d} saves {name} ({version})"), d)
                    }
                    Err(e) => (format!("device {d} could not save {name}: {e}"), d),
                }
            }
            Step::Box(b) => {
                let off = w.off.is_none().then_some(b);
                w.set_off(off);
                (format!("box off: {off:?}"), 0)
            }
            Step::Sync { d } => match w.devices[d].sync() {
                Ok(r) => (format!("device {d} syncs{}", r.flush.map_or(String::new(), |e| format!(" (upload: {e})"))), d),
                Err(e) => (format!("device {d} could not sync: {e}"), d),
            },
            Step::CleanUp { d } => match w.devices[d].gc() {
                Ok(_) => (format!("device {d} cleans up"), d),
                Err(e) => (format!("device {d} could not clean up: {e}"), d),
            },
            Step::Pass(by) => {
                w.tick(by);
                (format!("{by} s pass"), 0)
            }
            Step::Thin { d } => match w.devices[d].thin_history() {
                Ok(n) => (format!("device {d} thins {n} versions"), d),
                Err(e) => (format!("device {d} could not thin: {e}"), d),
            },
        };
        steps.push(what);
        let now = w.shapes(d);
        cut += now.iter().filter(|(id, s)| shapes[d].get(*id).is_some_and(|was| was != *s)).count();
        shapes[d] = now;
        if let Some(why) = w.check(&saved) {
            return (Some((why, steps)), cut, w.stale);
        }
    }
    (None, cut, w.stale)
}

// the shortest script found that still breaks the same way, steps left out
// one at a time
fn shrink(mut script: Vec<Step>) -> (String, Vec<String>) {
    let kind = |why: &str| why.split_once(": ").map_or(why, |w| w.1).split(':').next().unwrap_or("").split_once(' ').map_or(String::new(), |w| w.1.to_string());
    let (mut why, mut steps) = play(&script).0.expect("a broken script");
    let mut at = 0;
    while at < script.len() {
        let mut less = script.clone();
        less.remove(at);
        match play(&less).0 {
            Some((w, s)) if kind(&w) == kind(&why) => (script, why, steps) = (less, w, s),
            _ => at += 1,
        }
    }
    (why, steps)
}

#[test]
fn a_file_saved_with_a_box_off_and_cut_anew_elsewhere_opens_everywhere() {
    let one: Option<u64> = std::env::var("SIM_SEED").ok().map(|v| v.parse().unwrap());
    let n: u64 = std::env::var("SIM_SEEDS").ok().map_or(60, |v| v.parse().unwrap());
    let seeds: Vec<u64> = one.map_or((0..n).collect(), |s| vec![s]);
    let (mut failed, mut cut, mut stale, mut first) = (Vec::new(), 0, 0, None);
    for s in &seeds {
        let (broke, c, until_synced) = play(&script(*s));
        cut += c;
        stale += until_synced;
        if until_synced > 0 && first.is_none() {
            first = Some(*s);
        }
        if let Some((why, steps)) = broke {
            failed.push((steps.len(), *s, why));
        }
    }
    println!("{} schedules, {cut} stripes cut anew, {} failed; {stale} times a device opened a file only after syncing (first seed {first:?})", seeds.len(), failed.len());
    failed.sort_by_key(|f| (f.0, f.1));
    let mut kinds: BTreeMap<String, u64> = BTreeMap::new();
    for (_, seed, why) in &failed {
        let why = why.split_once(": ").map_or(why.as_str(), |w| w.1);
        let kind: String = why.split_once(' ').map_or(why, |w| w.1).split(':').next().unwrap_or("").into();
        kinds.entry(kind).or_insert(*seed);
    }
    for (kind, seed) in &kinds {
        let (why, steps) = shrink(script(*seed));
        println!("{kind} (seed {seed}), cut down: {why}\n  {}", steps.join("\n  "));
    }
    assert!(failed.is_empty(), "{} of {} schedules; seeds {:?}", failed.len(), seeds.len(), failed.iter().take(8).map(|f| f.1).collect::<Vec<_>>());
    // Not fixed (files-drive; recut-reads fixes it): a device opens a file
    // another one cut anew only once it has synced
    assert!(one.is_some() || stale > 0, "no longer as found. Fixed? Make this assert_eq!(stale, 0)");
    // the world it is about was reached
    assert!(one.is_some() || cut > 0, "no stripe was ever cut anew");
}
