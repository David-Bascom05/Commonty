//! A computer's disks saved whole, and one put back: the one way in for the
//! app, the USB and the box installer (docs/design/device-backups.md, Taking an
//! image, Restoring a computer).
//!
//! - `save`: every disk given, with its partition table, each partition by its
//!   filesystem's used blocks, a LUKS container's content through its opened
//!   mapping, and what lies outside every partition. Commits the backup, or
//!   makes none.
//! - `put_back`: one disk of a backup onto a disk of the same size or larger,
//!   everything read back from it. The disk comes as a `permit::Target`, so
//!   there is no way here to a disk without a permit for it.
//!
//! **The disks must hold still while they are read**: a frozen point, or a
//! system started from elsewhere. `save` only notices a change at a disk's
//! edges and at each partition's start, where a filesystem in use writes, and
//! then saves nothing.
//!
//! Not here: files of an image by name (its index needs a walk of each
//! filesystem), files left out by name (the page file), and a smaller disk,
//! which `restore` plans and whose shrinking is its caller's.
use crate::bytes::{RangeSet, ReadAt, Slice};
use crate::check::Expect;
use crate::image::{read_back, restore_volume, write_streams, Layer, VolumeImage};
use crate::parttable::{read_table, PartitionTable, TableKind};
use crate::permit::{Disk, DiskIdentity, Target};
use crate::restore::{plan, run, AttachedDisk, BootAction, Step, TargetDisk, Window};
use crate::snapshot::{self, commit, BackupKind, Snapshot, Source};
use crate::store::BackupStore;
use crate::usedmap::{by_content, everything, map_volume, FsKind, Opener, UsedMap, VolumeMap};
use crate::{Error, Result};

/// A disk to save, held still
pub struct SourceDisk<'a> {
    pub serial: String,
    pub model: String,
    // bytes in a sector, as the disk says
    pub sector: u32,
    pub dev: &'a dyn ReadAt,
}

/// What `save` saves, and as what: a backup of `device`, taken at `time`
/// (seconds since 1970)
pub struct Computer<'a> {
    pub device: String,
    pub time: u64,
    /// the system and the firmware's boot entries, with no disks: those are
    /// filled in
    pub about: Source,
    pub disks: Vec<SourceDisk<'a>>,
}

/// A part of a disk that a backup has as one volume: a partition, or what lies
/// between them (no index, though the disk has a table)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Region {
    pub partition: Option<u32>,
    pub start: u64,
    pub len: u64,
}

// at each end of a stretch outside every partition, zeros are kept as such:
// there the mark of an old disk array would lie, on the disk restored onto
const EDGE: u64 = 1 << 20;

/// Every byte of a disk but those of its table (`PartitionTable::raw`), which
/// a backup has apart
pub fn regions(t: &PartitionTable, size: u64) -> Vec<Region> {
    if t.parts.is_empty() && t.raw.is_empty() {
        return vec![Region { partition: None, start: 0, len: size }];
    }
    let mut rest = RangeSet::from_ranges([(0, size)]);
    for (o, b) in &t.raw {
        rest.remove(*o, *o + b.len() as u64);
    }
    let mut out = Vec::new();
    for p in &t.parts {
        rest.remove(p.start, p.start + p.len);
        out.push(Region { partition: Some(p.index), start: p.start, len: p.len });
    }
    out.extend(rest.iter().map(|(a, b)| Region { partition: None, start: a, len: b - a }));
    out.sort_by_key(|r| (r.start, r.partition));
    out
}

