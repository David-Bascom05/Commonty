// Restoring a computer from the Commonty USB (device-backups.md, Restoring a
// whole computer). The restore erases the disk it writes to, so it goes in two
// steps that cannot be run as one:
//
//   propose  reads the named disk's identity, plans the restore, and returns
//            the question the member answers: the exact disk (path, model,
//            serial, size), what will be written, and that everything on it
//            is erased
//   go       takes the member's typed answer (the disk's size), makes the
//            erase permit from it, checks that the disk is still the one that
//            was shown, erases it, and runs the plan
//
// Only the named disk is opened for writing, and the disk holding the backup
// can never be it. The machine's own tools (shrinking a filesystem, opening
// LUKS, the boot entry) come in through `Machine`, as the USB's helper
// provides them.

use commonty_backup::permit::{confirm_skip, erase, shown_size, BootSession, DiskIdentity, DiskLayer};
use commonty_backup::restore::{plan, run, AttachedDisk, Disk, RestorePlan, Step, TargetDisk};
use commonty_backup::snapshot::Snapshot;
use commonty_backup::store::BackupStore;
use commonty_backup::{Error, Result};

pub trait Machine: DiskLayer {
    // the disk opened for reading and writing; only `go` calls this, after the erase
    fn open(&mut self, disk: &str) -> Result<Box<dyn Disk + '_>>;
    // the other disks' table ids, to refuse a restore beside the disk the backup came from
    fn attached(&mut self, except: &str) -> Result<Vec<AttachedDisk>>;
    fn memory(&mut self) -> u64;
    fn esp_has_fallback(&mut self, disk: &str) -> bool;
    // a step that is the machine's own to run: shrink, FsCheck, OpenLuks, WriteInner, BootEntry
    fn finish(&mut self, disk: &str, step: &Step, cx: &Context) -> Result<()>;
}

// what a machine step reads: the backup and its chunks, and which of its disks this is
pub struct Context<'a> {
    pub snap: &'a Snapshot,
    pub store: &'a dyn BackupStore,
    pub src_disk: usize,
}

#[derive(Debug)]
pub struct Proposal {
    disk: String,
    src_disk: usize,
    identity: DiskIdentity,
    plan: RestorePlan,
    pub question: String,
}

impl Proposal {
    pub fn disk(&self) -> &str {
        &self.disk
    }
    pub fn identity(&self) -> &DiskIdentity {
        &self.identity
    }
    pub fn plan(&self) -> &RestorePlan {
        &self.plan
    }
}

#[derive(Debug)]
pub struct Done {
    pub steps_finished: usize,
}

// `src_disk`: which disk of the backup; `disk`: the machine's device it goes to
pub fn propose(m: &mut dyn Machine, snap: &Snapshot, src_disk: usize, disk: &str, backup_targets: &[DiskIdentity]) -> Result<Proposal> {
    let identity = m.identity(disk)?;
    if backup_targets.iter().any(|t| t.same_disk(&identity)) {
        return Err(Error::Refused("this disk holds the backup and cannot be restored onto".into()));
    }
    let target = TargetDisk { serial: identity.serial.clone(), model: identity.model.clone(), size: identity.size };
    let attached = m.attached(disk)?;
    let memory = m.memory();
    let fallback = m.esp_has_fallback(disk);
    let plan = plan(snap, src_disk, &target, &attached, memory, fallback)?;
    let question = format!(
        "Restore {} onto {disk} ({}, serial {}, {})?\nEverything on {disk} will be erased. Nothing on any other disk is changed.\nType the size of {disk}, {}, to go on.",
        snap.device,
        identity.model,
        identity.serial,
        shown_size(identity.size),
        shown_size(identity.size)
    );
    Ok(Proposal { disk: disk.into(), src_disk, identity, plan, question })
}

