//! The long run: new seeds for SIM_MINUTES, all cores. Counts every kind of
//! failure; fails, with the smallest story and its seed, on one that must
//! not happen: any.
use commonty_sim::{run_many, shrink, story};
use commonty_storage_sim::{Config, Faults, Storage, OPS_PER_YEAR};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[test]
#[ignore = "nightly"]
fn nightly() {
    let env = |k: &str, or: u64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(or);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs());
    let mut next = env("SIM_FROM", now << 24);
    let (from, began) = (next, std::time::Instant::now());
    let end = began + std::time::Duration::from_secs(60 * env("SIM_MINUTES", 30));
    let all = Config::default();
    let own = Config { space: false, ..all };
    let calm = Config { devices: 1, faults: Faults::NONE, ..all };
    let cases: [(&str, Config); 4] = [("every fault", all), ("own files, every fault", own), ("one device, no faults", calm), ("own files, one device, no faults", Config { space: false, ..calm })];
    let mut ops = 0;
    let mut seen = BTreeMap::new();
    while std::time::Instant::now() < end {
        for (name, cfg) in cases {
            let model = Storage { cfg, ..Default::default() };
            let tally = Mutex::new((0u64, BTreeMap::new(), None::<u64>));
            run_many(&model, next..next + 5000, |seed, o| {
                let mut t = tally.lock().unwrap_or_else(|e| e.into_inner());
                t.0 += o.ops;
                if let Some(kind) = o.kind() {
                    *t.1.entry(format!("{name}: {kind:?}")).or_insert(0u64) += 1;
                    if t.2.is_none_or(|s| seed < s) {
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
        next += 5000;
    }
    let years = ops as f64 / OPS_PER_YEAR as f64;
    let secs = began.elapsed().as_secs_f64();
    println!("{} scripts from seed {from}, {years:.0} years of traffic, {:.1} years a second; failures seen: {seen:#?}", (next - from) * 4, years / secs);
}