/// A disk's table as a backup goes by it. One that does not read well, or
/// that names what is not on the disk (the start of a filesystem without a
/// table can look like one), is none: the disk is one volume then
pub fn table_of(dev: &dyn ReadAt, sector: u32) -> Result<(PartitionTable, String)> {
    let size = dev.size();
    let none = |why: &str| (PartitionTable { kind: TableKind::None, sector, disk_size: size, disk_guid: [0; 16], parts: vec![], raw: vec![] }, why.to_string());
    match read_table(dev, sector) {
        Ok(t) if t.parts.iter().any(|p| p.len == 0 || p.start.checked_add(p.len).is_none_or(|e| e > size)) => Ok(none("its partition table names what is not on the disk")),
        Ok(t) => Ok((t, String::new())),
        Err(Error::Corrupt(why)) => Ok(none(&format!("its partition table does not read well ({why})"))),
        // a table that points past the end; a disk that cannot be read is no such thing
        Err(Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::InvalidInput) => Ok(none("its partition table points past the disk's end")),
        Err(e) => Err(e),
    }
}

/// What of a region is to be kept
pub fn map_region(r: &Region, table: &PartitionTable, dev: &dyn ReadAt, opener: &mut dyn Opener) -> Result<VolumeMap> {
    if r.partition.is_some() || table.kind == TableKind::None {
        return map_volume(dev, opener);
    }
    let (used, all) = by_content(dev, &RangeSet::from_ranges([(0, r.len)]), 4096)?;
    let mut zeros = all.intersect(0, EDGE);
    zeros.union(&all.intersect(r.len.saturating_sub(EDGE), r.len));
    let mut map = UsedMap::plain(FsKind::Unknown, r.len, used);
    map.zeros = zeros;
    map.note = "outside every partition".into();
    Ok(VolumeMap { note: map.note.clone(), map, inner: None, lvs: vec![] })
}

fn image_of(store: &mut dyn BackupStore, session: &str, dev: &dyn ReadAt, m: &VolumeMap) -> Result<VolumeImage> {
    let s = write_streams(store, session, dev, &m.map, &[], &[])?;
    let mut v = VolumeImage::empty(m.map.fs, dev.size());
    v.label = m.map.label.clone();
    v.fs_uuid = m.map.uuid.clone();
    v.block = m.map.block;
    v.used = m.map.used.total();
    v.lvs = m.lvs.clone();
    v.note = m.note.clone();
    (v.streams, v.extents, v.dropped, v.index) = (s.streams, s.extents, s.dropped, s.index);
    Ok(v)
}

/// Saves the disks as one backup and commits it. `now`: the clock, in seconds
/// since 1970
pub fn save(store: &mut dyn BackupStore, session: &str, what: Computer, opener: &mut dyn Opener, now: &dyn Fn() -> u64) -> Result<Snapshot> {
    let Computer { device, time, about, disks } = what;
    if disks.is_empty() || disks.iter().any(|d| d.dev.size() == 0) {
        return Err(Error::Refused("no disk to back up".into()));
    }
    let mut snap = Snapshot::new(&device, &time.to_string(), BackupKind::Computer);
    snap.started = now();
    snap.source = about;
    snap.source.disks.clear();
    let mut expect = Expect::default();
    for (at, d) in disks.iter().enumerate() {
        let is = || DiskIdentity::read(&d.serial, &d.model, d.dev, d.sector);
        let before = is()?;
        let (table, why) = table_of(d.dev, d.sector)?;
        for r in regions(&table, d.dev.size()) {
            let dev = Slice { dev: d.dev, start: r.start, len: r.len };
            // of a disk whose table was not understood, all of it
            let m = if why.is_empty() {
                map_region(&r, &table, &dev, opener)?
            } else {
                let map = everything(&dev, FsKind::Unknown, &why)?;
                VolumeMap { note: map.note.clone(), map, inner: None, lvs: vec![] }
            };
            let mut v = image_of(store, session, &dev, &m)?;
            (v.disk, v.partition, v.start) = (at as u32, r.partition, r.start);
            v.guid = table.parts.iter().find(|p| Some(p.index) == r.partition).map_or([0; 16], |p| p.guid);
            expect.volumes.push(m.map.used.clone());
            if let Some((data_offset, inner)) = &m.inner {
                let uuid = String::from_utf8_lossy(&m.map.uuid).into_owned();
                let open = opener.open_luks(&uuid).ok_or_else(|| Error::Refused(format!("the encrypted partition {uuid} was closed while it was read")))?;
                let mut content = image_of(store, session, &*open, inner)?;
                content.layer = Layer::LuksContent { data_offset: *data_offset };
                content.disk = at as u32;
                expect.volumes.push(inner.map.used.clone());
                v.inner = Some(Box::new(content));
            }
            snap.volumes.push(v);
        }
        if is()? != before {
            return Err(Error::Refused(format!("the disk {} {} changed while it was read: nothing was saved", d.model, d.serial)));
        }
        snap.source.disks.push(snapshot::Disk { serial: d.serial.clone(), model: d.model.clone(), size: d.dev.size(), table });
    }
    snap.took_secs = now().saturating_sub(snap.started);
    commit(store, session, &mut snap, &expect, now())?;
    Ok(snap)
}

