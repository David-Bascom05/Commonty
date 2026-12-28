// The partition table, read by our code and kept whole as its exact bytes:
// both copies of a GPT, or the MBR with its boot code and every extended
// boot record, with the disk's and every partition's ids. A restore onto a
// disk of the same size writes the bytes back as they were; onto another
// size it moves the backup GPT to the new end and changes only the sizes,
// keeping every id.

use crate::bytes::ReadAt;
use crate::enc::{Reader, Writer};
use crate::{corrupt, Error, Result};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TableKind {
    Gpt,
    Mbr,
    // no table: the disk is one filesystem, or empty
    None,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Partition {
    // the slot in the table (GPT entry number, MBR 0-3 primary, 4.. logical)
    pub index: u32,
    pub start: u64,
    pub len: u64,
    pub type_guid: [u8; 16],
    // GPT's unique partition GUID; for MBR the disk signature and slot
    pub guid: [u8; 16],
    pub name: String,
    pub attrs: u64,
    pub mbr_type: u8,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PartitionTable {
    pub kind: TableKind,
    pub sector: u32,
    pub disk_size: u64,
    // GPT's disk GUID; for MBR the 32-bit disk signature in the first bytes
    pub disk_guid: [u8; 16],
    pub parts: Vec<Partition>,
    // the table's own bytes at their disk offsets
    pub raw: Vec<(u64, Vec<u8>)>,
}

pub const ESP_TYPE: [u8; 16] = guid_bytes("C12A7328-F81F-11D2-BA4B-00A0C93EC93B");
pub const MSR_TYPE: [u8; 16] = guid_bytes("E3C9E316-0B5C-4DB8-817D-F92DF00215AE");

// a GUID as text to its on-disk (mixed-endian) bytes
pub const fn guid_bytes(s: &str) -> [u8; 16] {
    let b = s.as_bytes();
    const fn h(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => panic!("not hex"),
        }
    }
    let mut v = [0u8; 16];
    let mut i = 0;
    let mut j = 0;
    while i < b.len() {
        if b[i] == b'-' {
            i += 1;
            continue;
        }
        v[j] = h(b[i]) << 4 | h(b[i + 1]);
        j += 1;
        i += 2;
    }
    [v[3], v[2], v[1], v[0], v[5], v[4], v[7], v[6], v[8], v[9], v[10], v[11], v[12], v[13], v[14], v[15]]
}

pub fn guid_text(g: &[u8; 16]) -> String {
    format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        g[3], g[2], g[1], g[0], g[5], g[4], g[7], g[6], g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]
    )
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

// the post-MBR gap holds BIOS boot loaders' core images: kept up to this much
const GAP_KEPT: u64 = 1024 * 1024;

pub fn read_table(dev: &dyn ReadAt, sector: u32) -> Result<PartitionTable> {
    let ss = sector as u64;
    let size = dev.size();
    let mbr = dev.read_vec(0, ss as usize)?;
    let none = PartitionTable { kind: TableKind::None, sector, disk_size: size, disk_guid: [0; 16], parts: vec![], raw: vec![] };
    if mbr[510] != 0x55 || mbr[511] != 0xaa {
        return Ok(none);
    }
    let protective = (0..4).any(|i| mbr[446 + i * 16 + 4] == 0xee);
    if protective {
        let h = dev.read_vec(ss, ss as usize)?;
        if &h[0..8] == b"EFI PART" {
            return read_gpt(dev, sector, mbr, h);
        }
    }
    read_mbr(dev, sector, mbr)
}

