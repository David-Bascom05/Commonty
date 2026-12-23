# The simulated world (`core/sim`)

What a deterministic simulator needs that is not about what is being simulated:
randomness, time, scheduling, the network, devices and boxes and their disks,
faults, shrinking, run reports and the speed harness. The crate is
`commonty-sim`, with no dependencies. The file-storage simulator
(`storage-sim.md`) and the records simulator (`core/records`) are two users;
each keeps its own rules, reference model and invariants.

One seed is one exact run on every machine. A user of this crate must not read
a clock, take randomness or start a thread inside a run, nor let the order of a
`HashMap` decide anything.

## The interface

A simulator is a `Model`. Everything else (running, shrinking, telling, seeds
on every core, speed) comes from the crate.

```rust
pub trait Model: Sync {
    /// One thing that happens. It names what it acts on by numbers taken
    /// modulo what is there, so a script with steps cut out still runs
    type Step: Clone + Debug + Send;
    /// The kinds of failure
    type Kind: Copy + Eq + Debug + Send;
    /// The script of a seed
    fn script(&self, seed: u64) -> Vec<Self::Step>;
    /// The script run and checked. Calls `run.step(i)` before step i
    fn run(&self, seed: u64, steps: &[Self::Step], run: &mut Run) -> Result<(), Fail<Self::Kind>>;
}

pub type Coverage = BTreeMap<&'static str, u64>;
pub struct Fail<K> { pub kind: K, pub detail: String }

impl Run {
    pub fn step(&mut self, i: usize);
    /// A line of the story; the closure runs only when the story is wanted
    pub fn say(&mut self, line: impl FnOnce() -> String);
    /// Coverage: how often something really happened
    pub fn count(&mut self, what: &'static str);
    pub fn add(&mut self, what: &'static str, n: u64);
    /// A person's or program's operation, the unit of traffic
    pub fn op(&mut self);
    /// Simulated milliseconds the run spanned
    pub fn spanned(&mut self, ms: u64);
    pub fn at(&self) -> usize;
    pub fn telling(&self) -> bool;
}

pub struct Outcome<K> {
    pub failure: Option<(usize, Fail<K>)>,
    pub story: Vec<String>,
    pub coverage: Coverage,
    pub ops: u64,
    pub millis: u64,
}
impl<K: Copy> Outcome<K> { pub fn kind(&self) -> Option<K>; pub fn counted(&self, what: &str) -> u64; }

pub fn run_seed<M: Model>(m: &M, seed: u64, tell: bool) -> Outcome<M::Kind>;
pub fn run_script<M: Model>(m: &M, seed: u64, steps: &[M::Step], tell: bool) -> Outcome<M::Kind>;
/// Steps taken out while `fails` still holds, for a script of any shape
pub fn shrink_steps<S: Clone>(steps: Vec<S>, fails: impl Fn(&[S]) -> bool) -> Vec<S>;
/// The shortest script found that still fails the same way, or None if the seed passes
pub type Shrunk<M> = (Vec<<M as Model>::Step>, Outcome<<M as Model>::Kind>);
pub fn shrink<M: Model>(m: &M, seed: u64) -> Option<Shrunk<M>>;
pub fn story<S, K>(seed: u64, steps: &[S], outcome: &Outcome<K>) -> String;
/// One thread a core
pub fn run_many<M: Model>(m: &M, seeds: Range<u64>, each: impl Fn(u64, Outcome<M::Kind>) + Sync);
/// Seeds run on every core and timed
pub fn measure<M: Model>(m: &M, seeds: Range<u64>) -> Speed;
pub struct Speed { pub runs: u64, pub ops: u64, pub secs: f64, pub cores: usize, pub coverage: Coverage }
impl Speed { pub fn ops_a_second(&self) -> f64; pub fn years_a_second(&self, ops_a_year: u64) -> f64; }
/// Fixed seeds 0..n and n fresh ones (printed); SIM_SEED=<s> gives that one alone
pub fn gate_seeds(n: u64) -> [Range<u64>; 2];
```

