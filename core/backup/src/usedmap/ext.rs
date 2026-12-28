// ext2/3/4: each block group's block bitmap. A group flagged BLOCK_UNINIT
// (with group-descriptor checksums on) has no bitmap on disk; its used
// blocks are made as libext2fs makes them: the superblock and descriptor
// copies the group holds, and the group's own bitmaps and inode table,
// wherever flex_bg put them.

use super::{bitmap_ranges, cstr, le16, le32, FsKind, UsedMap};
use crate::bytes::{RangeSet, ReadAt};
use crate::{corrupt, Result};

const COMPAT_HAS_JOURNAL: u32 = 0x4;
const COMPAT_SPARSE_SUPER2: u32 = 0x200;
const INCOMPAT_EXTENTS: u32 = 0x40;
const INCOMPAT_META_BG: u32 = 0x10;
const INCOMPAT_64BIT: u32 = 0x80;
const INCOMPAT_FLEX_BG: u32 = 0x200;
const RO_SPARSE_SUPER: u32 = 0x1;
const RO_GDT_CSUM: u32 = 0x10;
const RO_BIGALLOC: u32 = 0x200;
const RO_METADATA_CSUM: u32 = 0x400;
const BG_BLOCK_UNINIT: u16 = 0x2;

pub fn version(sb: &[u8]) -> FsKind {
    let compat = le32(sb, 92);
    let incompat = le32(sb, 96);
    if incompat & (INCOMPAT_EXTENTS | INCOMPAT_64BIT | INCOMPAT_FLEX_BG) != 0 {
        FsKind::Ext(4)
    } else if compat & COMPAT_HAS_JOURNAL != 0 {
        FsKind::Ext(3)
    } else {
        FsKind::Ext(2)
    }
}

pub struct Super {
    pub block: u64,
    pub blocks: u64,
    pub first_data_block: u64,
    pub per_group: u64,
    pub groups: u64,
    pub cluster_ratio: u64,
    pub desc_size: u64,
    pub reserved_gdt: u64,
    pub first_meta_bg: u64,
    pub backup_bgs: [u32; 2],
    pub compat: u32,
    pub incompat: u32,
    pub ro: u32,
}

impl Super {
    fn has_super(&self, g: u64) -> bool {
        if g == 0 {
            return true;
        }
        if self.compat & COMPAT_SPARSE_SUPER2 != 0 {
            return g == self.backup_bgs[0] as u64 || g == self.backup_bgs[1] as u64;
        }
        if g <= 1 || self.ro & RO_SPARSE_SUPER == 0 {
            return true;
        }
        if g & 1 == 0 {
            return false;
        }
        for base in [3u64, 5, 7] {
            let mut x = base;
            while x < g {
                x *= base;
            }
            if x == g {
                return true;
            }
        }
        false
    }
    fn group_first(&self, g: u64) -> u64 {
        self.first_data_block + g * self.per_group
    }
    fn descs_per_block(&self) -> u64 {
        self.block / self.desc_size
    }
    fn desc_blocks(&self) -> u64 {
        self.groups.div_ceil(self.descs_per_block())
    }
    // where descriptor block `i` lives
    fn desc_block_loc(&self, i: u64) -> u64 {
        let first = self.first_data_block + 1;
        if self.incompat & INCOMPAT_META_BG == 0 || i < self.first_meta_bg {
            return first + i;
        }
        let g = i * self.descs_per_block();
        self.group_first(g) + self.has_super(g) as u64
    }
}

pub fn read_super(dev: &dyn ReadAt) -> Result<Super> {
    let sb = dev.read_vec(1024, 1024)?;
    if le16(&sb, 56) != 0xef53 {
        return corrupt("ext superblock");
    }
    let log = le32(&sb, 24);
    if log > 6 {
        return corrupt("ext block size");
    }
    let block = 1024u64 << log;
    let incompat = le32(&sb, 96);
    let ro = le32(&sb, 100);
    let compat = le32(&sb, 92);
    let mut blocks = le32(&sb, 4) as u64;
    let mut desc_size = 32;
    if incompat & INCOMPAT_64BIT != 0 {
        blocks |= (le32(&sb, 336) as u64) << 32;
        desc_size = le16(&sb, 254) as u64;
        if desc_size < 32 || !desc_size.is_power_of_two() {
            return corrupt("ext descriptor size");
        }
    }
    let first_data_block = le32(&sb, 20) as u64;
    let cluster_ratio = if ro & RO_BIGALLOC != 0 { 1u64 << (le32(&sb, 28).saturating_sub(log)) } else { 1 };
    let per_group = le32(&sb, 32) as u64;
    if per_group == 0 || blocks <= first_data_block {
        return corrupt("ext geometry");
    }
    let groups = (blocks - first_data_block).div_ceil(per_group);
    Ok(Super {
        block,
        blocks,
        first_data_block,
        per_group,
        groups,
        cluster_ratio,
        desc_size,
        reserved_gdt: le16(&sb, 206) as u64,
        first_meta_bg: le32(&sb, 260) as u64,
        backup_bgs: [le32(&sb, 588), le32(&sb, 592)],
        compat,
        incompat,
        ro,
    })
}

struct Desc {
    block_bitmap: u64,
    inode_bitmap: u64,
    inode_table: u64,
    flags: u16,
}