fn read_gpt(dev: &dyn ReadAt, sector: u32, mbr: Vec<u8>, h: Vec<u8>) -> Result<PartitionTable> {
    let ss = sector as u64;
    let hsize = le32(&h, 12) as usize;
    if !(92..=ss as usize).contains(&hsize) {
        return corrupt("GPT header size");
    }
    let mut hc = h[..hsize].to_vec();
    hc[16..20].fill(0);
    if crc32(&hc) != le32(&h, 16) {
        return corrupt("GPT header checksum");
    }
    let alt = le64(&h, 32);
    let entries_lba = le64(&h, 72);
    let n = le32(&h, 80) as u64;
    let esize = le32(&h, 84) as u64;
    if !(128..=4096).contains(&esize) || n > 1024 {
        return corrupt("GPT entry array");
    }
    let ebytes = n * esize;
    let esecs = ebytes.div_ceil(ss);
    let entries = dev.read_vec(entries_lba * ss, ebytes as usize)?;
    if crc32(&entries) != le32(&h, 88) {
        return corrupt("GPT entries checksum");
    }
    let mut disk_guid = [0u8; 16];
    disk_guid.copy_from_slice(&h[56..72]);
    let mut parts = Vec::new();
    for i in 0..n {
        let e = &entries[(i * esize) as usize..((i + 1) * esize) as usize];
        let type_guid: [u8; 16] = e[0..16].try_into().unwrap();
        if type_guid == [0; 16] {
            continue;
        }
        let first = le64(e, 32);
        let last = le64(e, 40);
        if last < first {
            return corrupt("GPT partition ends before it starts");
        }
        let name: Vec<u16> = e[56..128].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        parts.push(Partition {
            index: i as u32,
            start: first * ss,
            len: (last - first + 1) * ss,
            type_guid,
            guid: e[16..32].try_into().unwrap(),
            name: String::from_utf16_lossy(&name),
            attrs: le64(e, 48),
            mbr_type: 0,
        });
    }
    let primary_end = (entries_lba + esecs) * ss;
    let first_part = parts.iter().map(|p| p.start).min().unwrap_or(primary_end);
    let head_end = primary_end.max(first_part.min(GAP_KEPT)).min(dev.size());
    let mut raw = vec![(0, dev.read_vec(0, head_end as usize)?)];
    raw[0].1[..mbr.len()].copy_from_slice(&mbr);
    // the backup copy: its entries then its header in the last sector
    if (alt + 1) * ss <= dev.size() && alt > esecs {
        let start = (alt - esecs) * ss;
        raw.push((start, dev.read_vec(start, ((esecs + 1) * ss) as usize)?));
    }
    Ok(PartitionTable { kind: TableKind::Gpt, sector, disk_size: dev.size(), disk_guid, parts, raw })
}

fn read_mbr(dev: &dyn ReadAt, sector: u32, mbr: Vec<u8>) -> Result<PartitionTable> {
    let ss = sector as u64;
    let sig = le32(&mbr, 440);
    let mut disk_guid = [0u8; 16];
    disk_guid[..4].copy_from_slice(&sig.to_le_bytes());
    let id = |slot: u32| {
        let mut g = disk_guid;
        g[4..8].copy_from_slice(&slot.to_le_bytes());
        g
    };
    let mut parts = Vec::new();
    let mut raw = Vec::new();
    let mut ext: Option<u64> = None;
    for i in 0..4u32 {
        let e = &mbr[446 + i as usize * 16..446 + i as usize * 16 + 16];
        let t = e[4];
        let lba = le32(e, 8) as u64;
        let count = le32(e, 12) as u64;
        if t == 0 || count == 0 {
            continue;
        }
        if matches!(t, 0x05 | 0x0f | 0x85) {
            ext = Some(lba);
            continue;
        }
        parts.push(Partition { index: i, start: lba * ss, len: count * ss, type_guid: [0; 16], guid: id(i), name: String::new(), attrs: e[0] as u64, mbr_type: t });
    }
    // logical partitions: a chain of extended boot records, each kept raw
    if let Some(ext_start) = ext {
        let mut ebr = ext_start;
        let mut slot = 4u32;
        let mut seen = 0;
        loop {
            let b = dev.read_vec(ebr * ss, ss as usize)?;
            if b[510] != 0x55 || b[511] != 0xaa {
                return corrupt("extended boot record");
            }
            raw.push((ebr * ss, b.clone()));
            let e = &b[446..462];
            if e[4] != 0 && le32(e, 12) != 0 {
                let start = ebr + le32(e, 8) as u64;
                parts.push(Partition { index: slot, start: start * ss, len: le32(e, 12) as u64 * ss, type_guid: [0; 16], guid: id(slot), name: String::new(), attrs: e[0] as u64, mbr_type: e[4] });
                slot += 1;
            }
            let next = &b[462..478];
            seen += 1;
            if next[4] == 0 || seen > 256 {
                break;
            }
            ebr = ext_start + le32(next, 8) as u64;
        }
    }
    let first_part = parts.iter().map(|p| p.start).min().unwrap_or(ss);
    let head_end = ss.max(first_part.min(GAP_KEPT)).min(dev.size());
    let mut head = dev.read_vec(0, head_end as usize)?;
    head[..mbr.len()].copy_from_slice(&mbr);
    raw.insert(0, (0, head));
    Ok(PartitionTable { kind: TableKind::Mbr, sector, disk_size: dev.size(), disk_guid, parts, raw })
}

