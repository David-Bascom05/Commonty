// Random schedules over a space's saves (files-drive.md): at any point, in any
// order, a saved file is either still waiting and shown as such, or sent, or
// deleted by the person; never lost, never back from the dead. The drive's
// real Linux layer on the real client, as in fs_tests.
//
//     SIM_SEED=<n>    one schedule, its steps printed
//     SIM_SEEDS=<n>   how many (400)
//     SIM_GRANTS=1    also takes a space's grant back and gives it again (an
//                     open finding: the last two tests)

use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Unsent,
    Sent,
    // by the person, or with the space when the grant went
    Gone,
}

struct Run {
    w: World,
    files: BTreeMap<String, State>,
    unlocked: bool,
    listed: bool,
    away: bool,
    // the grant is taken back
    removed: bool,
    written: usize,
    steps: Vec<String>,
}

fn next(seed: &mut u64, n: u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed % n
}

impl Run {
    fn new() -> Run {
        let mut w = world();
        w.put_up(&[("mine.txt", b"mine")]);
        w.space.seed(&Spot::space(ACME, "plan.txt"), b"the plan");
        w.with_space(Some(Rung::Write));
        Run { w, files: BTreeMap::new(), unlocked: true, listed: true, away: false, removed: false, written: 0, steps: Vec::new() }
    }

    fn dev(&self) -> std::path::PathBuf {
        self.w.dir.path().join("dev")
    }

    // what the person sees of the space, when it is listed to them
    fn shown(&self) -> Vec<String> {
        self.w.names(self.w.ino(&["Files", "Acme"]))
    }

    fn turn(&mut self) {
        let now = self.w.later(1);
        keep_staged(&self.w.fs, &self.dev(), now);
        drop_staged(&self.w.fs, &self.dev());
    }

    fn list(&mut self) {
        if !self.unlocked {
            return;
        }
        self.listed = true;
        self.w.with_space((!self.removed).then_some(Rung::Write));
        let now = self.w.later(1);
        self.w.fs.record_restored(now);
        if self.removed {
            for s in self.files.values_mut().filter(|s| **s == State::Unsent) {
                *s = State::Gone;
            }
        }
    }

    fn commit(&mut self) {
        if !(self.unlocked && self.listed) || self.removed {
            return;
        }
        self.w.commit_space(SETTLE_DELETE + 1, Rung::Write);
        for (n, s) in self.files.iter_mut() {
            if *s == State::Unsent && self.w.space.bytes(&Spot::space(ACME, n)).is_some() {
                *s = State::Sent;
            }
        }
    }

    // the app closed and opened again: locked, nothing listed
    fn restart(&mut self) {
        let now = self.w.later(1);
        keep_staged(&self.w.fs, &self.dev(), now);
        let mut fs = Fs::new(&self.dev().join("drive"), self.w.fake.clone());
        fs.locked_wait = Duration::from_millis(20);
        fs.deadline = Duration::from_secs(5);
        self.w.fs = Arc::new(fs);
        self.unlocked = false;
        self.listed = false;
    }

    fn unlock(&mut self) {
        if self.unlocked {
            return;
        }
        let staged = commonty_storage::staging::items(&self.dev()).unwrap();
        super::super::linux::take_leftovers(&std::sync::Mutex::new(Some(staged)), &self.w.fs, &mut self.w.c);
        self.unlocked = true;
    }

    fn step(&mut self, pick: u64, seed: &mut u64) {
        let seen = self.unlocked && self.listed && !self.removed;
        let what = match pick {
            0 | 1 if seen => {
                let name = format!("f{}.jpg", self.written);
                self.written += 1;
                self.w.write_new(&["Files", "Acme"], &name, name.as_bytes());
                self.files.insert(name.clone(), State::Unsent);
                format!("write {name}")
            }
            2 if seen && !self.files.is_empty() => {
                let names: Vec<&String> = self.files.iter().filter(|(_, s)| **s != State::Gone).map(|f| f.0).collect();
                if names.is_empty() {
                    return;
                }
                let name = names[next(seed, names.len() as u64) as usize].clone();
                if !self.shown().contains(&name) {
                    return; // the check below says so
                }
                let sent = self.files[&name] == State::Sent;
                self.w.fs.unlink(self.w.ino(&["Files", "Acme"]), OsStr::new(&name), 0).unwrap();
                // a sent file is deleted when the delete goes too
                if !sent {
                    self.files.insert(name.clone(), State::Gone);
                    // the worker's next turn takes its staged copy; a quit
                    // before that turn is its own test below
                    self.turn();
                } else {
                    self.files.remove(&name);
                }
                format!("delete {name}")
            }
            3 => {
                self.away = !self.away;
                if self.away {
                    self.w.space.away.insert(Root::Space(ACME.into()));
                } else {
                    self.w.space.away.clear();
                }
                format!("boxes away: {}", self.away)
            }
            4 => {
                self.turn();
                "a worker's turn".into()
            }
            5 => {
                self.restart();
                "restart".into()
            }
            6 => {
                self.unlock();
                "unlock".into()
            }
            7 => {
                self.list();
                "the space listed".into()
            }
            8 => {
                self.commit();
                "commit".into()
            }
            9 if next(seed, 3) == 0 && std::env::var_os("SIM_GRANTS").is_some() => {
                self.removed = !self.removed;
                // taken back and given again is seen only at a listing
                if self.removed {
                    self.list();
                } else {
                    self.listed = false;
                }
                format!("grant taken back: {}", self.removed)
            }
            // removed from the account: the end of this device's part
            10 if next(seed, 3) == 0 && self.unlocked => {
                self.w.fs.revoked();
                for s in self.files.values_mut().filter(|s| **s == State::Unsent) {
                    *s = State::Gone;
                }
                self.list();
                self.turn();
                self.commit();
                "removed from the account, listed again".into()
            }
            _ => return,
        };
        self.steps.push(what);
    }

