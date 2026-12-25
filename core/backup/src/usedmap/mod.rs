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

use crate::bytes::{RangeSet, ReadAt, Slice};
use crate::enc::{Reader, Writer};
use crate::image::LogicalVolume;
use crate::{corrupt, Result};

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
    pub label: String,
    pub uuid: Vec<u8>,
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

// opens a LUKS container when the member gives its passphrase; None keeps it
// as ciphertext
pub trait Opener {
    fn open_luks<'a>(&'a mut self, uuid: &str) -> Option<Box<dyn ReadAt + 'a>>;
}

pub struct NoOpener;

impl Opener for NoOpener {
    fn open_luks<'a>(&'a mut self, _uuid: &str) -> Option<Box<dyn ReadAt + 'a>> {
        None
    }
}

pub fn detect(dev: &dyn ReadAt) -> Result<FsKind> {
    let size = dev.size();
    let head = dev.read_vec(0, 4096.min(size) as usize)?;
    if head.len() >= 8 && &head[0..6] == b"LUKS\xba\xbe" {
        return Ok(FsKind::Luks(u16::from_be_bytes([head[6], head[7]]) as u8));
    }
    if head.len() >= 2048 && (0..4).any(|s| &head[s * 512..s * 512 + 8] == b"LABELONE") {
        return Ok(FsKind::Lvm2);
    }
    if head.len() >= 4 && &head[0..4] == b"XFSB" {
        return Ok(FsKind::Xfs);
    }
    if size >= 0x10048 && &dev.read_vec(0x10040, 8)? == b"_BHRfS_M" {
        return Ok(FsKind::Btrfs);
    }
    if head.len() >= 1082 && head[1080] == 0x53 && head[1081] == 0xef {
        return Ok(ext::version(&dev.read_vec(1024, 1024)?));
    }
    if head.len() >= 11 && &head[3..11] == b"NTFS    " {
        return Ok(FsKind::Ntfs);
    }
    if swap::page_size(dev)?.is_some() {
        return Ok(FsKind::Swap);
    }
    if let Some(n) = fat::fat_bits(&head) {
        return Ok(FsKind::Fat(n));
    }
    if size >= 256 * 1024 && zfs_label(dev)? {
        return Ok(FsKind::Zfs);
    }
    Ok(FsKind::Unknown)
}

// ZFS keeps an uberblock array in the second half of each 256 KiB label
fn zfs_label(dev: &dyn ReadAt) -> Result<bool> {
    let ub = dev.read_vec(128 * 1024, 8)?;
    let m = u64::from_le_bytes(ub.try_into().unwrap());
    Ok(m == 0x00bab10c || m.swap_bytes() == 0x00bab10c)
}

pub fn used_map(dev: &dyn ReadAt) -> Result<UsedMap> {
    match detect(dev)? {
        FsKind::Fat(_) => fat::used(dev),
        FsKind::Ntfs => ntfs::used(dev),
        FsKind::Ext(_) => ext::used(dev),
        FsKind::Xfs => xfs::used(dev),
        FsKind::Btrfs => btrfs::used(dev),
        FsKind::Swap => swap::used(dev),
        fs => {
            let mut m = nonzero(dev, 4096)?;
            m.fs = fs;
            Ok(m)
        }
    }
}

// a volume and the layers inside it: a LUKS container's header raw and its
// content through the opened mapping; LVM's metadata raw and each logical
// volume's used blocks through its segments
pub fn map_volume(dev: &dyn ReadAt, opener: &mut dyn Opener) -> Result<VolumeMap> {
    match detect(dev)? {
        FsKind::Luks(v) => {
            let h = luks::header(dev)?;
            let mut map = UsedMap { fs: FsKind::Luks(v), block: 4096, size: dev.size(), used: RangeSet::new(), label: h.label.clone(), uuid: h.uuid.as_bytes().to_vec() };
            map.used.insert(0, h.data_offset.min(dev.size()));
            match opener.open_luks(&h.uuid) {
                Some(inner) => {
                    let inner_map = map_volume(&*inner, &mut NoOpener)?;
                    Ok(VolumeMap { map, inner: Some((h.data_offset, Box::new(inner_map))), lvs: vec![], note: String::new() })
                }
                None => {
                    // without the passphrase: the ciphertext, which neither compresses nor dedups
                    let rest = nonzero(&Slice { dev, start: h.data_offset, len: dev.size().saturating_sub(h.data_offset) }, 4096)?;
                    for (a, b) in rest.used.iter() {
                        map.used.insert(a + h.data_offset, b + h.data_offset);
                    }
                    Ok(VolumeMap { map, inner: None, lvs: vec![], note: "kept as ciphertext: not opened".into() })
                }
            }
        }
        FsKind::Lvm2 => lvm::map(dev),
        FsKind::Zfs => {
            let mut map = nonzero(dev, 4096)?;
            map.fs = FsKind::Zfs;
            Ok(VolumeMap { map, inner: None, lvs: vec![], note: "kept as non-zero blocks".into() })
        }
        FsKind::Unknown => Ok(VolumeMap { map: nonzero(dev, 4096)?, inner: None, lvs: vec![], note: "kept as non-zero blocks".into() }),
        _ => Ok(VolumeMap { map: used_map(dev)?, inner: None, lvs: vec![], note: String::new() }),
    }
}

// anything we do not read: its blocks that are not all zeros
pub fn nonzero(dev: &dyn ReadAt, block: u64) -> Result<UsedMap> {
    let size = dev.size();
    let mut used = RangeSet::new();
    let step = 1u64 << 20;
    let mut buf = vec![0u8; step as usize];
    let mut at = 0;
    while at < size {
        let n = (size - at).min(step) as usize;
        dev.read_at(at, &mut buf[..n])?;
        for (i, b) in buf[..n].chunks(block as usize).enumerate() {
            if b.iter().any(|&x| x != 0) {
                let s = at + i as u64 * block;
                used.insert(s, s + b.len() as u64);
            }
        }
        at += n as u64;
    }
    Ok(UsedMap { fs: FsKind::Unknown, block: block as u32, size, used, label: String::new(), uuid: vec![] })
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

    #[test]
    fn bitmap_ranges_counts_bits() {
        let mut s = RangeSet::new();
        bitmap_ranges(&[0b1000_0101, 0xff, 0x00, 0x01], 26, 100, 10, &mut s);
        assert_eq!(s, RangeSet::from_ranges([(100, 110), (120, 130), (170, 260), (340, 350)]));
    }
}
