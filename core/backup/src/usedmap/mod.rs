// Used-block maps, read by our own code from each filesystem's own records
// (device-backups.md, Image streams). Every map is in bytes of the volume
// and includes everything the filesystem needs that is not free: boot
// records, superblocks and their copies, metadata, the journal.

pub mod btrfs;
pub mod ext;
pub mod fat;
pub mod luks;
pub mod lvm;
pub mod ntfs;
pub mod swap;
pub mod xfs;

use crate::bytes::{RangeSet, ReadAt};
use crate::enc::{Reader, Writer};
use crate::image::LogicalVolume;
use crate::{corrupt, Error, Result};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FsKind {
    Unknown,
    Fat(u8),
    Ntfs,
    Ext(u8),
    Xfs,
    Btrfs,
    Swap,
    Luks(u8),
    Lvm2,
    Zfs,
}

impl FsKind {
    pub fn write(&self, w: &mut Writer) {
        let (a, b) = match *self {
            FsKind::Unknown => (0, 0),
            FsKind::Fat(n) => (1, n),
            FsKind::Ntfs => (2, 0),
            FsKind::Ext(n) => (3, n),
            FsKind::Xfs => (4, 0),
            FsKind::Btrfs => (5, 0),
            FsKind::Swap => (6, 0),
            FsKind::Luks(n) => (7, n),
            FsKind::Lvm2 => (8, 0),
            FsKind::Zfs => (9, 0),
        };
        w.u8(a).u8(b);
    }
    pub fn read(r: &mut Reader) -> Result<Self> {
        let (a, b) = (r.u8()?, r.u8()?);
        Ok(match a {
            0 => FsKind::Unknown,
            1 => FsKind::Fat(b),
            2 => FsKind::Ntfs,
            3 => FsKind::Ext(b),
            4 => FsKind::Xfs,
            5 => FsKind::Btrfs,
            6 => FsKind::Swap,
            7 => FsKind::Luks(b),
            8 => FsKind::Lvm2,
            9 => FsKind::Zfs,
            _ => return corrupt("filesystem kind"),
        })
    }
    pub fn name(&self) -> String {
        match self {
            FsKind::Unknown => "unknown".into(),
            FsKind::Fat(n) => format!("FAT{n}"),
            FsKind::Ntfs => "NTFS".into(),
            FsKind::Ext(n) => format!("ext{n}"),
            FsKind::Xfs => "XFS".into(),
            FsKind::Btrfs => "btrfs".into(),
            FsKind::Swap => "swap".into(),
            FsKind::Luks(n) => format!("LUKS{n}"),
            FsKind::Lvm2 => "LVM2".into(),
            FsKind::Zfs => "ZFS".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct UsedMap {
    pub fs: FsKind,
    pub block: u32,
    pub size: u64,
    pub used: RangeSet,
    // blocks that hold zeros and are not known to be free: nothing is copied of
    // them, and a restore writes them as zeros, over what the target had there
    pub zeros: RangeSet,
    pub label: String,
    pub uuid: Vec<u8>,
    // where the filesystem ends; what lies behind it is not its to call free
    pub end: u64,
    // why more was copied than the filesystem says is used; empty: it was believed
    pub note: String,
}

impl UsedMap {
    // a map that is only its blocks in use
    pub fn plain(fs: FsKind, size: u64, used: RangeSet) -> UsedMap {
        UsedMap { fs, block: 4096, size, used, zeros: RangeSet::new(), label: String::new(), uuid: vec![], end: size, note: String::new() }
    }
}

// a volume's map, with the layers below it
#[derive(Debug)]
pub struct VolumeMap {
    pub map: UsedMap,
    // a LUKS container's content: where its data starts, and its map
    pub inner: Option<(u64, Box<VolumeMap>)>,
    pub lvs: Vec<LogicalVolume>,
    pub note: String,
}

/// Where a LUKS container lies. A UUID alone does not say which one: a disk's
/// clone, or the disk it was restored from, carries the same
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Place {
    /// the disk, as the caller named it
    pub serial: String,
    pub model: String,
    pub start: u64,
    pub len: u64,
    /// from `start` on, where its content begins
    pub data_offset: u64,
    pub uuid: String,
}

// opens the LUKS container at a place when the member gives its passphrase;
// None keeps it as ciphertext. One that is open already is found by its place
// too, never by its UUID
pub trait Opener {
    fn open_luks<'a>(&'a mut self, at: &Place) -> Option<Box<dyn ReadAt + 'a>>;
}

pub struct NoOpener;

impl Opener for NoOpener {
    fn open_luks<'a>(&'a mut self, _at: &Place) -> Option<Box<dyn ReadAt + 'a>> {
        None
    }
}

