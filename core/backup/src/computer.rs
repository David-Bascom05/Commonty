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
//! system started from elsewhere. `save` only notices a change at the ends of a
//! disk, of each partition and of what an encrypted one holds, and at each LVM
//! volume's start, where a filesystem in use writes, and then saves nothing.
//! What was written in the middle of a file is not noticed: the caller holds
//! the disks (`FileDev::open_rw`), or saves a frozen point.
//!
//! Not here: files of an image by name (its index needs a walk of each
//! filesystem), files left out by name (the page file), and a smaller disk,
//! which `restore` plans and whose shrinking is its caller's.
use crate::bytes::{RangeSet, ReadAt, Slice};
use crate::check::Expect;
use crate::image::{read_back, write_streams, Layer, VolumeImage};
use crate::parttable::{read_table, PartitionTable, TableKind};
use crate::permit::{AsRead, Disk, DiskIdentity, Target};
use crate::restore::{behind_is_empty, plan, restore_front_last, run, write_zeros, AttachedDisk, BootAction, Step, TargetDisk, Window};
use crate::snapshot::{self, commit, BackupKind, Snapshot, Source};
use crate::store::BackupStore;
use crate::usedmap::{by_content, detect, everything, luks, lvm, map_volume, FsKind, NoOpener, Opener, Place, UsedMap, VolumeMap};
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
    /// this computer's other disks, which are not saved, and why: named in the
    /// backup as left out
    pub not_saved: Vec<(String, String)>,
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

/// Where the container of a region lies
pub(crate) fn place(disk: (&str, &str), r: &Region, data_offset: u64, uuid: &[u8]) -> Place {
    Place { serial: disk.0.into(), model: disk.1.into(), start: r.start, len: r.len, data_offset, uuid: String::from_utf8_lossy(uuid).into_owned() }
}

// says on which disk, and where on it, the region lies that is looked at
struct On<'a> {
    disk: (&'a str, &'a str),
    region: &'a Region,
    opener: &'a mut dyn Opener,
}

impl Opener for On<'_> {
    fn open_luks<'a>(&'a mut self, at: &Place) -> Option<Box<dyn ReadAt + 'a>> {
        self.opener.open_luks(&place(self.disk, self.region, at.data_offset, at.uuid.as_bytes()))
    }
}

/// What of a region of a disk (its serial and model) is to be kept
pub fn map_region(disk: (&str, &str), r: &Region, table: &PartitionTable, dev: &dyn ReadAt, opener: &mut dyn Opener) -> Result<VolumeMap> {
    if r.partition.is_some() || table.kind == TableKind::None {
        return map_volume(dev, &mut On { disk, region: r, opener });
    }
    let (used, all) = by_content(dev, &RangeSet::from_ranges([(0, r.len)]), 4096)?;
    let mut zeros = all.intersect(0, EDGE);
    zeros.union(&all.intersect(r.len.saturating_sub(EDGE), r.len));
    let mut map = UsedMap::plain(FsKind::Unknown, r.len, used);
    map.zeros = zeros;
    map.note = "outside every partition".into();
    Ok(VolumeMap { note: map.note.clone(), map, inner: None, lvs: vec![] })
}

// The places of a volume that a filesystem in use writes: its ends, each LVM
// volume's start, and the same of what an encrypted one holds
fn marks(dev: &dyn ReadAt, opener: &mut dyn Opener) -> Result<[u8; 32]> {
    let mut h = blake3::Hasher::new();
    let mut add = |a: u64, b: u64| -> Result<()> {
        h.update(&dev.read_vec(a, (b - a) as usize)?);
        Ok(())
    };
    let size = dev.size();
    add(0, EDGE.min(size))?;
    add(size.saturating_sub(EDGE), size)?;
    match detect(dev)? {
        FsKind::Lvm2 => {
            for lv in lvm::map(dev).map(|m| m.lvs).unwrap_or_default() {
                if let Some((_, at, len)) = lv.segments.first() {
                    let at = (*at).min(size);
                    add(at, at.saturating_add(EDGE.min(*len)).min(size))?;
                }
            }
        }
        FsKind::Luks(_) => {
            if let Ok(l) = luks::header(dev) {
                let at = Place { len: size, data_offset: l.data_offset, uuid: l.uuid, ..Place::default() };
                if let Some(content) = opener.open_luks(&at) {
                    h.update(&marks(&*content, &mut NoOpener)?);
                }
            }
        }
        _ => {}
    }
    Ok(*h.finalize().as_bytes())
}

