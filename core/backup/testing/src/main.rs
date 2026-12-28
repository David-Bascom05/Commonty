//! Tests only: the backup engine by hand, on the made-up disks of a virtual
//! machine (tests/backup).
//!
//! - `busy DISK`: "free", or why it may not be written over
//! - `hold DISK`: holds it as a restore does, until its input ends
//! - `copy FROM TO [PASSPHRASE]`: saves FROM, opening its encrypted partitions
//!   with PASSPHRASE, asks whether FROM could be erased, and puts it back onto
//!   TO, whose erase is agreed to here. Both are held all the while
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
    use commonty_backup::permit::{check_storage, confirm_skip, shown_size, BootSession, Handle, Held, Target};
    use commonty_backup::snapshot::Source;
    use commonty_backup::store::MemStore;
    use commonty_backup::usedmap::{Opener, Place};
    use commonty_backup::{Error, Result};
    use std::path::Path;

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
            _ => return Err(Error::Refused("busy DISK, hold DISK, or copy FROM TO [PASSPHRASE]".into())),
        }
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

        let mut held = Held::open(Path::new(to), "to", "made up", sector(to))?;
        let (handle, sector) = (held.handle()?, held.sector());
        let permit = confirm_skip(&boot, &[&held], &[shown_size(held.size())])?.remove(0);
        let mut target = Target::new(&boot, permit, &mut held, &[])?;
        let done = put_back(&store, &snap, 0, &mut target, &[], true, &mut |at| Ok(Box::new(Container::open(&handle, at, sector, passphrase.as_bytes(), true)?)))?;
        println!("put back, {} bytes written, {:?}", done.written.total(), done.boot);
        Ok(())
    }
}
