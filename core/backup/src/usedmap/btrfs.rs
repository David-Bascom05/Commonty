// btrfs: the device's allocated chunks. The superblock's system chunk array
// maps the chunk tree, the chunk tree maps every logical address, the root
// tree finds the device tree, and the device tree's DEV_EXTENT items are
// the byte ranges of this device in use. Single-device filesystems only.

use super::{cstr, le16, le32, le64, FsKind, UsedMap};
use crate::bytes::{RangeSet, ReadAt};
use crate::{corrupt, Result};
use std::collections::BTreeMap;

const SUPER: u64 = 0x10000;
const MIRRORS: [u64; 3] = [0x10000, 64 << 20, 256 << 30];
const CHUNK_ITEM: u8 = 228;
const ROOT_ITEM: u8 = 132;
const DEV_EXTENT: u8 = 204;
const DEV_TREE: u64 = 4;
const HEADER: usize = 101;

type ItemVisit<'a> = dyn FnMut((u64, u8, u64), &[u8]) -> Result<()> + 'a;

pub struct Fs<'a> {
    dev: &'a dyn ReadAt,
    nodesize: u64,
    devid: u64,
    // logical start -> (length, physical start on this device)
    chunks: BTreeMap<u64, (u64, u64)>,
}

fn key(b: &[u8], o: usize) -> (u64, u8, u64) {
    (le64(b, o), b[o + 8], le64(b, o + 9))
}

impl<'a> Fs<'a> {
    fn add_chunk(&mut self, logical: u64, item: &[u8]) -> Result<()> {
        if item.len() < 48 {
            return corrupt("btrfs chunk item");
        }
        let len = le64(item, 0);
        let stripes = le16(item, 44) as usize;
        if stripes == 0 || item.len() < 48 + stripes * 32 {
            return corrupt("btrfs chunk stripes");
        }
        // the first stripe on this device (DUP keeps two on one device)
        for i in 0..stripes {
            let s = 48 + i * 32;
            if le64(item, s) == self.devid {
                self.chunks.insert(logical, (len, le64(item, s + 8)));
                return Ok(());
            }
        }
        corrupt("btrfs chunk on another device: multi-device filesystems are kept as non-zero blocks")
    }

    fn physical(&self, logical: u64) -> Result<u64> {
        match self.chunks.range(..=logical).next_back() {
            Some((&l, &(len, phys))) if logical < l + len => Ok(phys + (logical - l)),
            _ => corrupt("btrfs logical address outside every chunk"),
        }
    }

    fn node(&self, logical: u64) -> Result<Vec<u8>> {
        let b = self.dev.read_vec(self.physical(logical)?, self.nodesize as usize)?;
        if le64(&b, 48) != logical {
            return corrupt("btrfs tree block not where its parent says");
        }
        Ok(b)
    }

    // every leaf item of the tree rooted at `root`: (key, data)
    fn items(&self, root: u64, f: &mut ItemVisit) -> Result<()> {
        let mut todo = vec![root];
        let mut seen = 0;
        while let Some(at) = todo.pop() {
            seen += 1;
            if seen > 1_000_000 {
                return corrupt("btrfs tree too large or looping");
            }
            let b = self.node(at)?;
            let n = le32(&b, 96) as usize;
            let level = b[100];
            if level == 0 {
                for i in 0..n {
                    let o = HEADER + i * 25;
                    if o + 25 > b.len() {
                        return corrupt("btrfs leaf");
                    }
                    let off = HEADER + le32(&b, o + 17) as usize;
                    let size = le32(&b, o + 21) as usize;
                    if off + size > b.len() {
                        return corrupt("btrfs item data");
                    }
                    f(key(&b, o), &b[off..off + size])?;
                }
            } else {
                for i in (0..n).rev() {
                    let o = HEADER + i * 33;
                    if o + 33 > b.len() {
                        return corrupt("btrfs node");
                    }
                    todo.push(le64(&b, o + 17));
                }
            }
        }
        Ok(())
    }
}

