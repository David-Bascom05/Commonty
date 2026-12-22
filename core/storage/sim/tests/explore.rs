//! By hand: many seeds, each failure shrunk, one story kept for each shape.
//! SEEDS=20000 ONLYLOSS=1 cargo test --release -p commonty-storage-sim \
//!   --test explore -- --ignored --nocapture
use commonty_storage_sim::{run_seed, script, shrink, Config, Faults};

#[test]
#[ignore = "by hand"]
fn explore() {
    let env = |k: &str| std::env::var(k).ok();
    let mut cfg = Config::default();
    if env("NOFAULT").is_some() {
        cfg.faults = Faults::NONE;
        cfg.devices = 1;
    }
    cfg.space &= env("NOSPACE").is_none();
    cfg.only_loss = env("ONLYLOSS").is_some();
    let number = |k: &str, or| env(k).and_then(|s| s.parse().ok()).unwrap_or(or);
    if let Some(seed) = env("SIM_SEED").and_then(|s| s.parse().ok()) {
        let (s, o) = shrink::shrink(&script::generate(seed, &cfg), &cfg).expect("that seed passes");
        println!("{}", shrink::story(&s, &o));
        return;
    }
    let mut shapes = std::collections::BTreeMap::new();
    for seed in 0..number("SEEDS", 2000) {
        let Some(f) = run_seed(seed, &cfg).failure else { continue };
        let (s, o) = shrink::shrink(&script::generate(seed, &cfg), &cfg).expect("it failed once");
        let words = ["saves", "renames", "folder", "deletes", "commits:", "stops", "loses", "lose", "syncs", "opens"];
        let key: Vec<&str> = o.story.iter().flat_map(|l| l.split(" (content").next().unwrap_or(l).split_whitespace().filter(|w| words.contains(w))).collect();
        let e = shapes.entry(format!("{:?}{key:?}", f.kind)).or_insert((0u32, shrink::story(&s, &o)));
        e.0 += 1;
    }
    let mut v: Vec<_> = shapes.values().collect();
    v.sort_by_key(|(n, s)| (s.lines().count(), u32::MAX - n));
    println!("{} shapes", v.len());
    for (n, s) in v.iter().take(number("SHOW", 12) as usize) {
        println!("x{n} {s}");
    }
}
