//! An old client beside a new one: two devices of one owner, each running a
//! `commonty-storage` command of its own version over the same boxes, saving,
//! deleting, syncing, cleaning and, partway, updating. Run by hand:
//!
//!   SIM_OLD_CLI=<a release's commonty-storage> SIM_NEW_CLI=<this one's> \
//!     cargo test --release -p commonty-storage-sim --test mixed -- --ignored --nocapture
//!
//! Not byte for byte: the clients use their own clocks and keys.
use commonty_sim::{run_many, shrink, story, Fail, Model, Rng, Run};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug)]
enum Step {
    Put { dev: u8, name: u8 },
    Delete { dev: u8, name: u8 },
    Sync { dev: u8 },
    Upload { dev: u8 },
    Clean { dev: u8 },
    /// several files saved, none sent
    Burst { dev: u8, names: u8 },
    /// this device's program replaced by the other one: the new version, or
    /// back to the old
    Switch { dev: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// a command that should work did not
    Refused,
    /// synced, the devices list different files
    Disagree,
    /// a saved version is in no history
    Lost,
    /// a listed file does not read back as something saved
    Unreadable,
    /// the new program lists two files under one name (v0.46 and app-v0.12
    /// do, for two conflict copies from one device)
    SameName,
}

struct Mixed {
    old: PathBuf,
    new: PathBuf,
    /// which devices begin on the new program
    begins_new: [bool; 2],
}

// months of a household's use: SIM_STEPS longer
fn steps() -> usize {
    std::env::var("SIM_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(60)
}

const NAMES: [&str; 3] = ["a.txt", "D/b.txt", "c"];

fn run_cli(bin: &Path, dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(bin).arg("--dir").arg(dir).args(args).output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!("{args:?}: {}{}", text, String::from_utf8_lossy(&out.stderr)).trim().to_string())
    }
}

impl Model for Mixed {
    type Step = Step;
    type Kind = Kind;

    fn script(&self, seed: u64) -> Vec<Step> {
        let mut r = Rng(seed);
        (0..steps())
            .map(|_| {
                let (dev, name) = (r.below(2) as u8, r.below(NAMES.len() as u64) as u8);
                match r.below(100) {
                    0..=29 => Step::Put { dev, name },
                    30..=39 => Step::Burst { dev, names: 2 + r.below(5) as u8 },
                    40..=49 => Step::Delete { dev, name },
                    50..=79 => Step::Sync { dev },
                    80..=87 => Step::Upload { dev },
                    88..=93 => Step::Clean { dev },
                    _ => Step::Switch { dev },
                }
            })
            .collect()
    }

