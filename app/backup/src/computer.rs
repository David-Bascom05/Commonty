// A whole computer as block images (device-backups.md, Taking an image): each
// disk's partition table is kept, and each partition, each LUKS container's
// content and each LVM physical volume is read through the engine's used-block
// maps into image streams. This reads devices that hold still: the Commonty
// USB's view of an unmounted machine, an LVM snapshot, a Windows shadow copy,
// or an image file. A running Linux filesystem without a block snapshot goes
// through the engine's live rounds (live.rs) before it comes here.
//
// Nothing here writes to a disk: every device is only read.

use crate::progress::Progress;
use crate::store::Sink;
use commonty_backup::bytes::{RangeSet, ReadAt, Slice};
use commonty_backup::check::Expect;
use commonty_backup::image::{write_streams, Layer, VolumeImage};
use commonty_backup::parttable::{read_table, PartitionTable, TableKind};
use commonty_backup::snapshot::{commit, BackupKind, Disk, Snapshot};
use commonty_backup::usedmap::{map_volume, FsKind, Opener, VolumeMap};
use commonty_backup::{Error, Result};
use std::sync::atomic::Ordering::Relaxed;

// a disk to read: its identity as the machine reports it, and its bytes
pub struct DiskSource<'a> {
    pub serial: String,
    pub model: String,
    pub dev: &'a dyn ReadAt,
    pub sector: u32,
}

#[derive(Debug)]
pub struct ComputerOutcome {
    pub snapshot: Snapshot,
    // what the volumes' used blocks add up to
    pub used_bytes: u64,
}

// reads count toward the progress bars, wait while paused and fail once stopped
struct Counting<'a> {
    inner: &'a dyn ReadAt,
    progress: &'a Progress,
}

impl ReadAt for Counting<'_> {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        if !self.progress.wait_go() {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "stopped"));
        }
        self.inner.read_at(off, buf)?;
        self.progress.read.fetch_add(buf.len() as u64, Relaxed);
        self.progress.uploaded.fetch_add(buf.len() as u64, Relaxed);
        Ok(())
    }
    fn size(&self) -> u64 {
        self.inner.size()
    }
}

fn stopped(e: Error) -> Error {
    match e {
        Error::Io(e) if e.kind() == std::io::ErrorKind::Interrupted => Error::Refused("stopped".into()),
        e => e,
    }
}

// a volume map and the maps of what lies inside it, in record order (a LUKS
// container, then its content)
fn used_in_order(vm: &VolumeMap, out: &mut Vec<RangeSet>) {
    out.push(vm.map.used.clone());
    if let Some((_, inner)) = &vm.inner {
        used_in_order(inner, out);
    }
}

fn image_of(vm: &VolumeMap, size: u64) -> VolumeImage {
    let mut v = VolumeImage::empty(vm.map.fs, size);
    v.label = vm.map.label.clone();
    v.fs_uuid = vm.map.uuid.clone();
    v.block = vm.map.block;
    v.used = vm.map.used.total();
    v.lvs = vm.lvs.clone();
    v.note = vm.note.clone();
    v
}

// the volume's streams, and its opened content's, read through `dev`
fn image_volume(store: &mut dyn commonty_backup::BackupStore, session: &str, dev: &dyn ReadAt, vm: &VolumeMap, opener: &mut dyn Opener, progress: &Progress) -> Result<VolumeImage> {
    let counted = Counting { inner: dev, progress };
    let mut v = image_of(vm, dev.size());
    let st = write_streams(store, session, &counted, &vm.map.used, &[], &[]).map_err(stopped)?;
    v.streams = st.streams;
    v.extents = st.extents;
    v.dropped = st.dropped;
    v.index = st.index;
    if let (Some((data_offset, inner_map)), FsKind::Luks(_)) = (&vm.inner, vm.map.fs) {
        let uuid = String::from_utf8_lossy(&vm.map.uuid).into_owned();
        // the member's passphrase opened it once to map it; read through the mapping again
        let Some(opened) = opener.open_luks(&uuid) else {
            return Err(Error::Refused(format!("the encrypted volume {uuid} could not be opened again")));
        };
        let mut inner = image_volume(store, session, &*opened, inner_map, &mut commonty_backup::usedmap::NoOpener, progress)?;
        inner.layer = Layer::LuksContent { data_offset: *data_offset };
        v.inner = Some(Box::new(inner));
    }
    Ok(v)
}