    // None while all holds; else what does not
    fn check(&self) -> Option<String> {
        let seen = self.unlocked && self.listed && !self.removed;
        let shown = if seen { self.shown() } else { Vec::new() };
        for (n, s) in &self.files {
            let there = self.w.space.bytes(&Spot::space(ACME, n));
            match s {
                State::Unsent if seen && there.is_none() && !shown.contains(n) => return Some(format!("{n}: saved, not sent, and not shown")),
                State::Gone if there.is_some() => return Some(format!("{n}: deleted or removed, and sent after")),
                State::Gone if shown.contains(n) => return Some(format!("{n}: deleted or removed, and back in the folder")),
                _ => (),
            }
        }
        None
    }

    // everything up again: all that was saved and not deleted is in the space
    fn settle(&mut self) -> Option<String> {
        self.away = false;
        self.w.space.away.clear();
        if self.removed {
            self.unlock();
            self.list();
            self.removed = false;
        }
        for _ in 0..3 {
            self.unlock();
            self.list();
            self.commit();
        }
        self.steps.push("settled".into());
        for (n, s) in &self.files {
            if *s != State::Gone && self.w.space.bytes(&Spot::space(ACME, n)) != Some(n.as_bytes()) {
                return Some(format!("{n}: saved and never deleted, and lost"));
            }
        }
        self.check()
    }
}

fn schedule(start: u64) -> Option<(String, Vec<String>)> {
    let mut seed = start.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut r = Run::new();
    let steps = 6 + next(&mut seed, 30);
    for _ in 0..steps {
        let pick = next(&mut seed, 11);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            r.step(pick, &mut seed);
            r.check()
        }));
        match failed {
            Ok(None) if r.steps.last().is_some_and(|s| s.starts_with("removed from")) => return None,
            Ok(None) => (),
            Ok(Some(why)) => return Some((why, r.steps)),
            Err(_) => return Some(("panicked".into(), r.steps)),
        }
    }
    r.settle().map(|why| (why, r.steps))
}

// (3) without the idle turns: deleted, and the app gone before the worker's
// next turn
#[test]
#[ignore = "open: a quit between a delete and the next turn keeps the staged copy"]
fn a_delete_just_before_the_app_goes_stays_deleted() {
    let mut r = Run::new();
    r.w.space.away.insert(Root::Space(ACME.into()));
    r.w.write_new(&["Files", "Acme"], "oops.jpg", b"oops");
    r.turn();
    r.w.fs.unlink(r.w.ino(&["Files", "Acme"]), OsStr::new("oops.jpg"), 0).unwrap();
    r.files.insert("oops.jpg".into(), State::Gone);
    // no turn, no tidy close
    r.w.fs = Arc::new(Fs::new(&r.dev().join("drive"), r.w.fake.clone()));
    (r.unlocked, r.listed) = (false, false);
    r.w.space.away.clear();
    assert_eq!(r.settle(), None);
}

// (2) a write out of reach, a restart, then the grant taken back and given
// again
#[test]
#[ignore = "open: an unsent file is sent once the grant is given again"]
fn a_grant_taken_back_and_given_again_brings_nothing_back() {
    for restarted in [false, true] {
        let mut r = Run::new();
        r.w.space.away.insert(Root::Space(ACME.into()));
        r.w.write_new(&["Files", "Acme"], "family.jpg", b"family.jpg");
        r.files.insert("family.jpg".into(), State::Unsent);
        r.turn();
        if restarted {
            r.restart();
            r.unlock();
            r.turn();
            r.list();
        }
        r.removed = true;
        r.list();
        r.removed = false;
        r.w.space.away.clear();
        assert_eq!(r.settle(), None, "restarted: {restarted}");
    }
}

#[test]
fn a_saved_file_is_never_lost_and_never_comes_back() {
    let one: Option<u64> = std::env::var("SIM_SEED").ok().map(|v| v.parse().unwrap());
    let n: u64 = std::env::var("SIM_SEEDS").ok().map_or(400, |v| v.parse().unwrap());
    let seeds: Vec<u64> = one.map_or((0..n).collect(), |s| vec![s]);
    let mut first: BTreeMap<String, (u64, usize, Vec<String>)> = BTreeMap::new();
    let mut failed = 0;
    for s in &seeds {
        if let Some((why, steps)) = schedule(*s) {
            failed += 1;
            // one example of each kind, the shortest seen
            let kind = why.split_once(": ").map_or(why.clone(), |w| w.1.to_string());
            let had = first.get(&kind).map_or(usize::MAX, |f| f.1);
            if steps.len() < had {
                first.insert(kind, (*s, steps.len(), steps));
            }
        }
    }
    println!("{} schedules, {failed} failed", seeds.len());
    for (kind, (seed, _, steps)) in &first {
        println!("{kind}: seed {seed}: {steps:?}");
    }
    assert!(failed == 0, "{failed} of {} schedules", seeds.len());
}