// the superblock and the full chunk map
fn open(dev: &dyn ReadAt) -> Result<(Vec<u8>, Fs<'_>)> {
    let sb = dev.read_vec(SUPER, 4096)?;
    if &sb[64..72] != b"_BHRfS_M" {
        return corrupt("btrfs superblock");
    }
    let nodesize = le32(&sb, 148) as u64;
    if !nodesize.is_power_of_two() || !(4096..=65536).contains(&nodesize) {
        return corrupt("btrfs node size");
    }
    let devid = le64(&sb, 201);
    let mut fs = Fs { dev, nodesize, devid, chunks: BTreeMap::new() };
    let n = le32(&sb, 160) as usize;
    if n > 2048 {
        return corrupt("btrfs system chunk array");
    }
    let arr = &sb[811..811 + n];
    let mut o = 0;
    while o + 17 + 48 <= arr.len() {
        let (_, t, logical) = key(arr, o);
        if t != CHUNK_ITEM {
            return corrupt("btrfs system chunk array item");
        }
        let stripes = le16(arr, o + 17 + 44) as usize;
        let len = 48 + stripes * 32;
        fs.add_chunk(logical, &arr[o + 17..(o + 17 + len).min(arr.len())])?;
        o += 17 + len;
    }
    let mut chunk_items = Vec::new();
    fs.items(le64(&sb, 88), &mut |k, d| {
        if k.1 == CHUNK_ITEM {
            chunk_items.push((k.2, d.to_vec()));
        }
        Ok(())
    })?;
    for (logical, item) in chunk_items {
        fs.add_chunk(logical, &item)?;
    }
    Ok((sb, fs))
}

// FIEMAP on btrfs gives logical addresses: the walker's extents through the
// chunk map to this device's offsets, split where a chunk ends
pub fn to_physical(dev: &dyn ReadAt, extents: &[(u64, u64, u64)]) -> Result<Vec<(u64, u64, u64)>> {
    let (_, fs) = open(dev)?;
    let mut out = Vec::new();
    for &(file_off, logical, len) in extents {
        let mut done = 0;
        while done < len {
            let at = logical + done;
            let Some((&l, &(clen, _))) = fs.chunks.range(..=at).next_back() else { return corrupt("btrfs address outside every chunk") };
            let n = (l + clen).saturating_sub(at).min(len - done);
            if n == 0 {
                return corrupt("btrfs address outside every chunk");
            }
            out.push((file_off + done, fs.physical(at)?, n));
            done += n;
        }
    }
    Ok(out)
}

// the DEV_EXTENT ranges (physical start, length) of the device
pub fn dev_extents(dev: &dyn ReadAt) -> Result<Vec<(u64, u64)>> {
    let (sb, fs) = open(dev)?;
    let devid = fs.devid;
    let mut dev_root = None;
    fs.items(le64(&sb, 80), &mut |k, d| {
        if k.0 == DEV_TREE && k.1 == ROOT_ITEM && d.len() >= 239 {
            dev_root = Some(le64(d, 176));
        }
        Ok(())
    })?;
    let Some(dev_root) = dev_root else { return corrupt("btrfs has no device tree") };
    let mut out = Vec::new();
    fs.items(dev_root, &mut |k, d| {
        if k.0 == devid && k.1 == DEV_EXTENT && d.len() >= 32 {
            out.push((k.2, le64(d, 24)));
        }
        Ok(())
    })?;
    Ok(out)
}

pub fn used(dev: &dyn ReadAt) -> Result<UsedMap> {
    let sb = dev.read_vec(SUPER, 4096)?;
    let total = le64(&sb, 112);
    if total > dev.size() {
        return corrupt("btrfs filesystem larger than its partition");
    }
    let mut used = RangeSet::new();
    // the first MiB btrfs never allocates (boot loaders may live there), and the superblock copies
    used.insert(0, (1 << 20).min(total));
    for m in MIRRORS {
        if m + 4096 <= total {
            used.insert(m, m + 4096);
        }
    }
    for (start, len) in dev_extents(dev)? {
        if start + len > total {
            return corrupt("btrfs device extent past the device");
        }
        used.insert(start, start + len);
    }
    Ok(UsedMap {
        fs: FsKind::Btrfs,
        block: le32(&sb, 144),
        size: dev.size(),
        used,
        label: cstr(&sb[299..299 + 256]),
        uuid: sb[32..48].to_vec(),
        end: total,
        zeros: RangeSet::new(),
        note: String::new(),
    })
}
