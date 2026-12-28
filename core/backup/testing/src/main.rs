//! Tests only: the backup engine by hand, on the made-up disks of a virtual
//! machine (tests/backup).
//!
//! - `busy DISK`: "free", or why it may not be written over
//! - `hold DISK`: holds it as a restore does, until its input ends
//! - `copy FROM TO [PASSPHRASE]`: saves FROM, opening its encrypted partitions
//!   with PASSPHRASE, asks whether FROM could be erased, and puts it back onto
//!   TO, whose erase is agreed to here. Both are held all the while
//! - `copy-running FROM TO [PASSPHRASE]`: the same of a disk that this system
//!   uses, as it was at one moment
//! - `freeze WHAT N SECONDS MOUNT...`: freezes them, waits a moment and lets them
//!   go on, and at step N has something go wrong: `die` (it is killed), `stop`
//!   (it hangs), `alone` (the process beside it is killed), `none`
//! - `freeze-all MOUNT...`: all of that at every step, and each time whether the
//!   filesystems can be written to again by then
#[cfg(target_os = "linux")]
fn main() {
    if let Err(e) = linux::run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
mod linux {
    use commonty_backup::bytes::{FileDev, ReadAt};
    use commonty_backup::computer::{put_back, save, Computer, SourceDisk};
    use commonty_backup::container::Container;
    use commonty_backup::freeze::Freezer;
    use commonty_backup::permit::{check_storage, confirm_skip, shown_size, BootSession, Handle, Held, Target};
    use commonty_backup::running::Linux;
    use commonty_backup::snapshot::{Snapshot, Source};
    use commonty_backup::still::{save_running, Running};
    use commonty_backup::store::MemStore;
    use commonty_backup::usedmap::{Opener, Place};
    use commonty_backup::{Error, Result};
    use std::path::Path;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    struct Open {
        disk: Handle,
        sector: u32,
        passphrase: String,
    }

    impl Opener for Open {
        fn open_luks<'a>(&'a mut self, at: &Place) -> Option<Box<dyn ReadAt + 'a>> {
            match Container::open(&self.disk, at, self.sector, self.passphrase.as_bytes(), false) {
                Ok(c) => Some(Box::new(c)),
                Err(e) => {
                    eprintln!("not opened: {e}");
                    None
                }
            }
        }
    }

    pub fn run() -> Result<()> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        match args.iter().map(|a| a.as_str()).collect::<Vec<_>>()[..] {
            ["busy", disk] => match FileDev::open_rw(Path::new(disk)) {
                Ok(_) => println!("free"),
                Err(e) if e.kind() == std::io::ErrorKind::ResourceBusy => println!("{e}"),
                Err(e) => return Err(e.into()),
            },
            ["hold", disk] => {
                let _held = FileDev::open_rw(Path::new(disk))?;
                println!("held");
                std::io::copy(&mut std::io::stdin(), &mut std::io::sink())?;
            }
            ["copy", from, to] => copy(from, to, "")?,
            ["copy", from, to, passphrase] => copy(from, to, passphrase)?,
            ["copy-running", from, to] => copy_running(from, to, "")?,
            ["copy-running", from, to, passphrase] => copy_running(from, to, passphrase)?,
            ["freeze", what, at, seconds, ref mounts @ ..] => {
                let n = |s: &str| s.parse().map_err(|_| Error::Refused(format!("{s} is no number")));
                freeze(what, n(at)?, n(seconds)?, mounts)?
            }
            ["freeze-all", ref mounts @ ..] => freeze_all(mounts).inspect_err(|e| {
                // told before anything here waits for a filesystem that stays frozen
                eprintln!("{e}");
                for m in mounts {
                    let _ = std::process::Command::new("fsfreeze").args(["--unfreeze", m]).stderr(Stdio::null()).status();
                }
            })?,
            _ => return Err(Error::Refused("busy DISK, hold DISK, copy or copy-running FROM TO [PASSPHRASE], freeze WHAT N SECONDS MOUNT... or freeze-all MOUNT...".into())),
        }
        Ok(())
    }

    // the step, and what goes wrong there
    fn freeze(what: &str, at: u64, seconds: u64, mounts: &[&str]) -> Result<()> {
        use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
        static GUARD: AtomicU32 = AtomicU32::new(0);
        let count = std::rc::Rc::new(AtomicU64::new(0));
        let (steps, what, mine) = (count.clone(), what.to_string(), std::process::id());
        let step = move || {
            if steps.fetch_add(1, SeqCst) != at {
                return;
            }
            let kill = |signal: &str, pid: u32| {
                let _ = std::process::Command::new("kill").args([signal, &pid.to_string()]).status();
            };
            match what.as_str() {
                "die" => kill("-KILL", mine),
                "stop" => kill("-STOP", mine),
                // unknown at the first step, when it has just been made
                "alone" if GUARD.load(SeqCst) != 0 => kill("-KILL", GUARD.load(SeqCst)),
                _ => {}
            }
        };
        let paths: Vec<&Path> = mounts.iter().map(Path::new).collect();
        let mut f = Freezer::with(&paths, Duration::from_secs(seconds), Box::new(step))?;
        GUARD.store(f.guard(), SeqCst);
        f.freeze()?;
        std::thread::sleep(Duration::from_millis(100));
        if !f.thaw()? {
            return Err(Error::Refused("the time was up before all was read".into()));
        }
        println!("{}", count.load(SeqCst));
        Ok(())
    }

    // a file written and on the disk within so long
    fn writable(mount: &str, within: Duration) -> bool {
        let (done, wait) = std::sync::mpsc::channel();
        let at = Path::new(mount).join("written");
        std::thread::spawn(move || {
            let _ = done.send(std::fs::File::create(at).and_then(|f| f.sync_all()).is_ok());
        });
        wait.recv_timeout(within) == Ok(true)
    }

    fn freeze_all(mounts: &[&str]) -> Result<()> {
        let no = |why: String| Err(Error::Refused(why));
        let me = std::env::current_exe()?;
        let start = |what: &str, at: u64, seconds: u64| {
            std::process::Command::new(&me).args(["freeze", what, &at.to_string(), &seconds.to_string()]).args(mounts).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        };
        let out = start("none", 0, 10)?.wait_with_output()?;
        let steps: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().map_err(|_| Error::Refused(format!("not frozen: {}", String::from_utf8_lossy(&out.stderr))))?;
        let moment = Duration::from_secs(1);
        // with this limit, long before which a thaw is due when one of the two is gone
        const LIMIT: u64 = 4;
        for what in ["die", "alone", "stop"] {
            for at in 0..steps {
                let began = Instant::now();
                let mut p = start(what, at, if what == "stop" { 1 } else { LIMIT })?;
                let mut hung = false;
                if what == "stop" {
                    std::thread::sleep(Duration::from_millis(1600));
                    hung = p.try_wait()?.is_none();
                    if !hung {
                        return no(format!("it did not hang at step {at}"));
                    }
                } else {
                    p.wait()?;
                }
                for m in mounts {
                    if !writable(m, moment) {
                        return no(format!("{what} at step {at}: {m} is still frozen after {:?}", began.elapsed()));
                    }
                }
                if hung {
                    std::process::Command::new("kill").args(["-CONT", &p.id().to_string()]).status()?;
                }
                let out = p.wait_with_output()?;
                // written to meanwhile, and so it may not count
                let ok = out.status.success();
                println!("{what} at step {at}: free again, {}", if ok { "counts".into() } else { String::from_utf8_lossy(&out.stderr).trim().to_string() });
                // the first step is before the freeze, and the last two after it
                if ok && what != "alone" && at > 0 && at + 2 < steps {
                    return no(format!("{what} at step {at}: a freeze that was broken off counts"));
                }
                if began.elapsed() > Duration::from_secs(LIMIT) {
                    return no(format!("{what} at step {at}: it took {:?}", began.elapsed()));
                }
            }
        }
        // for as long as a freeze lasts at most, and no longer
        let p = start("stop", steps / 2, 10)?;
        std::thread::sleep(Duration::from_secs(8));
        let early = mounts.iter().any(|m| !writable(m, Duration::from_millis(500)));
        std::thread::sleep(Duration::from_secs(2));
        let late = mounts.iter().all(|m| writable(m, moment));
        std::process::Command::new("kill").args(["-KILL", &p.id().to_string()]).status()?;
        if !early || !late {
            return no(format!("the limit of 10 seconds: frozen before it {early}, free after it {late}"));
        }
        println!("frozen for 10 seconds at most");
        Ok(())
    }

    fn sector(disk: &str) -> u32 {
        let name = disk.rsplit('/').next().unwrap_or_default();
        std::fs::read_to_string(format!("/sys/class/block/{name}/queue/logical_block_size")).ok().and_then(|s| s.trim().parse().ok()).expect("a disk's sectors")
    }

    fn copy(from: &str, to: &str, passphrase: &str) -> Result<()> {
        let source = Held::open(Path::new(from), "from", "made up", sector(from))?;
        let mut store = MemStore::new([7; 32]);
        store.copies = 1;
        let mut open = Open { disk: source.handle()?, sector: source.sector(), passphrase: passphrase.into() };
        let disk = SourceDisk { serial: "from".into(), model: "made up".into(), sector: source.sector(), dev: &source };
        let what = Computer { device: "pc".into(), time: 100, about: Source::default(), disks: vec![disk], not_saved: vec![] };
        let snap = save(&mut store, "s", what, &mut open, &|| 1)?;
        for v in &snap.volumes {
            println!("{:?} at {}: {}, {} of {} bytes used, opened: {} {}", v.partition, v.start, v.fs.name(), v.used, v.size, v.inner.is_some(), v.note);
        }
        for (what, why) in &snap.left_out {
            println!("left out: {}: {why}", String::from_utf8_lossy(what));
        }
        let boot = BootSession::new();
        check_storage(&boot, &store, "pc", "100", &[&source], &mut open)?;
        println!("the backup holds all of the disk");
        put(&boot, &store, &snap, to, passphrase)
    }

    fn copy_running(from: &str, to: &str, passphrase: &str) -> Result<()> {
        let mut store = MemStore::new([7; 32]);
        store.copies = 1;
        let began = Instant::now();
        let mut machine = Linux::new(&[(Path::new(from), "from", "made up")])?;
        let limits = machine.limits();
        println!("{limits:?}");
        let what = Running { device: "pc".into(), time: 100, about: Source::default(), not_saved: vec![], machine: &mut machine };
        let snap = save_running(&mut store, "s", what, &limits, &|| 1)?;
        drop(machine);
        for v in &snap.volumes {
            println!("{:?} at {}: {}, {} of {} bytes used, opened: {} {}", v.partition, v.start, v.fs.name(), v.used, v.size, v.inner.is_some(), v.note);
        }
        println!("saved while it runs, in {:?}", began.elapsed());
        put(&BootSession::new(), &store, &snap, to, passphrase)
    }

    fn put(boot: &BootSession, store: &MemStore, snap: &Snapshot, to: &str, passphrase: &str) -> Result<()> {
        let mut held = Held::open(Path::new(to), "to", "made up", sector(to))?;
        let (handle, sector) = (held.handle()?, held.sector());
        let permit = confirm_skip(boot, &[&held], &[shown_size(held.size())])?.remove(0);
        let mut target = Target::new(boot, permit, &mut held, &[])?;
        let done = put_back(store, snap, 0, &mut target, &[], true, &mut |at| Ok(Box::new(Container::open(&handle, at, sector, passphrase.as_bytes(), true)?)))?;
        println!("put back, {} bytes written, {:?}", done.written.total(), done.boot);
        Ok(())
    }
}