// What a volume says it is. More than one: a filesystem made over another left
// its mark, and which of them is alive cannot be told from here
fn signatures(dev: &dyn ReadAt) -> Result<Vec<(&'static str, Option<FsKind>)>> {
    let size = dev.size();
    let mut head = dev.read_vec(0, 8192.min(size) as usize)?;
    head.resize(8192, 0);
    let mut out: Vec<(&'static str, Option<FsKind>)> = Vec::new();
    if &head[0..6] == b"LUKS\xba\xbe" {
        out.push(("LUKS", Some(FsKind::Luks(u16::from_be_bytes([head[6], head[7]]) as u8))));
    }
    if (0..4).any(|s| &head[s * 512..s * 512 + 8] == b"LABELONE") {
        out.push(("LVM", Some(FsKind::Lvm2)));
    }
    if &head[0..4] == b"XFSB" {
        out.push(("XFS", Some(FsKind::Xfs)));
    }
    if size >= 0x10048 && &dev.read_vec(0x10040, 8)? == b"_BHRfS_M" {
        out.push(("btrfs", Some(FsKind::Btrfs)));
    }
    if size >= 2048 && head[1080] == 0x53 && head[1081] == 0xef {
        out.push(("ext", Some(ext::version(&head[1024..2048]))));
    }
    if &head[3..11] == b"NTFS    " {
        out.push(("NTFS", Some(FsKind::Ntfs)));
    }
    if swap::page_size(dev)?.is_some() {
        out.push(("swap", Some(FsKind::Swap)));
    }
    if let Some(n) = fat::fat_bits(&head) {
        out.push(("FAT", Some(FsKind::Fat(n))));
    }
    if zfs_label(dev)? {
        out.push(("ZFS", Some(FsKind::Zfs)));
    }
    // layers below a filesystem, whose blocks are not where it says, or which
    // it does not know of
    if raid_member(dev, &head)? {
        out.push(("a RAID member", None));
    }
    if head[4096 + 24..4096 + 40] == [0xc6, 0x85, 0x73, 0xf6, 0x4e, 0x1a, 0x45, 0xca, 0x82, 0x65, 0xf7, 0x1f, 0x48, 0xba, 0x6d, 0x81] {
        out.push(("bcache", None));
    }
    // BitLocker's identifier, in its own boot sector or a removable disk's FAT one
    const FVE: [u8; 16] = [0x3b, 0xd6, 0x67, 0x49, 0x29, 0x2e, 0xd8, 0x4a, 0x83, 0x99, 0xf6, 0xa3, 0x39, 0xe3, 0xd0, 0x01];
    if &head[3..11] == b"-FVE-FS-" || head[..512].windows(16).any(|w| w == FVE) {
        out.push(("BitLocker", None));
    }
    Ok(out)
}

// Linux' software RAID keeps its superblock at the start, after 4 KiB, or near
// the end (docs/driver-api/md in the kernel, and mdadm's super0.c, super1.c)
fn raid_member(dev: &dyn ReadAt, head: &[u8]) -> Result<bool> {
    const MD: u32 = 0xa92b_4efc;
    if le32(head, 0) == MD || le32(head, 4096) == MD {
        return Ok(true);
    }
    let size = dev.size();
    let sectors = size / 512;
    let mut ends = Vec::new();
    if sectors > 32 {
        ends.push(((sectors - 16) & !7) * 512);
    }
    if size >= 128 << 10 {
        ends.push((size & !0xffff) - 0x10000);
    }
    for at in ends {
        let m = dev.read_vec(at, 4)?;
        if le32(&m, 0) == MD || be32(&m, 0) == MD {
            return Ok(true);
        }
    }
    Ok(false)
}

// ZFS keeps a ring of uberblocks in the second half of each 256 KiB label; a
// young pool has written few of them, and not the first
fn zfs_label(dev: &dyn ReadAt) -> Result<bool> {
    for label in [0u64, 256 << 10] {
        if dev.size() < label + (256 << 10) {
            break;
        }
        let ring = dev.read_vec(label + (128 << 10), 128 << 10)?;
        if ring.chunks(1024).any(|u| le64(u, 0) == 0x00ba_b10c || be64(u, 0) == 0x00ba_b10c) {
            return Ok(true);
        }
    }
    Ok(false)
}

// the one thing a volume is, or why that cannot be said
fn only(dev: &dyn ReadAt) -> Result<std::result::Result<FsKind, String>> {
    let found = signatures(dev)?;
    Ok(match &found[..] {
        [] => Err("nothing known here".into()),
        [(_, Some(k))] => Ok(*k),
        [(name, None)] => Err(format!("this is {name}")),
        all => Err(format!("it carries the marks of {}", all.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(" and "))),
    })
}

pub fn detect(dev: &dyn ReadAt) -> Result<FsKind> {
    Ok(only(dev)?.unwrap_or(FsKind::Unknown))
}

// What a filesystem says is used, and only where it can be believed: it is the
// only one here, was shut down cleanly and its records read well. In every
// other case all of it is copied, and `note` says why. What lies behind the
// filesystem's end is copied too: it cannot say that this is free.
pub fn used_map(dev: &dyn ReadAt) -> Result<UsedMap> {
    let kind = match only(dev)? {
        Ok(k) => k,
        Err(why) => return everything(dev, FsKind::Unknown, &why),
    };
    let read = (|| -> Result<std::result::Result<UsedMap, String>> {
        let unsure = match kind {
            FsKind::Fat(_) => fat::unsure(dev)?,
            FsKind::Ntfs => ntfs::unsure(dev)?,
            FsKind::Ext(_) => ext::unsure(dev)?,
            FsKind::Xfs => xfs::unsure(dev)?,
            // btrfs never writes over what its last superblock names
            _ => None,
        };
        if let Some(why) = unsure {
            return Ok(Err(why));
        }
        Ok(Ok(match kind {
            FsKind::Fat(_) => fat::used(dev)?,
            FsKind::Ntfs => ntfs::used(dev)?,
            FsKind::Ext(_) => ext::used(dev)?,
            FsKind::Xfs => xfs::used(dev)?,
            FsKind::Btrfs => btrfs::used(dev)?,
            FsKind::Swap => swap::used(dev)?,
            other => return Ok(Err(format!("{} is not read by itself", other.name()))),
        }))
    })();
    let mut map = match read {
        Ok(Ok(m)) => m,
        Ok(Err(why)) => return everything(dev, kind, &why),
        Err(Error::Corrupt(why)) => return everything(dev, kind, &format!("its own records do not read well ({why})")),
        // a record that points past the end; a disk that cannot be read is no such thing
        Err(Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::InvalidInput) => {
            return everything(dev, kind, "its own records point past its end")
        }
        Err(e) => return Err(e),
    };
    let end = map.end.min(dev.size());
    if end < dev.size() {
        let (used, zeros) = by_content(dev, &RangeSet::from_ranges([(end, dev.size())]), 4096)?;
        // a block the filesystem has a part of is its own already
        map.zeros = zeros;
        map.zeros.subtract(&map.used);
        map.used.union(&used);
    }
    Ok(map)
}

// a volume and the layers inside it: a LUKS container's header raw and its
// content through the opened mapping; LVM's metadata raw and each logical
// volume's used blocks through its segments
pub fn map_volume(dev: &dyn ReadAt, opener: &mut dyn Opener) -> Result<VolumeMap> {
    let plain = |map: UsedMap| VolumeMap { note: map.note.clone(), map, inner: None, lvs: vec![] };
    match only(dev)? {
        Ok(FsKind::Luks(v)) => {
            let h = match luks::header(dev) {
                Ok(h) => h,
                Err(Error::Corrupt(why)) => return Ok(plain(everything(dev, FsKind::Luks(v), &why)?)),
                Err(e) => return Err(e),
            };
            let start = h.data_offset.min(dev.size());
            let mut map = UsedMap {
                fs: FsKind::Luks(v),
                block: 4096,
                size: dev.size(),
                used: RangeSet::from_ranges([(0, start)]),
                zeros: RangeSet::new(),
                label: h.label.clone(),
                uuid: h.uuid.as_bytes().to_vec(),
                end: dev.size(),
                note: String::new(),
            };
            let at = Place { len: dev.size(), data_offset: h.data_offset, uuid: h.uuid.clone(), ..Place::default() };
            if let Some(inner) = opener.open_luks(&at) {
                let inner_map = map_volume(&*inner, &mut NoOpener)?;
                // a container may be shorter than its partition: what lies behind
                // it is seen through no mapping, and is kept as it is
                let end = start.checked_add(inner.size()).filter(|e| *e <= dev.size()).ok_or_else(|| Error::Refused(format!("what was opened for the encrypted partition {} is longer than it", h.uuid)))?;
                let (used, zeros) = by_content(dev, &RangeSet::from_ranges([(end, dev.size())]), 4096)?;
                if !used.is_empty() {
                    map.note = format!("{} bytes behind the encrypted container were copied as they are", used.total());
                }
                map.used.union(&used);
                map.zeros = zeros;
                let note = map.note.clone();
                return Ok(VolumeMap { map, inner: Some((h.data_offset, Box::new(inner_map))), lvs: vec![], note });
            }
            // without the passphrase: the ciphertext, which neither compresses nor dedups
            let (used, zeros) = by_content(dev, &RangeSet::from_ranges([(start, dev.size())]), 4096)?;
            map.used.union(&used);
            map.zeros = zeros;
            map.note = "kept as ciphertext: not opened".into();
            Ok(plain(map))
        }
        Ok(FsKind::Lvm2) => match lvm::map(dev) {
            Err(Error::Corrupt(why)) => Ok(plain(everything(dev, FsKind::Lvm2, &why)?)),
            other => other,
        },
        _ => Ok(plain(used_map(dev)?)),
    }
}

// all of a volume, but that zeros are noted and not copied
pub fn everything(dev: &dyn ReadAt, fs: FsKind, why: &str) -> Result<UsedMap> {
    let mut m = nonzero(dev, 4096)?;
    m.fs = fs;
    m.note = format!("all of it was copied: {why}");
    Ok(m)
}

// anything we do not read: its blocks that are not all zeros, and those that are
pub fn nonzero(dev: &dyn ReadAt, block: u64) -> Result<UsedMap> {
    let size = dev.size();
    let (used, zeros) = by_content(dev, &RangeSet::from_ranges([(0, size)]), block)?;
    Ok(UsedMap { fs: FsKind::Unknown, block: block as u32, size, used, zeros, label: String::new(), uuid: vec![], end: size, note: String::new() })
}

// of these ranges, the blocks with anything in them and those with none
pub(crate) fn by_content(dev: &dyn ReadAt, ranges: &RangeSet, block: u64) -> Result<(RangeSet, RangeSet)> {
    let (mut used, mut zeros) = (RangeSet::new(), RangeSet::new());
    let mut buf = vec![0u8; 1 << 20];
    for (start, end) in ranges.iter() {
        let mut at = start;
        while at < end {
            // up to the next MiB, so blocks lie where the volume's do
            let n = (end - at).min((1 << 20) - at % (1 << 20)) as usize;
            dev.read_at(at, &mut buf[..n])?;
            let mut o = 0;
            while o < n {
                let here = at + o as u64;
                let l = ((block - here % block) as usize).min(n - o);
                let into = if buf[o..o + l].iter().any(|&x| x != 0) { &mut used } else { &mut zeros };
                into.insert(here, here + l as u64);
                o += l;
            }
            at += n as u64;
        }
    }
    Ok((used, zeros))
}

pub(crate) fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub(crate) fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
pub(crate) fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
pub(crate) fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
pub(crate) fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
}
pub(crate) fn be64(b: &[u8], o: usize) -> u64 {
    u64::from_be_bytes(b[o..o + 8].try_into().unwrap())
}

