//! Real processes, killed at any moment while they write, count, sync and
//! offer checkpoints on one box; and one process whose threads do all that at
//! once. What was confirmed is there, on every device, and each play once.
//! `KILL_ROUNDS` and `THREAD_ROUNDS` choose more.
use commonty_records_store::app::{Counter, Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const T: Table = Table::new("notes", 1);
const TEXT: Text = Text::new("text");
const PLAYS: Counter = Counter::new("plays");
const SONG: [u8; 16] = [7; 16];

/// A directory that writes each name once, as a box does
struct Once(DirStore, std::path::PathBuf);

impl PieceStore for Once {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        // the file's lock: other programs write here too
        let one = std::fs::File::create(&self.1)?;
        #[allow(clippy::incompatible_msrv)] // a test alone, built by the pinned toolchain
        one.lock()?;
        match self.0.get(name) {
            Ok(held) if held == bytes => Ok(()),
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => self.0.put(name, bytes),
        }
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.0.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.0.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.0.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.0.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.0.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        self.0.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        Ok((self.free()?, 0))
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(Vec::new())
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        Ok(true)
    }
    fn takes_records(&self) -> io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        (z ^ (z >> 31)) % n.max(1)
    }
}

fn env(name: &str, or: u64) -> u64 {
    std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or)
}

fn open(dir: &Path, who: u8) -> Db {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    let db = Db::open(dir, keys, Box::new(|_| Standing::Now), Indexes::default()).unwrap_or_else(|e| panic!("device {who} does not open: {e}"));
    let mut store = db.store().unwrap_or_else(|e| panic!("device {who} does not open: {e}"));
    store.replica.flush_at = 5;
    store.replica.spare_pages = 0;
    drop(store);
    db
}

fn texts(db: &Db) -> BTreeSet<String> {
    db.list(&T, usize::MAX).into_iter().filter_map(|id| db.text(&T, id, TEXT)).collect()
}

fn write(db: &mut Db, text: &str) -> bool {
    db.edit(&T, |e| {
        let id = e.new_record();
        e.put(id, TEXT, text);
    })
    .is_ok()
}

/// The other process: only with `KILL_HOME` set does it do anything. Each
/// change is said before it is asked for and again once it is confirmed
#[test]
fn a_process_that_is_killed() {
    let Ok(home) = std::env::var("KILL_HOME") else { return };
    let (home, who, round) = (Path::new(&home), env("KILL_WHO", 0) as u8, env("KILL_ROUND", 0));
    let place = Once(DirStore::create_local(&home.join("box")).unwrap(), home.join("one"));
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut rng = Rng(round << 8 ^ u64::from(who));
    let mut out = std::io::stdout();
    let mut db = open(&home.join(who.to_string()), who);
    for i in 0..u64::MAX {
        match rng.below(10) {
            0..=4 => {
                let text = format!("{who}-{round}-{i}");
                if write(&mut db, &text) {
                    writeln!(out, "\nWROTE {text}").unwrap();
                } else {
                    writeln!(out, "\nREFUSED {text}").unwrap();
                }
            }
            5..=6 => {
                writeln!(out, "\nCOUNTS").unwrap();
                db.edit(&T, |e| e.count(SONG, PLAYS, 1)).unwrap();
                writeln!(out, "\nCOUNTED").unwrap();
            }
            7..=8 => {
                if let Err(e) = db.syncer().unwrap().sync(&boxes) {
                    writeln!(out, "\nSYNC {e}").unwrap();
                }
                db.refresh().unwrap();
            }
            _ => drop(db.checkpoint(&boxes)),
        }
        out.flush().unwrap();
    }
}

