// NTFS: the cluster bitmap is the $DATA of $Bitmap (MFT record 6), found
// through the MFT's first record run and decoded from its run list. The
// backup boot sector past the last cluster is kept too.

use super::{bitmap_ranges, le16, le32, le64, FsKind, UsedMap};
use crate::bytes::{RangeSet, ReadAt};
use crate::{corrupt, Result};

pub struct Boot {
    pub bps: u64,
    pub cluster: u64,
    pub total_sectors: u64,
    pub mft_lcn: u64,
    pub record: u64,
    pub serial: [u8; 8],
}

pub fn boot(dev: &dyn ReadAt) -> Result<Boot> {
    let b = dev.read_vec(0, 512)?;
    if &b[3..11] != b"NTFS    " {
        return corrupt("NTFS boot sector");
    }
    let bps = le16(&b, 11) as u64;
    let spc = match b[13] {
        x if x <= 0x80 => x as u64,
        x => 1u64 << (256 - x as u32),
    };
    if !matches!(bps, 512 | 1024 | 2048 | 4096) || spc == 0 {
        return corrupt("NTFS geometry");
    }
    let cluster = bps * spc;
    let cpr = b[64] as i8;
    let record = if cpr > 0 { cpr as u64 * cluster } else { 1u64 << (-cpr as u32) };
    Ok(Boot {
        bps,
        cluster,
        total_sectors: le64(&b, 40),
        mft_lcn: le64(&b, 48),
        record,
        serial: b[72..80].try_into().unwrap(),
    })
}

// an MFT record with its update sequence applied
pub fn record(dev: &dyn ReadAt, b: &Boot, n: u64) -> Result<Vec<u8>> {
    let mut r = dev.read_vec(b.mft_lcn * b.cluster + n * b.record, b.record as usize)?;
    if &r[0..4] != b"FILE" {
        return corrupt("MFT record");
    }
    let usa = le16(&r, 4) as usize;
    let count = le16(&r, 6) as usize;
    if count == 0 || usa + count * 2 > r.len() {
        return corrupt("MFT update sequence");
    }
    let usn = [r[usa], r[usa + 1]];
    for i in 1..count {
        let end = i * b.bps as usize;
        if end > r.len() {
            break;
        }
        if r[end - 2..end] != usn {
            return corrupt("MFT record torn (update sequence mismatch)");
        }
        r[end - 2] = r[usa + 2 * i];
        r[end - 1] = r[usa + 2 * i + 1];
    }
    Ok(r)
}

// the attribute of `kind` (unnamed) in a record
fn attribute(r: &[u8], kind: u32) -> Result<Option<&[u8]>> {
    let mut o = le16(r, 20) as usize;
    while o + 8 <= r.len() {
        let t = le32(r, o);
        if t == 0xffff_ffff {
            break;
        }
        let len = le32(r, o + 4) as usize;
        if len < 16 || o + len > r.len() {
            return corrupt("MFT attribute length");
        }
        if t == kind && r[o + 9] == 0 {
            return Ok(Some(&r[o..o + len]));
        }
        o += len;
    }
    Ok(None)
}

// (lcn, clusters) runs of a non-resident attribute; sparse runs are None
pub fn runs(attr: &[u8]) -> Result<Vec<(Option<u64>, u64)>> {
    if attr[8] == 0 {
        return corrupt("attribute is resident");
    }
    let mut o = le16(attr, 32) as usize;
    let mut lcn: i64 = 0;
    let mut out = Vec::new();
    while o < attr.len() && attr[o] != 0 {
        let h = attr[o];
        let ls = (h & 0xf) as usize;
        let os = (h >> 4) as usize;
        if ls == 0 || ls > 8 || os > 8 || o + 1 + ls + os > attr.len() {
            return corrupt("NTFS run list");
        }
        let mut len = 0u64;
        for i in 0..ls {
            len |= (attr[o + 1 + i] as u64) << (8 * i);
        }
        if os == 0 {
            out.push((None, len));
        } else {
            let mut d = 0i64;
            for i in 0..os {
                d |= (attr[o + 1 + ls + i] as i64) << (8 * i);
            }
            // sign-extend
            let shift = 64 - 8 * os as u32;
            d = (d << shift) >> shift;
            lcn += d;
            if lcn < 0 {
                return corrupt("NTFS run before the volume");
            }
            out.push((Some(lcn as u64), len));
        }
        o += 1 + ls + os;
    }
    Ok(out)
}

pub fn read_runs(dev: &dyn ReadAt, cluster: u64, runs: &[(Option<u64>, u64)], len: u64) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(len as usize);
    for &(lcn, n) in runs {
        let bytes = n * cluster;
        match lcn {
            Some(l) => out.extend_from_slice(&dev.read_vec(l * cluster, bytes as usize)?),
            None => out.resize(out.len() + bytes as usize, 0),
        }
        if out.len() as u64 >= len {
            break;
        }
    }
    if (out.len() as u64) < len {
        return corrupt("NTFS runs shorter than the data");
    }
    out.truncate(len as usize);
    Ok(out)
}