// what of a volume is in no backup by design, in words
fn left_out(fs: FsKind) -> Option<&'static str> {
    (fs == FsKind::Swap).then_some("swap comes back empty: what was in it is not kept")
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
    let Computer { device, time, about, disks, not_saved } = what;
    if disks.is_empty() || disks.iter().any(|d| d.dev.size() == 0) {
        return Err(Error::Refused("no disk to back up".into()));
    }
    let mut snap = Snapshot::new(&device, &time.to_string(), BackupKind::Computer);
    snap.started = now();
    snap.source = about;
    snap.source.disks.clear();
    snap.left_out = not_saved.into_iter().map(|(name, why)| (name.into_bytes(), why)).collect();
    snap.left_out.push((b"firmware settings".to_vec(), "what is set in the computer's firmware (BIOS or UEFI) is on no disk".into()));
    let mut expect = Expect::default();
    // each disk as it was before the first byte of it was read
    let mut seen = Vec::new();
    for (at, d) in disks.iter().enumerate() {
        let before = DiskIdentity::read(&d.serial, &d.model, d.dev, d.sector)?;
        let name = (d.serial.as_str(), d.model.as_str());
        let mut volumes = Vec::new();
        let (table, why) = table_of(d.dev, d.sector)?;
        for r in regions(&table, d.dev.size()) {
            let dev = Slice { dev: d.dev, start: r.start, len: r.len };
            // of a disk whose table was not understood, all of it
            volumes.push((r, marks(&dev, &mut On { disk: name, region: &r, opener: &mut *opener })?));
            let m = if why.is_empty() {
                map_region(name, &r, &table, &dev, opener)?
            } else {
                let map = everything(&dev, FsKind::Unknown, &why)?;
                VolumeMap { note: map.note.clone(), map, inner: None, lvs: vec![] }
            };
            let mut v = image_of(store, session, &dev, &m)?;
            let mut names: Vec<(String, &str)> = Vec::new();
            let part = match r.partition {
                Some(i) => format!("partition {} of {} {}", i + 1, d.model, d.serial),
                None => format!("{} {}", d.model, d.serial),
            };
            for (m, part) in std::iter::once((&m, part.clone())).chain(m.inner.iter().map(|(_, i)| (&**i, format!("{part}, encrypted")))) {
                names.extend(left_out(m.map.fs).map(|w| (part.clone(), w)));
                names.extend(m.lvs.iter().filter_map(|l| left_out(l.fs).map(|w| (format!("{part}, {}", l.name), w))));
            }
            snap.left_out.extend(names.into_iter().map(|(n, w)| (n.into_bytes(), w.to_string())));
            (v.disk, v.partition, v.start) = (at as u32, r.partition, r.start);
            v.guid = table.parts.iter().find(|p| Some(p.index) == r.partition).map_or([0; 16], |p| p.guid);
            expect.volumes.push(m.map.used.clone());
            if let Some((data_offset, inner)) = &m.inner {
                let place = place(name, &r, *data_offset, &m.map.uuid);
                let open = opener.open_luks(&place).ok_or_else(|| Error::Refused(format!("the encrypted partition {} was closed while it was read", place.uuid)))?;
                let mut content = image_of(store, session, &*open, inner)?;
                content.layer = Layer::LuksContent { data_offset: *data_offset };
                content.disk = at as u32;
                expect.volumes.push(inner.map.used.clone());
                v.inner = Some(Box::new(content));
            }
            snap.volumes.push(v);
        }
        seen.push((before, volumes));
        snap.source.disks.push(snapshot::Disk { serial: d.serial.clone(), model: d.model.clone(), size: d.dev.size(), table });
    }
    // last, of every disk: one may change while another is read
    for (d, (before, volumes)) in disks.iter().zip(seen) {
        let mut same = DiskIdentity::read(&d.serial, &d.model, d.dev, d.sector)? == before;
        for (r, was) in volumes {
            let dev = Slice { dev: d.dev, start: r.start, len: r.len };
            same = same && marks(&dev, &mut On { disk: (&d.serial, &d.model), region: &r, opener: &mut *opener })? == was;
        }
        if !same {
            return Err(Error::Refused(format!("the disk {} {} changed while it was read: nothing was saved", d.model, d.serial)));
        }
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

/// Opens the LUKS container that was just written to the target at this place:
/// the person types its passphrase. Its UUID is not enough to go by: the disk
/// the backup was taken from, or a clone of it, has one with the same
pub type OpenTarget<'a> = &'a mut dyn FnMut(&Place) -> Result<Box<dyn Disk>>;

// Whether a mapping shows what is on the target at `at`, and no other disk:
// what is written there, by the target itself, is what changes in it. Nothing
// is written through the mapping, which would be another disk's loss
fn shows(target: &mut dyn Disk, at: u64, mapping: &mut dyn Disk, len: u64) -> Result<bool> {
    const PIECE: u64 = 4096;
    if len < PIECE || ReadAt::size(mapping) < len {
        return Ok(false);
    }
    let mut seen = |off: u64, what: &[u8]| -> Result<Vec<u8>> {
        target.write_at(at + off, what)?;
        target.settle()?;
        mapping.settle()?;
        Ok(ReadAt::read_vec(mapping, off, PIECE as usize)?)
    };
    let mut one = vec![0u8; PIECE as usize];
    getrandom::getrandom(&mut one).map_err(|e| Error::Refused(e.to_string()))?;
    let other: Vec<u8> = one.iter().map(|b| !*b).collect();
    // its start and its end, each changed and changed back
    for off in [0, (len - PIECE) / PIECE * PIECE] {
        let (a, b, again) = (seen(off, &one)?, seen(off, &other)?, seen(off, &one)?);
        if a == b || a != again {
            return Ok(false);
        }
    }
    Ok(true)
}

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
            (Step::OpenLuks { volume, .. }, o) => {
                // the one before is closed first
                *o = None;
                let v = &snap.volumes[*volume];
                let inner = content(*volume)?;
                let Layer::LuksContent { data_offset } = inner.layer else { return Err(Error::Corrupt("a container's content without its place".into())) };
                let id = target.id().clone();
                let at = place((&id.serial, &id.model), &Region { partition: v.partition, start: v.start, len: v.size }, data_offset, &v.fs_uuid);
                if data_offset.checked_add(inner.size).is_none_or(|e| e > v.size) {
                    return Err(Error::Corrupt("a container's content is longer than its partition".into()));
                }
                let mut d = open(&at)?;
                if !shows(target.disk(), v.start + data_offset, &mut *d, inner.size)? {
                    return Err(Error::Refused(format!("what was opened as {} is not the encrypted partition on this disk: nothing was written through it", at.uuid)));
                }
                *o = Some((*volume, d));
            }
            (Step::WriteInner { volume }, Some((v, d))) if v == volume => {
                let c = content(*volume)?;
                restore_front_last(store, c, &mut Window { disk: &mut **d, start: 0, len: c.size })?;
            }
            (Step::ReadBackInner { volume }, Some((v, d))) if v == volume => {
                let c = content(*volume)?;
                let bad = read_back(store, c, &Window { disk: &mut **d, start: 0, len: c.size })?;
                if !bad.is_empty() {
                    write_zeros(&mut **d, 0, EDGE.min(c.size))?;
                    d.settle()?;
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
    let src_end = volumes().map(|v| v.start + v.size).max().unwrap_or(0);
    if !behind_is_empty(&p, src_end, &AsRead(&*target.disk()))? {
        return Err(Error::Refused("behind the backup's end the disk is not empty".into()));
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
        Computer { device: "pc".into(), time: 100, about: Source::default(), disks: vec![disk], not_saved: vec![] }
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
    // bits over: the mapping starts 2 MiB into the partition
    const DATA: usize = 2 << 20;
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
    // opens the container at a place of the disk, as long as it was made
    struct Opens(Shared, usize);
    impl Opener for Opens {
        fn open_luks<'a>(&'a mut self, at: &Place) -> Option<Box<dyn ReadAt + 'a>> {
            assert_eq!((at.serial.as_str(), at.model.as_str(), at.start as usize, at.len as usize), ("A", "M", 8 * MIB, 12 * MIB));
            Some(Box::new(Mapping(self.0.clone(), 8 * MIB + at.data_offset as usize, self.1)))
        }
    }

    // the second partition made an encrypted one, with a letter in it
    fn encrypted() -> Vec<u8> {
        let mut d = made_up();
        let at = 8 * MIB;
        d[at..20 * MIB].fill(0xff); // zeros, through the mapping
        d[at..at + 592].copy_from_slice(&header());
        let shared = Shared(Rc::new(RefCell::new(d)));
        Mapping(shared.clone(), at + DATA, WHOLE).write_at(3 * MIB as u64, b"a secret letter").unwrap();
        let d = shared.0.borrow().clone();
        d
    }
    const WHOLE: usize = 12 * MIB - DATA;

    fn header() -> [u8; 592] {
        let mut h = [0u8; 592];
        h[..6].copy_from_slice(b"LUKS\xba\xbe");
        h[7] = 1;
        h[8..11].copy_from_slice(b"aes");
        h[104..108].copy_from_slice(&((DATA / 512) as u32).to_be_bytes());
        h[168..177].copy_from_slice(b"some-uuid");
        h
    }

    fn shared(d: &[u8]) -> Shared {
        Shared(Rc::new(RefCell::new(d.to_vec())))
    }

    #[test]
    fn an_encrypted_partition_comes_back_through_its_mapping() {
        let d = encrypted();
        let at = 8 * MIB;
        let mut store = MemStore::new([1; 32]);
        let s = save(&mut store, "s", of(&d), &mut Opens(shared(&d), WHOLE), &|| 7).unwrap();
        let v = s.volumes.iter().find(|v| v.partition == Some(1)).unwrap();
        assert!(v.inner.is_some() && matches!(v.fs, FsKind::Luks(1)), "{v:?}");

        let mut to = Shared(Rc::new(RefCell::new(vec![0xee; d.len()])));
        let other = to.clone();
        let asked = RefCell::new(vec![]);
        onto_with(&store, &s, &mut to, 512, &mut |p| {
            asked.borrow_mut().push((p.uuid.clone(), p.serial.clone(), p.start as usize, p.len as usize, p.data_offset as usize));
            Ok(Box::new(Mapping(other.clone(), at + DATA, 12 * MIB - DATA)))
        })
        .unwrap();
        assert_eq!(*asked.borrow(), [("some-uuid".to_string(), "T".to_string(), at, 12 * MIB, DATA)]);
        assert!(to.0.borrow()[at..20 * MIB] == d[at..20 * MIB]);
        // without the passphrase it is not said to be done
        let mut to = Shared(Rc::new(RefCell::new(vec![0xee; d.len()])));
        assert!(onto(&store, &s, &mut to).is_err());
    }

    // the old disk, or a clone of it, has a container with the same UUID
    #[test]
    fn another_disks_container_is_not_written_through() {
        let d = encrypted();
        let mut store = MemStore::new([1; 32]);
        let s = save(&mut store, "s", of(&d), &mut Opens(shared(&d), WHOLE), &|| 7).unwrap();
        let clone = shared(&d);
        let mut to = shared(&vec![0xee; d.len()]);
        let e = onto_with(&store, &s, &mut to, 512, &mut |_| Ok(Box::new(Mapping(clone.clone(), 8 * MIB + DATA, WHOLE)))).unwrap_err();
        assert!(e.to_string().contains("not the encrypted partition on this disk"), "{e}");
        assert!(*clone.0.borrow() == d, "the other disk was written");
        // nor one on this disk that begins elsewhere, or is too short
        for (from, len) in [(8 * MIB + DATA + 4096, WHOLE - 4096), (8 * MIB + DATA, WHOLE - 4096)] {
            let mut to = shared(&vec![0xee; d.len()]);
            let own = to.clone();
            assert!(onto_with(&store, &s, &mut to, 512, &mut |_| Ok(Box::new(Mapping(own.clone(), from, len)))).is_err());
        }
    }

    // What an encrypted partition holds changes while its header stands still,
    // in the middle of the disk
    #[test]
    fn an_encrypted_partition_in_use_is_not_saved() {
        // a filesystem's superblock, and that of a volume in the LVM in it
        let lvm = crate::usedmap::lvm::tests::make_pv(WHOLE, &[("root", &[(0, 1, 1)])]);
        for (content, at) in [(None, 1100), (Some(&lvm), crate::usedmap::lvm::map(&lvm).unwrap().lvs[0].segments[0].1 as usize + 1100)] {
            const PART: usize = 17 * MIB;
            let mut d = make_gpt(48 * MIB as u64, &[((PART / 512) as u64, (PART + 12 * MIB) as u64 / 512 - 1, MSR_TYPE, [2; 16])], [9; 16]);
            d[PART..PART + 12 * MIB].fill(0xff);
            d[PART..PART + 592].copy_from_slice(&header());
            for (i, b) in content.into_iter().flatten().enumerate() {
                d[PART + DATA + i] = !*b;
            }
            let mut store = MemStore::new([1; 32]);
            let busy = Busy(RefCell::new(d), PART + DATA + at);
            struct Through<'b>(&'b Busy);
            impl ReadAt for Through<'_> {
                fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
                    self.0.read_at((PART + DATA) as u64 + off, buf)?;
                    buf.iter_mut().for_each(|b| *b = !*b);
                    Ok(())
                }
                fn size(&self) -> u64 {
                    WHOLE as u64
                }
            }
            struct Open<'b>(&'b Busy);
            impl Opener for Open<'_> {
                fn open_luks<'a>(&'a mut self, _: &Place) -> Option<Box<dyn ReadAt + 'a>> {
                    Some(Box::new(Through(self.0)))
                }
            }
            let e = save(&mut store, "s", of(&busy), &mut Open(&busy), &|| 7).unwrap_err();
            assert!(e.to_string().contains("changed while it was read"), "{e}");
            assert!(store.records.is_empty());
        }
    }

    // A container made shorter than its partition: what is behind it
    #[test]
    fn bytes_behind_an_encrypted_container_are_kept_and_told() {
        let mut d = encrypted();
        let len = WHOLE - 2 * MIB;
        d[18 * MIB..20 * MIB].fill(0);
        d[19 * MIB..19 * MIB + 5].copy_from_slice(b"notes");
        let mut store = MemStore::new([1; 32]);
        let s = save(&mut store, "s", of(&d), &mut Opens(shared(&d), len), &|| 7).unwrap();
        let v = s.volumes.iter().find(|v| v.partition == Some(1)).unwrap();
        assert!(v.inner.is_some() && v.note.contains("behind the encrypted container"), "{}", v.note);
        let mut to = shared(&vec![0xee; d.len()]);
        let own = to.clone();
        // opened anew it is as long as the partition: that is no matter
        onto_with(&store, &s, &mut to, 512, &mut |_| Ok(Box::new(Mapping(own.clone(), 8 * MIB + DATA, WHOLE)))).unwrap();
        assert!(to.0.borrow()[8 * MIB..20 * MIB] == d[8 * MIB..20 * MIB]);
        // and the disk may be erased only while they are as they were
        let ask = |d: &Vec<u8>| {
            let id = DiskIdentity::read("A", "M", d, 512).unwrap();
            check_storage(&BootSession::new(), &store, "pc", "100", &[Candidate { id, dev: d, sector: 512 }], &mut Opens(shared(d), len))
        };
        ask(&d).unwrap();
        d[19 * MIB + 1] = b'i';
        assert!(ask(&d).is_err());
        // something longer than the partition is not its content
        assert!(save(&mut MemStore::new([1; 32]), "s", of(&d), &mut Opens(shared(&d), WHOLE + 512), &|| 7).is_err());
    }

    #[test]
    fn what_is_not_in_the_backup_is_in_its_record() {
        let mut d = made_up();
        d[8 * MIB..20 * MIB].fill(0);
        d[8 * MIB + 4086..8 * MIB + 4096].copy_from_slice(b"SWAPSPACE2");
        let mut store = MemStore::new([1; 32]);
        let mut pc = of(&d);
        pc.not_saved = vec![("Seagate Z9".into(), "it was not chosen".into())];
        save(&mut store, "s", pc, &mut NoOpener, &|| 7).unwrap();
        let s = load(&store, "pc", "100").unwrap();
        let told: Vec<String> = s.left_out.iter().map(|(n, w)| format!("{}: {w}", String::from_utf8_lossy(n))).collect();
        assert_eq!(told.len(), 3, "{told:?}");
        for part in ["Seagate Z9: it was not chosen", "firmware settings", "partition 2 of M A: swap comes back empty"] {
            assert!(told.iter().any(|t| t.contains(part)), "{told:?}");
        }
    }

    #[test]
    fn a_larger_disk_keeps_no_mark_of_what_it_was() {
        let mut plain = made_up();
        plain[..34 * 512].fill(0);
        for d in [made_up(), plain] {
            let mut store = MemStore::new([1; 32]);
            let s = saved(&mut store, &d).unwrap();
            let mut to = vec![0xee; 48 * MIB];
            onto(&store, &s, &mut to).unwrap();
            // an array's mark stands in the last 128 KiB, a pool's in the last 512
            let table = read_table(&to, 512).unwrap().raw.iter().skip(1).map(|r| r.1.len()).sum::<usize>();
            assert!(to[47 * MIB..48 * MIB - table].iter().all(|b| *b == 0));
            assert!(to[32 * MIB..33 * MIB - 33 * 512].iter().all(|b| *b == 0));
        }
    }

    // a disk that goes away after so many writes
    struct Cut(Vec<u8>, usize);
    impl ReadAt for Cut {
        fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.0.read_at(off, buf)
        }
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
    }
    impl WriteAt for Cut {
        fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
            if self.1 == 0 {
                return Err(std::io::Error::other("gone"));
            }
            self.1 -= 1;
            self.0.write_at(off, data)
        }
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
    }

    #[test]
    fn a_restore_cut_off_leaves_no_disk_that_looks_whole() {
        let mut plain = made_up();
        plain[..34 * 512].fill(0);
        // a filesystem without a table, known by its first bytes
        plain[..1024].fill(7);
        for (d, table) in [(made_up(), true), (plain, false)] {
            let mut store = MemStore::new([1; 32]);
            let s = saved(&mut store, &d).unwrap();
            for old in [vec![0xee; d.len()], d.clone()] {
                let mut writes = 1;
                loop {
                    let mut to = Cut(old.clone(), writes);
                    if onto(&store, &s, &mut to).is_ok() {
                        break;
                    }
                    let good = |at: usize, n: usize| to.0[at..at + n] == d[at..at + n];
                    let all = [(MIB, 9000), (8 * MIB, 9000), (19 * MIB, 9000), (25 * MIB, 9000)].into_iter().all(|(a, n)| good(a, n));
                    let known = if table { read_table(&to.0, 512).is_ok_and(|t| !t.parts.is_empty()) } else { good(0, 1024) };
                    // the very first write takes the old one away
                    assert!(!known || all, "whole by its looks after {writes} writes");
                    writes += 1;
                }
                assert!(writes > 5);
            }
        }
    }
}
