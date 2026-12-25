//! The real storage client against boxes that rot, lose pieces, are wiped,
//! go away for a while and come back with old contents: three directory boxes, so two data pieces and a spare. While only
//! one box has been harmed since the last full repair, everything saved and
//! uploaded reads back from the boxes, the device's own copy gone.
use commonty_sim::{Fail, Model, Rng, Run};
use commonty_storage::Client;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// saved and uploaded, then the device's own copy dropped
    Put { name: u8, size: u32 },
    /// one byte of one piece changed
    Rot { on: u8, which: u16 },
    /// one piece gone though the box took it
    Lose { on: u8, which: u16 },
    /// every piece on the box gone
    Wipe { on: u8 },
    /// one piece cut short
    Cut { on: u8, which: u16 },
    /// the box unreachable until it returns
    Leave { on: u8 },
    Return,
    /// the box's disk as it stands, kept
    Keep { on: u8 },
    /// the box back to what was kept, everything since lost
    Stale { on: u8 },
    Repair,
    Restart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// a call that should work did not
    Refused,
    /// a file does not read back with one box harmed
    Unreadable,
    /// read, but not the bytes saved
    Wrong,
    /// repair said all was well and it was not
    Repair,
    Panic,
}

#[derive(Clone, Copy, Debug)]
pub struct Boxes {
    pub steps: u32,
}

impl Default for Boxes {
    fn default() -> Boxes {
        Boxes { steps: 24 }
    }
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("{}: {e}", dir.display()),
    };
    for e in entries {
        let path = e.expect("a directory entry").path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn pieces(root: &Path, on: u8) -> Vec<PathBuf> {
    let mut out = Vec::new();
    files(&root.join(format!("box{on}/pieces")), &mut out);
    // names are random: ordered by size then content, so a seed picks alike
    out.sort_by_cached_key(|p| std::fs::metadata(p).map_or((0, p.clone()), |m| (m.len(), p.clone())));
    out
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy(&e.path(), &target)?;
        } else {
            std::fs::copy(e.path(), target)?;
        }
    }
    Ok(())
}

fn bytes(id: u64, len: u32) -> Vec<u8> {
    let mut r = Rng(id);
    (0..len.max(1)).map(|_| r.next_u64() as u8).collect()
}

impl Model for Boxes {
    type Step = Step;
    type Kind = Kind;

    fn script(&self, seed: u64) -> Vec<Step> {
        let mut r = Rng(seed);
        // one box is the unlucky one until a repair
        let mut on = r.below(3) as u8;
        (0..self.steps)
            .map(|_| {
                let which = r.next_u64() as u16;
                match r.below(100) {
                    0..=39 => {
                        let most = if r.chance(50) { 400_000 } else { 3000 };
                        Step::Put { name: r.below(4) as u8, size: 1 + r.below(most) as u32 }
                    }
                    40..=51 => Step::Rot { on, which },
                    52..=59 => Step::Lose { on, which },
                    60..=65 => Step::Cut { on, which },
                    66..=68 => Step::Wipe { on },
                    69..=72 => Step::Leave { on },
                    73..=75 => Step::Return,
                    76..=82 => Step::Keep { on },
                    83..=89 => Step::Stale { on },
                    90..=97 => {
                        on = r.below(3) as u8;
                        Step::Repair
                    }
                    _ => Step::Restart,
                }
            })
            .collect()
    }

    fn run(&self, _seed: u64, steps: &[Step], run: &mut Run) -> Result<(), Fail<Kind>> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drive(steps, run))).unwrap_or_else(|why| {
            let why = why.downcast_ref::<String>().map(String::as_str).or(why.downcast_ref::<&str>().copied());
            Err(Fail { kind: Kind::Panic, detail: why.unwrap_or_default().to_string() })
        })
    }
}

