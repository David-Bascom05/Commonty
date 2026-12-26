// LVM2 physical volumes: the label and metadata area are kept raw; each
// logical volume's used blocks are found by reading it through its segments
// and mapped back onto the physical volume, so the image needs no
// device-mapper to write back. That holds for a volume a person sees (VISIBLE)
// whose segments are all linear and all on this disk. With any other one here
// (striped, a thin pool or its hidden parts, RAID, a cache, a volume group over
// several disks) everything on the disk outside those is copied: which extents
// are in use, and what a hidden part holds, is not for this code to say.

use super::{le32, le64, FsKind, UsedMap, VolumeMap};
use crate::bytes::{RangeSet, ReadAt};
use crate::image::LogicalVolume;
use crate::{corrupt, Result};
use std::io;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Num(i64),
    Str(String),
    List(Vec<Value>),
    Section(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, k: &str) -> Option<&Value> {
        match self {
            Value::Section(v) => v.iter().find(|(n, _)| n == k).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn num(&self, k: &str) -> Option<i64> {
        match self.get(k)? {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn str(&self, k: &str) -> Option<&str> {
        match self.get(k)? {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn sections(&self) -> Vec<(&str, &Value)> {
        match self {
            Value::Section(v) => v.iter().filter(|(_, v)| matches!(v, Value::Section(_))).map(|(n, v)| (n.as_str(), v)).collect(),
            _ => vec![],
        }
    }
}

// LVM's text metadata: `name = value`, `name { ... }`, lists in [ ], # comments
pub fn parse(text: &str) -> Result<Value> {
    let mut toks: Vec<String> = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'#' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'"' => {
                let mut s = String::from("\"");
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        i += 1;
                    }
                    s.push(b[i] as char);
                    i += 1;
                }
                toks.push(s);
                i += 1;
            }
            b'{' | b'}' | b'[' | b']' | b'=' | b',' => {
                toks.push((c as char).to_string());
                i += 1;
            }
            c if c.is_ascii_whitespace() || c == 0 => i += 1,
            _ => {
                let s = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && !b"{}[]=,#\"".contains(&b[i]) {
                    i += 1;
                }
                toks.push(text[s..i].to_string());
            }
        }
    }
    fn value(t: &[String], p: &mut usize) -> Result<Value> {
        let tok = t.get(*p).ok_or_else(|| crate::Error::Corrupt("LVM metadata ends early".into()))?;
        *p += 1;
        if let Some(s) = tok.strip_prefix('"') {
            return Ok(Value::Str(s.to_string()));
        }
        if tok == "[" {
            let mut v = Vec::new();
            while t.get(*p).map(String::as_str) != Some("]") {
                if t.get(*p).map(String::as_str) == Some(",") {
                    *p += 1;
                    continue;
                }
                v.push(value(t, p)?);
            }
            *p += 1;
            return Ok(Value::List(v));
        }
        tok.parse::<i64>().map(Value::Num).or_else(|_| corrupt("LVM metadata value"))
    }
    fn section(t: &[String], p: &mut usize, top: bool) -> Result<Value> {
        let mut v = Vec::new();
        loop {
            match t.get(*p).map(String::as_str) {
                None if top => return Ok(Value::Section(v)),
                None => return corrupt("LVM metadata section not closed"),
                Some("}") if !top => {
                    *p += 1;
                    return Ok(Value::Section(v));
                }
                Some(name) => {
                    let name = name.to_string();
                    *p += 1;
                    match t.get(*p).map(String::as_str) {
                        Some("=") => {
                            *p += 1;
                            v.push((name, value(t, p)?));
                        }
                        Some("{") => {
                            *p += 1;
                            v.push((name, section(t, p, false)?));
                        }
                        _ => return corrupt("LVM metadata syntax"),
                    }
                }
            }
        }
    }
    section(&toks, &mut 0, true)
}

// what LVM names the hidden parts of its volumes; it gives no volume of a
// person's such a name (lvreserved names, lib/metadata in LVM2)
const PARTS: [&str; 16] =
    ["_tdata", "_tmeta", "_pmspare", "_cdata", "_cmeta", "_corig", "_cvol", "_wcorig", "_rimage", "_rmeta", "_mimage", "_mlog", "_vdata", "_vorigin", "_imeta", "_iorig"];

pub struct Pv {
    pub uuid: String,
    // the label sector and metadata areas, kept raw
    pub raw: RangeSet,
    pub pe_start: u64,
    pub metadata: Value,
}

pub fn read_pv(dev: &dyn ReadAt) -> Result<Pv> {
    let head = dev.read_vec(0, 2048)?;
    let Some(ls) = (0..4).find(|s| &head[s * 512..s * 512 + 8] == b"LABELONE") else { return corrupt("LVM label") };
    let l = &head[ls * 512..ls * 512 + 512];
    if &l[24..32] != b"LVM2 001" {
        return corrupt("LVM label type");
    }
    let pvh = ls * 512 + le32(l, 20) as usize;
    if pvh + 72 > 2048 {
        return corrupt("LVM label offset");
    }
    let pv = dev.read_vec(pvh as u64, 512.min(2048 - pvh))?;
    let uuid = String::from_utf8_lossy(&pv[0..32]).to_string();
    let mut o = 40;
    let mut data = Vec::new();
    let mut mdas = Vec::new();
    for list in [&mut data, &mut mdas] {
        loop {
            if o + 16 > pv.len() {
                return corrupt("LVM disk areas");
            }
            let (off, size) = (le64(&pv, o), le64(&pv, o + 8));
            o += 16;
            if off == 0 {
                break;
            }
            list.push((off, size));
        }
    }
    let Some(&(pe_start, _)) = data.first() else { return corrupt("LVM data area") };
    let mut raw = RangeSet::new();
    raw.insert(0, pe_start);
    let mut text = None;
    for &(mo, ms) in &mdas {
        raw.insert(mo, mo + ms);
        if text.is_some() {
            continue;
        }
        let h = dev.read_vec(mo, 512)?;
        if &h[4..20] != b" LVM2 x[5A%r0N*>" {
            return corrupt("LVM metadata area header");
        }
        let (loff, lsize) = (le64(&h, 40), le64(&h, 48));
        if lsize == 0 || lsize > ms {
            continue;
        }
        let first = lsize.min(ms - loff);
        let mut t = dev.read_vec(mo + loff, first as usize)?;
        // the area is a ring after its 512-byte header
        if first < lsize {
            t.extend(dev.read_vec(mo + 512, (lsize - first) as usize)?);
        }
        text = Some(String::from_utf8_lossy(&t).to_string());
    }
    let Some(text) = text else { return corrupt("LVM metadata text") };
    Ok(Pv { uuid, raw, pe_start, metadata: parse(&text)? })
}

// a logical volume read through its segments on the physical volume
pub struct LvDev<'a> {
    pub dev: &'a dyn ReadAt,
    pub segments: Vec<(u64, u64, u64)>,
    pub size: u64,
}

