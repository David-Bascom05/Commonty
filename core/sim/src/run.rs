//! Models run, shrunk, told and timed.
use crate::{Rng, Time};
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

/// How often each thing happened, by name
pub type Coverage = BTreeMap<&'static str, u64>;

/// A simulator: a script from a seed, and the script run and checked
pub trait Model: Sync {
    /// One thing that happens. It names what it acts on by numbers taken
    /// modulo what is there, so a script with steps cut out still runs
    type Step: Clone + Debug + Send;
    type Kind: Copy + Eq + Debug + Send;
    fn script(&self, seed: u64) -> Vec<Self::Step>;
    /// Calls `run.step(i)` before step i
    fn run(&self, seed: u64, steps: &[Self::Step], run: &mut Run) -> Result<(), Fail<Self::Kind>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fail<K> {
    pub kind: K,
    pub detail: String,
}

/// What a run reports as it goes
#[derive(Debug, Default)]
pub struct Run {
    tell: bool,
    at: usize,
    story: Vec<String>,
    coverage: Coverage,
    ops: u64,
    millis: Time,
}

impl Run {
    pub fn step(&mut self, i: usize) {
        self.at = i;
    }
    pub fn at(&self) -> usize {
        self.at
    }
    pub fn telling(&self) -> bool {
        self.tell
    }
    /// A line of the story; made only when the story is wanted
    pub fn say(&mut self, line: impl FnOnce() -> String) {
        if self.tell {
            self.story.push(line());
        }
    }
    /// Coverage: how often something really happened
    pub fn count(&mut self, what: &'static str) {
        self.add(what, 1);
    }
    pub fn add(&mut self, what: &'static str, n: u64) {
        if n > 0 {
            *self.coverage.entry(what).or_default() += n;
        }
    }
    /// A person's or program's operation, the unit of traffic
    pub fn op(&mut self) {
        self.ops += 1;
    }
    /// Simulated milliseconds the run spanned
    pub fn spanned(&mut self, ms: Time) {
        self.millis = ms;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome<K> {
    /// the step it failed at (the script's length: at the end), and how
    pub failure: Option<(usize, Fail<K>)>,
    pub story: Vec<String>,
    pub coverage: Coverage,
    pub ops: u64,
    pub millis: Time,
}

impl<K: Copy> Outcome<K> {
    pub fn kind(&self) -> Option<K> {
        self.failure.as_ref().map(|f| f.1.kind)
    }
    pub fn counted(&self, what: &str) -> u64 {
        self.coverage.get(what).copied().unwrap_or(0)
    }
}

pub fn run_script<M: Model>(m: &M, seed: u64, steps: &[M::Step], tell: bool) -> Outcome<M::Kind> {
    let mut run = Run { tell, ..Run::default() };
    let failure = m.run(seed, steps, &mut run).err().map(|f| (run.at, f));
    if let Some((_, f)) = &failure {
        let line = format!("FAILS ({:?}): {}", f.kind, f.detail);
        run.say(|| line);
    }
    Outcome { failure, story: run.story, coverage: run.coverage, ops: run.ops, millis: run.millis }
}

pub fn run_seed<M: Model>(m: &M, seed: u64, tell: bool) -> Outcome<M::Kind> {
    run_script(m, seed, &m.script(seed), tell)
}

/// Steps taken out, in ever smaller runs, while `fails` still holds
pub fn shrink_steps<S: Clone>(mut steps: Vec<S>, fails: impl Fn(&[S]) -> bool) -> Vec<S> {
    let mut size = steps.len() / 2;
    while size > 0 {
        let (mut at, mut cut) = (0, false);
        while at < steps.len() {
            let mut fewer = steps.clone();
            fewer.drain(at..(at + size).min(fewer.len()));
            if fails(&fewer) {
                steps = fewer;
                cut = true;
            } else {
                at += size;
            }
        }
        if !cut {
            size /= 2;
        }
    }
    steps
}

/// A shrunk script and its run, told
pub type Shrunk<M> = (Vec<<M as Model>::Step>, Outcome<<M as Model>::Kind>);

/// The shortest script found that still fails the same way, told; None if the
/// seed passes
pub fn shrink<M: Model>(m: &M, seed: u64) -> Option<Shrunk<M>> {
    let steps = m.script(seed);
    let kind = run_script(m, seed, &steps, false).kind()?;
    let steps = shrink_steps(steps, |s| run_script(m, seed, s, false).kind() == Some(kind));
    let outcome = run_script(m, seed, &steps, true);
    Some((steps, outcome))
}

/// The story with its seed, as a report or a test keeps it
pub fn story<S, K>(seed: u64, steps: &[S], outcome: &Outcome<K>) -> String {
    let mut out = format!("seed {seed} ({} steps):\n", steps.len());
    for line in &outcome.story {
        out.push_str("  ");
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// Every seed run, one thread a core
pub fn run_many<M: Model>(m: &M, seeds: Range<u64>, each: impl Fn(u64, Outcome<M::Kind>) + Sync) {
    let next = AtomicU64::new(seeds.start);
    std::thread::scope(|s| {
        for _ in 0..cores() {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Relaxed);
                if seed >= seeds.end {
                    break;
                }
                each(seed, run_seed(m, seed, false));
            });
        }
    });
}

#[derive(Clone, Debug)]
pub struct Speed {
    pub runs: u64,
    pub ops: u64,
    pub secs: f64,
    pub cores: usize,
    pub coverage: Coverage,
}

impl Speed {
    pub fn ops_a_second(&self) -> f64 {
        self.ops as f64 / self.secs
    }
    /// Years of traffic each second, a year being `ops_a_year` operations:
    /// only what happened counts, never idle time
    pub fn years_a_second(&self, ops_a_year: u64) -> f64 {
        self.ops_a_second() / ops_a_year as f64
    }
}

/// Seeds run on every core and timed
pub fn measure<M: Model>(m: &M, seeds: Range<u64>) -> Speed {
    let total = Mutex::new((0, 0, Coverage::new()));
    let start = std::time::Instant::now();
    run_many(m, seeds, |_, o| {
        let mut t = total.lock().unwrap_or_else(|e| e.into_inner());
        t.0 += 1;
        t.1 += o.ops;
        for (k, v) in o.coverage {
            *t.2.entry(k).or_insert(0) += v;
        }
    });
    let secs = start.elapsed().as_secs_f64();
    let (runs, ops, coverage) = total.into_inner().unwrap_or_else(|e| e.into_inner());
    Speed { runs, ops, secs, cores: cores(), coverage }
}

/// Fixed seeds 0..n and n fresh ones from the clock, printed; SIM_SEED=<s>
/// gives that one alone
pub fn gate_seeds(n: u64) -> [Range<u64>; 2] {
    if let Some(s) = std::env::var("SIM_SEED").ok().and_then(|s| s.parse::<u64>().ok()) {
        return [s..s + 1, 0..0];
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs());
    let fresh = Rng(now).next_u64() >> 8;
    println!("fresh seeds {fresh}..{}", fresh + n);
    [0..n, fresh..fresh + n]
}
