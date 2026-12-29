// Restore planning (device-backups.md, Restoring a computer): what is written
// in which order, what is read back, the partition table with every id
// kept, the firmware boot entry made again, the refusal while the source
// disk is attached, and shrinking onto a smaller disk per filesystem.

use crate::bytes::{RangeSet, ReadAt, WriteAt};
use crate::image::{all_zero, read_back, restore_volume, Layer, VolumeImage};
use crate::permit::{Disk, Target};
use crate::parttable::{guid_text, PartitionTable, TableKind, ESP_TYPE};
use crate::snapshot::Snapshot;
use crate::store::BackupStore;
use crate::usedmap::FsKind;
use crate::{Error, Result};

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

#[derive(Clone, Debug)]
pub struct TargetDisk {
    pub serial: String,
    pub model: String,
    pub size: u64,
}

// another disk attached to the machine being restored, by its table's ids
#[derive(Clone, Debug)]
pub struct AttachedDisk {
    pub name: String,
    pub disk_guid: [u8; 16],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShrinkTool {
    Ntfsresize,
    Resize2fs,
    BtrfsResize,
}

impl ShrinkTool {
    pub fn for_fs(fs: FsKind) -> std::result::Result<ShrinkTool, &'static str> {
        match fs {
            FsKind::Ntfs => Ok(ShrinkTool::Ntfsresize),
            FsKind::Ext(_) => Ok(ShrinkTool::Resize2fs),
            FsKind::Btrfs => Ok(ShrinkTool::BtrfsResize),
            FsKind::Xfs => Err("XFS cannot shrink"),
            FsKind::Lvm2 => Err("LVM volumes are not shrunk in this version"),
            FsKind::Luks(_) => Err("encrypted (LUKS) partitions are not shrunk in this version"),
            FsKind::Zfs => Err("ZFS is not shrunk in this version"),
            FsKind::Swap => Err("swap is made again, not shrunk"),
            _ => Err("this partition's filesystem cannot be shrunk"),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum BootAction {
    // efibootmgr: a new entry with the source's label and loader on the same ESP
    Create { label: String, partition: [u8; 16], loader: String },
    // the firmware's fallback path; copied from the source's loader when it is not there
    Fallback { copy_from: Option<String> },
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Step {
    // zeros where the disk's old table and the marks of what it was once part
    // of stand: from here to the end nobody takes it for a whole disk
    Blank { regions: Vec<(u64, u64)> },
    WriteTable { regions: Vec<(u64, u64)> },
    // a volume at `start` on the target; a shrinking one onto a join of its
    // new place and `overflow` bytes in memory, at its old size
    WriteVolume { volume: usize, start: u64, len: u64, overflow: u64 },
    // the member types the old passphrase; the content goes through the mapping
    OpenLuks { volume: usize, uuid: String },
    WriteInner { volume: usize },
    ReadBack { volume: usize },
    // the same of a LUKS container's content, through the mapping
    ReadBackInner { volume: usize },
    Shrink { volume: usize, tool: ShrinkTool, new_len: u64 },
    FsCheck { volume: usize, fs: FsKind },
    BootEntry(BootAction),
}

#[derive(Clone, Debug)]
pub struct RestorePlan {
    pub target: TargetDisk,
    pub steps: Vec<Step>,
    pub table: Vec<(u64, Vec<u8>)>,
    pub new_lens: Vec<(u32, u64)>,
    // space after the last partition the restored machine can grow into
    pub free_after: u64,
    pub overflow: u64,
}

// the smallest a shrunk filesystem may be: its used blocks, a tenth more and 16 MiB
pub fn min_size(v: &VolumeImage) -> u64 {
    (v.used + v.used / 10 + 16 * MIB).div_ceil(MIB) * MIB
}

fn volume_name(v: &VolumeImage, t: &PartitionTable) -> String {
    let p = v.partition.and_then(|i| t.parts.iter().find(|p| p.index == i));
    match p {
        Some(p) if !p.name.is_empty() => format!("partition {} ({}, {})", p.index + 1, p.name, v.fs.name()),
        Some(p) => format!("partition {} ({})", p.index + 1, v.fs.name()),
        None if t.kind != TableKind::None => "what lies outside every partition".into(),
        None => format!("the {} volume", v.fs.name()),
    }
}

// the boot entry to make again: the one the source booted from (else the
// first in its order) when its ESP is on this disk; else the fallback path
pub fn boot_action(snap: &Snapshot, table: &PartitionTable, esp_has_fallback: bool) -> BootAction {
    let src = &snap.source;
    let here = |g: &[u8; 16]| table.parts.iter().any(|p| p.guid == *g && p.type_guid == ESP_TYPE);
    let order = src.boot_current.into_iter().chain(src.boot_order.iter().copied());
    for n in order {
        if let Some(e) = src.boot_entries.iter().find(|e| e.number == n && here(&e.partition)) {
            return BootAction::Create { label: e.label.clone(), partition: e.partition, loader: e.loader.clone() };
        }
    }
    let loader = src.boot_entries.iter().find(|e| here(&e.partition)).map(|e| e.loader.clone());
    BootAction::Fallback { copy_from: if esp_has_fallback { None } else { loader } }
}

pub fn plan(snap: &Snapshot, disk: usize, target: &TargetDisk, attached: &[AttachedDisk], memory: u64, esp_has_fallback: bool) -> Result<RestorePlan> {
    let src = snap.source.disks.get(disk).ok_or_else(|| Error::Refused("the backup has no such disk".into()))?;
    let t = &src.table;
    if t.kind != TableKind::None {
        if let Some(a) = attached.iter().find(|a| a.disk_guid == t.disk_guid) {
            return Err(Error::Refused(format!(
                "the disk this backup was taken from ({}, {}) is attached: two disks with one id would confuse the system. Detach it first.",
                a.name,
                guid_text(&t.disk_guid)
            )));
        }
    }
    let mut vols: Vec<(usize, &VolumeImage)> = snap.volumes.iter().enumerate().filter(|(_, v)| v.disk == disk as u32).collect();
    vols.sort_by_key(|(_, v)| v.start);
    let ss = t.sector as u64;
    // a GPT's backup copy takes the last 33 sectors
    let tail = if t.kind == TableKind::Gpt { 33 * ss } else { 0 };
    let usable_end = target.size.saturating_sub(tail) / MIB * MIB;
    let shrinking = target.size < src.size;
    let mut new_lens = Vec::new();
    let mut overflow = 0;
    let mut steps = Vec::new();
    let mut deferred = Vec::new();
    if shrinking {
        // zeros outside every partition need no room
        let outside = |v: &VolumeImage| v.partition.is_none() && t.kind != TableKind::None;
        vols.retain(|(_, v)| !(outside(v) && v.extents.is_empty() && v.start + v.size > usable_end));
        for (_, v) in &vols {
            let end = v.start + v.size;
            if end <= target.size.saturating_sub(tail) {
                continue;
            }
            let name = volume_name(v, t);
            if v.start + MIB > usable_end {
                return Err(Error::Refused(format!("{name} starts past the end of the smaller disk; a disk of at least {} is needed", crate::permit::shown_size(src.size))));
            }
            let tool = ShrinkTool::for_fs(v.fs).map_err(|why| {
                let needed = src.size;
                Error::Refused(format!("{name}: {why}. A disk of at least {} is needed.", crate::permit::shown_size(needed)))
            })?;
            let new_len = usable_end - v.start;
            let min = min_size(v);
            if new_len < min {
                let needed = src.size - (v.size - min);
                return Err(Error::Refused(format!("{name} holds too much to fit. A disk of at least {} is needed.", crate::permit::shown_size(needed))));
            }
            // what lies past the new end is kept in memory until the shrink moves it
            let mut past = v.covered().intersect(new_len, v.size);
            past.union(&v.dropped_ranges().intersect(new_len, v.size));
            overflow += past.total();
            let idx = v.partition.ok_or_else(|| Error::Refused(format!("{name} has no partition to resize")))?;
            new_lens.push((idx, new_len));
            deferred.push((idx, tool, new_len));
        }
        if overflow > memory.saturating_sub(GIB) {
            return Err(Error::Refused(format!(
                "shrinking needs {} of memory for what lies past the new ends; {} is missing",
                crate::permit::shown_size(overflow),
                crate::permit::shown_size(overflow - memory.saturating_sub(GIB))
            )));
        }
    }
    let table = t.layout_for(target.size, &new_lens)?;
    let regions: Vec<(u64, u64)> = table.iter().map(|(o, b)| (*o, b.len() as u64)).collect();
    steps.push(Step::Blank { regions: blank(src.size - tail.min(src.size), target.size) });
    for (i, v) in &vols {
        let shrink = deferred.iter().find(|(idx, _, _)| Some(*idx) == v.partition);
        let ov = if let Some(&(_, _, new_len)) = shrink {
            let mut past = v.covered().intersect(new_len, v.size);
            past.union(&v.dropped_ranges().intersect(new_len, v.size));
            past.total()
        } else {
            0
        };
        steps.push(Step::WriteVolume { volume: *i, start: v.start, len: v.size, overflow: ov });
        if v.inner.is_some() {
            let uuid = String::from_utf8_lossy(&v.fs_uuid).into_owned();
            steps.push(Step::OpenLuks { volume: *i, uuid });
            steps.push(Step::WriteInner { volume: *i });
            steps.push(Step::ReadBackInner { volume: *i });
        }
        steps.push(Step::ReadBack { volume: *i });
        if let Some(&(_, tool, new_len)) = shrink {
            steps.push(Step::Shrink { volume: *i, tool, new_len });
            steps.push(Step::FsCheck { volume: *i, fs: v.fs });
        }
    }
    // only now: a table over partitions that are half written, or over a
    // filesystem that still has its old size, is what a restore cut off in
    // between would leave
    if !regions.is_empty() {
        steps.push(Step::WriteTable { regions });
    }
    steps.push(Step::BootEntry(boot_action(snap, t, esp_has_fallback)));
    let last_end = vols.iter().map(|(_, v)| v.start + v.size).max().unwrap_or(0);
    let free_after = if shrinking { 0 } else { target.size.saturating_sub(tail).saturating_sub(last_end.max(src.size.saturating_sub(tail))) };
    Ok(RestorePlan { target: target.clone(), steps, table, new_lens, free_after, overflow })
}

// The marks of an old partition table, disk array or pool stand within this of
// a disk's ends
const EDGE: u64 = MIB;

// What of the target is emptied first: its two ends, and on a larger disk the
// start of the stretch behind what the backup has
fn blank(src_end: u64, size: u64) -> Vec<(u64, u64)> {
    let mut out = RangeSet::from_ranges([(0, EDGE.min(size)), (size.saturating_sub(EDGE), size)]);
    out.insert(src_end.min(size), (src_end + EDGE).min(size));
    out.iter().map(|(a, b)| (a, b - a)).collect()
}

// Behind what the backup has of a disk, only the new table and zeros at both
// ends of the stretch
pub(crate) fn behind_is_empty(plan: &RestorePlan, src_end: u64, dev: &dyn ReadAt) -> Result<bool> {
    let mut left = RangeSet::new();
    for s in &plan.steps {
        if let Step::Blank { regions } = s {
            left.union(&RangeSet::from_ranges(regions.iter().map(|(a, n)| (*a, a + n))));
        }
    }
    left.remove(0, src_end);
    for (o, b) in &plan.table {
        left.remove(*o, *o + b.len() as u64);
    }
    all_zero(dev, &left)
}

pub(crate) fn write_zeros(out: &mut dyn WriteAt, a: u64, b: u64) -> Result<()> {
    let zeros = vec![0u8; MIB as usize];
    let mut at = a;
    while at < b {
        let n = (b - at).min(MIB);
        out.write_at(at, &zeros[..n as usize])?;
        at += n;
    }
    Ok(())
}

// Keeps back what goes to the first MiB
struct FrontLater<'a, 'b> {
    to: &'a mut Window<'b>,
    kept: Vec<(u64, Vec<u8>)>,
}

impl WriteAt for FrontLater<'_, '_> {
    fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
        let front = EDGE.saturating_sub(off).min(data.len() as u64) as usize;
        if front > 0 {
            self.kept.push((off, data[..front].to_vec()));
        }
        if front < data.len() {
            self.to.write_at(off + front as u64, &data[front..])?;
        }
        Ok(())
    }
    fn size(&self) -> u64 {
        WriteAt::size(self.to)
    }
}

// A volume whose first MiB, by which a system knows it, is empty until all the
// rest is on the disk: for one that no partition table hides until it is whole
pub(crate) fn restore_front_last(store: &dyn BackupStore, v: &VolumeImage, w: &mut Window) -> Result<RangeSet> {
    let end = EDGE.min(w.len);
    write_zeros(w, 0, end)?;
    w.disk.settle()?;
    let mut later = FrontLater { to: w, kept: vec![] };
    let written = restore_volume(store, v, &mut later)?;
    let kept = later.kept;
    w.disk.settle()?;
    for (off, data) in kept {
        w.write_at(off, &data)?;
    }
    w.disk.settle()?;
    Ok(written)
}

pub(crate) struct Window<'a> {
    pub disk: &'a mut dyn Disk,
    pub start: u64,
    pub len: u64,
}

impl WriteAt for Window<'_> {
    fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
        if off + data.len() as u64 > self.len {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "past the partition"));
        }
        self.disk.write_at(self.start + off, data)
    }
    fn size(&self) -> u64 {
        self.len
    }
}