// Backs the disks up as images and commits the backup. The caller has named
// each disk to the member; this only reads them.
#[allow(clippy::too_many_arguments)]
pub fn back_up_computer<S: Sink>(
    store: &mut S,
    device: &str,
    time: u64,
    system: &str,
    disks: &[DiskSource],
    opener: &mut dyn Opener,
    parent: Option<&Snapshot>,
    on_demand: bool,
    progress: &Progress,
) -> Result<ComputerOutcome> {
    progress.set_phase(0);
    struct Found {
        disk: u32,
        part: Option<u32>,
        guid: [u8; 16],
        start: u64,
        len: u64,
        map: VolumeMap,
    }
    let mut snap = Snapshot::new(device, &time.to_string(), BackupKind::Computer);
    snap.source.system = system.into();
    snap.on_demand = on_demand;
    snap.parent = parent.map(|p| p.time.clone());
    let mut found: Vec<Found> = Vec::new();
    for (i, d) in disks.iter().enumerate() {
        let table: PartitionTable = read_table(d.dev, d.sector)?;
        snap.source.disks.push(Disk { serial: d.serial.clone(), model: d.model.clone(), size: d.dev.size(), table: table.clone() });
        // no table: the whole disk is one filesystem (or empty)
        if table.kind == TableKind::None {
            let len = d.dev.size();
            let map = map_volume(d.dev, opener)?;
            found.push(Found { disk: i as u32, part: None, guid: [0; 16], start: 0, len, map });
        }
        for p in &table.parts {
            let slice = Slice { dev: d.dev, start: p.start, len: p.len.min(d.dev.size().saturating_sub(p.start)) };
            let map = map_volume(&slice, opener)?;
            found.push(Found { disk: i as u32, part: Some(p.index), guid: p.guid, start: p.start, len: slice.len, map });
        }
    }
    let mut expect = Vec::new();
    for f in &found {
        used_in_order(&f.map, &mut expect);
    }
    let used_bytes: u64 = expect.iter().map(|r| r.total()).sum();
    progress.read_total.store(used_bytes, Relaxed);
    progress.upload_total.store(used_bytes, Relaxed);
    progress.files_total.store(found.len() as u64, Relaxed);
    progress.set_phase(1);
    let session = store.begin()?;
    let started = crate::now();
    snap.started = started;
    let result = (|| -> Result<()> {
        for f in &found {
            let d = &disks[f.disk as usize];
            let slice = Slice { dev: d.dev, start: f.start, len: f.len };
            let mut v = image_volume(store, &session, &slice, &f.map, opener, progress)?;
            v.disk = f.disk;
            v.partition = f.part;
            v.guid = f.guid;
            v.start = f.start;
            v.size = f.len;
            snap.volumes.push(v);
            progress.files.fetch_add(1, Relaxed);
        }
        Ok(())
    })();
    // a stop keeps the session for a resume: dedup skips what went up
    result?;
    snap.took_secs = crate::now().saturating_sub(started);
    progress.set_phase(2);
    commit(store, &session, &mut snap, &Expect { volumes: expect, ..Default::default() }, crate::now())?;
    Ok(ComputerOutcome { snapshot: snap, used_bytes })
}

// What the machine's own tools write to a disk so that it can be read as one
// moment: an LVM snapshot (metadata of the volume group, and the snapshot's
// room) or a frozen filesystem (FIFREEZE: writes stop for at most 10 seconds,
// nothing is written). Each names the exact volume and is asked before it
// runs: the helper takes a `Consent`, and the only way to make one is a yes
// from `ask`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DiskWrite {
    LvmSnapshot { vg: String, lv: String, device: String, serial: String, bytes: u64 },
    Freeze { mount: String, device: String, serial: String },
}

impl DiskWrite {
    // the question as the member reads it: which volume, on which disk, what is written
    pub fn question(&self) -> String {
        match self {
            DiskWrite::LvmSnapshot { vg, lv, device, serial, bytes } => format!(
                "To back up {vg}/{lv} ({device}, disk {serial}) as it is at one moment, Commonty will create a temporary snapshot of it, using {} of free space in the volume group {vg}, and remove it when the backup ends. Nothing else on the disk is changed. Allow?",
                commonty_backup::permit::shown_size(*bytes)
            ),
            DiskWrite::Freeze { mount, device, serial } => format!(
                "To read {mount} ({device}, disk {serial}) as it is at one moment, Commonty will pause writes to it for at most 10 seconds, up to three times. Nothing is written to the disk. Allow?"
            ),
        }
    }
}

// the member's yes to one write; nothing else makes one
#[derive(Debug)]
pub struct Consent {
    write: DiskWrite,
}

impl Consent {
    pub fn write(&self) -> &DiskWrite {
        &self.write
    }
}

pub trait Asker {
    // shows the question; true only for the member's yes
    fn ask(&mut self, question: &str) -> bool;
}