impl PartitionTable {
    pub fn write(&self, w: &mut Writer) {
        w.u8(match self.kind {
            TableKind::Gpt => 1,
            TableKind::Mbr => 2,
            TableKind::None => 0,
        });
        w.u32(self.sector).u64(self.disk_size).raw(&self.disk_guid);
        w.list(&self.parts, |w, p| {
            w.u32(p.index).u64(p.start).u64(p.len).raw(&p.type_guid).raw(&p.guid).str(&p.name).u64(p.attrs).u8(p.mbr_type);
        });
        w.list(&self.raw, |w, (o, b)| {
            w.u64(*o).bytes(b);
        });
    }

    pub fn read(r: &mut Reader) -> Result<Self> {
        let kind = match r.u8()? {
            0 => TableKind::None,
            1 => TableKind::Gpt,
            2 => TableKind::Mbr,
            _ => return corrupt("table kind"),
        };
        Ok(PartitionTable {
            kind,
            sector: r.u32()?,
            disk_size: r.u64()?,
            disk_guid: r.array()?,
            parts: r.list(|r| {
                Ok(Partition {
                    index: r.u32()?,
                    start: r.u64()?,
                    len: r.u64()?,
                    type_guid: r.array()?,
                    guid: r.array()?,
                    name: r.str()?,
                    attrs: r.u64()?,
                    mbr_type: r.u8()?,
                })
            })?,
            raw: r.list(|r| Ok((r.u64()?, r.bytes()?)))?,
        })
    }

    pub fn hash(&self) -> [u8; 32] {
        let mut w = Writer::new();
        self.write(&mut w);
        *blake3::hash(&w.buf).as_bytes()
    }