/// What `put_back` did, and what is left to do outside the disk
#[derive(Debug)]
pub struct PutBack {
    pub written: RangeSet,
    /// how the firmware finds the system again, which is the caller's to set
    pub boot: BootAction,
}

/// Opens a LUKS container that was just written to the target, by its UUID:
/// the person types its passphrase
pub type OpenTarget<'a> = &'a mut dyn FnMut(&str) -> Result<Box<dyn Disk>>;

/// Disk `disk` of a backup written onto `target`, and read back from it whole.
/// `attached`: the other disks of this machine; the one the backup was taken
/// from may not be among them. `esp_has_fallback`: whether the boot partition
/// has the loader firmwares try by themselves
pub fn put_back(store: &dyn BackupStore, snap: &Snapshot, disk: usize, target: &mut Target, attached: &[AttachedDisk], esp_has_fallback: bool, open: OpenTarget) -> Result<PutBack> {
    let src = snap.source.disks.get(disk).ok_or_else(|| Error::Refused("the backup has no such disk".into()))?;
    let id = target.id().clone();
    if id.size < src.size {
        return Err(Error::Refused(format!("a disk of at least {} is needed", crate::permit::shown_size(src.size))));
    }
    // a table counts in the disk's own sectors
    if src.table.kind != TableKind::None && src.table.sector != target.sector() {
        return Err(Error::Refused(format!("this disk has sectors of {} bytes and the backed up one had {}: its partition table would not fit", target.sector(), src.table.sector)));
    }
    // all of it is there, before the first byte of what the disk holds goes
    let volumes = || snap.volumes.iter().filter(|v| v.disk as usize == disk);
    if let Some(c) = volumes().flat_map(|v| v.all_chunks().chain(v.inner.iter().flat_map(|i| i.all_chunks()))).find(|c| !store.has(&c.id)) {
        return Err(Error::Missing(c.id));
    }
    let to = TargetDisk { serial: id.serial, model: id.model, size: id.size };
    let p = plan(snap, disk, &to, attached, 0, esp_has_fallback)?;
    let (mut from, mut written, mut boot) = (0, RangeSet::new(), None);
    // the container opened last, and which volume it is
    let mut opened: Option<(usize, Box<dyn Disk>)> = None;
    loop {
        let ran = run(store, snap, &p, from, target)?;
        written.union(&ran.written);
        let Some(at) = ran.waits else { break };
        let content = |v: usize| snap.volumes[v].inner.as_deref().ok_or_else(|| Error::Corrupt("a container without its content".into()));
        match (&p.steps[at], &mut opened) {
            (Step::OpenLuks { volume, uuid }, o) => {
                // the one before is closed first
                *o = None;
                *o = Some((*volume, open(uuid)?));
            }
            (Step::WriteInner { volume }, Some((v, d))) if v == volume => {
                let len = ReadAt::size(&**d);
                let mut w = Window { disk: &mut **d, start: 0, len };
                restore_volume(store, content(*volume)?, &mut w)?;
                d.settle()?;
            }
            (Step::ReadBackInner { volume }, Some((v, d))) if v == volume => {
                let len = ReadAt::size(&**d);
                let bad = read_back(store, content(*volume)?, &Window { disk: &mut **d, start: 0, len })?;
                if !bad.is_empty() {
                    return Err(Error::Refused(format!("{} chunks read back different from the encrypted partition", bad.len())));
                }
            }
            (Step::BootEntry(b), _) => boot = Some(b.clone()),
            (step, _) => return Err(Error::Refused(format!("{step:?} is not done here"))),
        }
        from = at + 1;
    }
    drop(opened);
    target.disk().settle()?;
    // the last word: the table stands as written, whatever was written after it
    for (o, b) in &p.table {
        if ReadAt::read_vec(target.disk(), *o, b.len())? != *b {
            return Err(Error::Refused("the partition table read back different from the disk".into()));
        }
    }
    let boot = boot.ok_or_else(|| Error::Corrupt("a restore plan without its end".into()))?;
    Ok(PutBack { written, boot })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::WriteAt;
    use crate::parttable::{tests::make_gpt, ESP_TYPE, MSR_TYPE};
    use crate::permit::{check_storage, confirm_skip, shown_size, BootSession, Candidate};
    use crate::snapshot::load;
    use crate::store::MemStore;
    use crate::usedmap::NoOpener;
    use std::cell::RefCell;
    use std::rc::Rc;

    const MIB: usize = 1 << 20;

    // 32 MiB: two partitions at 1 to 3 and 8 to 20 MiB, and in between and
    // after them bytes that are in none
    fn made_up() -> Vec<u8> {
        let s = |mib: usize| (mib * MIB / 512) as u64;
        let mut d = make_gpt(32 * MIB as u64, &[(s(1), s(3) - 1, ESP_TYPE, [1; 16]), (s(8), s(20) - 1, MSR_TYPE, [2; 16])], [9; 16]);
        for (at, fill) in [(MIB, 1u8), (2 * MIB + 4096, 2), (5 * MIB, 3), (8 * MIB, 4), (19 * MIB, 5), (25 * MIB, 6)] {
            for (i, b) in d[at..at + 9000].iter_mut().enumerate() {
                *b = fill.wrapping_add((i * i) as u8) | 1;
            }
        }
        d
    }

    fn of(d: &dyn ReadAt) -> Computer<'_> {
        let disk = SourceDisk { serial: "A".into(), model: "M".into(), sector: 512, dev: d };
        Computer { device: "pc".into(), time: 100, about: Source::default(), disks: vec![disk] }
    }

    fn saved(store: &mut MemStore, d: &dyn ReadAt) -> Result<Snapshot> {
        save(store, "s", of(d), &mut NoOpener, &|| 7)
    }

    fn onto(store: &MemStore, s: &Snapshot, disk: &mut dyn Disk) -> Result<PutBack> {
        onto_with(store, s, disk, 512, &mut |_| Err(Error::Refused("no passphrase".into())))
    }

    fn onto_with(store: &MemStore, s: &Snapshot, disk: &mut dyn Disk, sector: u32, open: OpenTarget) -> Result<PutBack> {
        let boot = BootSession::new();
        let size = ReadAt::size(disk);
        let id = {
            let all = ReadAt::read_vec(disk, 0, size as usize).unwrap();
            DiskIdentity::read("T", "New", &all, sector).unwrap()
        };
        let permit = confirm_skip(&boot, &[id], &[shown_size(size)]).unwrap().remove(0);
        let mut t = Target::new(&boot, permit, "T", "New", sector, disk, &[]).unwrap();
        put_back(store, s, 0, &mut t, &[], true, open)
    }

    #[test]
    fn a_whole_disk_comes_back_the_same_on_a_used_one() {
        let d = made_up();
        let mut store = MemStore::new([1; 32]);
        saved(&mut store, &d).unwrap();
        let s = load(&store, "pc", "100").unwrap();
        // the two partitions, and what is before, between and after them
        assert_eq!(s.volumes.iter().map(|v| v.partition).collect::<Vec<_>>(), [Some(0), None, Some(1), None]);
        let mut to = vec![0xee; d.len()];
        let r = onto(&store, &s, &mut to).unwrap();
        assert!(matches!(r.boot, BootAction::Fallback { .. }));
        // all that was written is the same, and what was not held nothing: the
        // middle of the empty stretches outside partitions
        let mut rest = RangeSet::from_ranges([(0, d.len() as u64)]);
        rest.subtract(&r.written);
        assert!(r.written.iter().all(|(a, b)| d[a as usize..b as usize] == to[a as usize..b as usize]));
        assert!(rest.iter().all(|(a, b)| d[a as usize..b as usize].iter().all(|x| *x == 0)));
        assert!(r.written.contains_range(5 * MIB as u64, 5 * MIB as u64 + 9000));
        assert!(to[3 * MIB] == 0 && to[8 * MIB - 1] == 0, "an old mark at the ends of the stretch is gone");
    }

    #[test]
    fn a_larger_disk_gets_its_table_at_its_own_end() {
        let d = made_up();
        let mut store = MemStore::new([1; 32]);
        let s = saved(&mut store, &d).unwrap();
        let mut to = vec![0xee; 48 * MIB];
        onto(&store, &s, &mut to).unwrap();
        let t = read_table(&to, 512).unwrap();
        assert_eq!((t.disk_guid, t.parts.len(), t.raw.len()), ([9; 16], 2, 2));
        assert!(t.raw[1].0 > 47 * MIB as u64);
        assert_eq!(to[8 * MIB..20 * MIB], d[8 * MIB..20 * MIB]);
        assert_eq!(to[25 * MIB..25 * MIB + 9000], d[25 * MIB..25 * MIB + 9000]);
        // a disk with other sectors than the table counts in
        assert!(onto_with(&store, &s, &mut vec![0; 48 * MIB], 4096, &mut |_| panic!()).is_err());
        // and a smaller one gets nothing
        let mut small = vec![0xee; 31 * MIB];
        assert!(onto(&store, &s, &mut small).unwrap_err().to_string().contains("at least"));
        assert!(small.iter().all(|b| *b == 0xee));
    }

    // What lies in no partition was in no backup, and the disk could be erased
    #[test]
    fn bytes_outside_every_partition_count_for_the_erase_permit() {
        let mut d = made_up();
        let mut store = MemStore::new([1; 32]);
        let s = saved(&mut store, &d).unwrap();
        let ask = |store: &MemStore, d: &Vec<u8>| {
            let id = DiskIdentity::read("A", "M", d, 512).unwrap();
            check_storage(&BootSession::new(), store, "pc", "100", &[Candidate { id, dev: d, sector: 512 }], &mut NoOpener)
        };
        assert!(ask(&store, &d).is_ok());
        // a backup that left them out
        let mut without = s.clone();
        without.volumes.retain(|v| v.partition.is_some());
        store.records.insert(("pc".into(), "100".into()), without.encode());
        assert!(ask(&store, &d).unwrap_err().to_string().contains("outside every partition"));
        store.records.insert(("pc".into(), "100".into()), s.encode());
        // and one written there since, in the middle of an empty stretch
        d[6 * MIB + 100] = 1;
        assert!(ask(&store, &d).is_err());
    }

    #[test]
    fn a_disk_without_a_table_or_with_a_bad_one_is_kept_whole() {
        let good = made_up();
        let mut plain = good.clone();
        plain[..34 * 512].fill(0);
        let mut damaged = good.clone();
        damaged[512 + 60] ^= 1;
        // a table that names more than there is, as a disk image cut short has
        let short = good[..12 * MIB].to_vec();
        for (d, why) in [(plain, ""), (damaged, "does not read well"), (short, "not on the disk")] {
            let mut store = MemStore::new([1; 32]);
            let s = saved(&mut store, &d).unwrap();
            assert_eq!(s.volumes.len(), 1);
            assert!(s.volumes[0].note.contains(why), "{}", s.volumes[0].note);
            let mut to = vec![0xee; d.len()];
            onto(&store, &s, &mut to).unwrap();
            assert!(to == d, "{why}");
            let id = DiskIdentity::read("A", "M", &d, 512).unwrap();
            check_storage(&BootSession::new(), &store, "pc", "100", &[Candidate { id, dev: &d, sector: 512 }], &mut NoOpener).unwrap();
        }
    }

    // a disk that something writes to while it is read
    struct Busy(RefCell<Vec<u8>>, usize);
    impl ReadAt for Busy {
        fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            if off >= 19 * MIB as u64 {
                let mut d = self.0.borrow_mut();
                d[self.1] = d[self.1].wrapping_add(1);
            }
            self.0.borrow().read_at(off, buf)
        }
        fn size(&self) -> u64 {
            self.0.borrow().len() as u64
        }
    }

    #[test]
    fn a_disk_in_use_is_not_saved() {
        let mut store = MemStore::new([1; 32]);
        // a filesystem's own first blocks
        let e = saved(&mut store, &Busy(RefCell::new(made_up()), 8 * MIB + 1024)).unwrap_err();
        assert!(e.to_string().contains("changed while it was read"), "{e}");
        assert!(store.records.is_empty());
    }

    #[test]
    fn nothing_is_written_when_the_backup_is_not_all_there() {
        let d = made_up();
        let mut store = MemStore::new([1; 32]);
        let s = saved(&mut store, &d).unwrap();
        let last = s.volumes.last().unwrap().all_chunks().last().unwrap().id;
        store.chunks.remove(&last);
        let mut to = vec![0xee; d.len()];
        assert!(matches!(onto(&store, &s, &mut to), Err(Error::Missing(_))));
        assert!(to.iter().all(|b| *b == 0xee));
    }

    // a disk whose writes are lost unless it is told to settle, and that then
    // gives back what is really on it
    struct Lazy {
        on: Vec<u8>,
        memory: Vec<(u64, Vec<u8>)>,
        lost: Option<u64>,
    }
    impl ReadAt for Lazy {
        fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            let mut now = self.on[off as usize..off as usize + buf.len()].to_vec();
            for (o, b) in &self.memory {
                let (a, z) = (off.max(*o), (off + buf.len() as u64).min(o + b.len() as u64));
                if a < z {
                    now[(a - off) as usize..(z - off) as usize].copy_from_slice(&b[(a - o) as usize..(z - o) as usize]);
                }
            }
            buf.copy_from_slice(&now);
            Ok(())
        }
        fn size(&self) -> u64 {
            self.on.len() as u64
        }
    }
    impl WriteAt for Lazy {
        fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
            self.memory.push((off, data.to_vec()));
            Ok(())
        }
        fn size(&self) -> u64 {
            self.on.len() as u64
        }
        fn settle(&mut self) -> std::io::Result<()> {
            for (o, b) in std::mem::take(&mut self.memory) {
                for (i, x) in b.into_iter().enumerate() {
                    if Some(o + i as u64) != self.lost {
                        self.on[o as usize + i] = x;
                    }
                }
            }
            Ok(())
        }
    }

    #[test]
    fn it_is_read_back_from_the_disk_and_not_from_memory() {
        let d = made_up();
        let mut store = MemStore::new([1; 32]);
        let s = saved(&mut store, &d).unwrap();
        let lazy = |lost| Lazy { on: vec![0xee; d.len()], memory: vec![], lost };
        let mut good = lazy(None);
        onto(&store, &s, &mut good).unwrap();
        assert!(good.memory.is_empty() && good.on[8 * MIB..20 * MIB] == d[8 * MIB..20 * MIB]);
        // a byte the disk never kept: in a partition, outside, and in the table
        for at in [8 * MIB + 5, 5 * MIB + 5, 1030] {
            assert!(onto(&store, &s, &mut lazy(Some(at as u64))).is_err(), "lost at {at}");
        }
    }

    // A container as cryptsetup lays it out, with a cipher that only turns
    // bits over: the mapping starts 64 KiB into the partition
    const DATA: usize = 64 << 10;
    #[derive(Clone)]
    struct Shared(Rc<RefCell<Vec<u8>>>);
    struct Mapping(Shared, usize, usize);
    impl ReadAt for Shared {
        fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.0.borrow().read_at(off, buf)
        }
        fn size(&self) -> u64 {
            self.0.borrow().len() as u64
        }
    }
    impl WriteAt for Shared {
        fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
            self.0.borrow_mut().write_at(off, data)
        }
        fn size(&self) -> u64 {
            self.0.borrow().len() as u64
        }
    }
    impl ReadAt for Mapping {
        fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.0.read_at(self.1 as u64 + off, buf)?;
            buf.iter_mut().for_each(|b| *b = !*b);
            Ok(())
        }
        fn size(&self) -> u64 {
            self.2 as u64
        }
    }
    impl WriteAt for Mapping {
        fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
            let turned: Vec<u8> = data.iter().map(|b| !*b).collect();
            self.0.write_at(self.1 as u64 + off, &turned)
        }
        fn size(&self) -> u64 {
            self.2 as u64
        }
    }
    struct Opens(Shared);
    impl Opener for Opens {
        fn open_luks<'a>(&'a mut self, _: &str) -> Option<Box<dyn ReadAt + 'a>> {
            Some(Box::new(Mapping(self.0.clone(), 8 * MIB + DATA, 12 * MIB - DATA)))
        }
    }

    #[test]
    fn an_encrypted_partition_comes_back_through_its_mapping() {
        let mut d = made_up();
        let at = 8 * MIB;
        d[at..20 * MIB].fill(0xff); // zeros, through the mapping
        let mut h = [0u8; 592];
        h[..6].copy_from_slice(b"LUKS\xba\xbe");
        h[7] = 1;
        h[8..11].copy_from_slice(b"aes");
        h[104..108].copy_from_slice(&((DATA / 512) as u32).to_be_bytes());
        h[168..177].copy_from_slice(b"some-uuid");
        d[at..at + 592].copy_from_slice(&h);
        let shared = Shared(Rc::new(RefCell::new(d.clone())));
        Mapping(shared.clone(), at + DATA, 12 * MIB - DATA).write_at(3 * MIB as u64, b"a secret letter").unwrap();
        d = shared.0.borrow().clone();

        let mut store = MemStore::new([1; 32]);
        let s = save(&mut store, "s", of(&d), &mut Opens(shared), &|| 7).unwrap();
        let v = s.volumes.iter().find(|v| v.partition == Some(1)).unwrap();
        assert!(v.inner.is_some() && matches!(v.fs, FsKind::Luks(1)), "{v:?}");

        let mut to = Shared(Rc::new(RefCell::new(vec![0xee; d.len()])));
        let other = to.clone();
        let asked = RefCell::new(vec![]);
        onto_with(&store, &s, &mut to, 512, &mut |uuid| {
            asked.borrow_mut().push(uuid.to_string());
            Ok(Box::new(Mapping(other.clone(), at + DATA, 12 * MIB - DATA)))
        })
        .unwrap();
        assert_eq!(*asked.borrow(), ["some-uuid"]);
        assert!(to.0.borrow()[at..20 * MIB] == d[at..20 * MIB]);
        // without the passphrase it is not said to be done
        let mut to = Shared(Rc::new(RefCell::new(vec![0xee; d.len()])));
        assert!(onto(&store, &s, &mut to).is_err());
    }
}
