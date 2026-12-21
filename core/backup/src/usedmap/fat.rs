// FAT12/16/32 (the EFI system partition): the reserved area, the FATs and
// FAT12/16's root directory are used; a data cluster is used when its FAT
// entry is not zero.

use super::{cstr, le16, le32, FsKind, UsedMap};
use crate::bytes::{RangeSet, ReadAt};
use crate::{corrupt, Result};

pub struct Geometry {
    pub bits: u8,
    pub bps: u64,
    pub spc: u64,
    pub reserved: u64,
    pub fats: u64,
    pub fat_sectors: u64,
    pub root_sectors: u64,
    pub total_sectors: u64,
    pub clusters: u64,
}

impl Geometry {
    pub fn data_start(&self) -> u64 {
        (self.reserved + self.fats * self.fat_sectors + self.root_sectors) * self.bps
    }
    pub fn cluster_bytes(&self) -> u64 {
        self.spc * self.bps
    }
}

pub fn geometry(bs: &[u8]) -> Option<Geometry> {
    if bs.len() < 512 || bs[510] != 0x55 || bs[511] != 0xaa {
        return None;
    }
    let bps = le16(bs, 11) as u64;
    let spc = bs[13] as u64;
    let reserved = le16(bs, 14) as u64;
    let fats = bs[16] as u64;
    let root_entries = le16(bs, 17) as u64;
    let total16 = le16(bs, 19) as u64;
    let fat16 = le16(bs, 22) as u64;
    let total32 = le32(bs, 32) as u64;
    if !matches!(bps, 512 | 1024 | 2048 | 4096) || !spc.is_power_of_two() || spc > 128 || reserved == 0 || fats == 0 || fats > 4 {
        return None;
    }
    let fat_sectors = if fat16 != 0 { fat16 } else { le32(bs, 36) as u64 };
    let total_sectors = if total16 != 0 { total16 } else { total32 };
    let root_sectors = (root_entries * 32).div_ceil(bps);
    let meta = reserved + fats * fat_sectors + root_sectors;
    if fat_sectors == 0 || total_sectors <= meta {
        return None;
    }
    let clusters = (total_sectors - meta) / spc;
    let bits = if clusters < 4085 {
        12
    } else if clusters < 65525 {
        16
    } else {
        32
    };
    Some(Geometry { bits, bps, spc, reserved, fats, fat_sectors, root_sectors, total_sectors, clusters })
}

pub fn fat_bits(head: &[u8]) -> Option<u8> {
    geometry(head).map(|g| g.bits)
}

pub fn entry(fat: &[u8], bits: u8, n: u64) -> u32 {
    match bits {
        12 => {
            let o = (n + n / 2) as usize;
            let v = le16(fat, o) as u32;
            if n % 2 == 0 {
                v & 0xfff
            } else {
                v >> 4
            }
        }
        16 => le16(fat, n as usize * 2) as u32,
        _ => le32(fat, n as usize * 4) & 0x0fff_ffff,
    }
}

pub fn used(dev: &dyn ReadAt) -> Result<UsedMap> {
    let bs = dev.read_vec(0, 512)?;
    let Some(g) = geometry(&bs) else { return corrupt("FAT boot sector") };
    if g.total_sectors * g.bps > dev.size() {
        return corrupt("FAT larger than its partition");
    }
    let fat = dev.read_vec(g.reserved * g.bps, (g.fat_sectors * g.bps) as usize)?;
    if ((g.clusters + 2) * g.bits as u64).div_ceil(8) > fat.len() as u64 {
        return corrupt("FAT shorter than its clusters");
    }
    let mut used = RangeSet::new();
    let data = g.data_start();
    used.insert(0, data);
    let cb = g.cluster_bytes();
    for n in 2..g.clusters + 2 {
        if entry(&fat, g.bits, n) != 0 {
            let a = data + (n - 2) * cb;
            used.insert(a, a + cb);
        }
    }
    let (label_at, id_at) = if g.bits == 32 { (71, 67) } else { (43, 39) };
    Ok(UsedMap {
        fs: FsKind::Fat(g.bits),
        block: cb as u32,
        size: dev.size(),
        used,
        label: cstr(&bs[label_at..label_at + 11]),
        uuid: bs[id_at..id_at + 4].to_vec(),
    })
}
