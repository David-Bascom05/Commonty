//! A made-up disk of a running Windows, saved while it is written to and put
//! back: a virtual disk in a file, with a boot partition and an NTFS volume.
//! Windows itself attaches what came back and checks it. Needs an
//! administrator, so it runs where COMMONTY_BACKUP_SHADOW is set
#![cfg(windows)]
use commonty_backup::computer::{put_back, save, Computer, SourceDisk};
use commonty_backup::permit::{confirm_skip, shown_size, BootSession, Held, Target};
use commonty_backup::shadow::{disk_of, Shadow, Wanted};
use commonty_backup::snapshot::Source;
use commonty_backup::store::MemStore;
use commonty_backup::usedmap::{FsKind, NoOpener};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;

const MIB: u64 = 1 << 20;
const SIZE: u64 = 600;
// what a virtual disk of a fixed size has behind its bytes
const FOOTER: u64 = 512;

fn diskpart(dir: &Path, script: &str) -> String {
    let at = dir.join("script.txt");
    std::fs::write(&at, script).unwrap();
    let out = Command::new("diskpart").arg("/s").arg(&at).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{script}\n{text}");
    text
}

// a virtual disk that is attached, for as long as this lives
struct Attached<'a>(&'a Path, PathBuf);
impl Drop for Attached<'_> {
    fn drop(&mut self) {
        let script = self.0.join("detach.txt");
        let _ = std::fs::write(&script, format!("select vdisk file=\"{}\"\ndetach vdisk\n", self.1.display()));
        let _ = Command::new("diskpart").arg("/s").arg(&script).output();
    }
}

fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
}

// 0: just made, and not written yet
fn number(p: &Path) -> u64 {
    std::fs::read_to_string(p).unwrap().trim().parse().unwrap_or(0)
}