The world's parts, used by a model as it likes:

```rust
pub struct Rng(pub u64);              // splitmix64
impl Rng {
    pub fn next_u64(&mut self) -> u64;
    pub fn below(&mut self, n: u64) -> u64;
    pub fn chance(&mut self, per_thousand: u64) -> bool;
    /// A mix of the allowed fault bits, each on half the time (swarm)
    pub fn swarm(&mut self, allowed: u32) -> u32;
}

/// Simulated milliseconds since the run began
pub type Time = u64;

/// Events in time order, ties in the order pushed. Time jumps, never ticks
pub struct Schedule<E>;
impl<E> Schedule<E> {
    pub fn now(&self) -> Time;
    pub fn at(&mut self, when: Time, e: E);
    pub fn after(&mut self, delay: Time, e: E);
    pub fn next_event(&mut self) -> Option<E>;    // moves now() to the event
    pub fn next_until(&mut self, t: Time) -> Option<E>;
    pub fn advance(&mut self, to: Time);
    pub fn len(&self) -> usize;
}

/// A device's or box's wall clock, wrong by an offset and a drift
pub struct Clock { pub offset_ms: i64, pub drift_ppm: i32 }
impl Clock { pub fn wall(&self, now: Time) -> u64; }

/// Who hears whom. The model schedules what `send` returns
pub struct Net { pub drop: u64, pub repeat: u64, pub delay: (Time, Time) }  // per thousand; range
impl Net {
    pub fn new(delay: (Time, Time)) -> Net;
    pub fn cut(&mut self, a: u32, b: u32);
    pub fn heal(&mut self, a: u32, b: u32);
    pub fn heal_all(&mut self);
    /// When the message arrives: never, once or twice. Unequal delays reorder
    pub fn send(&self, rng: &mut Rng, now: Time, from: u32, to: u32) -> [Option<Time>; 2];
}

/// A disk of named files, as a crash leaves it
pub struct Disk;
impl Disk {
    pub fn new(capacity: u64) -> Disk;
    pub fn read(&self, name: &str) -> Option<&[u8]>;
    pub fn names(&self) -> impl Iterator<Item = &str>;
    pub fn append(&mut self, name: &str, bytes: &[u8]) -> Result<(), Full>;  // creates
    pub fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), Full>;   // replaces the contents
    pub fn rename(&mut self, from: &str, to: &str) -> bool;                  // over `to`, atomically
    pub fn remove(&mut self, name: &str) -> bool;
    pub fn sync(&mut self, name: &str);   // the file's bytes are durable
    pub fn sync_names(&mut self);         // creations, renames, removals are durable
    pub fn used(&self) -> u64;
    /// Power lost: see below
    pub fn crash(&mut self, rng: &mut Rng);
    /// One bit of one durable byte flips; the file, or None on an empty disk
    pub fn rot(&mut self, rng: &mut Rng) -> Option<String>;
    pub fn wipe(&mut self);
}

/// A box or a peer's replica of `S`: up, not listening, or wiped
pub struct Replica<S> { pub state: S, pub deaf_until: Time }
impl<S: Default> Replica<S> {
    pub fn listening(&self, now: Time) -> bool;
    pub fn wipe(&mut self);
}
```

### What a crash leaves

- Of the names' changes since the last `sync_names`, a prefix (in order)
  survives.
- A file keeps its synced bytes. Bytes appended since are cut at a random point
  (a torn write); sometimes the cut tail is left as zeroes.
- A file written over (`write`) and not synced holds the old contents, the new
  ones cut short, or the new ones.

A store that syncs a file and then its names before it calls a change durable
keeps it; one that does not will lose it in some seed.

## Not here yet

Slow disks (latency on a disk call), a disk that reports an error without
losing anything, and boxes that answer with something false are not in the
first version. Ask for what `core/records` needs.