#[test]
fn processes_killed_at_any_moment() {
    let d = tempfile::TempDir::new().unwrap();
    let mut rng = Rng(env("KILL_SEED", 1));
    let devices = [11u8, 12, 13];
    let (mut wrote, mut asked, mut counted) = (vec![BTreeSet::new(); 3], [0u64; 3], [0u64; 3]);
    let mut syncs = BTreeSet::new();
    std::fs::create_dir_all(d.path().join("box")).unwrap();
    for round in 0..env("KILL_ROUNDS", 12) {
        let mut running: Vec<_> = devices
            .iter()
            .map(|who| {
                let mut c = std::process::Command::new(std::env::current_exe().unwrap());
                c.args(["--exact", "a_process_that_is_killed", "--nocapture"]).env("KILL_HOME", d.path()).env("KILL_WHO", who.to_string()).env("KILL_ROUND", round.to_string());
                let mut child = c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
                let out = child.stdout.take().unwrap();
                let read = std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).collect::<Vec<String>>());
                (child, read)
            })
            .collect();
        // some die as they open, some long after
        let mut order: Vec<usize> = vec![0, 1, 2];
        order.rotate_left(rng.below(3) as usize);
        for i in order {
            std::thread::sleep(Duration::from_micros(rng.below(60_000)));
            running[i].0.kill().unwrap();
        }
        for (i, (child, read)) in running.into_iter().enumerate() {
            let out = child.wait_with_output().unwrap();
            assert!(out.status.code().is_none(), "round {round}: device {i} stopped by itself: {}", String::from_utf8_lossy(&out.stderr));
            for line in read.join().unwrap() {
                match line.split_once(' ') {
                    Some(("WROTE", text)) => drop(wrote[i].insert(text.to_string())),
                    Some(("REFUSED", text)) => panic!("round {round}: device {i} may not write {text}"),
                    Some(("SYNC", e)) => drop(syncs.insert(e.to_string())),
                    _ if line == "COUNTS" => asked[i] += 1,
                    _ if line == "COUNTED" => counted[i] += 1,
                    _ => {}
                }
            }
            // before any sync: all it confirmed itself
            let db = open(&d.path().join(devices[i].to_string()), devices[i]);
            let there = texts(&db);
            assert!(wrote[i].is_subset(&there), "round {round}: device {i} lost {:?}", wrote[i].difference(&there));
        }
    }
    println!("{} written, {} counted, {} asked; syncs said {syncs:?}", wrote.iter().map(|w| w.len()).sum::<usize>(), counted.iter().sum::<u64>(), asked.iter().sum::<u64>());
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap(), d.path().join("one"));
    let mut dbs: Vec<Db> = devices.iter().map(|who| open(&d.path().join(who.to_string()), *who)).collect();
    all_there(&mut dbs, &place, &wrote, asked.iter().sum(), counted.iter().sum());
}

/// Synced until nothing moves, all show the same, and all that was confirmed
fn all_there(dbs: &mut [Db], place: &Once, wrote: &[BTreeSet<String>], asked: u64, counted: u64) {
    for _ in 0..4 {
        for db in dbs.iter_mut() {
            db.syncer().unwrap().sync(&[place]).unwrap();
            db.refresh().unwrap();
        }
    }
    let first = texts(&dbs[0]);
    for (i, db) in dbs.iter().enumerate() {
        let there = texts(db);
        let lacks: Vec<_> = wrote.iter().flatten().filter(|t| !there.contains(*t)).collect();
        assert!(lacks.is_empty(), "device {i} lacks {lacks:?}");
        assert_eq!(there, first, "device {i} and the first");
        let total = db.total(&T, SONG, PLAYS);
        assert!((counted..=asked).contains(&total), "device {i} counts {total}; {counted} confirmed, {asked} asked");
    }
}

/// Two threads sync and a third offers checkpoints while the app writes,
/// counts and reads what they brought; another device does the same
#[test]
fn threads_all_at_once() {
    for round in 0..env("THREAD_ROUNDS", 6) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap(), d.path().join("one"));
        let mut dbs = vec![open(&d.path().join("0"), 11), open(&d.path().join("1"), 12)];
        let done = AtomicBool::new(false);
        let mut wrote = Vec::new();
        std::thread::scope(|s| {
            let apps: Vec<_> = dbs
                .iter_mut()
                .enumerate()
                .map(|(who, db)| {
                    for part in 0..3 {
                        let (syncer, place, done) = (db.syncer().unwrap(), &place, &done);
                        s.spawn(move || {
                            while !done.load(Ordering::Relaxed) {
                                let boxes: [&dyn PieceStore; 1] = [place];
                                let said = if part == 2 { syncer.checkpoint(&boxes) } else { syncer.sync(&boxes) };
                                said.unwrap_or_else(|e| panic!("device {who}: {e}"));
                                std::thread::sleep(Duration::from_micros(300 * part));
                            }
                        });
                    }
                    s.spawn(move || {
                        let mut wrote = BTreeSet::new();
                        for i in 0..150 {
                            let text = format!("{who}:{i}");
                            assert!(write(db, &text), "round {round}: device {who} may not write");
                            wrote.insert(text);
                            db.edit(&T, |e| e.count(SONG, PLAYS, 1)).unwrap();
                            if i % 7 == 0 {
                                db.refresh().unwrap();
                                assert!(wrote.is_subset(&texts(db)), "round {round}: device {who} does not show its own");
                            }
                        }
                        wrote
                    })
                })
                .collect();
            wrote = apps.into_iter().map(|a| a.join()).collect();
            done.store(true, Ordering::Relaxed);
        });
        let wrote: Vec<_> = wrote.into_iter().map(|w| w.unwrap()).collect();
        all_there(&mut dbs, &place, &wrote, 300, 300);
    }
}
