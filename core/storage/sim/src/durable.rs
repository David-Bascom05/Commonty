//! The real storage client's own state on a disk that fails: saves,
//! deletions, restores and uploads by one device, with the disk full partway
//! through a write, the program stopped at any write step (leaving a torn
//! log tail) and restarts, held to a map of what was saved.
//!
//! The faults go in by the client's own hook on its write steps
//! (`boxes::Faults`), over real files, in memory where the system has it.
use commonty_sim::{Fail, Model, Rng, Run};
use commonty_storage::boxes::Faults;
use commonty_storage::Client;
use commonty_storage_core::index::VersionId;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `fail`: the write step it stops at, none when past them all
    Put { name: u8, size: u32, fail: Option<(Fault, u8)> },
    Delete { name: u8, fail: Option<(Fault, u8)> },
    Restore { name: u8, which: u8, fail: Option<(Fault, u8)> },
    Flush,
    Restart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// the disk full: the call fails and the program goes on
    Full,
    /// the program stops there, what was not yet synced cut anywhere, and
    /// starts again
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// the client no longer opens
    Open,
    /// a file reported saved is not there, or holds something older
    Lost,
    /// a file reported deleted is back
    Back,
    /// a listed file does not read
    Unreadable,
    /// a content reported saved is in no version of its name
    History,
    /// the client panics
    Panic,
}

#[derive(Clone, Copy, Debug)]
pub struct Durable {
    pub steps: u32,
    pub full: bool,
    pub stop: bool,
}

impl Default for Durable {
    fn default() -> Durable {
        Durable { steps: 40, full: true, stop: true }
    }
}

const NAMES: [&str; 4] = ["a.txt", "b.bin", "D/c.txt", "D/d"];

fn bytes(id: u64, len: u32) -> Vec<u8> {
    let mut r = Rng(id);
    let mut out = id.to_le_bytes().to_vec();
    while out.len() < len as usize {
        out.extend(r.next_u64().to_le_bytes());
    }
    out.truncate((len as usize).max(8));
    out
}

fn id_of(b: &[u8]) -> u64 {
    b.get(..8).and_then(|x| x.try_into().ok()).map_or(0, u64::from_le_bytes)
}

fn temp() -> std::io::Result<tempfile::TempDir> {
    // memory where there is some: nothing here is about a real disk
    let shm = Path::new("/dev/shm");
    if shm.is_dir() {
        tempfile::tempdir_in(shm)
    } else {
        tempfile::tempdir()
    }
}

struct World {
    dir: PathBuf,
    client: Option<Client>,
    // what each name was last reported to hold (None: deleted or never made)
    held: BTreeMap<u8, u64>,
    // what a failed call may also have left, until a restart shows which
    maybe: BTreeMap<u8, Vec<Option<u64>>>,
    // every content reported saved, by name
    saved: BTreeSet<(u8, u64)>,
    versions: Vec<(u8, VersionId, u64)>,
}

impl World {
    fn c(&mut self) -> &mut Client {
        self.client.as_mut().expect("open")
    }

    fn open(&mut self) -> Result<(), Fail<Kind>> {
        self.client = None;
        match Client::open(&self.dir) {
            Ok(c) => {
                self.client = Some(c);
                Ok(())
            }
            Err(e) => Err(Fail { kind: Kind::Open, detail: e.to_string() }),
        }
    }

