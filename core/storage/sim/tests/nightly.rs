//! The long run: new seeds for SIM_MINUTES, all cores. Counts every kind of
//! failure; fails, with the smallest story and its seed, on one that must
//! not happen (the gate's list, docs/design/storage-sim.md).
use commonty_sim::{run_many, run_seed, shrink, story};
use commonty_storage_sim::boxes::Boxes;
use commonty_storage_sim::durable::Durable;
use commonty_storage_sim::silent::{self, Silent};
use commonty_storage_sim::{Config, Faults, Kind, Storage, OPS_PER_YEAR};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[test]
#[ignore = "nightly"]
fn nightly() {
    let env = |k: &str, or: u64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(or);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs());
    let mut next = env("SIM_FROM", now << 24);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60 * env("SIM_MINUTES", 30));
    let all = Config::default();
    let appends = Config { devices: 1, space: false, renames: false, ..all };
    let calm = Config { faults: Faults::NONE, ..appends };
    type Never = fn(Kind) -> bool;
    let bulk = Config { bulk: 800, steps: 80, ..calm };
    let shared = Config { share: true, renames: false, ..calm };
    let cases: [(&str, Config, Never); 5] = [
        ("rungs lost and regained", Config { space: true, ..shared }, |_| true),
        ("folders of hundreds of files", bulk, |k| !matches!(k, Kind::Differs | Kind::Unseen | Kind::Trash)),
        ("every fault", all, |k| matches!(k, Kind::Disagree | Kind::Retention)),
        ("one device, no renames", appends, |k| k == Kind::Lost),
        ("one device, no renames, no faults", calm, |_| true),
    ];
    let mut ops = 0;
    let mut seen = BTreeMap::new();
    while std::time::Instant::now() < end {
        for (name, cfg, never) in cases {
            let model = Storage { cfg, ..Default::default() };
            let tally = Mutex::new((0u64, BTreeMap::new(), None::<u64>));
            run_many(&model, next..next + 5000, |seed, o| {
                let mut t = tally.lock().unwrap_or_else(|e| e.into_inner());
                t.0 += o.ops;
                if let Some(kind) = o.kind() {
                    *t.1.entry(format!("{name}: {kind:?}")).or_insert(0u64) += 1;
                    if never(kind) && t.2.is_none_or(|s| seed < s) {
                        t.2 = Some(seed);
                    }
                }
            });
            let (n, kinds, bad) = tally.into_inner().unwrap_or_else(|e| e.into_inner());
            ops += n;
            for (k, v) in kinds {
                *seen.entry(k).or_insert(0) += v;
            }
            if let Some(seed) = bad {
                let (steps, o) = shrink(&model, seed).expect("it failed once");
                panic!("{name}: SIM_SEED={seed}\n{}", story(seed, &steps, &o));
            }
        }
        // the client's own state on a failing disk: stops and full disks
        let disk = Durable::default();
        let tally = Mutex::new((0u64, None::<u64>));
        run_many(&disk, next..next + 2000, |seed, o| {
            let mut t = tally.lock().unwrap_or_else(|e| e.into_inner());
            t.0 += o.ops;
            if o.kind().is_some() && t.1.is_none_or(|s| seed < s) {
                t.1 = Some(seed);
            }
        });
        let (n, bad) = tally.into_inner().unwrap_or_else(|e| e.into_inner());
        ops += n;
        if let Some(seed) = bad {
            let (steps, o) = shrink(&disk, seed).expect("it failed once");
            panic!("the client on a failing disk: SIM_SEED={seed}\n{}", story(seed, &steps, &o));
        }
        // and against boxes that rot, lose pieces and are wiped
        let boxes = Boxes::default();
        let tally = Mutex::new((0u64, None::<u64>));
        run_many(&boxes, next..next + 300, |seed, o| {
            let mut t = tally.lock().unwrap_or_else(|e| e.into_inner());
            t.0 += o.ops;
            if o.kind().is_some() && t.1.is_none_or(|s| seed < s) {
                t.1 = Some(seed);
            }
        });
        let (n, bad) = tally.into_inner().unwrap_or_else(|e| e.into_inner());
        ops += n;
        if let Some(seed) = bad {
            let (steps, o) = shrink(&boxes, seed).expect("it failed once");
            panic!("the client and harmed boxes: SIM_SEED={seed}\n{}", story(seed, &steps, &o));
        }
        // and the real client: one device and several as the mirror does, and
        // with boxes wiped and rotted as without
        let end = |m: &Storage, seed| {
            let o = run_seed(m, seed, true);
            (o.kind(), o.story.iter().find(|l| l.starts_with("at the end: ")).map(|l| l.split(", ").count()))
        };
        let one = Storage { cfg: Config { devices: 1, ..all }, keep_all: true, together: true, ..Default::default() };
        let many = Storage { cfg: Config { steps: 60, faults: Faults { boxes: false, ..Faults::ALL }, ..all }, ..one };
        let harmed = Storage { cfg: all, real: true, together: true, on_time: true, ..Default::default() };
        let pairs = [
            ("one real client and its mirror", one, Storage { real: true, ..one }),
            ("real clients and their mirrors", many, Storage { real: true, ..many }),
            ("boxes harmed and not", harmed, Storage { sham: true, ..harmed }),
            // the newcomer's read alone: what lands late may rightly differ
            ("late writes", Storage { on_time: false, ..harmed }, Storage { on_time: false, ..harmed }),
        ];
        for (name, a, b) in pairs {
            let parted = Mutex::new(None::<u64>);
            run_many(&a, next..next + 1000, |seed, o| {
                let unread = o.failure.as_ref().is_some_and(|f| f.1.detail.contains("a new device reads"));
                if unread || end(&a, seed) != end(&b, seed) {
                    let mut first = parted.lock().unwrap_or_else(|e| e.into_inner());
                    *first = Some(first.map_or(seed, |s| s.min(seed)));
                }
            });
            if let Some(seed) = parted.into_inner().unwrap_or_else(|e| e.into_inner()) {
                let (x, y) = (run_seed(&a, seed, true), run_seed(&b, seed, true));
                panic!("{name}: SIM_SEED={seed}\n{}\n{}", story(seed, &[] as &[commonty_storage_sim::Step], &x), story(seed, &[] as &[commonty_storage_sim::Step], &y));
            }
        }
        // and stores that give no answer. The two copies made at once for a
        // silent box are known (tests/silent.rs)
        let quiet = Silent::default();
        let tally = Mutex::new((0u64, None::<u64>));
        run_many(&quiet, next..next + 500, |seed, o| {
            let mut t = tally.lock().unwrap_or_else(|e| e.into_inner());
            t.0 += o.ops;
            if o.kind().is_some_and(|k| !matches!(k, silent::Kind::Copied | silent::Kind::CopiedFromSilent)) && t.1.is_none_or(|s| seed < s) {
                t.1 = Some(seed);
            }
        });
        let (n, bad) = tally.into_inner().unwrap_or_else(|e| e.into_inner());
        ops += n;
        if let Some(seed) = bad {
            // not shrunk: which box holds a piece differs from run to run
            panic!("stores that give no answer: SIM_SEED={seed}\n{}", story(seed, &[] as &[silent::Step], &run_seed(&quiet, seed, true)));
        }
        next += 5000;
    }
    println!("{:.0} years of traffic; failures seen: {seen:#?}", ops as f64 / OPS_PER_YEAR as f64);
}