// The bitmap is NTFS' word only when Windows put the volume away: no dirty
// mark, and nothing left to do in its journal ($LogFile). After "Shut down"
// with Fast Startup, or a hibernation, there is.
pub fn unsure(dev: &dyn ReadAt) -> Result<Option<String>> {
    const DIRTY: u16 = 1;
    const CLEAN: u16 = 2;
    const NO_CLIENT: u16 = 0xffff;
    let b = boot(dev)?;
    let volume = record(dev, &b, 3)?;
    let info = attribute(&volume, 0x70)?.and_then(|a| a.get(le16(a, 20) as usize..)?.get(..12));
    let Some(info) = info else { return corrupt("$Volume has no information") };
    if le16(info, 10) & DIRTY != 0 {
        return Ok(Some("Windows marked it to be checked".into()));
    }
    let log = record(dev, &b, 2)?;
    let Some(data) = attribute(&log, 0x80)? else { return corrupt("$LogFile has no data") };
    let runs = runs(data)?;
    let len = le64(data, 48);
    let head = read_runs(dev, b.cluster, &runs, 4096.min(len))?;
    if head.len() < 4096 {
        return corrupt("$LogFile is too short");
    }
    // never used since it was made
    if head[..4] == [0xff; 4] {
        return Ok(None);
    }
    let page = if &head[..4] == b"RSTR" { le32(&head, 16) as u64 } else { 4096 };
    if !(512..=65536).contains(&page) || !page.is_power_of_two() {
        return corrupt("$LogFile page size");
    }
    let both = read_runs(dev, b.cluster, &runs, (2 * page).min(len))?;
    // of its two restart pages, the later one: (its number, put away in order)
    let mut last: Option<(u64, bool)> = None;
    for p in both.chunks(page as usize).filter(|p| p.starts_with(b"RSTR")) {
        let at = le16(p, 24) as usize;
        let Some(area) = p.get(at..at + 16).filter(|_| at + 16 <= 510) else { return corrupt("$LogFile restart area") };
        let (lsn, in_use, flags) = (le64(area, 0), le16(area, 12), le16(area, 14));
        if last.is_none_or(|l| lsn > l.0) {
            last = Some((lsn, in_use == NO_CLIENT || flags & CLEAN != 0));
        }
    }
    Ok(match last {
        Some((_, true)) => None,
        Some((_, false)) => Some("Windows did not shut it down fully (Fast Startup, a hibernation or a crash)".into()),
        None => Some("its journal does not say how it was shut down".into()),
    })
}

pub fn used(dev: &dyn ReadAt) -> Result<UsedMap> {
    let b = boot(dev)?;
    let clusters = b.total_sectors * b.bps / b.cluster;
    let rec = record(dev, &b, 6)?;
    let Some(data) = attribute(&rec, 0x80)? else { return corrupt("$Bitmap has no data") };
    let bitmap_len = le64(data, 48);
    let bitmap = read_runs(dev, b.cluster, &runs(data)?, bitmap_len)?;
    if bitmap.len() as u64 * 8 < clusters {
        return corrupt("$Bitmap shorter than the volume");
    }
    let mut used = RangeSet::new();
    bitmap_ranges(&bitmap, clusters, 0, b.cluster, &mut used);
    // the boot sector always, and its backup in the volume's last sector
    used.insert(0, b.bps);
    let backup = b.total_sectors * b.bps;
    if backup + b.bps <= dev.size() {
        used.insert(backup, backup + b.bps);
    }
    let label = record(dev, &b, 3)
        .ok()
        .and_then(|r| {
            let a = attribute(&r, 0x60).ok().flatten()?;
            let vo = le16(a, 20) as usize;
            let vl = le32(a, 16) as usize;
            let s: Vec<u16> = a.get(vo..vo.checked_add(vl)?)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            Some(String::from_utf16_lossy(&s))
        })
        .unwrap_or_default();
    Ok(UsedMap { fs: FsKind::Ntfs, block: b.cluster as u32, size: dev.size(), used, label, uuid: b.serial.to_vec(), end: clusters * b.cluster, zeros: RangeSet::new(), note: String::new() })
}

pub fn free_clusters(dev: &dyn ReadAt) -> Result<u64> {
    let b = boot(dev)?;
    let m = used(dev)?;
    let clusters = b.total_sectors * b.bps / b.cluster;
    let in_clusters = m.used.intersect(0, clusters * b.cluster).total() / b.cluster;
    Ok(clusters - in_clusters)
}