pub fn go(s: &BootSession, m: &mut dyn Machine, store: &dyn BackupStore, snap: &Snapshot, p: &Proposal, typed: &str, backup_targets: &[DiskIdentity]) -> Result<Done> {
    // the typed size is the member's yes, for this disk and this boot only
    let permits = confirm_skip(s, std::slice::from_ref(&p.identity), &[typed.to_string()])?;
    // the erase checks the disk is still the one shown and is not the backup's
    erase(s, m, &p.disk, &permits[0], backup_targets)?;
    let pending = {
        let mut dev = m.open(&p.disk)?;
        run(store, snap, &p.plan, &mut *dev)?
    };
    let mut n = 0;
    let cx = Context { snap, store, src_disk: p.src_disk };
    for step in &pending.steps {
        m.finish(&p.disk, step, &cx)?;
        n += 1;
    }
    Ok(Done { steps_finished: n })
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_backup::bytes::{RangeSet, ReadAt, WriteAt};
    use commonty_backup::image::{write_streams, VolumeImage};
    use commonty_backup::parttable::{crc32, guid_bytes, read_table, ESP_TYPE};
    use commonty_backup::snapshot::{commit, BackupKind, BootEntry, Disk as SrcDisk};
    use commonty_backup::store::MemStore;
    use commonty_backup::usedmap::FsKind;
    use std::collections::HashMap;

    const LINUX: [u8; 16] = guid_bytes("0FC63DAF-8483-4772-8E79-3D69D8477DE4");
    const MIB: u64 = 1 << 20;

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

    // a small GPT disk, as sgdisk would write it; partitions are (first, last, type, guid) in sectors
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

    struct Fake {
        serial: String,
        model: String,
        data: Vec<u8>,
        writes: u64,
    }

    #[derive(Default)]
    struct Pc {
        disks: HashMap<String, Fake>,
        erased: Vec<String>,
        finished: Vec<Step>,
    }

    impl Pc {
        fn add(&mut self, name: &str, serial: &str, data: Vec<u8>) {
            self.disks.insert(name.into(), Fake { serial: serial.into(), model: "Disk".into(), data, writes: 0 });
        }
    }

    struct Open<'a>(&'a mut Fake);
    impl ReadAt for Open<'_> {
        fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.0.data.read_at(off, buf)
        }
        fn size(&self) -> u64 {
            self.0.data.len() as u64
        }
    }
    impl WriteAt for Open<'_> {
        fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
            self.0.writes += 1;
            self.0.data.write_at(off, data)
        }
        fn size(&self) -> u64 {
            self.0.data.len() as u64
        }
    }

    impl DiskLayer for Pc {
        fn identity(&mut self, disk: &str) -> Result<DiskIdentity> {
            let d = self.disks.get(disk).ok_or_else(|| Error::Refused(format!("no disk {disk}")))?;
            DiskIdentity::read(&d.serial, &d.model, &d.data, 512)
        }
        fn erase(&mut self, disk: &str) -> Result<()> {
            let d = self.disks.get_mut(disk).unwrap();
            d.data.iter_mut().for_each(|b| *b = 0);
            d.writes += 1;
            self.erased.push(disk.into());
            Ok(())
        }
    }

    impl Machine for Pc {
        fn open(&mut self, disk: &str) -> Result<Box<dyn Disk + '_>> {
            assert!(self.erased.iter().any(|e| e == disk), "{disk} opened for writing before its erase");
            Ok(Box::new(Open(self.disks.get_mut(disk).unwrap())))
        }
        fn attached(&mut self, except: &str) -> Result<Vec<AttachedDisk>> {
            let mut v = Vec::new();
            for (n, d) in &self.disks {
                if n != except {
                    if let Ok(t) = read_table(&d.data, 512) {
                        v.push(AttachedDisk { name: n.clone(), disk_guid: t.disk_guid });
                    }
                }
            }
            Ok(v)
        }
        fn memory(&mut self) -> u64 {
            8 << 30
        }
        fn esp_has_fallback(&mut self, _: &str) -> bool {
            true
        }
        fn finish(&mut self, _: &str, step: &Step, _: &Context) -> Result<()> {
            self.finished.push(step.clone());
            Ok(())
        }
    }

    // a backup of a 64 MiB disk with an ESP and a data partition, in an in-memory store
    fn backup() -> (Snapshot, MemStore, Vec<u8>) {
        let size = 64 * MIB;
        let mut disk = gpt(size, &[(2048, 4095, ESP_TYPE, [1; 16]), (4096, size / 512 - 34, LINUX, [2; 16])], [9; 16]);
        let table = read_table(&disk, 512).unwrap();
        for p in &table.parts {
            let n = (p.len.min(3 * MIB)) as usize;
            disk[p.start as usize..p.start as usize + n].copy_from_slice(&noise(n, p.index as u64 + 1));
        }
        let mut store = MemStore::new([7; 32]);
        let mut s = Snapshot::new("pc", "t", BackupKind::Computer);
        s.source.disks.push(SrcDisk { serial: "OLD".into(), model: "Old disk".into(), size, table: table.clone() });
        let mut expect = Vec::new();
        for p in &table.parts {
            let part = commonty_backup::bytes::Slice { dev: &disk, start: p.start, len: p.len };
            let used = RangeSet::from_ranges([(0, p.len.min(3 * MIB))]);
            let st = write_streams(&mut store, "s", &part, &used, &[], &[]).unwrap();
            let mut v = VolumeImage::empty(FsKind::Unknown, p.len);
            v.partition = Some(p.index);
            v.guid = p.guid;
            v.start = p.start;
            v.used = used.total();
            v.streams = st.streams;
            v.extents = st.extents;
            v.index = st.index;
            s.volumes.push(v);
            expect.push(used);
        }
        s.source.boot_entries = vec![BootEntry { number: 1, label: "ubuntu".into(), partition: [1; 16], loader: "\\EFI\\ubuntu\\shimx64.efi".into() }];
        s.source.boot_order = vec![1];
        commit(&mut store, "s", &mut s, &commonty_backup::check::Expect { volumes: expect, ..Default::default() }, 1).unwrap();
        (s, store, disk)
    }

    fn pc_with_blank_target(extra: bool) -> Pc {
        let mut pc = Pc::default();
        // a replacement disk with something left on it, and the stick the backup is read from
        let mut old = vec![0u8; (128 * MIB) as usize];
        old[(5 * MIB) as usize..(5 * MIB + 4096) as usize].copy_from_slice(&noise(4096, 77));
        pc.add("/dev/nvme0n1", "NEW1", old);
        let stick = gpt(64 * MIB, &[(2048, 4095, ESP_TYPE, [5; 16])], [4; 16]);
        pc.add("/dev/sda", "STICK", stick);
        if extra {
            pc.add("/dev/nvme1n1", "OTHER", gpt(64 * MIB, &[(2048, 4095, LINUX, [6; 16])], [6; 16]));
        }
        pc
    }

    // what the member types: the size shown for the 128 MiB replacement disk
    fn size() -> String {
        shown_size(128 * MIB)
    }

    fn stick_identity(pc: &mut Pc) -> DiskIdentity {
        pc.identity("/dev/sda").unwrap()
    }

    #[test]
    fn the_question_names_the_exact_disk_and_says_it_is_erased() {
        let (snap, _store, _) = backup();
        let mut pc = pc_with_blank_target(false);
        let stick = stick_identity(&mut pc);
        let p = propose(&mut pc, &snap, 0, "/dev/nvme0n1", &[stick]).unwrap();
        for must in ["/dev/nvme0n1", "NEW1", "Disk", size().as_str(), "erased", "Nothing on any other disk"] {
            assert!(p.question.contains(must), "{must} not in {}", p.question);
        }
        // proposing writes nothing
        assert!(pc.disks.values().all(|d| d.writes == 0) && pc.erased.is_empty());
    }

    #[test]
    fn the_typed_size_restores_onto_that_disk_and_no_other() {
        let (snap, store, source) = backup();
        let mut pc = pc_with_blank_target(true);
        let before: Vec<(String, Vec<u8>)> = ["/dev/sda", "/dev/nvme1n1"].iter().map(|n| (n.to_string(), pc.disks[*n].data.clone())).collect();
        let stick = stick_identity(&mut pc);
        let session = BootSession::new();
        let p = propose(&mut pc, &snap, 0, "/dev/nvme0n1", std::slice::from_ref(&stick)).unwrap();
        let done = go(&session, &mut pc, &store, &snap, &p, &size(), &[stick]).unwrap();
        assert!(done.steps_finished >= 1, "the boot entry is the machine's to make");
        assert!(matches!(pc.finished.last(), Some(Step::BootEntry(_))));
        // the table and both volumes are the backup's
        let got = &pc.disks["/dev/nvme0n1"].data;
        let t = read_table(got, 512).unwrap();
        assert_eq!(t.disk_guid, [9; 16]);
        for p in &snap.source.disks[0].table.parts {
            let n = (p.len.min(3 * MIB)) as usize;
            assert_eq!(&got[p.start as usize..p.start as usize + n], &source[p.start as usize..p.start as usize + n], "partition {}", p.index);
        }
        // what was on the disk before is gone
        assert!(got[(5 * MIB) as usize..(5 * MIB + 4096) as usize].iter().all(|b| *b == 0));
        // every other disk is byte for byte what it was, and was never written
        for (n, data) in before {
            assert_eq!(pc.disks[&n].data, data, "{n} changed");
            assert_eq!(pc.disks[&n].writes, 0, "{n} was written");
        }
        assert_eq!(pc.erased, vec!["/dev/nvme0n1".to_string()]);
    }

    #[test]
    fn a_wrong_size_typed_writes_nothing() {
        let (snap, store, _) = backup();
        let mut pc = pc_with_blank_target(false);
        let stick = stick_identity(&mut pc);
        let p = propose(&mut pc, &snap, 0, "/dev/nvme0n1", std::slice::from_ref(&stick)).unwrap();
        for typed in ["", "yes", "64 MB", "256 GB"] {
            let err = go(&BootSession::new(), &mut pc, &store, &snap, &p, typed, std::slice::from_ref(&stick)).unwrap_err();
            assert!(matches!(err, Error::Refused(_)), "{typed}: {err:?}");
        }
        assert!(pc.erased.is_empty());
        assert!(pc.disks.values().all(|d| d.writes == 0));
    }

    #[test]
    fn a_disk_that_changed_after_it_was_shown_is_not_erased() {
        let (snap, store, _) = backup();
        let mut pc = pc_with_blank_target(false);
        let stick = stick_identity(&mut pc);
        let p = propose(&mut pc, &snap, 0, "/dev/nvme0n1", std::slice::from_ref(&stick)).unwrap();
        // the member swapped the disk (same name, another serial and content) before answering
        pc.add("/dev/nvme0n1", "SWAPPED", vec![9u8; (128 * MIB) as usize]);
        let err = go(&BootSession::new(), &mut pc, &store, &snap, &p, &size(), &[stick]).unwrap_err();
        assert!(matches!(err, Error::Refused(_)), "{err:?}");
        assert!(pc.erased.is_empty());
        assert_eq!(pc.disks["/dev/nvme0n1"].writes, 0);
    }

    #[test]
    fn the_disk_holding_the_backup_is_never_the_target() {
        let (snap, store, _) = backup();
        let mut pc = pc_with_blank_target(false);
        let stick = stick_identity(&mut pc);
        assert!(propose(&mut pc, &snap, 0, "/dev/sda", std::slice::from_ref(&stick)).is_err());
        // and a permit made for another disk cannot be used on it
        let p = propose(&mut pc, &snap, 0, "/dev/nvme0n1", std::slice::from_ref(&stick)).unwrap();
        let mut forged = Proposal { disk: "/dev/sda".into(), src_disk: 0, identity: p.identity.clone(), plan: p.plan.clone(), question: String::new() };
        forged.disk = "/dev/sda".into();
        let err = go(&BootSession::new(), &mut pc, &store, &snap, &forged, &size(), &[stick]).unwrap_err();
        assert!(matches!(err, Error::Refused(_)), "{err:?}");
        assert!(pc.erased.is_empty());
    }

    #[test]
    fn a_restore_beside_the_disk_the_backup_came_from_is_refused() {
        let (snap, _store, source) = backup();
        let mut pc = pc_with_blank_target(false);
        // the original disk is still attached: two disks with one id
        pc.add("/dev/nvme1n1", "ORIG", source);
        let stick = stick_identity(&mut pc);
        let err = propose(&mut pc, &snap, 0, "/dev/nvme0n1", &[stick]).unwrap_err();
        assert!(err.to_string().contains("attached"), "{err}");
    }
}