impl ReadAt for LvDev<'_> {
    fn read_at(&self, mut off: u64, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let Some(&(lo, po, len)) = self.segments.iter().find(|(lo, _, len)| off >= *lo && off < lo + len) else {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "outside the logical volume"));
            };
            let n = ((lo + len - off) as usize).min(buf.len());
            let (head, rest) = buf.split_at_mut(n);
            self.dev.read_at(po + (off - lo), head)?;
            buf = rest;
            off += n as u64;
        }
        Ok(())
    }
    fn size(&self) -> u64 {
        self.size
    }
}

pub fn map(dev: &dyn ReadAt) -> Result<VolumeMap> {
    let pv = read_pv(dev)?;
    let mut used = pv.raw.clone();
    let (vgname, vg) = pv.metadata.sections().into_iter().next().ok_or_else(|| crate::Error::Corrupt("LVM volume group".into()))?;
    let extent = vg.num("extent_size").filter(|&n| n > 0).ok_or_else(|| crate::Error::Corrupt("LVM extent size".into()))? as u64 * 512;
    let pvs = vg.get("physical_volumes").map(|p| p.sections()).unwrap_or_default();
    let this = pvs.iter().find(|(_, p)| p.str("id").map(|s| s.replace('-', "")) == Some(pv.uuid.clone())).map(|(n, _)| n.to_string());
    let Some(this) = this else { return corrupt("this physical volume is not in its volume group") };
    let pe_start = pvs.iter().find(|(n, _)| *n == this).and_then(|(_, p)| p.num("pe_start")).map(|s| s as u64 * 512).unwrap_or(pv.pe_start);
    let mut lvs = Vec::new();
    let mut notes = Vec::new();
    // what is accounted for by a volume's own filesystem
    let mut mapped = pv.raw.clone();
    let mut zeros = RangeSet::new();
    let mut others = Vec::new();
    for (name, lv) in vg.get("logical_volumes").map(|l| l.sections()).unwrap_or_default() {
        let visible = matches!(lv.get("status"), Some(Value::List(s)) if s.contains(&Value::Str("VISIBLE".into())));
        let mut segments: Vec<(u64, u64, u64)> = Vec::new();
        let mut linear = visible && !PARTS.iter().any(|p| name.contains(p));
        for (_, seg) in lv.sections() {
            let (Some(start), Some(count)) = (seg.num("start_extent"), seg.num("extent_count")) else {
                linear = false;
                continue;
            };
            match (seg.str("type") == Some("striped") && seg.num("stripe_count") == Some(1), seg.get("stripes")) {
                (true, Some(Value::List(s))) if s.len() == 2 && s[0] == Value::Str(this.clone()) => {
                    let Value::Num(pe) = s[1] else { return corrupt("LVM stripe") };
                    if start < 0 || count <= 0 || pe < 0 {
                        return corrupt("LVM segment");
                    }
                    segments.push((start as u64 * extent, pe_start + pe as u64 * extent, count as u64 * extent));
                }
                _ => linear = false,
            }
        }
        segments.sort();
        // one after the other from the volume's start, none missing, inside the disk
        let mut size = 0;
        for &(lo, po, len) in &segments {
            linear &= lo == size && po + len <= dev.size() && !mapped.overlaps(po, po + len);
            size += len;
        }
        let mut fs = FsKind::Unknown;
        if linear && size > 0 {
            let inner = super::used_map(&LvDev { dev, segments: segments.clone(), size })?;
            fs = inner.fs;
            // through the segments onto the physical volume
            let through = |r: &RangeSet, into: &mut RangeSet| {
                for (a, b) in r.iter() {
                    for &(lo, po, len) in &segments {
                        let (x, y) = (a.max(lo), b.min(lo + len));
                        if x < y {
                            into.insert(po + (x - lo), po + (y - lo));
                        }
                    }
                }
            };
            through(&inner.used, &mut used);
            through(&inner.zeros, &mut zeros);
            for &(_, po, len) in &segments {
                mapped.insert(po, po + len);
            }
            if !inner.note.is_empty() {
                notes.push(format!("{name}: {}", inner.note));
            }
        } else {
            others.push(name.to_string());
        }
        lvs.push(LogicalVolume { name: format!("{vgname}/{name}"), size, segments, fs });
    }
    if !others.is_empty() {
        let mut rest = RangeSet::from_ranges([(0, dev.size())]);
        rest.subtract(&mapped);
        let (held, empty) = super::by_content(dev, &rest, 4096)?;
        used.union(&held);
        zeros.union(&empty);
        notes.push(format!("all of the rest of the disk was copied: {} not a plain volume on this disk", match &others[..] {
            [one] => format!("{one} is"),
            all => format!("{} are", all.join(", ")),
        }));
    }
    let note = notes.join("; ");
    let map = UsedMap { fs: FsKind::Lvm2, block: 512, size: dev.size(), used, zeros, label: vgname.to_string(), uuid: pv.uuid.into_bytes(), end: dev.size(), note: note.clone() };
    Ok(VolumeMap { map, inner: None, lvs, note })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // a physical volume as pvcreate and vgcreate write it, with `lvs` as
    // (name, [(start extent, count, pv extent)])
    type Segs<'a> = &'a [(u64, u64, u64)];

    pub fn make_pv(size: usize, lvs: &[(&str, Segs)]) -> Vec<u8> {
        let mut text = String::new();
        for (name, segs) in lvs {
            text += &format!("{name} {{\nid = \"y\"\nstatus = [\"READ\", \"WRITE\", \"VISIBLE\"]\nsegment_count = {}\n", segs.len());
            for (i, (start, count, pe)) in segs.iter().enumerate() {
                text += &format!("segment{} {{\nstart_extent = {start}\nextent_count = {count}\ntype = \"striped\"\nstripe_count = 1\nstripes = [\n\"pv0\", {pe}\n]\n}}\n", i + 1);
            }
            text += "}\n";
        }
        make_pv_with(size, &text)
    }

    // the same with the volumes in LVM's own words
    pub fn make_pv_with(size: usize, volumes: &str) -> Vec<u8> {
        let mut d = vec![0u8; size];
        let uuid = "abcdefABCDEF0123456789ghijklmnop";
        d[512..520].copy_from_slice(b"LABELONE");
        d[512 + 20..512 + 24].copy_from_slice(&32u32.to_le_bytes());
        d[512 + 24..512 + 32].copy_from_slice(b"LVM2 001");
        let p = 512 + 32;
        d[p..p + 32].copy_from_slice(uuid.as_bytes());
        d[p + 32..p + 40].copy_from_slice(&(size as u64).to_le_bytes());
        // data area at 1 MiB, then the metadata area at 4 KiB
        d[p + 40..p + 48].copy_from_slice(&(1u64 << 20).to_le_bytes());
        d[p + 72..p + 80].copy_from_slice(&4096u64.to_le_bytes());
        d[p + 80..p + 88].copy_from_slice(&((1u64 << 20) - 4096).to_le_bytes());
        let mut text = String::from("# Generated by LVM2\nvg0 {\nid = \"x\"\nseqno = 3\nextent_size = 2048\nphysical_volumes {\npv0 {\nid = \"abcdef-ABCD-EF01-2345-6789-ghij-klmnop\"\ndevice = \"/dev/sda2\"\nstatus = [\"ALLOCATABLE\"]\npe_start = 2048\npe_count = 7\n}\n}\nlogical_volumes {\n");
        text += volumes;
        text += "}\n}\n";
        let m = 4096;
        d[m + 4..m + 20].copy_from_slice(b" LVM2 x[5A%r0N*>");
        d[m + 40..m + 48].copy_from_slice(&512u64.to_le_bytes());
        d[m + 48..m + 56].copy_from_slice(&(text.len() as u64).to_le_bytes());
        d[m + 512..m + 512 + text.len()].copy_from_slice(text.as_bytes());
        d
    }

    #[test]
    fn lvm_maps_logical_volumes_through_their_segments() {
        let mib = 1u64 << 20;
        // root: LV extents 0-1 at PV extents 3-4, extent 2 at PV extent 0
        let mut d = make_pv(8 << 20, &[("root", &[(0, 2, 3), (2, 1, 0)]), ("data", &[(0, 1, 5)])]);
        // root holds a swap header at its start, data some bytes at its middle
        let root0 = (mib + 3 * mib) as usize;
        d[root0 + 4086..root0 + 4096].copy_from_slice(b"SWAPSPACE2");
        let data0 = (mib + 5 * mib) as usize;
        d[data0 + 8192] = 1;
        let m = map(&d).unwrap();
        assert_eq!(m.map.fs, FsKind::Lvm2);
        assert_eq!(m.lvs.len(), 2);
        assert_eq!(m.lvs[0].name, "vg0/root");
        assert_eq!(m.lvs[0].fs, FsKind::Swap);
        assert_eq!(m.lvs[0].size, 3 * mib);
        let want = RangeSet::from_ranges([(0, mib), (root0 as u64, root0 as u64 + 4096), (data0 as u64 + 8192, data0 as u64 + 12288)]);
        assert_eq!(m.map.used, want);
        let v = parse("a { b = [ \"x\", 1 ] c = -2 # note\n }").unwrap();
        assert_eq!(v.get("a").unwrap().num("c"), Some(-2));
    }

    const MIB: usize = 1 << 20;

    // a byte in every extent, and where each is
    fn filled(mut d: Vec<u8>) -> (Vec<u8>, Vec<u64>) {
        let at: Vec<u64> = (0..7).map(|e| ((1 + e) * MIB + 600_000) as u64).collect();
        for &a in &at {
            d[a as usize] = 1;
        }
        (d, at)
    }

    fn volume(name: &str, visible: bool, segment: &str) -> String {
        let v = if visible { ", \"VISIBLE\"" } else { "" };
        format!("{name} {{\nid = \"y\"\nstatus = [\"READ\", \"WRITE\"{v}]\nsegment_count = 1\nsegment1 {{\nstart_extent = 0\n{segment}\n}}\n}}\n")
    }

    // Every kind of volume that is no plain one on this disk: all of the disk is
    // in the image but what a plain volume beside it calls free, and it is said
    #[test]
    fn a_volume_that_is_not_plain_loses_nothing() {
        let plain = |pe: u32, n: u32| format!("extent_count = {n}\ntype = \"striped\"\nstripe_count = 1\nstripes = [ \"pv0\", {pe} ]");
        for (what, volumes) in [
            ("striped over two disks", volume("data", true, "extent_count = 4\ntype = \"striped\"\nstripe_count = 2\nstripe_size = 128\nstripes = [ \"pv0\", 2, \"pv1\", 0 ]")),
            ("on another disk in part", volume("data", true, "extent_count = 4\ntype = \"striped\"\nstripe_count = 1\nstripes = [ \"pv1\", 0 ]")),
            (
                "a thin pool",
                volume("thin", true, "extent_count = 9\ntype = \"thin\"\nthin_pool = \"pool\"")
                    + &volume("pool", true, "extent_count = 4\ntype = \"thin-pool\"\nmetadata = \"pool_tmeta\"\npool = \"pool_tdata\"")
                    + &volume("pool_tmeta", false, &plain(2, 1))
                    + &volume("pool_tdata", false, &plain(3, 4)),
            ),
            (
                "RAID",
                volume("data", true, "extent_count = 4\ntype = \"raid5\"\ndevice_count = 2\nraids = [ \"data_rmeta_0\", \"data_rimage_0\" ]")
                    + &volume("data_rmeta_0", false, &plain(2, 1))
                    + &volume("data_rimage_0", false, &plain(3, 4)),
            ),
        ] {
            // a hidden part begins with what looks like a filesystem: that of
            // the first thin volume, or of the first stripe
            let mut d = make_pv_with(8 * MIB, &(volume("root", true, &plain(0, 1)) + &volumes));
            for e in [0, 2, 3] {
                d[(1 + e) * MIB..(2 + e) * MIB].copy_from_slice(&crate::usedmap::fat::tests::small(MIB));
            }
            let (d, at) = filled(d);
            let m = map(&d).unwrap();
            assert!(!m.map.used.contains_range(at[0], at[0] + 1), "{what}: root is plain, and calls this free");
            for (e, a) in at.iter().enumerate().skip(1) {
                assert!(m.map.used.contains_range(*a, a + 1), "{what}: extent {e} left out");
            }
            assert!(m.note.contains("copied") && m.note.contains("not a plain volume"), "{what}: {:?}", m.note);
        }
    }

    // the one volume at PV extent 5, its data a MiB further than its start
    fn one(name: &str) -> (Vec<u8>, u64) {
        let mut d = make_pv(16 << 20, &[(name, &[(0, 3, 5)])]);
        let at = (6u64 << 20) + (2 << 20);
        d[at as usize..at as usize + 4096].fill(9);
        (d, at)
    }

    #[test]
    fn a_striped_volume_is_kept_whole_as_its_note_says() {
        let (mut d, at) = one("data");
        let t = d.windows(16).position(|w| w == b"stripe_count = 1").unwrap();
        d[t + 15] = b'2';
        let m = map(&d).unwrap();
        assert!(m.map.used.contains_range(at, at + 4096), "{}", m.note);
    }

    #[test]
    fn a_thin_pools_data_is_not_read_as_its_first_volumes_filesystem() {
        let (mut d, at) = one("pool_tdata");
        d[(6 << 20) + 4086..(6 << 20) + 4096].copy_from_slice(b"SWAPSPACE2");
        let m = map(&d).unwrap();
        assert!(m.map.used.contains_range(at, at + 4096), "taken for {:?}", m.lvs[0].fs);
    }
}