    // the bytes to write onto a disk of `disk_size`, partitions resized as
    // `new_len` says (index -> bytes); ids are never changed
    pub fn layout_for(&self, disk_size: u64, new_len: &[(u32, u64)]) -> Result<Vec<(u64, Vec<u8>)>> {
        let resized = |i: u32| new_len.iter().find(|(x, _)| *x == i).map(|(_, l)| *l);
        let ss = self.sector as u64;
        for p in &self.parts {
            let len = resized(p.index).unwrap_or(p.len);
            if p.start + len > disk_size {
                return Err(Error::Refused(format!("partition {} does not fit on the disk", p.index + 1)));
            }
        }
        match self.kind {
            TableKind::None => Ok(vec![]),
            TableKind::Mbr => {
                if new_len.is_empty() {
                    return Ok(self.raw.clone());
                }
                let mut raw = self.raw.clone();
                for p in &self.parts {
                    let Some(len) = resized(p.index) else { continue };
                    let count = u32::try_from(len / ss).map_err(|_| Error::Refused("too large for MBR".into()))?;
                    if p.index < 4 {
                        let o = 446 + p.index as usize * 16 + 12;
                        raw[0].1[o..o + 4].copy_from_slice(&count.to_le_bytes());
                    } else {
                        // the logical partition's own record precedes it
                        let (_, ebr) = raw[1..].iter_mut().filter(|(o, _)| *o < p.start).max_by_key(|(o, _)| *o).ok_or_else(|| Error::Corrupt("logical partition without its record".into()))?;
                        ebr[458..462].copy_from_slice(&count.to_le_bytes());
                    }
                }
                Ok(raw)
            }
            TableKind::Gpt => {
                let same = disk_size == self.disk_size && new_len.is_empty();
                if same {
                    return Ok(self.raw.clone());
                }
                let mut head = self.raw[0].1.clone();
                let hs = ss as usize;
                let h = &head[hs..2 * hs];
                let hsize = le32(h, 12) as usize;
                let entries_lba = le64(h, 72);
                let n = le32(h, 80) as u64;
                let esize = le32(h, 84) as u64;
                let esecs = (n * esize).div_ceil(ss);
                let last_lba = disk_size / ss - 1;
                let eo = (entries_lba * ss) as usize;
                let mut entries = head[eo..eo + (n * esize) as usize].to_vec();
                for p in &self.parts {
                    if let Some(len) = resized(p.index) {
                        let o = (p.index as u64 * esize) as usize;
                        let last = p.start / ss + len / ss - 1;
                        entries[o + 40..o + 48].copy_from_slice(&last.to_le_bytes());
                    }
                }
                let ecrc = crc32(&entries);
                head[eo..eo + entries.len()].copy_from_slice(&entries);
                // the protective MBR covers the whole disk again
                let cover = u32::try_from(last_lba).unwrap_or(u32::MAX);
                for i in 0..4 {
                    let o = 446 + i * 16;
                    if head[o + 4] == 0xee {
                        head[o + 12..o + 16].copy_from_slice(&cover.to_le_bytes());
                    }
                }
                let mut primary = head[hs..hs + hsize].to_vec();
                primary[32..40].copy_from_slice(&last_lba.to_le_bytes());
                primary[48..56].copy_from_slice(&(last_lba - esecs - 1).to_le_bytes());
                primary[88..92].copy_from_slice(&ecrc.to_le_bytes());
                let mut backup = primary.clone();
                backup[24..32].copy_from_slice(&last_lba.to_le_bytes());
                backup[32..40].copy_from_slice(&1u64.to_le_bytes());
                backup[72..80].copy_from_slice(&(last_lba - esecs).to_le_bytes());
                for h in [&mut primary, &mut backup] {
                    h[16..20].fill(0);
                    let c = crc32(h);
                    h[16..20].copy_from_slice(&c.to_le_bytes());
                }
                head[hs..hs + hsize].copy_from_slice(&primary);
                let mut tail = vec![0u8; ((esecs + 1) * ss) as usize];
                tail[..entries.len()].copy_from_slice(&entries);
                tail[(esecs * ss) as usize..(esecs * ss) as usize + hsize].copy_from_slice(&backup);
                Ok(vec![(0, head), ((last_lba - esecs) * ss, tail)])
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // a small GPT disk image, as sgdisk would write it
    pub fn make_gpt(size: u64, parts: &[(u64, u64, [u8; 16], [u8; 16])], disk_guid: [u8; 16]) -> Vec<u8> {
        let ss = 512u64;
        let mut d = vec![0u8; size as usize];
        let last = size / ss - 1;
        d[446 + 4] = 0xee;
        d[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
        d[446 + 12..446 + 16].copy_from_slice(&(last as u32).to_le_bytes());
        d[510] = 0x55;
        d[511] = 0xaa;
        let mut entries = vec![0u8; 128 * 128];
        for (i, (first, lastp, t, g)) in parts.iter().enumerate() {
            let e = &mut entries[i * 128..(i + 1) * 128];
            e[0..16].copy_from_slice(t);
            e[16..32].copy_from_slice(g);
            e[32..40].copy_from_slice(&first.to_le_bytes());
            e[40..48].copy_from_slice(&lastp.to_le_bytes());
            e[56] = b'p';
        }
        let ecrc = crc32(&entries);
        let header = |my: u64, alt: u64, elba: u64| {
            let mut h = vec![0u8; 92];
            h[0..8].copy_from_slice(b"EFI PART");
            h[8..12].copy_from_slice(&0x10000u32.to_le_bytes());
            h[12..16].copy_from_slice(&92u32.to_le_bytes());
            h[24..32].copy_from_slice(&my.to_le_bytes());
            h[32..40].copy_from_slice(&alt.to_le_bytes());
            h[40..48].copy_from_slice(&34u64.to_le_bytes());
            h[48..56].copy_from_slice(&(last - 33).to_le_bytes());
            h[56..72].copy_from_slice(&disk_guid);
            h[72..80].copy_from_slice(&elba.to_le_bytes());
            h[80..84].copy_from_slice(&128u32.to_le_bytes());
            h[84..88].copy_from_slice(&128u32.to_le_bytes());
            h[88..92].copy_from_slice(&ecrc.to_le_bytes());
            let c = crc32(&h);
            h[16..20].copy_from_slice(&c.to_le_bytes());
            h
        };
        d[512..604].copy_from_slice(&header(1, last, 2));
        d[1024..1024 + entries.len()].copy_from_slice(&entries);
        let bo = ((last - 32) * ss) as usize;
        d[bo..bo + entries.len()].copy_from_slice(&entries);
        let ho = (last * ss) as usize;
        d[ho..ho + 92].copy_from_slice(&header(last, 1, last - 32));
        d
    }

    #[test]
    fn gpt_read_keeps_ids_and_both_copies() {
        let g1 = [7u8; 16];
        let disk = make_gpt(4 << 20, &[(2048, 4095, ESP_TYPE, g1), (4096, 8000, MSR_TYPE, [9; 16])], [5; 16]);
        let t = read_table(&disk, 512).unwrap();
        assert_eq!(t.kind, TableKind::Gpt);
        assert_eq!(t.disk_guid, [5; 16]);
        assert_eq!(t.parts.len(), 2);
        assert_eq!(t.parts[0].guid, g1);
        assert_eq!(t.parts[0].start, 2048 * 512);
        assert_eq!(t.parts[0].len, 2048 * 512);
        // same size: written back as the exact bytes
        let mut out = vec![0u8; disk.len()];
        for (o, b) in t.layout_for(disk.len() as u64, &[]).unwrap() {
            out[o as usize..o as usize + b.len()].copy_from_slice(&b);
        }
        let mut ranges = crate::bytes::RangeSet::new();
        for (o, b) in &t.raw {
            ranges.insert(*o, *o + b.len() as u64);
        }
        for (a, b) in ranges.iter() {
            assert_eq!(out[a as usize..b as usize], disk[a as usize..b as usize]);
        }
        let mut w = Writer::new();
        t.write(&mut w);
        assert_eq!(PartitionTable::read(&mut Reader::new(&w.buf)).unwrap(), t);
    }

    #[test]
    fn gpt_on_a_larger_disk_keeps_ids_and_moves_the_backup() {
        let disk = make_gpt(4 << 20, &[(2048, 4095, ESP_TYPE, [1; 16]), (4096, 6000, MSR_TYPE, [2; 16])], [3; 16]);
        let t = read_table(&disk, 512).unwrap();
        let mut big = vec![0u8; 8 << 20];
        for (o, b) in t.layout_for(big.len() as u64, &[(1, 1000 * 512)]).unwrap() {
            big[o as usize..o as usize + b.len()].copy_from_slice(&b);
        }
        let t2 = read_table(&big, 512).unwrap();
        assert_eq!(t2.disk_guid, t.disk_guid);
        assert_eq!(t2.parts.iter().map(|p| p.guid).collect::<Vec<_>>(), t.parts.iter().map(|p| p.guid).collect::<Vec<_>>());
        assert_eq!(t2.parts[1].len, 1000 * 512);
        assert_eq!(t2.raw.len(), 2);
        assert_eq!(t2.raw[1].0 + t2.raw[1].1.len() as u64, big.len() as u64);
    }

    #[test]
    fn mbr_with_logical_partitions() {
        let mut d = vec![0u8; 8 << 20];
        d[440..444].copy_from_slice(&0xdeadbeefu32.to_le_bytes());
        let put = |d: &mut [u8], at: usize, slot: usize, t: u8, lba: u32, n: u32| {
            let o = at + 446 + slot * 16;
            d[o + 4] = t;
            d[o + 8..o + 12].copy_from_slice(&lba.to_le_bytes());
            d[o + 12..o + 16].copy_from_slice(&n.to_le_bytes());
            d[at + 510] = 0x55;
            d[at + 511] = 0xaa;
        };
        put(&mut d, 0, 0, 0x83, 2048, 2048);
        put(&mut d, 0, 1, 0x05, 4096, 8192);
        put(&mut d, 4096 * 512, 0, 0x83, 63, 1000);
        put(&mut d, 4096 * 512, 1, 0x05, 2048, 2000);
        put(&mut d, 6144 * 512, 0, 0x07, 63, 900);
        let t = read_table(&d, 512).unwrap();
        assert_eq!(t.kind, TableKind::Mbr);
        assert_eq!(&t.disk_guid[..4], &0xdeadbeefu32.to_le_bytes());
        assert_eq!(t.parts.len(), 3);
        assert_eq!(t.parts[1].start, (4096 + 63) * 512);
        assert_eq!(t.parts[2].start, (6144 + 63) * 512);
        assert_eq!(t.parts[2].mbr_type, 0x07);
        assert_eq!(t.raw.len(), 3);
        let lay = t.layout_for(d.len() as u64, &[(5, 500 * 512)]).unwrap();
        let mut d2 = d.clone();
        for (o, b) in lay {
            d2[o as usize..o as usize + b.len()].copy_from_slice(&b);
        }
        assert_eq!(read_table(&d2, 512).unwrap().parts[2].len, 500 * 512);
    }
}