    // every name against what was reported; `settled`: just reopened, so
    // what a failed call left is now decided
    fn check(&mut self, settled: bool) -> Result<(), Fail<Kind>> {
        let listed: BTreeSet<String> = self.c().list().into_iter().map(|l| l.name).collect();
        for (n, name) in NAMES.iter().enumerate() {
            let n = n as u8;
            let now = if listed.contains(*name) {
                match self.c().get(name) {
                    Ok(b) => Some(id_of(&b)),
                    Err(e) => return Err(Fail { kind: Kind::Unreadable, detail: format!("{name}: {e}") }),
                }
            } else {
                None
            };
            let want = self.held.get(&n).copied();
            let may = self.maybe.get(&n).is_some_and(|m| m.contains(&now));
            if now != want && !may {
                let kind = if want.is_none() { Kind::Back } else { Kind::Lost };
                return Err(Fail { kind, detail: format!("{name} should hold {want:?}, holds {now:?}") });
            }
            if settled {
                match now {
                    Some(c) => self.held.insert(n, c),
                    None => self.held.remove(&n),
                };
            }
        }
        if settled {
            self.maybe.clear();
        }
        Ok(())
    }

    fn history(&mut self) -> Result<(), Fail<Kind>> {
        for (n, content) in self.saved.clone() {
            let name = NAMES[n as usize];
            let versions = self.c().history(name).map_err(|e| Fail { kind: Kind::History, detail: format!("{name}: {e}") })?;
            let found = versions.iter().filter(|v| !v.deleted).any(|v| {
                let mut b = Vec::new();
                self.client.as_ref().and_then(|c| c.reader_of(&v.path, v.version).ok()?.read_to_end(&mut b).ok()).is_some() && id_of(&b) == content
            });
            if !found {
                return Err(Fail { kind: Kind::History, detail: format!("no version of {name} holds content {content}") });
            }
        }
        Ok(())
    }

    // one call that writes, under `fail`; `after`: what the name holds if it
    // lands. Whether it was reported done
    fn call(&mut self, n: u8, after: Option<u64>, fail: Option<(Fault, u8)>, rng: &mut Rng, run: &mut Run, f: impl FnOnce(&mut Client) -> Result<(), commonty_storage::Error>) -> Result<bool, Fail<Kind>> {
        let log = self.dir.join("log");
        let len = || std::fs::metadata(&log).map_or(0, |m| m.len());
        let before = len();
        let faults = Arc::new(Faults::default());
        if let Some((_, at)) = fail {
            self.c().faults = Some(faults.clone());
            faults.crash_after(at as u64);
        }
        run.op();
        let done = f(self.c()).is_ok();
        let failed = faults.crashed();
        faults.disarm();
        self.c().faults = None;
        if done {
            match after {
                Some(c) => {
                    self.held.insert(n, c);
                    self.saved.insert((n, c));
                }
                None => {
                    self.held.remove(&n);
                }
            }
            self.maybe.remove(&n);
        } else {
            self.maybe.entry(n).or_default().push(after);
        }
        if failed && !done {
            match fail {
                Some((Fault::Stop, _)) => {
                    run.count("stops");
                    self.client = None;
                    // bytes written and not synced: any length of them stays,
                    // sometimes as zeroes
                    let now = len();
                    if now > before {
                        let cut = before + rng.below(now - before + 1);
                        let torn = std::fs::OpenOptions::new().write(true).open(&log).and_then(|file| {
                            file.set_len(cut)?;
                            if rng.chance(300) {
                                file.set_len(now)?;
                            }
                            Ok(())
                        });
                        torn.map_err(|e| Fail { kind: Kind::Open, detail: e.to_string() })?;
                        run.count("torn_tails");
                    }
                    self.open()?;
                    self.check(true)?;
                }
                _ => run.count("full_disks"),
            }
        }
        Ok(done)
    }
}

impl Model for Durable {
    type Step = Step;
    type Kind = Kind;

    fn script(&self, seed: u64) -> Vec<Step> {
        let mut r = Rng(seed);
        (0..self.steps)
            .map(|_| {
                let kind = if r.chance(500) { Fault::Full } else { Fault::Stop };
                let allowed = match kind {
                    Fault::Full => self.full,
                    Fault::Stop => self.stop,
                };
                let at = r.below(12) as u8;
                let fail = (r.chance(150) && allowed).then_some((kind, at));
                let (name, which) = (r.below(NAMES.len() as u64) as u8, r.next_u64() as u8);
                let size = if r.chance(30) { 200_000 } else { 8 + r.below(2000) as u32 };
                match r.below(100) {
                    0..=54 => Step::Put { name, size, fail },
                    55..=69 => Step::Delete { name, fail },
                    70..=79 => Step::Restore { name, which, fail },
                    80..=87 => Step::Flush,
                    _ => Step::Restart,
                }
            })
            .collect()
    }