#[test]
fn a_disk_of_a_running_windows_comes_back_as_it_was_at_one_moment() {
    if std::env::var_os("COMMONTY_BACKUP_SHADOW").is_none() {
        eprintln!("skipped: COMMONTY_BACKUP_SHADOW is not set");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let (from, to) = (dir.join("from.vhd"), dir.join("to.vhd"));
    let (mnt, back) = (dir.join("mnt"), dir.join("back"));
    std::fs::create_dir(&mnt).unwrap();
    std::fs::create_dir(&back).unwrap();
    let source = Attached(dir, from.clone());
    diskpart(dir, &format!(
        "create vdisk file=\"{f}\" maximum={SIZE} type=fixed\nselect vdisk file=\"{f}\"\nattach vdisk\nconvert gpt\ncreate partition efi size=100\nformat quick fs=fat32 label=BOOT\ncreate partition primary\nformat quick fs=ntfs label=made\nassign mount=\"{m}\"\n",
        f = from.display(), m = mnt.display()
    ));

    // much that is there, much that was deleted, and a page file of a kind
    let kept = noise(1, 20 << 20);
    std::fs::write(mnt.join("kept.bin"), &kept).unwrap();
    std::fs::write(mnt.join("gone.bin"), noise(2, 60 << 20)).unwrap();
    std::fs::write(mnt.join("pagefile.sys"), noise(3, 30 << 20)).unwrap();
    for i in 0..200 {
        std::fs::write(mnt.join(format!("small{i}")), noise(100 + i, 3000)).unwrap();
    }
    std::fs::remove_file(mnt.join("gone.bin")).unwrap();

    // a number in one file and then in another, each on the disk before the
    // next, with other files coming and going
    let go = Arc::new(AtomicBool::new(true));
    let (on, at) = (go.clone(), mnt.clone());
    let writer = std::thread::spawn(move || {
        let put = |name: &str, n: u64| {
            let mut f = std::fs::File::create(at.join(name)).unwrap();
            f.write_all(format!("{n:>12}").as_bytes()).unwrap();
            f.sync_all().unwrap();
        };
        let mut n = 0;
        while on.load(SeqCst) {
            n += 1;
            // written beside, so that neither is ever empty
            put(if n % 2 == 0 { "a0" } else { "a1" }, n);
            put(if n % 2 == 0 { "b0" } else { "b1" }, n);
            std::fs::write(at.join(format!("f{}", n % 40)), noise(n, 60_000)).unwrap();
            let _ = std::fs::remove_file(at.join(format!("f{}", (n + 9) % 40)));
        }
        n
    });
    std::thread::sleep(std::time::Duration::from_secs(1));

    let mut store = MemStore::new([7; 32]);
    store.copies = 1;
    let wanted = [Wanted { number: disk_of(&mnt).unwrap(), serial: "from", model: "made up" }];
    let shadow = Shadow::new(&wanted).unwrap();
    // much is written after that moment, and is in no backup
    std::thread::sleep(std::time::Duration::from_secs(2));
    std::fs::write(mnt.join("later.bin"), noise(5, 5 << 20)).unwrap();
    let disk = SourceDisk { serial: "from".into(), model: "made up".into(), sector: 512, dev: &shadow.disks[0] };
    let what = Computer { device: "pc".into(), time: 100, about: Source::default(), disks: vec![disk], not_saved: shadow.left_out.clone() };
    let snap = save(&mut store, "s", what, &mut NoOpener, &|| 1).unwrap();
    drop(shadow);
    go.store(false, SeqCst);
    let last = writer.join().unwrap();
    for v in &snap.volumes {
        println!("{:?} at {}: {}, {} of {} bytes used {}", v.partition, v.start, v.fs.name(), v.used, v.size, v.note);
    }
    println!("uploaded {}, left out {:?}, {last} writes", store.uploaded, shadow_names(&snap));
    assert!(snap.volumes.iter().any(|v| v.fs == FsKind::Ntfs));
    assert!(shadow_names(&snap).contains(&"pagefile.sys".to_string()));
    // neither what was deleted nor the page file
    assert!(store.uploaded < 55 * MIB, "{}", store.uploaded);

    // the source goes first: what comes back has the same ids
    drop(source);
    let mut footer = vec![0; FOOTER as usize];
    let mut f = std::fs::File::open(&from).unwrap();
    f.seek(SeekFrom::End(-(FOOTER as i64))).unwrap();
    f.read_exact(&mut footer).unwrap();
    std::fs::write(&to, vec![0xee; (SIZE * MIB) as usize]).unwrap();
    {
        let boot = BootSession::new();
        let mut held = Held::open(&to, "to", "made up", 512).unwrap();
        let permit = confirm_skip(&boot, &[&held], &[shown_size(SIZE * MIB)]).unwrap().remove(0);
        let mut target = Target::new(&boot, permit, &mut held, &[]).unwrap();
        put_back(&store, &snap, 0, &mut target, &[], true, &mut |_| unreachable!()).unwrap();
    }
    std::fs::File::options().append(true).open(&to).unwrap().write_all(&footer).unwrap();

    let _copy = Attached(dir, to.clone());
    let attached = diskpart(dir, &format!("select vdisk file=\"{}\"\nattach vdisk\nlist partition\n", to.display()));
    // Windows' own partition comes first or last, as it likes: the largest is ours
    let ours = attached.lines().filter(|l| l.contains("Primary")).filter_map(|l| l.split_whitespace().nth(1)?.parse::<u32>().ok()).next_back().unwrap_or_else(|| panic!("{attached}"));
    diskpart(dir, &format!("select vdisk file=\"{}\"\nselect partition {ours}\nassign mount=\"{}\"\n", to.display(), back.display()));

    let check = Command::new("chkdsk").arg(&back).output().unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stdout));
    assert!(std::fs::read(back.join("kept.bin")).unwrap() == kept);
    for i in 0..200 {
        assert!(std::fs::read(back.join(format!("small{i}"))).unwrap() == noise(100 + i, 3000), "small{i}");
    }
    assert!(!back.join("gone.bin").exists() && !back.join("later.bin").exists());
    // there, as long as it was, and empty
    let page = std::fs::read(back.join("pagefile.sys")).unwrap();
    assert!(page.len() == 30 << 20 && page.iter().all(|b| *b == 0));
    // at any one moment the second number is the first, or the one before
    let newest = |n: &str| number(&back.join(format!("{n}0"))).max(number(&back.join(format!("{n}1"))));
    let (a, b) = (newest("a"), newest("b"));
    assert!(b == a || b + 1 == a, "{a} and then {b}");
    assert!(a > 1 && a < last, "{a} of {last}");
}

fn shadow_names(s: &commonty_backup::snapshot::Snapshot) -> Vec<String> {
    s.left_out.iter().map(|(n, _)| String::from_utf8_lossy(n).into_owned()).collect()
}
