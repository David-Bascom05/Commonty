// XFS: each allocation group's free space is the by-block-number btree its
// AGF roots; everything else in the group is used (headers, the free list,
// inodes, the log, data).

use super::{be16, be32, be64, cstr, FsKind, UsedMap};
use crate::bytes::{RangeSet, ReadAt};
use crate::{corrupt, Result};

pub struct Super {
    pub block: u64,
    pub dblocks: u64,
    pub agblocks: u64,
    pub agcount: u64,
    pub sector: u64,
    pub crc: bool,
}

pub fn read_super(dev: &dyn ReadAt) -> Result<Super> {
    let sb = dev.read_vec(0, 512)?;
    if &sb[0..4] != b"XFSB" {
        return corrupt("XFS superblock");
    }
    let s = Super {
        block: be32(&sb, 4) as u64,
        dblocks: be64(&sb, 8),
        agblocks: be32(&sb, 84) as u64,
        agcount: be32(&sb, 88) as u64,
        sector: be16(&sb, 102) as u64,
        crc: be16(&sb, 100) & 0xf == 5,
    };
    if !s.block.is_power_of_two() || s.block < 512 || s.agblocks == 0 || s.agcount == 0 || !s.sector.is_power_of_two() {
        return corrupt("XFS geometry");
    }
    Ok(s)
}

// free extents (AG block, length) of one AG's by-block btree
pub fn free_extents(dev: &dyn ReadAt, s: &Super, ag: u64) -> Result<Vec<(u64, u64)>> {
    let ag_start = ag * s.agblocks * s.block;
    let agf = dev.read_vec(ag_start + s.sector, s.sector as usize)?;
    if &agf[0..4] != b"XAGF" {
        return corrupt("XFS AGF");
    }
    let root = be32(&agf, 16) as u64;
    let levels = be32(&agf, 28);
    let (hdr, magic): (usize, &[u8]) = if s.crc { (56, b"AB3B") } else { (16, b"ABTB") };
    let mut out = Vec::new();
    let mut todo = vec![(root, levels.saturating_sub(1))];
    let mut visited = 0u64;
    while let Some((blk, level)) = todo.pop() {
        visited += 1;
        if visited > s.agblocks || blk >= s.agblocks {
            return corrupt("XFS free-space btree loops or points outside its AG");
        }
        let b = dev.read_vec(ag_start + blk * s.block, s.block as usize)?;
        if &b[0..4] != magic || be16(&b, 4) as u32 != level {
            return corrupt("XFS free-space btree block");
        }
        let n = be16(&b, 6) as usize;
        if level == 0 {
            if hdr + n * 8 > b.len() {
                return corrupt("XFS btree records");
            }
            for i in 0..n {
                let o = hdr + i * 8;
                out.push((be32(&b, o) as u64, be32(&b, o + 4) as u64));
            }
        } else {
            let maxrecs = (s.block as usize - hdr) / 12;
            if n > maxrecs {
                return corrupt("XFS btree node");
            }
            let po = hdr + maxrecs * 8;
            for i in (0..n).rev() {
                todo.push((be32(&b, po + i * 4) as u64, level - 1));
            }
        }
    }
    Ok(out)
}

pub fn used(dev: &dyn ReadAt) -> Result<UsedMap> {
    let s = read_super(dev)?;
    if s.dblocks * s.block > dev.size() {
        return corrupt("XFS filesystem larger than its partition");
    }
    let mut used = RangeSet::new();
    used.insert(0, s.dblocks * s.block);
    for ag in 0..s.agcount {
        let base = ag * s.agblocks;
        for (start, len) in free_extents(dev, &s, ag)? {
            if start + len > s.agblocks {
                return corrupt("XFS free extent past its AG");
            }
            used.remove((base + start) * s.block, (base + start + len) * s.block);
        }
    }
    let sb = dev.read_vec(0, 512)?;
    Ok(UsedMap { fs: FsKind::Xfs, block: s.block as u32, size: dev.size(), used, label: cstr(&sb[108..120]), uuid: sb[32..48].to_vec() })
}
