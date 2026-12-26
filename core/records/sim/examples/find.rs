//! Runs histories from many seeds and prints each kind of failure once, with
//! the shortest script found for it:
//! `cargo run --release -p commonty-records-sim --example find -- from count [errors] [hostile] [known] [restores] [calm] [still] [quick]`
use commonty_records_sim::{generate, run, shrink::shrink_while, Config};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// What a failure says, without its numbers and names
fn kind(failure: &str) -> String {
    let words: String = failure.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect();
    words.split(" at Some").next().unwrap_or_default().replace("##", "#").chars().take(90).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |what: &str| args.iter().any(|a| a == what);
    let number = |i: usize, or: u64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (from, count) = (number(0, 0), number(1, 1000));
    let config = |seed: u64| Config { steps: 30 + (seed % 7) as usize * 60, records: 1 + seed % 6, devices: 2 + seed % 5, faults: !has("calm"), removals: !has("still"), errors: has("errors"), hostile: has("hostile"), known: has("known"), restores: has("restores") };
    let next = AtomicU64::new(from);
    let found: Mutex<BTreeMap<String, (u64, u64)>> = Mutex::default();
    let started = std::time::Instant::now();
    let each = |work: &(dyn Fn() + Sync)| {
        std::thread::scope(|s| {
            for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
                s.spawn(work);
            }
        })
    };
    each(&|| loop {
        let seed = next.fetch_add(1, Ordering::Relaxed);
        if seed >= from + count {
            break;
        }
        let cfg = config(seed);
        if let Some(failure) = run(&generate(seed, &cfg), &cfg).failure {
            let mut found = found.lock().unwrap();
            let e = found.entry(kind(&failure)).or_insert((seed, 0));
            // the shortest script is the quickest to cut down
            if config(seed).steps < config(e.0).steps {
                e.0 = seed;
            }
            e.1 += 1;
        }
    });
    let found = found.into_inner().unwrap();
    println!("{count} histories in {:.1?}, {} kinds of failure", started.elapsed(), found.len());
    if has("quick") {
        found.iter().for_each(|(what, (seed, times))| println!("{times} times, seed {seed}: {what}"));
        return;
    }
    let left = Mutex::new(found.into_iter().collect::<Vec<_>>());
    each(&|| loop {
        let Some((what, (seed, times))) = left.lock().unwrap().pop() else { break };
        let cfg = config(seed);
        let short = shrink_while(&generate(seed, &cfg), |s| run(s, &cfg).failure.is_some_and(|f| kind(&f) == what));
        println!("\n{times} times, seed {seed}: {}\n{:?}", run(&short, &cfg).failure.unwrap_or_default().chars().take(700).collect::<String>(), short.steps);
    });
}