// The bitmaps are the filesystem's word only once its journal is empty, and it
// was put away in order. A frozen one is: freezing empties the journal
pub fn unsure(dev: &dyn ReadAt) -> Result<Option<String>> {
    const VALID: u16 = 1;
    const ERRORS: u16 = 2;
    const RECOVER: u32 = 0x4;
    const JOURNAL_DEVICE: u32 = 0x8;
    // file types, the journal's recovery, meta_bg, extents, 64 bits, multiple
    // mount protection, flex_bg, large attributes, checksum seed, large folders,
    // data in inodes, encryption, folded case: none moves a bitmap
    const KNOWN: u32 = 0x2 | RECOVER | INCOMPAT_META_BG | INCOMPAT_EXTENTS | INCOMPAT_64BIT | 0x100 | INCOMPAT_FLEX_BG | 0x400 | 0x2000 | 0x4000 | 0x8000 | 0x10000 | 0x20000;
    let sb = dev.read_vec(1024, 1024)?;
    let (state, incompat) = (le16(&sb, 58), le32(&sb, 96));
    Ok(if incompat & JOURNAL_DEVICE != 0 {
        Some("it is another filesystem's journal".into())
    } else if incompat & !KNOWN != 0 {
        Some("it has features this version does not know".into())
    } else if state & ERRORS != 0 {
        Some("it says that it has errors".into())
    } else if state & VALID == 0 || incompat & RECOVER != 0 {
        Some("it was not shut down cleanly".into())
    } else {
        None
    })
}

pub fn used(dev: &dyn ReadAt) -> Result<UsedMap> {
    let s = read_super(dev)?;
    let sbraw = dev.read_vec(1024, 1024)?;
    if s.blocks * s.block > dev.size() {
        return corrupt("ext filesystem larger than its partition");
    }
    let inodes_per_group = le32(&sbraw, 40) as u64;
    let inode_size = if le32(&sbraw, 76) == 0 { 128 } else { le16(&sbraw, 88) as u64 };
    let itable_blocks = (inodes_per_group * inode_size).div_ceil(s.block);
    let mut descs = Vec::with_capacity(s.groups as usize);
    for db in 0..s.desc_blocks() {
        let b = dev.read_vec(s.desc_block_loc(db) * s.block, s.block as usize)?;
        for k in 0..s.descs_per_block() {
            if descs.len() as u64 == s.groups {
                break;
            }
            let d = &b[(k * s.desc_size) as usize..((k + 1) * s.desc_size) as usize];
            let hi = |o: usize| if s.desc_size >= 64 { (le32(d, o) as u64) << 32 } else { 0 };
            descs.push(Desc {
                block_bitmap: le32(d, 0) as u64 | hi(32),
                inode_bitmap: le32(d, 4) as u64 | hi(36),
                inode_table: le32(d, 8) as u64 | hi(40),
                flags: le16(d, 18),
            });
        }
    }
    let csum = s.ro & (RO_GDT_CSUM | RO_METADATA_CSUM) != 0;
    let cb = s.block * s.cluster_ratio;
    let mut used = RangeSet::new();
    // the boot area before the superblock, and block 0 with 1 KiB blocks
    used.insert(0, (s.first_data_block * s.block).max(1024));
    let old_desc_blocks = if s.incompat & INCOMPAT_META_BG != 0 { s.first_meta_bg } else { s.desc_blocks() + s.reserved_gdt };
    let mark = |used: &mut RangeSet, blk: u64, n: u64| {
        // bigalloc: whole clusters
        let a = blk * s.block / cb * cb;
        let b = ((blk + n) * s.block).div_ceil(cb) * cb;
        used.insert(a, b.min(s.blocks * s.block));
    };
    for (g, d) in descs.iter().enumerate() {
        let g = g as u64;
        let first = s.group_first(g);
        let in_group = (s.blocks - first).min(s.per_group);
        if csum && d.flags & BG_BLOCK_UNINIT != 0 {
            // as ext2fs_reserve_super_and_bgd, then the group's own metadata
            let gb = if first == 0 && s.block == 1024 { 1 } else { first };
            if s.has_super(g) {
                mark(&mut used, gb, 1);
            }
            let dpb = s.descs_per_block();
            let meta_bg = g / dpb;
            if s.incompat & INCOMPAT_META_BG == 0 || meta_bg < s.first_meta_bg {
                if s.has_super(g) {
                    mark(&mut used, gb + 1, old_desc_blocks);
                }
            } else if matches!(g % dpb, 0 | 1) || g % dpb == dpb - 1 {
                mark(&mut used, gb + s.has_super(g) as u64, 1);
            }
            for (blk, n) in [(d.inode_table, itable_blocks), (d.block_bitmap, 1), (d.inode_bitmap, 1)] {
                if blk != 0 {
                    mark(&mut used, blk, n);
                }
            }
            continue;
        }
        let bits = in_group.div_ceil(s.cluster_ratio);
        let bm = dev.read_vec(d.block_bitmap * s.block, s.block as usize)?;
        if bits.div_ceil(8) > bm.len() as u64 {
            return corrupt("ext bitmap smaller than its group");
        }
        bitmap_ranges(&bm, bits, first * s.block, cb, &mut used);
    }
    // the last group's bitmap may run past the end
    used.remove(s.blocks * s.block, u64::MAX);
    Ok(UsedMap {
        fs: version(&sbraw),
        block: s.block as u32,
        size: dev.size(),
        used,
        label: cstr(&sbraw[120..136]),
        uuid: sbraw[104..120].to_vec(),
        end: s.blocks * s.block,
        zeros: RangeSet::new(),
        note: String::new(),
    })
}
