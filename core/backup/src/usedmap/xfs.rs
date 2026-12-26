// XFS: each allocation group's free space is the by-block-number btree its
// AGF roots; everything else in the group is used (headers, the free list,
// inodes, the log, data). The free list's blocks are kept as used on purpose (agfl_blocks).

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

// The blocks on one AG's free list (the AGFL, the blocks the allocator keeps back for growing its
// own btrees), as AG block numbers. They hold no data, but they are not in the free-space btree,
// so the used map keeps them as used: a few blocks an AG imaged too many, never one missed.
// `xfs_db freesp` counts them as free; a reader that wants the btree's own free space leaves them out
pub fn agfl_blocks(dev: &dyn ReadAt, s: &Super, ag: u64) -> Result<Vec<u64>> {
    let ag_start = ag * s.agblocks * s.block;
    let agf = dev.read_vec(ag_start + s.sector, s.sector as usize)?;
    if &agf[0..4] != b"XAGF" {
        return corrupt("XFS AGF");
    }
    let (first, count) = (be32(&agf, 40) as u64, be32(&agf, 48) as u64);
    // the list is a ring of 4-byte slots after the header a checksummed filesystem has
    let hdr = if s.crc { 36 } else { 0 };
    let slots = (s.sector - hdr) / 4;
    if count == 0 {
        return Ok(vec![]);
    }
    if count > slots || first >= slots {
        return corrupt("XFS free list");
    }
    let list = dev.read_vec(ag_start + 3 * s.sector, s.sector as usize)?;
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let at = (hdr + ((first + i) % slots) * 4) as usize;
        let blk = be32(&list, at) as u64;
        if blk >= s.agblocks {
            return corrupt("XFS free list block outside its AG");
        }
        out.push(blk);
    }
    Ok(out)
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

// The free-space trees are XFS' word only when its log has nothing left to do:
// the last record in it is then the one an unmount writes (xfs_log_unmount_write
// in the kernel). A frozen filesystem is not told apart from one that crashed.
pub fn unsure(dev: &dyn ReadAt) -> Result<Option<String>> {
    const MAGIC: u32 = 0xfeed_babe;
    const UNMOUNT: u8 = 0x20;
    let s = read_super(dev)?;
    let sb = dev.read_vec(0, 512)?;
    if sb[126] != 0 {
        return Ok(Some("it was being made".into()));
    }
    let (start, blocks, log2) = (be64(&sb, 48), be32(&sb, 96) as u64, sb[124] as u32);
    if start == 0 {
        return Ok(Some("its log is on another disk".into()));
    }
    if log2 >= 32 || (start >> log2) >= s.agcount {
        return corrupt("XFS log start");
    }
    let at = ((start >> log2) * s.agblocks + (start & ((1 << log2) - 1))) * s.block;
    let len = blocks * s.block;
    // the record with the highest number: (it, whether it is an unmount)
    let mut last: Option<(u64, bool)> = None;
    let mut done = 0;
    while done < len {
        let n = (len - done).min(1 << 20);
        let part = dev.read_vec(at + done, n as usize)?;
        for (i, h) in part.chunks_exact(512).enumerate() {
            if be32(h, 0) != MAGIC || !matches!(be32(h, 8) & 0xff, 1..=3) {
                continue;
            }
            let lsn = be64(h, 16);
            if last.is_some_and(|l| lsn <= l.0) {
                continue;
            }
            let heads = (be32(h, 320) as u64).div_ceil(32 << 10).max(1);
            let body = (done + i as u64 * 512 + heads * 512) % len;
            let op = dev.read_vec(at + body, 512)?;
            last = Some((lsn, be32(h, 40) == 1 && op[9] & UNMOUNT != 0));
        }
        done += n;
    }
    Ok(match last {
        Some((_, true)) => None,
        Some((_, false)) => Some("it was not shut down cleanly".into()),
        None => Some("its log says nothing".into()),
    })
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
    Ok(UsedMap { fs: FsKind::Xfs, block: s.block as u32, size: dev.size(), used, label: cstr(&sb[108..120]), uuid: sb[32..48].to_vec(), end: s.dblocks * s.block, zeros: RangeSet::new(), note: String::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    // one AG of 8 sectors' worth: the AGF at sector 1, the free list at sector 3
    fn ag(crc: bool, first: u32, count: u32, list: &[u32]) -> (Vec<u8>, Super) {
        let s = Super { block: 4096, dblocks: 64, agblocks: 64, agcount: 1, sector: 512, crc };
        let mut d = vec![0u8; 64 * 4096];
        d[512..516].copy_from_slice(b"XAGF");
        d[512 + 40..512 + 44].copy_from_slice(&first.to_be_bytes());
        d[512 + 48..512 + 52].copy_from_slice(&count.to_be_bytes());
        let hdr = if crc { 36 } else { 0 };
        for (i, b) in list.iter().enumerate() {
            let at = 3 * 512 + hdr + i * 4;
            d[at..at + 4].copy_from_slice(&b.to_be_bytes());
        }
        (d, s)
    }

    #[test]
    fn the_free_list_is_the_blocks_it_counts_from_its_first_slot_round_the_ring() {
        // a checksummed list has 119 slots after its 36-byte header, a plain one 128
        let (d, s) = ag(true, 0, 3, &[7, 8, 9]);
        assert_eq!(agfl_blocks(&d, &s, 0).unwrap(), vec![7, 8, 9]);
        let (mut d, s) = ag(true, 118, 3, &[]);
        for (slot, b) in [(118u32, 20u32), (0, 21), (1, 22)] {
            let at = 3 * 512 + 36 + slot as usize * 4;
            d[at..at + 4].copy_from_slice(&b.to_be_bytes());
        }
        assert_eq!(agfl_blocks(&d, &s, 0).unwrap(), vec![20, 21, 22], "it wraps");
        let (d, s) = ag(false, 126, 2, &[]);
        assert_eq!(agfl_blocks(&d, &s, 0).unwrap().len(), 2);
        let (d, s) = ag(true, 0, 0, &[]);
        assert!(agfl_blocks(&d, &s, 0).unwrap().is_empty(), "an empty list");
    }

    #[test]
    fn a_free_list_that_cannot_be_is_refused() {
        let (d, s) = ag(true, 0, 500, &[]);
        assert!(agfl_blocks(&d, &s, 0).is_err(), "more blocks than slots");
        let (d, s) = ag(true, 500, 1, &[]);
        assert!(agfl_blocks(&d, &s, 0).is_err(), "a first slot past the ring");
        let (d, s) = ag(true, 0, 1, &[64]);
        assert!(agfl_blocks(&d, &s, 0).is_err(), "a block outside its AG");
    }
}