impl ReadAt for Window<'_> {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        if off + buf.len() as u64 > self.len {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "past the partition"));
        }
        ReadAt::read_at(&*self.disk, self.start + off, buf)
    }
    fn size(&self) -> u64 {
        self.len
    }
}

// how far `run` came
#[derive(Debug)]
pub struct Ran {
    // the step it stands before, which is the caller's to do: one that needs a
    // passphrase, a tool, the firmware, or the join of a shrinking volume.
    // Done, `run` goes on from the step after it. None: the restore is done
    pub waits: Option<usize>,
    pub written: RangeSet,
}

// Runs the plan's steps from `from` on, in their order, on the disk its permit
// opened, and stops before the first that is not its own: nothing later is
// done before it, as the steps after it stand on it. Stops for good at the
// first mismatch.
pub fn run(store: &dyn BackupStore, snap: &Snapshot, plan: &RestorePlan, from: usize, target: &mut Target) -> Result<Ran> {
    if (&target.id().serial, &target.id().model, target.id().size) != (&plan.target.serial, &plan.target.model, plan.target.size) {
        return Err(Error::Refused("this plan was made for another disk".into()));
    }
    let disk = target.disk();
    // a volume on a join of the disk and memory is written, and read back, there
    let joined = |v: usize| plan.steps.iter().any(|s| matches!(s, Step::WriteVolume { volume, overflow, .. } if *volume == v && *overflow > 0));
    let mut written = RangeSet::new();
    for (at, step) in plan.steps.iter().enumerate().skip(from) {
        match step {
            Step::Blank { regions } => {
                for (a, n) in regions {
                    write_zeros(disk, *a, a + n)?;
                    written.insert(*a, a + n);
                }
                // on the disk before anything else is
                disk.settle()?;
            }
            Step::WriteTable { .. } => {
                // and the table after everything else is
                disk.settle()?;
                for (o, b) in &plan.table {
                    disk.write_at(*o, b)?;
                    written.insert(*o, *o + b.len() as u64);
                }
            }
            Step::WriteVolume { volume, start, len, .. } if !joined(*volume) => {
                let v = &snap.volumes[*volume];
                if v.layer != Layer::Partition {
                    return Err(Error::Corrupt("a top-level volume inside a mapping".into()));
                }
                let mut w = Window { disk: &mut *disk, start: *start, len: *len };
                let whole = plan.table.is_empty();
                for (a, b) in if whole { restore_front_last(store, v, &mut w)? } else { restore_volume(store, v, &mut w)? }.iter() {
                    written.insert(start + a, start + b);
                }
            }
            Step::ReadBack { volume } if !joined(*volume) => {
                let v = &snap.volumes[*volume];
                disk.settle()?;
                let w = Window { disk: &mut *disk, start: v.start, len: v.size };
                let bad = read_back(store, v, &w)?;
                if !bad.is_empty() {
                    // one that no table hides does not stay as if it were good
                    if plan.table.is_empty() {
                        write_zeros(disk, v.start, v.start + EDGE.min(v.size))?;
                        disk.settle()?;
                    }
                    return Err(Error::Refused(format!("{} chunks read back different from the disk", bad.len())));
                }
            }
            _ => {
                disk.settle()?;
                return Ok(Ran { waits: Some(at), written });
            }
        }
    }
    disk.settle()?;
    Ok(Ran { waits: None, written })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permit::Held;
    use crate::parttable::{read_table, tests::make_gpt};
    use crate::snapshot::{BackupKind, BootEntry, Disk as SrcDisk};

    const LINUX: [u8; 16] = crate::parttable::guid_bytes("0FC63DAF-8483-4772-8E79-3D69D8477DE4");

    fn snap_with(fs: FsKind, used: u64) -> Snapshot {
        let size = 64 * MIB;
        let disk = make_gpt(size, &[(2048, 4095, ESP_TYPE, [1; 16]), (4096, (size / 512) - 34, LINUX, [2; 16])], [9; 16]);
        let table = read_table(&disk, 512).unwrap();
        let mut s = Snapshot::new("pc", "t", BackupKind::Computer);
        s.source.disks.push(SrcDisk { serial: "S".into(), model: "M".into(), size, table: table.clone() });
        for p in &table.parts {
            let mut v = VolumeImage::empty(if p.index == 0 { FsKind::Fat(32) } else { fs }, p.len);
            v.partition = Some(p.index);
            v.guid = p.guid;
            v.start = p.start;
            v.used = if p.index == 0 { MIB / 2 } else { used };
            // its used blocks spread to the end
            if p.index == 1 {
                v.extents.push(crate::image::Extent { stream: 0, stream_off: 0, vol_off: 0, len: used / 2 });
                v.extents.push(crate::image::Extent { stream: 0, stream_off: used / 2, vol_off: p.len - used / 2, len: used / 2 });
            }
            s.volumes.push(v);
        }
        s.source.boot_entries = vec![
            BootEntry { number: 3, label: "USB".into(), partition: [7; 16], loader: "\\EFI\\BOOT\\BOOTX64.EFI".into() },
            BootEntry { number: 1, label: "ubuntu".into(), partition: [1; 16], loader: "\\EFI\\ubuntu\\shimx64.efi".into() },
        ];
        s.source.boot_order = vec![3, 1];
        s
    }

    fn target(size: u64) -> TargetDisk {
        TargetDisk { serial: "T".into(), model: "New".into(), size }
    }

    #[test]
    fn restore_keeps_disk_and_partition_ids() {
        let s = snap_with(FsKind::Ext(4), 4 * MIB);
        for size in [64 * MIB, 128 * MIB] {
            let p = plan(&s, 0, &target(size), &[], 8 * GIB, true).unwrap();
            let mut disk = vec![0u8; size as usize];
            for (o, b) in &p.table {
                disk[*o as usize..*o as usize + b.len()].copy_from_slice(b);
            }
            let t = read_table(&disk, 512).unwrap();
            assert_eq!(t.disk_guid, [9; 16]);
            assert_eq!(t.parts.iter().map(|p| (p.guid, p.start, p.len)).collect::<Vec<_>>(), s.source.disks[0].table.parts.iter().map(|p| (p.guid, p.start, p.len)).collect::<Vec<_>>());
            // the old table goes first and the new one comes last
            assert!(matches!(p.steps[0], Step::Blank { .. }));
            assert!(matches!(p.steps[p.steps.len() - 2], Step::WriteTable { .. }));
            if size > 64 * MIB {
                assert_eq!(p.free_after, 64 * MIB);
            }
        }
    }

    // zeros past the end of a smaller disk need no room; bytes there do, and
    // are not dropped without a word
    #[test]
    fn what_lies_outside_partitions_stops_a_shrink_only_when_it_holds_something() {
        let mut s = snap_with(FsKind::Ext(4), 4 * MIB);
        let mut rest = VolumeImage::empty(FsKind::Unknown, 512);
        rest.start = 63 * MIB;
        s.volumes.push(rest);
        let p = plan(&s, 0, &target(48 * MIB), &[], 8 * GIB, true).unwrap();
        assert!(!p.steps.iter().any(|x| matches!(x, Step::WriteVolume { volume: 2, .. })));
        s.volumes[2].extents.push(crate::image::Extent { stream: 0, stream_off: 0, vol_off: 0, len: 512 });
        let err = plan(&s, 0, &target(48 * MIB), &[], 8 * GIB, true).unwrap_err().to_string();
        assert!(err.contains("outside every partition"), "{err}");
    }

    #[test]
    fn restore_refuses_while_source_attached() {
        let s = snap_with(FsKind::Ext(4), 4 * MIB);
        let other = AttachedDisk { name: "sdb".into(), disk_guid: [9; 16] };
        let err = plan(&s, 0, &target(64 * MIB), &[other], 8 * GIB, true).unwrap_err();
        assert!(err.to_string().contains("attached"));
        plan(&s, 0, &target(64 * MIB), &[AttachedDisk { name: "usb".into(), disk_guid: [4; 16] }], 8 * GIB, true).unwrap();
    }

    #[test]
    fn restore_recreates_boot_entry() {
        let s = snap_with(FsKind::Ext(4), 4 * MIB);
        let t = &s.source.disks[0].table;
        // the USB entry's ESP is not on this disk: the next in order
        assert_eq!(boot_action(&s, t, true), BootAction::Create { label: "ubuntu".into(), partition: [1; 16], loader: "\\EFI\\ubuntu\\shimx64.efi".into() });
        let mut none = s.clone();
        none.source.boot_entries.retain(|e| e.number == 3);
        assert_eq!(boot_action(&none, t, true), BootAction::Fallback { copy_from: None });
        let mut no_order = s.clone();
        no_order.source.boot_order.clear();
        // no order recorded: still the loader of an entry on this disk, through the fallback
        assert_eq!(boot_action(&no_order, t, false), BootAction::Fallback { copy_from: Some("\\EFI\\ubuntu\\shimx64.efi".into()) });
        let p = plan(&s, 0, &target(64 * MIB), &[], 8 * GIB, true).unwrap();
        assert!(matches!(p.steps.last(), Some(Step::BootEntry(BootAction::Create { .. }))));
    }

    #[test]
    fn shrink_plan_per_filesystem() {
        let s = snap_with(FsKind::Ext(4), 4 * MIB);
        let p = plan(&s, 0, &target(48 * MIB), &[], 8 * GIB, true).unwrap();
        assert_eq!(p.new_lens.len(), 1);
        let (idx, len) = p.new_lens[0];
        assert_eq!(idx, 1);
        assert_eq!(2 * MIB + len, 47 * MIB);
        // the part past the new end overflows into memory
        assert_eq!(p.overflow, 2 * MIB);
        // written at its old size onto the join, shrunk by its own tool, checked, then the table
        let kinds: Vec<&Step> = p.steps.iter().collect();
        assert!(matches!(kinds.last().unwrap(), Step::BootEntry(_)));
        assert!(matches!(kinds[kinds.len() - 2], Step::WriteTable { .. }));
        assert!(p.steps.contains(&Step::Shrink { volume: 1, tool: ShrinkTool::Resize2fs, new_len: len }));
        assert!(p.steps.contains(&Step::FsCheck { volume: 1, fs: FsKind::Ext(4) }));
        // the overflow must fit in memory less 1 GiB
        let err = plan(&s, 0, &target(48 * MIB), &[], GIB + MIB, true).unwrap_err();
        assert!(err.to_string().contains("missing"), "{err}");
        // too full to fit
        let full = snap_with(FsKind::Ext(4), 40 * MIB);
        let err = plan(&full, 0, &target(48 * MIB), &[], 8 * GIB, true).unwrap_err();
        assert!(err.to_string().contains("at least"), "{err}");
        for fs in [FsKind::Ntfs, FsKind::Btrfs] {
            plan(&snap_with(fs, 4 * MIB), 0, &target(48 * MIB), &[], 8 * GIB, true).unwrap();
        }
    }

    // The table with the new sizes is written once the filesystem fits them, and
    // nothing that stands on a step of the caller's is done before it
    fn to_erase<'a>(boot: &crate::permit::BootSession, held: &'a mut Held) -> Target<'a> {
        let permit = crate::permit::confirm_skip(boot, &[held], &[crate::permit::shown_size(ReadAt::size(held))]).unwrap().remove(0);
        Target::new(boot, permit, held, &[]).unwrap()
    }

    // The table with the new sizes is written once the filesystem fits them, and
    // nothing that stands on a step of the caller's is done before it
    #[test]
    fn nothing_is_done_before_what_it_stands_on() {
        let s = snap_with(FsKind::Ext(4), 4 * MIB);
        let store = crate::store::MemStore::new([1; 32]);
        let boot = crate::permit::BootSession::new();
        let p = plan(&s, 0, &target(48 * MIB), &[], 8 * GIB, true).unwrap();
        // nothing to write but the table: what matters is when
        let mut snap = s.clone();
        for v in &mut snap.volumes {
            v.streams.clear();
            v.extents.clear();
        }
        let mut disk = vec![0u8; 48 * MIB as usize];
        let mut held = Held::holding(&mut disk, "T", "New", 512);
        let mut target = to_erase(&boot, &mut held);
        let (mut from, mut waited) = (0, Vec::new());
        while let Some(at) = run(&store, &snap, &p, from, &mut target).unwrap().waits {
            let mut head = vec![0u8; MIB as usize];
            ReadAt::read_at(&*target.disk(), 0, &mut head).unwrap();
            let shrunk = waited.iter().any(|w| matches!(w, Step::FsCheck { .. }));
            assert!(shrunk || head.iter().all(|b| *b == 0), "the new table is on the disk before {:?}", p.steps[at]);
            waited.push(p.steps[at].clone());
            from = at + 1;
        }
        let kinds: Vec<&str> = waited.iter().map(|w| match w {
            Step::WriteVolume { volume: 1, .. } => "write",
            Step::ReadBack { volume: 1 } => "read back",
            Step::Shrink { .. } => "shrink",
            Step::FsCheck { .. } => "check",
            Step::BootEntry(_) => "boot",
            other => panic!("not the caller's: {other:?}"),
        }).collect();
        assert_eq!(kinds, ["write", "read back", "shrink", "check", "boot"]);
        drop(held);
        assert!(read_table(&disk, 512).is_ok());
    }

    #[test]
    fn a_disk_is_written_over_only_by_its_permit() {
        let boot = crate::permit::BootSession::new();
        let size = 48 * MIB;
        let mut disk = vec![0u8; size as usize];
        let permit = |held: &Held| crate::permit::confirm_skip(&boot, &[held], &[crate::permit::shown_size(size)]).unwrap().remove(0);
        let other = permit(&Held::holding(disk.clone(), "U", "New", 512));
        let mut held = Held::holding(&mut disk, "T", "New", 512);
        let mine = held.id().unwrap();
        // another disk's, one from before the disk changed, and the disk that holds the backup
        assert!(Target::new(&boot, other, &mut held, &[]).is_err());
        let own = permit(&held);
        assert!(Target::new(&boot, own, &mut held, std::slice::from_ref(&mine)).is_err());
        let own = permit(&held);
        to_erase(&boot, &mut held).disk().write_at(9, &[1]).unwrap();
        assert!(Target::new(&boot, own, &mut held, &[]).is_err());
        to_erase(&boot, &mut held).disk().write_at(9, &[0]).unwrap();
        // and a plan for another disk is not run on it
        let s = snap_with(FsKind::Ext(4), 4 * MIB);
        let elsewhere = TargetDisk { serial: "U".into(), model: "New".into(), size };
        let p = plan(&s, 0, &elsewhere, &[], 8 * GIB, true).unwrap();
        let mut t = to_erase(&boot, &mut held);
        assert!(run(&crate::store::MemStore::new([1; 32]), &s, &p, 0, &mut t).is_err());
        drop(held);
        assert!(disk.iter().all(|b| *b == 0));
    }

    #[test]
    fn shrink_refused_for_xfs() {
        for (fs, why) in [(FsKind::Xfs, "XFS cannot shrink"), (FsKind::Lvm2, "LVM"), (FsKind::Luks(2), "LUKS"), (FsKind::Zfs, "ZFS")] {
            let s = snap_with(fs, 4 * MIB);
            let err = plan(&s, 0, &target(48 * MIB), &[], 8 * GIB, true).unwrap_err().to_string();
            assert!(err.contains(why) && err.contains("partition 2") && err.contains("at least"), "{err}");
        }
    }
}