    fn run(&self, _seed: u64, steps: &[Step], run: &mut Run) -> Result<(), Fail<Kind>> {
        let fail = |kind, detail: String| Fail { kind, detail };
        let t = tempfile::tempdir().map_err(|e| fail(Kind::Refused, e.to_string()))?;
        let dirs = [t.path().join("a"), t.path().join("b")];
        let mut new = self.begins_new;
        let bin = |new: [bool; 2], d: usize| if new[d] { &self.new } else { &self.old };
        let cli = |new: [bool; 2], d: usize, args: &[&str]| run_cli(bin(new, d), &dirs[d], args).map_err(|e| fail(Kind::Refused, format!("device {d} ({}): {e}", if new[d] { "new" } else { "old" })));
        let path = |p: PathBuf| p.to_string_lossy().into_owned();
        cli(new, 0, &["init", "--name", "a"])?;
        for i in 0..3 {
            let (b, r, h) = (path(t.path().join(format!("box{i}"))), format!("r{i}"), format!("h{i}"));
            cli(new, 0, &["boxes", "add", &b, "--region", &r, "--home", &h])?;
        }
        cli(new, 0, &["sync"])?;
        let asked = cli(new, 1, &["devices", "request", "--name", "b", "--box", &path(t.path().join("box0"))])?;
        let code = asked.lines().find(|l| l.contains("approve")).and_then(|l| l.split_whitespace().last()).ok_or_else(|| fail(Kind::Refused, asked.clone()))?.to_string();
        cli(new, 0, &["devices", "approve", &code])?;
        cli(new, 1, &["devices", "finish"])?;
        cli(new, 1, &["sync"])?;
        cli(new, 0, &["sync"])?;
        // by the size, which no two saves share
        let mut saved: BTreeMap<usize, usize> = BTreeMap::new();
        let mut mine: [Vec<usize>; 2] = Default::default();
        let content = |size: usize| vec![b'a' + (size % 26) as u8; size];
        for (i, step) in steps.iter().enumerate() {
            run.step(i);
            run.say(|| format!("{step:?}"));
            run.op();
            match *step {
                Step::Put { dev, name } => {
                    let size = 100 + i;
                    let file = t.path().join("in");
                    std::fs::write(&file, content(size)).map_err(|e| fail(Kind::Refused, e.to_string()))?;
                    cli(new, dev as usize, &["put", &path(file), NAMES[name as usize]])?;
                    saved.insert(size, name as usize);
                    mine[dev as usize].push(size);
                }
                Step::Delete { dev, name } => {
                    // nothing to delete there is not a failure
                    if let Err(e) = cli(new, dev as usize, &["rm", NAMES[name as usize]]) {
                        if !e.detail.contains("no such file") {
                            return Err(e);
                        }
                    }
                }
                Step::Sync { dev } => drop(cli(new, dev as usize, &["sync"])?),
                Step::Upload { dev } => drop(cli(new, dev as usize, &["upload"])?),
                Step::Clean { dev } => drop(cli(new, dev as usize, &["clean"])?),
                Step::Burst { dev, names } => {
                    for n in 0..names {
                        let (size, name) = (100 + steps.len() + 10 * i + n as usize, (n as usize + i) % NAMES.len());
                        let file = t.path().join("in");
                        std::fs::write(&file, content(size)).map_err(|e| fail(Kind::Refused, e.to_string()))?;
                        cli(new, dev as usize, &["put", &path(file), NAMES[name]])?;
                        saved.insert(size, name);
                        mine[dev as usize].push(size);
                    }
                }
                Step::Switch { dev } => {
                    run.count("switches");
                    let d = dev as usize;
                    new[d] = !new[d];
                    // the other program, the same folder: what this device
                    // saved, sent or not, is all still there
                    for size in &mine[d] {
                        let name = saved[size];
                        let text = cli(new, d, &["history", NAMES[name]])?;
                        if !text.lines().filter_map(|l| l.split_whitespace().nth(2)?.parse::<usize>().ok()).any(|s| s == *size) {
                            return Err(fail(Kind::Lost, format!("device {d}, just switched: its own {size} byte save of {} is gone", NAMES[name])));
                        }
                    }
                }
            }
        }
        run.step(steps.len());
        for d in [0, 1, 0, 1] {
            cli(new, d, &["sync"])?;
        }
        let listed = |d| -> Result<Vec<String>, Fail<Kind>> { Ok(cli(new, d, &["ls"])?.lines().map(|l| l.trim().to_string()).collect()) };
        let lists = [listed(0)?, listed(1)?];
        // an old program gives two copies from one device one name, the new
        // one numbers the later: the same files either way
        let unnumbered = |line: &str| match (line.find("(conflict from "), line.rfind(')')) {
            (Some(from), Some(end)) => {
                let inside = line[from..end].trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
                format!("{}{inside}{}", &line[..from], &line[end..])
            }
            _ => line.to_string(),
        };
        let as_files = |l: &[String]| {
            let mut v: Vec<String> = l.iter().map(|l| unnumbered(l)).collect();
            v.sort();
            v
        };
        if as_files(&lists[0]) != as_files(&lists[1]) {
            return Err(fail(Kind::Disagree, format!("{:?} and {:?}", lists[0], lists[1])));
        }
        let name_of = |line: &str| line.splitn(3, ' ').nth(2).map(|n| n.trim().to_string()).unwrap_or_default();
        let mut shared = None;
        for (d, lines) in lists.iter().enumerate() {
            let mut names = BTreeMap::new();
            for line in lines {
                *names.entry(name_of(line)).or_insert(0) += 1;
            }
            if new[d] {
                shared = shared.or(names.iter().find(|(_, n)| **n > 1).map(|(name, n)| format!("device {d} lists {n} files as {name}")));
            }
            let mut known: Vec<BTreeSet<usize>> = Vec::new();
            for name in NAMES {
                // columns: version, time, size, unit, device; no history for a
                // name never saved
                let text = cli(new, d, &["history", name]).unwrap_or_default();
                known.push(text.lines().filter_map(|l| l.split_whitespace().nth(2)?.parse().ok()).collect());
            }
            if let Some((size, name)) = saved.iter().find(|(size, name)| !known[**name].contains(size)) {
                return Err(fail(Kind::Lost, format!("device {d}: the {size} byte save of {} is not in its history", NAMES[*name])));
            }
            for line in lines {
                let Some(size) = line.split(' ').next().and_then(|s| s.parse::<usize>().ok()) else { continue };
                if names.get(&name_of(line)) != Some(&1) {
                    continue;
                }
                let out = t.path().join("out");
                cli(new, d, &["get", &name_of(line), &path(out.clone())]).map_err(|e| fail(Kind::Unreadable, e.detail))?;
                if std::fs::read(&out).ok() != Some(content(size)) {
                    return Err(fail(Kind::Unreadable, format!("device {d}: {line} does not read back")));
                }
            }
        }
        match shared {
            Some(detail) => Err(fail(Kind::SameName, detail)),
            None => Ok(()),
        }
    }
}

#[test]
#[ignore = "needs two builds of the command: see the top of this file"]
fn an_old_client_beside_a_new_one() {
    let var = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")));
    let (old, new) = (var("SIM_OLD_CLI"), var("SIM_NEW_CLI"));
    let runs: u64 = std::env::var("SIM_RUNS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
    let mut broke = Vec::new();
    for begins_new in [[false, false], [true, false], [false, true], [true, true]] {
        let model = Mixed { old: old.clone(), new: new.clone(), begins_new };
        let found: Mutex<BTreeMap<String, (u64, u64)>> = Mutex::default();
        run_many(&model, 0..runs, |seed, o| {
            if let Some(k) = o.kind() {
                let mut f = found.lock().unwrap_or_else(|e| e.into_inner());
                let e = f.entry(format!("{k:?}")).or_insert((0, seed));
                e.0 += 1;
                e.1 = e.1.min(seed);
            }
        });
        let found = found.into_inner().unwrap_or_else(|e| e.into_inner());
        println!("begins new {begins_new:?}: of {runs} runs, {found:?}");
        for (kind, (_, seed)) in found {
            if let Some((steps, o)) = shrink(&model, seed) {
                println!("{}", story(seed, &steps, &o));
            }
            broke.push((begins_new, kind));
        }
    }
    assert!(broke.is_empty(), "{broke:?}");
}