fn drive(steps: &[Step], run: &mut Run) -> Result<(), Fail<Kind>> {
    let fail = |kind: Kind, detail: String| Fail { kind, detail };
    let refused = |e: &dyn std::fmt::Display| Fail { kind: Kind::Refused, detail: e.to_string() };
    let shm = Path::new("/dev/shm");
    let t = if shm.is_dir() { tempfile::tempdir_in(shm) } else { tempfile::tempdir() }.map_err(|e| refused(&e))?;
    let dir = t.path().join("client");
    let (mut c, _) = Client::init(&dir, "sim").map_err(|e| refused(&e))?;
    for i in 0..3 {
        c.add_box(&t.path().join(format!("box{i}")), "r", &format!("h{i}"), &format!("b{i}")).map_err(|e| refused(&e))?;
    }
    let drop_copies = |dir: &Path| {
        for sub in ["cache", "keep"] {
            let mut all = Vec::new();
            files(&dir.join(sub), &mut all);
            for f in all {
                let _ = std::fs::remove_file(f);
            }
        }
    };
    let mut held: BTreeMap<u8, Vec<u8>> = BTreeMap::new();
    // the box harmed since the last repair
    let mut harmed: Option<u8> = None;
    let mut client = Some(c);
    let mut away: Option<u8> = None;
    let mut kept: Option<u8> = None;
    let at = |on: u8| t.path().join(format!("box{on}"));
    let elsewhere = t.path().join("away");
    for (i, step) in steps.iter().enumerate() {
        run.step(i);
        run.say(|| format!("{step:?}"));
        let c = client.as_mut().expect("open");
        // a script cut down by shrinking may harm two boxes at once: not held
        // against the client, so left out
        if let Step::Rot { on, .. } | Step::Lose { on, .. } | Step::Cut { on, .. } | Step::Wipe { on } | Step::Leave { on } | Step::Stale { on } = *step {
            // a box that is away is left as it is
            if harmed.is_some_and(|h| h != on) || away.is_some() {
                continue;
            }
        }
        match *step {
            Step::Put { name, size } => {
                let data = bytes(i as u64 + 1, size);
                run.op();
                c.put(&format!("f{name}"), &data).map_err(|e| refused(&e))?;
                c.flush().map_err(|e| refused(&e))?;
                held.insert(name, data);
                drop_copies(&dir);
            }
            Step::Rot { on, which } | Step::Lose { on, which } | Step::Cut { on, which } => {
                let all = pieces(t.path(), on);
                let Some(path) = all.get(which as usize % all.len().max(1)) else { continue };
                harmed = Some(on);
                let done = match step {
                    Step::Lose { .. } => std::fs::remove_file(path),
                    _ => std::fs::read(path).and_then(|mut b| {
                        if matches!(step, Step::Cut { .. }) {
                            b.truncate(b.len() / 2);
                        } else if !b.is_empty() {
                            let at = which as usize % b.len();
                            b[at] ^= 1;
                        }
                        std::fs::write(path, b)
                    }),
                };
                done.map_err(|e| refused(&e))?;
                run.count("harmed_pieces");
            }
            Step::Wipe { on } => {
                harmed = Some(on);
                for f in pieces(t.path(), on) {
                    std::fs::remove_file(f).map_err(|e| refused(&e))?;
                }
                run.count("wiped");
            }
            Step::Leave { on } => {
                std::fs::rename(at(on), &elsewhere).map_err(|e| refused(&e))?;
                away = Some(on);
                harmed = Some(on);
                run.count("left");
            }
            Step::Return => {
                let Some(on) = away.take() else { continue };
                // whatever was made in its place meanwhile is not the box
                let _ = std::fs::remove_dir_all(at(on));
                std::fs::rename(&elsewhere, at(on)).map_err(|e| refused(&e))?;
                // as the app syncs: a client restarted while the box was away
                // opens it again only then
                c.sync().map_err(|e| refused(&e))?;
            }
            Step::Keep { on } => {
                if away == Some(on) {
                    continue;
                }
                let _ = std::fs::remove_dir_all(t.path().join("kept"));
                copy(&at(on), &t.path().join("kept")).map_err(|e| refused(&e))?;
                kept = Some(on);
            }
            Step::Stale { on } => {
                if kept != Some(on) {
                    continue;
                }
                harmed = Some(on);
                std::fs::remove_dir_all(at(on)).map_err(|e| refused(&e))?;
                copy(&t.path().join("kept"), &at(on)).map_err(|e| refused(&e))?;
                run.count("stale");
            }
            Step::Repair => {
                run.op();
                let r = c.repair(false).map_err(|e| refused(&e))?;
                run.say(|| format!("  rebuilt {} bad {} waiting {} stuck {} no room {}", r.rebuilt, r.bad_pieces, r.waiting, r.stuck, r.no_room));
                // nothing left over: every piece is whole again
                if r.waiting == 0 && r.stuck == 0 && r.no_room == 0 && away.is_none() {
                    harmed = None;
                    run.count("repairs");
                }
            }
            Step::Restart => {
                drop(client.take());
                client = Some(Client::open(&dir).map_err(|e| refused(&e))?);
            }
        }
        drop_copies(&dir);
        let c = client.as_ref().expect("open");
        for (name, data) in &held {
            match c.get(&format!("f{name}")) {
                Ok(b) if &b == data => {}
                Ok(_) => return Err(fail(Kind::Wrong, format!("f{name}"))),
                Err(e) => return Err(fail(Kind::Unreadable, format!("f{name}: {e}"))),
            }
        }
        drop_copies(&dir);
    }
    Ok(())
}