    fn run(&self, seed: u64, steps: &[Step], run: &mut Run) -> Result<(), Fail<Kind>> {
        catch_unwind(AssertUnwindSafe(|| drive(seed, steps, run))).unwrap_or_else(|why| {
            let why = why.downcast_ref::<String>().map(String::as_str).or(why.downcast_ref::<&str>().copied());
            Err(Fail { kind: Kind::Panic, detail: why.unwrap_or_default().to_string() })
        })
    }
}

fn drive(seed: u64, steps: &[Step], run: &mut Run) -> Result<(), Fail<Kind>> {
    let fail = |e: String| Fail { kind: Kind::Open, detail: e };
    let t = temp().map_err(|e| fail(e.to_string()))?;
    let dir = t.path().join("client");
    let (mut client, _) = Client::init(&dir, "sim").map_err(|e| fail(e.to_string()))?;
    for i in 0..3 {
        client.add_box(&t.path().join(format!("box{i}")), "r", &format!("h{i}"), &format!("b{i}")).map_err(|e| fail(e.to_string()))?;
    }
    let mut w = World { dir, client: Some(client), held: BTreeMap::new(), maybe: BTreeMap::new(), saved: BTreeSet::new(), versions: Vec::new() };
    let mut rng = Rng(seed ^ 0x5eed);
    for (i, step) in steps.iter().enumerate() {
        run.step(i);
        w.c().clock = Some(1_000_000 + i as u64);
        let told = |f: &Option<(Fault, u8)>| match f {
            Some((Fault::Full, at)) => format!(", the disk full at write step {at}"),
            Some((Fault::Stop, at)) => format!(", stopping at write step {at}"),
            None => String::new(),
        };
        match *step {
            Step::Put { name, size, fail } => {
                let content = i as u64 + 1;
                let data = bytes(content, size);
                let path = NAMES[name as usize];
                run.say(|| format!("saves {path} (content {content}){}", told(&fail)));
                let mut made = None;
                w.call(name, Some(content), fail, &mut rng, run, |c| {
                    made = Some(c.put(path, &data)?);
                    Ok(())
                })?;
                w.versions.extend(made.map(|v| (name, v, content)));
            }
            Step::Delete { name, fail } => {
                if !w.held.contains_key(&name) {
                    continue;
                }
                let path = NAMES[name as usize];
                run.say(|| format!("deletes {path}{}", told(&fail)));
                w.call(name, None, fail, &mut rng, run, |c| c.delete(path))?;
            }
            Step::Restore { name, which, fail } => {
                let of: Vec<_> = w.versions.iter().filter(|v| v.0 == name).collect();
                let Some(&&(_, version, content)) = of.get(which as usize % of.len().max(1)) else { continue };
                let path = NAMES[name as usize];
                run.say(|| format!("restores {path} (content {content}){}", told(&fail)));
                w.call(name, Some(content), fail, &mut rng, run, |c| c.restore(path, version).map(|_| ()))?;
            }
            Step::Flush => {
                run.say(|| "uploads".into());
                w.c().flush().map_err(|e| Fail { kind: Kind::Unreadable, detail: format!("flush: {e}") })?;
            }
            Step::Restart => {
                run.say(|| "restarts".into());
                run.count("restarts");
                w.open()?;
                w.check(true)?;
                continue;
            }
        }
        w.check(false)?;
    }
    run.step(steps.len());
    run.say(|| "restarts at the end".into());
    w.open()?;
    w.check(true)?;
    w.history()
}
