// The machine's own tools for a restore from the USB (device-backups.md,
// Restoring a whole computer): shrinking a filesystem onto a smaller disk,
// checking it, opening LUKS to write its content, and making the boot entry.
// They run as commands through a `Runner`, so tests run them on image files or
// record them; nothing here is run on a real disk except by the USB itself,
// after `usb_restore::go` has erased the one disk the member named.
//
// A volume that shrinks is not edited on the disk. It is restored from the
// backup into a scratch file (the USB's memory-backed folder), shrunk and
// checked there, and only then copied to its place on the disk, so a failed
// shrink leaves the disk as the restore wrote it and never half-resized. The
// scratch file has a bound: a volume larger than it is refused with the size
// that is needed. The restored files are plain there, in the memory of the
// machine being restored, and the file is removed as soon as it is copied.

use crate::usb_restore::Context;
use commonty_backup::bytes::{FileDev, ReadAt, WriteAt};
use commonty_backup::image::{read_back, restore_volume};
use commonty_backup::parttable::ESP_TYPE;
use commonty_backup::permit::shown_size;
use commonty_backup::restore::{BootAction, ShrinkTool, Step};
use commonty_backup::usedmap::FsKind;
use commonty_backup::{Error, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub trait Runner {
    // runs a command; `stdin` goes to its input and is never part of the command line
    fn run(&mut self, argv: &[&str], stdin: Option<&[u8]>) -> Result<String>;
}

// the real thing: the command, failing with what it said when it did not succeed
pub struct Process;

impl Runner for Process {
    fn run(&mut self, argv: &[&str], stdin: Option<&[u8]>) -> Result<String> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut c = Command::new(argv[0]);
        c.args(&argv[1..]).stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| Error::Refused(format!("{} could not start: {e}", argv[0])))?;
        if let Some(input) = stdin {
            child.stdin.take().expect("piped").write_all(input)?;
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            return Err(Error::Refused(format!("{} failed: {}", argv[0], String::from_utf8_lossy(&out.stderr).trim())));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

type PartPath = Box<dyn Fn(&str, u32) -> String>;
type Passphrases = Box<dyn FnMut(&str) -> Option<String>>;

struct Staged {
    path: PathBuf,
}

pub struct Tools<R: Runner> {
    pub runner: R,
    // where staged volumes are kept, and the most one may hold
    pub scratch: PathBuf,
    pub scratch_limit: u64,
    // the device of partition `index` of a disk, once the table is written
    pub part_path: PartPath,
    // the device name of an opened LUKS mapping
    pub mapper: Box<dyn Fn(&str) -> PathBuf>,
    // the member's old passphrase for a container, by its UUID
    pub passphrase: Passphrases,
    // where the EFI system partition is mounted to copy a fallback loader
    pub esp_mount: PathBuf,
    staged: HashMap<usize, Staged>,
    table_read: bool,
}

impl<R: Runner> Tools<R> {
    pub fn new(runner: R, scratch: PathBuf, scratch_limit: u64) -> Self {
        Tools {
            runner,
            scratch,
            scratch_limit,
            part_path: Box::new(|d, i| if d.chars().last().is_some_and(|c| c.is_ascii_digit()) { format!("{d}p{}", i + 1) } else { format!("{d}{}", i + 1) }),
            mapper: Box::new(|n| PathBuf::from(format!("/dev/mapper/{n}"))),
            passphrase: Box::new(|_| None),
            esp_mount: PathBuf::from("/run/commonty-esp"),
            staged: HashMap::new(),
            table_read: false,
        }
    }

    fn partition_device(&mut self, disk: &str, index: u32) -> Result<String> {
        // the kernel reads the table the restore wrote once, before any partition is used
        if !self.table_read {
            self.runner.run(&["partprobe", disk], None)?;
            self.runner.run(&["udevadm", "settle"], None)?;
            self.table_read = true;
        }
        Ok((self.part_path)(disk, index))
    }

    fn volume_partition(&self, cx: &Context, volume: usize) -> Result<u32> {
        cx.snap.volumes[volume].partition.ok_or_else(|| Error::Refused("this volume has no partition".into()))
    }

    // the volume as the backup has it, in a scratch file
    fn stage(&mut self, cx: &Context, volume: usize) -> Result<PathBuf> {
        if let Some(s) = self.staged.get(&volume) {
            return Ok(s.path.clone());
        }
        let v = &cx.snap.volumes[volume];
        if v.size > self.scratch_limit {
            return Err(Error::Refused(format!(
                "this volume is {}; the room kept for shrinking is {}. Restore onto a disk of at least {} instead, or free memory.",
                shown_size(v.size),
                shown_size(self.scratch_limit),
                shown_size(cx.snap.source.disks[cx.src_disk].size)
            )));
        }
        std::fs::create_dir_all(&self.scratch)?;
        let path = self.scratch.join(format!("volume-{volume}.img"));
        std::fs::File::create(&path)?.set_len(v.size)?;
        let mut dev = FileDev::open_rw(&path)?;
        restore_volume(cx.store, v, &mut dev)?;
        self.staged.insert(volume, Staged { path: path.clone() });
        Ok(path)
    }

    fn unstage(&mut self, volume: usize) {
        if let Some(s) = self.staged.remove(&volume) {
            let _ = std::fs::remove_file(s.path);
        }
    }

    fn check(&mut self, fs: FsKind, dev: &str) -> Result<()> {
        let argv: Vec<&str> = match fs {
            FsKind::Ext(_) => vec!["e2fsck", "-fn", dev],
            FsKind::Ntfs => vec!["ntfsfix", "--no-action", dev],
            FsKind::Fat(_) => vec!["fsck.fat", "-n", dev],
            FsKind::Btrfs => vec!["btrfs", "check", "--readonly", dev],
            FsKind::Xfs => vec!["xfs_repair", "-n", dev],
            // nothing of ours can say more about the others than the read-back did
            _ => return Ok(()),
        };
        self.runner.run(&argv, None).map(|_| ()).map_err(|e| Error::Refused(format!("the restored filesystem did not check clean: {e}")))
    }

    fn shrink(&mut self, tool: ShrinkTool, dev: &Path, new_len: u64) -> Result<()> {
        let d = dev.to_str().ok_or_else(|| Error::Refused("scratch path".into()))?;
        match tool {
            ShrinkTool::Resize2fs => {
                // resize2fs asks for a check first, in 1 KiB units
                self.runner.run(&["e2fsck", "-fy", d], None)?;
                let size = format!("{}K", new_len / 1024);
                self.runner.run(&["resize2fs", d, &size], None)?;
            }
            ShrinkTool::Ntfsresize => {
                let size = new_len.to_string();
                self.runner.run(&["ntfsresize", "--force", "--no-progress-bar", "--size", &size, d], None)?;
            }
            ShrinkTool::BtrfsResize => {
                // btrfs resizes only mounted; this is the scratch file, never the disk
                let mnt = self.scratch.join("mnt");
                std::fs::create_dir_all(&mnt)?;
                let m = mnt.to_str().ok_or_else(|| Error::Refused("scratch path".into()))?;
                self.runner.run(&["mount", "-o", "loop", d, m], None)?;
                let r = self.runner.run(&["btrfs", "filesystem", "resize", &new_len.to_string(), m], None);
                let u = self.runner.run(&["umount", m], None);
                r?;
                u?;
            }
        }
        std::fs::OpenOptions::new().write(true).open(dev)?.set_len(new_len)?;
        Ok(())
    }

    // the staged, shrunk and checked volume to its place on the disk, then read back
    fn place(&mut self, disk: &str, cx: &Context, volume: usize) -> Result<()> {
        let v = &cx.snap.volumes[volume];
        let Some(s) = self.staged.get(&volume) else { return Ok(()) };
        let path = s.path.clone();
        let len = std::fs::metadata(&path)?.len();
        let src = FileDev::open(&path)?;
        let mut dst = FileDev::open_rw(Path::new(disk))?;
        let mut at = 0;
        while at < len {
            let n = (len - at).min(1 << 20) as usize;
            dst.write_at(v.start + at, &src.read_vec(at, n)?)?;
            at += n as u64;
        }
        let mut at = 0;
        while at < len {
            let n = (len - at).min(1 << 20) as usize;
            if dst.read_vec(v.start + at, n)? != src.read_vec(at, n)? {
                return Err(Error::Refused("the shrunk volume read back different from what was written".into()));
            }
            at += n as u64;
        }
        self.unstage(volume);
        Ok(())
    }

    fn boot_entry(&mut self, disk: &str, cx: &Context, action: &BootAction) -> Result<()> {
        let table = &cx.snap.source.disks[cx.src_disk].table;
        let esp = |g: &[u8; 16]| table.parts.iter().find(|p| p.guid == *g && p.type_guid == ESP_TYPE).map(|p| p.index);
        match action {
            BootAction::Create { label, partition, loader } => {
                let idx = esp(partition).ok_or_else(|| Error::Refused("the boot entry's partition is not on this disk".into()))?;
                // efibootmgr numbers partitions from 1, in the table's slots
                let part = (idx + 1).to_string();
                self.runner.run(&["efibootmgr", "--create", "--disk", disk, "--part", &part, "--label", label, "--loader", loader], None)?;
            }
            BootAction::Fallback { copy_from: None } => {}
            BootAction::Fallback { copy_from: Some(loader) } => {
                let idx = table.parts.iter().find(|p| p.type_guid == ESP_TYPE).map(|p| p.index).ok_or_else(|| Error::Refused("no EFI system partition to put a loader on".into()))?;
                let dev = self.partition_device(disk, idx)?;
                std::fs::create_dir_all(&self.esp_mount)?;
                let m = self.esp_mount.to_str().ok_or_else(|| Error::Refused("mount path".into()))?.to_string();
                self.runner.run(&["mount", &dev, &m], None)?;
                let copied = (|| -> Result<()> {
                    let from = self.esp_mount.join(loader.trim_start_matches('\\').replace('\\', "/"));
                    let to = self.esp_mount.join("EFI/BOOT/BOOTX64.EFI");
                    std::fs::create_dir_all(to.parent().expect("has a parent"))?;
                    std::fs::copy(&from, &to).map_err(|e| Error::Refused(format!("the loader {loader} is not on the restored system partition: {e}")))?;
                    Ok(())
                })();
                let u = self.runner.run(&["umount", &m], None);
                copied?;
                u?;
            }
        }
        Ok(())
    }

    fn open_luks(&mut self, disk: &str, cx: &Context, volume: usize, uuid: &str) -> Result<()> {
        let idx = self.volume_partition(cx, volume)?;
        let dev = self.partition_device(disk, idx)?;
        let Some(pass) = (self.passphrase)(uuid) else {
            return Err(Error::Refused("the passphrase of the encrypted volume was not given".into()));
        };
        let name = format!("commonty-restore-{volume}");
        // the passphrase goes in on the input, never on the command line
        self.runner.run(&["cryptsetup", "open", "--type", "luks", "--key-file", "-", &dev, &name], Some(pass.as_bytes()))?;
        Ok(())
    }

    fn write_inner(&mut self, cx: &Context, volume: usize) -> Result<()> {
        let v = &cx.snap.volumes[volume];
        let inner = v.inner.as_deref().ok_or_else(|| Error::Corrupt("no content inside the encrypted volume".into()))?;
        let name = format!("commonty-restore-{volume}");
        let path = (self.mapper)(&name);
        let wrote = (|| -> Result<()> {
            let mut dev = FileDev::open_rw(&path)?;
            restore_volume(cx.store, inner, &mut dev)?;
            let bad = read_back(cx.store, inner, &FileDev::open(&path)?)?;
            if !bad.is_empty() {
                return Err(Error::Refused(format!("{} chunks of the encrypted volume read back different", bad.len())));
            }
            Ok(())
        })();
        // closed whatever happened: a mapping left open holds the disk
        let closed = self.runner.run(&["cryptsetup", "close", &name], None);
        wrote?;
        closed?;
        Ok(())
    }
}

impl<R: Runner> Tools<R> {
    pub fn run_step(&mut self, disk: &str, step: &Step, cx: &Context) -> Result<()> {
        match step {
            // a shrinking volume is staged when it is shrunk, whatever the disk holds
            Step::WriteVolume { .. } | Step::ReadBack { .. } => Ok(()),
            Step::Shrink { volume, tool, new_len } => {
                let path = self.stage(cx, *volume)?;
                let r = self.shrink(*tool, &path, *new_len);
                if r.is_err() {
                    self.unstage(*volume);
                }
                r
            }
            Step::FsCheck { volume, fs } => {
                let Some(s) = self.staged.get(volume) else {
                    // a volume that was not shrunk: checked where it is
                    let idx = self.volume_partition(cx, *volume)?;
                    let dev = self.partition_device(disk, idx)?;
                    return self.check(*fs, &dev);
                };
                let path = s.path.to_str().ok_or_else(|| Error::Refused("scratch path".into()))?.to_string();
                let r = self.check(*fs, &path).and_then(|_| self.place(disk, cx, *volume));
                if r.is_err() {
                    self.unstage(*volume);
                }
                r
            }
            Step::OpenLuks { volume, uuid } => self.open_luks(disk, cx, *volume, uuid),
            Step::WriteInner { volume } => self.write_inner(cx, *volume),
            Step::BootEntry(a) => self.boot_entry(disk, cx, a),
            Step::WriteTable { .. } => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usb_restore::Context;
    use commonty_backup::bytes::RangeSet;
    use commonty_backup::image::{write_streams, Layer, VolumeImage};
    use commonty_backup::parttable::{crc32, guid_bytes, read_table};
    use commonty_backup::snapshot::{commit, BackupKind, BootEntry, Disk as SrcDisk, Snapshot};
    use commonty_backup::store::MemStore;
    use std::cell::RefCell;
    use std::rc::Rc;

    const LINUX: [u8; 16] = guid_bytes("0FC63DAF-8483-4772-8E79-3D69D8477DE4");
    const MIB: u64 = 1 << 20;

    fn tmp() -> tempfile::TempDir {
        let base = option_env!("CARGO_TARGET_TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        std::fs::create_dir_all(&base).unwrap();
        tempfile::tempdir_in(base).unwrap()
    }

    fn on_path(t: &str) -> bool {
        std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(t).is_file()))
    }

    fn noise(n: usize, seed: u64) -> Vec<u8> {
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect()
    }

    fn gpt(size: u64, parts: &[(u64, u64, [u8; 16], [u8; 16])], disk_guid: [u8; 16]) -> Vec<u8> {
        let ss = 512u64;
        let mut d = vec![0u8; size as usize];
        let last = size / ss - 1;
        d[446 + 4] = 0xee;
        d[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
        d[446 + 12..446 + 16].copy_from_slice(&(last as u32).to_le_bytes());
        d[510] = 0x55;
        d[511] = 0xaa;
        let mut entries = vec![0u8; 128 * 128];
        for (i, (first, lastp, t, g)) in parts.iter().enumerate() {
            let e = &mut entries[i * 128..(i + 1) * 128];
            e[0..16].copy_from_slice(t);
            e[16..32].copy_from_slice(g);
            e[32..40].copy_from_slice(&first.to_le_bytes());
            e[40..48].copy_from_slice(&lastp.to_le_bytes());
            e[56] = b'p';
        }
        let ecrc = crc32(&entries);
        let header = |my: u64, alt: u64, elba: u64| {
            let mut h = vec![0u8; 92];
            h[0..8].copy_from_slice(b"EFI PART");
            h[8..12].copy_from_slice(&0x10000u32.to_le_bytes());
            h[12..16].copy_from_slice(&92u32.to_le_bytes());
            h[24..32].copy_from_slice(&my.to_le_bytes());
            h[32..40].copy_from_slice(&alt.to_le_bytes());
            h[40..48].copy_from_slice(&34u64.to_le_bytes());
            h[48..56].copy_from_slice(&(last - 33).to_le_bytes());
            h[56..72].copy_from_slice(&disk_guid);
            h[72..80].copy_from_slice(&elba.to_le_bytes());
            h[80..84].copy_from_slice(&128u32.to_le_bytes());
            h[84..88].copy_from_slice(&128u32.to_le_bytes());
            h[88..92].copy_from_slice(&ecrc.to_le_bytes());
            let c = crc32(&h);
            h[16..20].copy_from_slice(&c.to_le_bytes());
            h
        };
        d[512..604].copy_from_slice(&header(1, last, 2));
        d[1024..1024 + entries.len()].copy_from_slice(&entries);
        let bo = ((last - 32) * ss) as usize;
        d[bo..bo + entries.len()].copy_from_slice(&entries);
        let ho = (last * ss) as usize;
        d[ho..ho + 92].copy_from_slice(&header(last, 1, last - 32));
        d
    }

    // a runner that records every command (and what went to the input), and
    // can stand in for one, so a test sees exactly what would be run
    type Call = (Vec<String>, Option<Vec<u8>>);

    #[derive(Clone, Default)]
    struct Rec(Rc<RefCell<Vec<Call>>>);

    impl Runner for Rec {
        fn run(&mut self, argv: &[&str], stdin: Option<&[u8]>) -> Result<String> {
            self.0.borrow_mut().push((argv.iter().map(|s| s.to_string()).collect(), stdin.map(|b| b.to_vec())));
            Ok(String::new())
        }
    }

    impl Rec {
        fn names(&self) -> Vec<String> {
            self.0.borrow().iter().map(|(a, _)| a[0].clone()).collect()
        }
        fn find(&self, prog: &str) -> Vec<Vec<String>> {
            self.0.borrow().iter().filter(|(a, _)| a[0] == prog).map(|(a, _)| a.clone()).collect()
        }
    }

    // real e2fsprogs on the scratch files, everything else recorded
    #[derive(Clone)]
    struct Hybrid(Rec);
    impl Runner for Hybrid {
        fn run(&mut self, argv: &[&str], stdin: Option<&[u8]>) -> Result<String> {
            self.0.run(argv, stdin)?;
            if matches!(argv[0], "e2fsck" | "resize2fs") {
                Process.run(argv, stdin)
            } else {
                Ok(String::new())
            }
        }
    }

    // a backup of a disk with an ESP (partition 0) and an ext4 partition (1)
    // made by mke2fs, whose used blocks reach the end of the partition
    fn ext4_backup(dir: &Path) -> (Snapshot, MemStore) {
        ext4_backup_with(dir, &[])
    }

    fn ext4_backup_with(dir: &Path, extra: &[&str]) -> (Snapshot, MemStore) {
        let src = dir.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("big.bin"), noise(1_500_000, 8)).unwrap();
        std::fs::write(src.join("small.txt"), b"hello\n").unwrap();
        let part = dir.join("p.img");
        let plen = 40 * MIB;
        std::fs::File::create(&part).unwrap().set_len(plen).unwrap();
        assert!(std::process::Command::new("mke2fs").args(["-q", "-F", "-t", "ext4"]).args(extra).arg("-d").arg(&src).arg(&part).status().unwrap().success());
        let size = 64 * MIB;
        let esp_len = 2 * MIB;
        let first = 2048u64;
        let p2 = first + esp_len / 512;
        let mut disk = gpt(size, &[(first, p2 - 1, ESP_TYPE, [1; 16]), (p2, p2 + plen / 512 - 1, LINUX, [2; 16])], [9; 16]);
        disk[(p2 * 512) as usize..(p2 * 512 + plen) as usize].copy_from_slice(&std::fs::read(&part).unwrap());
        let table = read_table(&disk, 512).unwrap();
        let mut store = MemStore::new([7; 32]);
        let mut s = Snapshot::new("pc", "t", BackupKind::Computer);
        s.source.disks.push(SrcDisk { serial: "OLD".into(), model: "Old".into(), size, table: table.clone() });
        let mut expect = Vec::new();
        for p in &table.parts {
            let sl = commonty_backup::bytes::Slice { dev: &disk, start: p.start, len: p.len };
            let map = commonty_backup::usedmap::used_map(&sl).unwrap_or_else(|_| commonty_backup::usedmap::UsedMap { fs: FsKind::Unknown, block: 4096, size: p.len, used: RangeSet::from_ranges([(0, 4096)]), label: String::new(), uuid: vec![] });
            let st = write_streams(&mut store, "s", &sl, &map.used, &[], &[]).unwrap();
            let mut v = VolumeImage::empty(map.fs, p.len);
            v.partition = Some(p.index);
            v.guid = p.guid;
            v.start = p.start;
            v.used = map.used.total();
            v.streams = st.streams;
            v.extents = st.extents;
            v.index = st.index;
            s.volumes.push(v);
            expect.push(map.used);
        }
        s.source.boot_entries = vec![BootEntry { number: 1, label: "ubuntu".into(), partition: [1; 16], loader: "\\EFI\\ubuntu\\shimx64.efi".into() }];
        s.source.boot_order = vec![1];
        commit(&mut store, "s", &mut s, &commonty_backup::check::Expect { volumes: expect, ..Default::default() }, 1).unwrap();
        (s, store)
    }

    fn cx<'a>(s: &'a Snapshot, st: &'a MemStore) -> Context<'a> {
        Context { snap: s, store: st, src_disk: 0 }
    }

    #[test]
    fn a_volume_is_shrunk_checked_in_scratch_and_only_then_put_on_the_disk() {
        if !(on_path("mke2fs") && on_path("resize2fs") && on_path("e2fsck")) {
            eprintln!("skipped: e2fsprogs not found");
            return;
        }
        let dir = tmp();
        let (snap, store) = ext4_backup(dir.path());
        let v = &snap.volumes[1];
        // the disk the volume goes on, as the restore left it: nothing of this volume yet
        let target = dir.path().join("target.img");
        std::fs::File::create(&target).unwrap().set_len(48 * MIB).unwrap();
        let new_len = 24 * MIB;
        let rec = Rec::default();
        let mut t = Tools::new(Hybrid(rec.clone()), dir.path().join("scratch"), 64 * MIB);
        let c = cx(&snap, &store);
        let d = target.to_str().unwrap();
        for step in [
            Step::WriteVolume { volume: 1, start: v.start, len: v.size, overflow: MIB },
            Step::ReadBack { volume: 1 },
            Step::Shrink { volume: 1, tool: ShrinkTool::Resize2fs, new_len },
            Step::FsCheck { volume: 1, fs: v.fs },
        ] {
            t.run_step(d, &step, &c).unwrap();
        }
        // the order of the commands: check, then resize, then the check of the result
        assert_eq!(rec.names(), ["e2fsck", "resize2fs", "e2fsck"]);
        assert_eq!(rec.find("resize2fs")[0][2], format!("{}K", new_len / 1024));
        // its place on the disk holds a filesystem that checks clean at the new size
        let place = dir.path().join("placed.img");
        let mut got = FileDev::open(&target).unwrap().read_vec(v.start, new_len as usize).unwrap();
        got.truncate(new_len as usize);
        std::fs::write(&place, &got).unwrap();
        assert!(std::process::Command::new("e2fsck").arg("-fn").arg(&place).status().unwrap().success());
        // and the scratch file is gone
        assert!(!dir.path().join("scratch/volume-1.img").exists());
        // the files are still in it
        let out = std::process::Command::new("debugfs").args(["-R", "cat /small.txt"]).arg(&place).output().unwrap();
        assert_eq!(out.stdout, b"hello\n");
    }

    #[test]
    fn a_volume_larger_than_the_room_for_shrinking_is_refused_with_what_is_needed() {
        if !on_path("mke2fs") {
            return;
        }
        let dir = tmp();
        let (snap, store) = ext4_backup(dir.path());
        let mut t = Tools::new(Rec::default(), dir.path().join("scratch"), 8 * MIB);
        let err = t.run_step("/dev/null", &Step::Shrink { volume: 1, tool: ShrinkTool::Resize2fs, new_len: 24 * MIB }, &cx(&snap, &store)).unwrap_err();
        let w = err.to_string();
        assert!(w.contains("room kept for shrinking") && w.contains("at least"), "{w}");
        // nothing was created and no tool ran
        assert!(!dir.path().join("scratch").exists());
        assert!(t.runner.names().is_empty());
    }

    #[test]
    fn a_failed_shrink_leaves_the_disk_untouched_and_no_scratch() {
        if !on_path("mke2fs") {
            return;
        }
        struct Fails(Rec);
        impl Runner for Fails {
            fn run(&mut self, argv: &[&str], stdin: Option<&[u8]>) -> Result<String> {
                self.0.run(argv, stdin)?;
                if argv[0] == "resize2fs" {
                    return Err(Error::Refused("resize2fs failed: no room".into()));
                }
                Ok(String::new())
            }
        }
        let dir = tmp();
        let (snap, store) = ext4_backup(dir.path());
        let target = dir.path().join("target.img");
        std::fs::write(&target, vec![0x5a; (48 * MIB) as usize]).unwrap();
        let mut t = Tools::new(Fails(Rec::default()), dir.path().join("scratch"), 64 * MIB);
        let c = cx(&snap, &store);
        assert!(t.run_step(target.to_str().unwrap(), &Step::Shrink { volume: 1, tool: ShrinkTool::Resize2fs, new_len: 24 * MIB }, &c).is_err());
        assert!(std::fs::read(&target).unwrap().iter().all(|b| *b == 0x5a), "the disk was written");
        assert!(!dir.path().join("scratch/volume-1.img").exists());
    }

    #[test]
    fn each_filesystem_is_shrunk_and_checked_by_its_own_tool() {
        let dir = tmp();
        let (snap, store) = if on_path("mke2fs") { ext4_backup(dir.path()) } else { return };
        let c = cx(&snap, &store);
        for (tool, fs, want) in [
            (ShrinkTool::Ntfsresize, FsKind::Ntfs, vec!["ntfsresize", "ntfsfix"]),
            (ShrinkTool::BtrfsResize, FsKind::Btrfs, vec!["mount", "btrfs", "umount", "btrfs"]),
            (ShrinkTool::Resize2fs, FsKind::Ext(4), vec!["e2fsck", "resize2fs", "e2fsck"]),
        ] {
            let target = dir.path().join("t.img");
            std::fs::File::create(&target).unwrap().set_len(48 * MIB).unwrap();
            let rec = Rec::default();
            let mut t = Tools::new(rec.clone(), dir.path().join("sc"), 64 * MIB);
            t.run_step(target.to_str().unwrap(), &Step::Shrink { volume: 1, tool, new_len: 24 * MIB }, &c).unwrap();
            t.run_step(target.to_str().unwrap(), &Step::FsCheck { volume: 1, fs }, &c).unwrap();
            assert_eq!(rec.names(), want, "{tool:?}");
            if tool == ShrinkTool::Ntfsresize {
                assert_eq!(rec.find("ntfsresize")[0][4], (24 * MIB).to_string());
            }
        }
    }

    #[test]
    fn the_boot_entry_is_made_on_the_esp_by_efibootmgr_or_a_fallback_loader_is_copied() {
        let dir = tmp();
        let (snap, store) = if on_path("mke2fs") { ext4_backup(dir.path()) } else { return };
        let c = cx(&snap, &store);
        let rec = Rec::default();
        let mut t = Tools::new(rec.clone(), dir.path().join("sc"), MIB);
        t.run_step("/dev/nvme0n1", &Step::BootEntry(BootAction::Create { label: "ubuntu".into(), partition: [1; 16], loader: "\\EFI\\ubuntu\\shimx64.efi".into() }), &c).unwrap();
        assert_eq!(rec.find("efibootmgr")[0], ["efibootmgr", "--create", "--disk", "/dev/nvme0n1", "--part", "1", "--label", "ubuntu", "--loader", "\\EFI\\ubuntu\\shimx64.efi"]);
        // an entry whose partition is not on this disk is not made
        assert!(t.run_step("/dev/nvme0n1", &Step::BootEntry(BootAction::Create { label: "x".into(), partition: [7; 16], loader: "\\x".into() }), &c).is_err());
        // a fallback loader is copied from the restored system partition to the firmware's path
        t.esp_mount = dir.path().join("esp");
        std::fs::create_dir_all(t.esp_mount.join("EFI/ubuntu")).unwrap();
        std::fs::write(t.esp_mount.join("EFI/ubuntu/shimx64.efi"), b"loader").unwrap();
        t.run_step("/dev/nvme0n1", &Step::BootEntry(BootAction::Fallback { copy_from: Some("\\EFI\\ubuntu\\shimx64.efi".into()) }), &c).unwrap();
        assert_eq!(std::fs::read(t.esp_mount.join("EFI/BOOT/BOOTX64.EFI")).unwrap(), b"loader");
        let names = rec.names();
        let m = names.iter().position(|n| n == "mount").unwrap();
        assert_eq!(&names[m..], ["mount", "umount"]);
        // nothing to copy when the fallback is already there
        let before = rec.names().len();
        t.run_step("/dev/nvme0n1", &Step::BootEntry(BootAction::Fallback { copy_from: None }), &c).unwrap();
        assert_eq!(rec.names().len(), before);
    }

    #[test]
    fn a_luks_volumes_content_is_written_through_the_mapping_with_the_passphrase_on_the_input_only() {
        let dir = tmp();
        let (mut snap, mut store) = if on_path("mke2fs") { ext4_backup(dir.path()) } else { return };
        // volume 1 becomes a LUKS container whose content is volume 1's old content
        let mut inner = snap.volumes[1].clone();
        inner.layer = Layer::LuksContent { data_offset: 16 * MIB };
        inner.partition = None;
        let mut outer = VolumeImage::empty(FsKind::Luks(2), snap.volumes[1].size);
        outer.partition = Some(1);
        outer.start = snap.volumes[1].start;
        outer.fs_uuid = b"1111-2222".to_vec();
        outer.inner = Some(Box::new(inner.clone()));
        snap.volumes[1] = outer;
        let _ = &mut store;
        let mapped = dir.path().join("mapped.img");
        std::fs::File::create(&mapped).unwrap().set_len(inner.size).unwrap();
        let rec = Rec::default();
        let mut t = Tools::new(rec.clone(), dir.path().join("sc"), MIB);
        let m = mapped.clone();
        t.mapper = Box::new(move |_| m.clone());
        t.passphrase = Box::new(|u| (u == "1111-2222").then(|| "old secret".to_string()));
        let c = cx(&snap, &store);
        t.run_step("/dev/nvme0n1", &Step::OpenLuks { volume: 1, uuid: "1111-2222".into() }, &c).unwrap();
        t.run_step("/dev/nvme0n1", &Step::WriteInner { volume: 1 }, &c).unwrap();
        let (args, input) = rec.0.borrow().iter().find(|(a, _)| a[0] == "cryptsetup").cloned().unwrap();
        assert_eq!(input.as_deref(), Some(&b"old secret"[..]));
        assert!(args.iter().all(|a| !a.contains("secret")), "{args:?}");
        assert!(args.contains(&"/dev/nvme0n1p2".to_string()));
        // the table is read once, before the partition is used, and the mapping is closed after
        let names = rec.names();
        assert_eq!(names, ["partprobe", "udevadm", "cryptsetup", "cryptsetup"]);
        assert_eq!(rec.find("cryptsetup")[1][1], "close");
        // the content is the backup's, block for block
        let got = std::fs::read(&mapped).unwrap();
        let want = {
            let mut w = vec![0u8; inner.size as usize];
            restore_volume(&store, &inner, &mut w).unwrap();
            w
        };
        assert_eq!(got, want);
        // no passphrase, no open
        t.passphrase = Box::new(|_| None);
        assert!(t.run_step("/dev/nvme0n1", &Step::OpenLuks { volume: 1, uuid: "1111-2222".into() }, &c).is_err());
    }

    #[test]
    fn a_shrinking_restore_runs_and_leaves_the_volumes_write_and_read_back_to_the_machine() {
        if !on_path("mke2fs") {
            return;
        }
        let dir = tmp();
        // groups of 16 MiB without flex_bg: the last group's own metadata lies past the new end
        let (snap, store) = ext4_backup_with(dir.path(), &["-b", "4096", "-g", "4096", "-O", "^flex_bg,^resize_inode"]);
        // a smaller disk: the data partition cannot keep its size
        let target = commonty_backup::restore::TargetDisk { serial: "T".into(), model: "M".into(), size: 32 * MIB };
        let plan = commonty_backup::restore::plan(&snap, 0, &target, &[], 8 << 30, true).unwrap();
        assert!(plan.overflow > 0, "the test needs blocks past the new end");
        let mut disk = vec![0u8; (32 * MIB) as usize];
        // the used blocks of this volume reach its end, so what lies past the new end overflows
        let pending = commonty_backup::restore::run(&store, &snap, &plan, &mut disk).unwrap();
        let steps: Vec<&Step> = pending.steps.iter().collect();
        assert!(steps.iter().any(|s| matches!(s, Step::ReadBack { volume: 1 })) == steps.iter().any(|s| matches!(s, Step::WriteVolume { volume: 1, overflow, .. } if *overflow > 0)));
        assert!(steps.iter().any(|s| matches!(s, Step::Shrink { volume: 1, .. })));
        // the table of the smaller disk is on it
        assert_eq!(read_table(&disk, 512).unwrap().parts.len(), 2);
    }
}