pub fn ask(a: &mut dyn Asker, w: DiskWrite) -> Result<Consent> {
    if a.ask(&w.question()) {
        Ok(Consent { write: w })
    } else {
        Err(Error::Refused("not allowed".into()))
    }
}

// the room a classic LVM snapshot is given: a tenth of the volume, at least
// 1 GiB; None when the volume group has less free
pub fn lvm_snapshot_bytes(volume: u64, group_free: u64) -> Option<u64> {
    let want = (volume / 10).max(1 << 30);
    (group_free >= want).then_some(want)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemSink;
    use commonty_backup::bytes::FileDev;
    use commonty_backup::image::{read_back, restore_volume};
    use commonty_backup::parttable::{crc32, guid_bytes};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const LINUX_DATA: [u8; 16] = guid_bytes("0FC63DAF-8483-4772-8E79-3D69D8477DE4");
    const MIB: u64 = 1 << 20;

    fn on_path(t: &str) -> bool {
        std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(t).is_file()))
    }

    fn tmp() -> tempfile::TempDir {
        let base = option_env!("CARGO_TARGET_TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        std::fs::create_dir_all(&base).unwrap();
        tempfile::tempdir_in(base).unwrap()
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

    // a small GPT disk image, as sgdisk would write it; partitions are
    // (first sector, last sector, type, guid)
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

    // a disk file with one GPT table and an ext4 partition made by mke2fs on
    // its own image file (no loop devices, nothing mounted)
    fn make_disk(dir: &Path) -> (PathBuf, Vec<(String, Vec<u8>)>) {
        let src = dir.join("src");
        let files = vec![("big.bin".to_string(), noise(900_000, 5)), ("notes/a.txt".to_string(), b"kept\n".to_vec())];
        for (p, d) in &files {
            let p = src.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, d).unwrap();
        }
        let part = dir.join("part.img");
        std::fs::File::create(&part).unwrap().set_len(24 * MIB).unwrap();
        let ok = Command::new("mke2fs").args(["-q", "-F", "-t", "ext4", "-d"]).arg(&src).arg(&part).status().unwrap().success();
        assert!(ok, "mke2fs failed");
        let disk = dir.join("disk.img");
        let size = 32 * MIB;
        let start = MIB;
        let len = 24 * MIB;
        let mut bytes = gpt(size, &[(start / 512, (start + len) / 512 - 1, LINUX_DATA, [9; 16])], [4; 16]);
        bytes[start as usize..(start + len) as usize].copy_from_slice(&std::fs::read(&part).unwrap());
        std::fs::write(&disk, bytes).unwrap();
        (disk, files)
    }

    #[test]
    fn a_disk_file_is_imaged_committed_and_restored_block_for_block() {
        if !on_path("mke2fs") {
            eprintln!("skipped: mke2fs not found; run under `nix shell nixpkgs#e2fsprogs`");
            return;
        }
        let dir = tmp();
        let (disk, _files) = make_disk(dir.path());
        let dev = FileDev::open(&disk).unwrap();
        let mut store = MemSink::new();
        let progress = Progress::default();
        let src = [DiskSource { serial: "SER1".into(), model: "File disk".into(), dev: &dev, sector: 512 }];
        let out = back_up_computer(&mut store, "pc", 1_700_000_000, "Linux", &src, &mut commonty_backup::usedmap::NoOpener, None, true, &progress).unwrap();
        let s = &out.snapshot;
        assert_eq!(s.volumes.len(), 1);
        assert_eq!(s.volumes[0].fs.name(), "ext4");
        assert_eq!(s.source.disks.len(), 1);
        assert_eq!(s.source.disks[0].serial, "SER1");
        assert!(out.used_bytes > 900_000 && out.used_bytes < 8 * MIB, "{}", out.used_bytes);
        // the progress bars ended where the work did
        assert_eq!(progress.read.load(Relaxed), out.used_bytes);
        // committed: the record loads and names its chunks
        let loaded = commonty_backup::snapshot::load(&store.mem, "pc", &s.time).unwrap();
        assert_eq!(&loaded, s);
        // restored onto a second file, every used block equal and the whole read back clean
        let v = &s.volumes[0];
        let out_img = dir.path().join("restored.img");
        std::fs::File::create(&out_img).unwrap().set_len(v.size).unwrap();
        let mut w = FileDev::open_rw(&out_img).unwrap();
        let written = restore_volume(&store.mem, v, &mut w).unwrap();
        let r = FileDev::open(&out_img).unwrap();
        assert!(read_back(&store.mem, v, &r).unwrap().is_empty());
        let part = Slice { dev: &dev, start: v.start, len: v.size };
        for (a, b) in written.iter() {
            let mut at = a;
            while at < b {
                let n = (b - at).min(MIB) as usize;
                assert_eq!(part.read_vec(at, n).unwrap(), r.read_vec(at, n).unwrap(), "block at {at} differs");
                at += n as u64;
            }
        }
        if on_path("e2fsck") {
            assert!(Command::new("e2fsck").arg("-fn").arg(&out_img).status().unwrap().success());
        }
    }

    #[test]
    fn a_stop_ends_the_backup_and_commits_nothing() {
        if !on_path("mke2fs") {
            eprintln!("skipped: mke2fs not found");
            return;
        }
        let dir = tmp();
        let (disk, _) = make_disk(dir.path());
        let dev = FileDev::open(&disk).unwrap();
        let mut store = MemSink::new();
        let progress = Progress::default();
        progress.stop.store(true, Relaxed);
        let src = [DiskSource { serial: "SER1".into(), model: "File disk".into(), dev: &dev, sector: 512 }];
        let err = back_up_computer(&mut store, "pc", 1, "Linux", &src, &mut commonty_backup::usedmap::NoOpener, None, true, &progress).unwrap_err();
        assert!(matches!(&err, Error::Refused(w) if w == "stopped"), "{err:?}");
        assert!(commonty_backup::BackupStore::list_records(&store.mem, "pc").unwrap().is_empty());
    }

    struct Says(bool, Vec<String>);
    impl Asker for Says {
        fn ask(&mut self, q: &str) -> bool {
            self.1.push(q.into());
            self.0
        }
    }

    fn snap_write() -> DiskWrite {
        DiskWrite::LvmSnapshot { vg: "vg0".into(), lv: "root".into(), device: "/dev/mapper/vg0-root".into(), serial: "S123".into(), bytes: 20 << 30 }
    }

    #[test]
    fn a_write_to_a_disk_is_asked_by_name_and_refused_without_a_yes() {
        let mut no = Says(false, vec![]);
        assert!(ask(&mut no, snap_write()).is_err());
        let q = &no.1[0];
        for must in ["vg0/root", "/dev/mapper/vg0-root", "S123", "21 GB"] {
            assert!(q.contains(must), "{must} not in {q}");
        }
        let mut yes = Says(true, vec![]);
        let c = ask(&mut yes, snap_write()).unwrap();
        assert_eq!(c.write(), &snap_write());
        let f = DiskWrite::Freeze { mount: "/home".into(), device: "/dev/nvme0n1p3".into(), serial: "S9".into() };
        let mut yes = Says(true, vec![]);
        ask(&mut yes, f).unwrap();
        assert!(yes.1[0].contains("/home") && yes.1[0].contains("nvme0n1p3") && yes.1[0].contains("Nothing is written"));
    }

    #[test]
    fn a_snapshot_gets_a_tenth_of_the_volume_and_at_least_a_gibibyte() {
        let g = 1u64 << 30;
        assert_eq!(lvm_snapshot_bytes(100 * g, 50 * g), Some(10 * g));
        assert_eq!(lvm_snapshot_bytes(4 * g, 50 * g), Some(g));
        assert_eq!(lvm_snapshot_bytes(100 * g, 9 * g), None);
        assert_eq!(lvm_snapshot_bytes(100 * g, 10 * g), Some(10 * g));
    }

    #[test]
    fn a_disk_with_no_table_is_one_volume_from_its_first_byte() {
        if !on_path("mke2fs") {
            eprintln!("skipped: mke2fs not found");
            return;
        }
        let dir = tmp();
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("f"), noise(200_000, 3)).unwrap();
        let img = dir.path().join("whole.img");
        std::fs::File::create(&img).unwrap().set_len(8 * MIB).unwrap();
        assert!(Command::new("mke2fs").args(["-q", "-F", "-d"]).arg(&src).arg(&img).status().unwrap().success());
        let dev = FileDev::open(&img).unwrap();
        let mut store = MemSink::new();
        let d = [DiskSource { serial: "S".into(), model: "M".into(), dev: &dev, sector: 512 }];
        let out = back_up_computer(&mut store, "pc", 1, "Linux", &d, &mut commonty_backup::usedmap::NoOpener, None, true, &Progress::default()).unwrap();
        let v = &out.snapshot.volumes[0];
        assert_eq!((v.partition, v.start, v.size), (None, 0, 8 * MIB));
        let back = dir.path().join("back.img");
        std::fs::File::create(&back).unwrap().set_len(v.size).unwrap();
        restore_volume(&store.mem, v, &mut FileDev::open_rw(&back).unwrap()).unwrap();
        if on_path("e2fsck") {
            assert!(Command::new("e2fsck").arg("-fn").arg(&back).status().unwrap().success());
        }
    }
}