pub(crate) fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim_end().to_string()
}

// a bitmap of `count` units of `unit` bytes, starting at byte `base`, into used ranges
pub(crate) fn bitmap_ranges(bits: &[u8], count: u64, base: u64, unit: u64, out: &mut RangeSet) {
    let mut i = 0u64;
    while i < count {
        let byte = bits[(i / 8) as usize];
        if byte == 0 && i % 8 == 0 && i + 8 <= count {
            i += 8;
            continue;
        }
        if byte == 0xff && i % 8 == 0 && i + 8 <= count {
            out.insert(base + i * unit, base + (i + 8) * unit);
            i += 8;
            continue;
        }
        if byte >> (i % 8) & 1 == 1 {
            out.insert(base + i * unit, base + (i + 1) * unit);
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonzero_keeps_only_written_blocks() {
        let mut d = vec![0u8; 3 << 20];
        d[5000] = 1;
        d[(2 << 20) + 4095] = 9;
        let m = nonzero(&d, 4096).unwrap();
        assert_eq!(m.used, RangeSet::from_ranges([(4096, 8192), ((2 << 20), (2 << 20) + 4096)]));
    }

    // Marks of two filesystems, or of a layer below one: whichever the map of
    // one would leave out may be all that the other has
    #[test]
    fn a_volume_that_may_be_something_else_is_copied_whole() {
        let size = 1usize << 20;
        let fat = fat::tests::small(size);
        let far = size - 5000;
        let mark = |at: usize, m: &[u8]| {
            let mut d = fat.clone();
            d[far] = 9;
            d[at..at + m.len()].copy_from_slice(m);
            d
        };
        let left_out = used_map(&mark(far, &[9])).unwrap();
        assert!(left_out.note.is_empty() && !left_out.used.contains_range(far as u64, far as u64 + 1));
        let ub = 0x00ba_b10cu64;
        for (what, d) in [
            ("an old ext", mark(1080, &[0x53, 0xef])),
            ("an old btrfs", mark(0x10040, b"_BHRfS_M")),
            ("a young ZFS pool, its first uberblocks not written yet", mark((128 << 10) + 9 * 4096, &ub.to_le_bytes())),
            ("ZFS from the other byte order", mark((128 << 10) + 1024, &ub.to_be_bytes())),
            ("a RAID member, superblock 1.2", mark(4096, &0xa92b_4efcu32.to_le_bytes())),
            ("superblock 1.0, at the end", mark(((size / 512 - 16) & !7) * 512, &0xa92b_4efcu32.to_le_bytes())),
            ("superblock 0.90", mark(size - 0x10000, &0xa92b_4efcu32.to_le_bytes())),
            ("a removable BitLocker disk", mark(0x1a8, &[0x3b, 0xd6, 0x67, 0x49, 0x29, 0x2e, 0xd8, 0x4a, 0x83, 0x99, 0xf6, 0xa3, 0x39, 0xe3, 0xd0, 0x01])),
        ] {
            let m = used_map(&d).unwrap();
            assert!(m.used.contains_range(far as u64, far as u64 + 1), "{what}: left out");
            assert_eq!(m.fs, FsKind::Unknown, "{what}");
            assert!(m.note.contains("all of it was copied"), "{what}: {}", m.note);
            assert_eq!(map_volume(&d, &mut NoOpener).unwrap().note, m.note, "{what}: not told");
        }
    }

    #[test]
    fn a_filesystem_whose_records_do_not_read_is_copied_whole() {
        let mut d = vec![0u8; 1 << 20];
        d[..4].copy_from_slice(b"XFSB");
        d[500_000] = 3;
        let m = used_map(&d).unwrap();
        assert!(m.used.contains_range(500_000, 500_001) && m.note.contains("do not read"), "{}", m.note);
    }

    // a block of zeros may be a file's: onto a disk that held something else, it
    // has to come back as zeros
    #[test]
    fn zeros_of_a_volume_copied_whole_come_back_as_zeros() {
        let mut d = vec![0u8; 3 << 20];
        for i in (0..d.len()).step_by(12_288) {
            d[i] = 1 + (i % 200) as u8;
        }
        let m = used_map(&d).unwrap();
        let mut store = crate::store::MemStore::new([1; 32]);
        let st = crate::image::write_streams(&mut store, "s", &d, &m, &[], &[]).unwrap();
        let mut v = crate::image::VolumeImage::empty(m.fs, m.size);
        (v.streams, v.extents, v.dropped) = (st.streams, st.extents, st.dropped);
        let mut target = vec![0xeeu8; d.len()];
        crate::image::restore_volume(&store, &v, &mut target).unwrap();
        assert!(target == d, "bytes of the disk's earlier life are left");
        assert!(crate::image::read_back(&store, &v, &target).unwrap().is_empty());
    }

    #[test]
    fn bitmap_ranges_counts_bits() {
        let mut s = RangeSet::new();
        bitmap_ranges(&[0b1000_0101, 0xff, 0x00, 0x01], 26, 100, 10, &mut s);
        assert_eq!(s, RangeSet::from_ranges([(100, 110), (120, 130), (170, 260), (340, 350)]));
    }
}
