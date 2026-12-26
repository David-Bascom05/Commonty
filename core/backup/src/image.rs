// Image streams (device-backups.md, Image streams). A volume is kept as its
// used blocks: each file of 64 KiB or more gives its blocks in the file's own
// order as a stream of its own (so it is the same chunks as the file in
// Files), everything else goes in volume order as one more stream, and the
// extent map says where each range of each stream lies on the volume. The
// walk that orders the blocks also writes the file index, a tree naming
// every file with where its bytes lie in the streams.

use crate::bytes::{RangeSet, ReadAt, WriteAt};
use crate::enc::{Reader, Writer};
use crate::store::{get_verified, put_stream, read_refs, write_refs, BackupStore, ChunkId, ChunkRef};
use crate::tree::{Content, Entry, ImageLoc, Kind, TreeWriter};
use crate::usedmap::{FsKind, UsedMap};
use crate::{corrupt, Error, Result};
use std::collections::BTreeMap;
use std::io::Read;

// files this large or larger get a stream of their own
pub const FILE_ORDER_MIN: u64 = 64 * 1024;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Stream {
    pub chunks: Vec<ChunkRef>,
    pub len: u64,
    // a file-order stream (one file's data) or the volume-order rest
    pub file: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Extent {
    pub stream: u32,
    pub stream_off: u64,
    pub vol_off: u64,
    pub len: u64,
}

// a file dropped from the image by its extents (a swap file, the device key
// file); restore writes its ranges as zeros so it comes back empty. Without a
// path: blocks that held zeros, in a volume of which all was copied
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Dropped {
    pub path: Vec<u8>,
    pub ranges: Vec<(u64, u64)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    // offsets are the partition's (or the whole disk's, without a table)
    Partition,
    // offsets are the opened LUKS mapping's, whose data starts this far into the partition
    LuksContent { data_offset: u64 },
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LogicalVolume {
    pub name: String,
    pub size: u64,
    // (offset in the volume, offset on the physical volume, length)
    pub segments: Vec<(u64, u64, u64)>,
    pub fs: FsKind,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VolumeImage {
    // the disk (index in the snapshot's disks) and partition slot it came from
    pub disk: u32,
    pub partition: Option<u32>,
    pub guid: [u8; 16],
    pub start: u64,
    pub size: u64,
    pub fs: FsKind,
    pub label: String,
    pub fs_uuid: Vec<u8>,
    pub block: u32,
    pub used: u64,
    pub layer: Layer,
    pub streams: Vec<Stream>,
    pub extents: Vec<Extent>,
    pub dropped: Vec<Dropped>,
    pub index: Option<Vec<ChunkRef>>,
    // a LUKS container's content, read through the opened mapping
    pub inner: Option<Box<VolumeImage>>,
    pub lvs: Vec<LogicalVolume>,
    // why the volume is kept as it is ("taken live", "kept as non-zero blocks")
    pub note: String,
}

impl VolumeImage {
    pub fn empty(fs: FsKind, size: u64) -> Self {
        VolumeImage {
            disk: 0,
            partition: None,
            guid: [0; 16],
            start: 0,
            size,
            fs,
            label: String::new(),
            fs_uuid: vec![],
            block: 4096,
            used: 0,
            layer: Layer::Partition,
            streams: vec![],
            extents: vec![],
            dropped: vec![],
            index: None,
            inner: None,
            lvs: vec![],
            note: String::new(),
        }
    }

    pub fn write(&self, w: &mut Writer) {
        w.u32(self.disk);
        w.opt(&self.partition, |w, p| {
            w.u32(*p);
        });
        w.raw(&self.guid).u64(self.start).u64(self.size);
        self.fs.write(w);
        w.str(&self.label).bytes(&self.fs_uuid).u32(self.block).u64(self.used);
        match self.layer {
            Layer::Partition => w.u8(0),
            Layer::LuksContent { data_offset } => w.u8(1).u64(data_offset),
        };
        w.list(&self.streams, |w, s| {
            write_refs(w, &s.chunks);
            w.u64(s.len).bool(s.file);
        });
        w.list(&self.extents, |w, e| {
            w.u32(e.stream).u64(e.stream_off).u64(e.vol_off).u64(e.len);
        });
        w.list(&self.dropped, |w, d| {
            w.bytes(&d.path).list(&d.ranges, |w, (a, b)| {
                w.u64(*a).u64(*b);
            });
        });
        w.opt(&self.index, |w, i| write_refs(w, i));
        w.opt(&self.inner, |w, i| i.write(w));
        w.list(&self.lvs, |w, l| {
            w.str(&l.name).u64(l.size).list(&l.segments, |w, (a, b, c)| {
                w.u64(*a).u64(*b).u64(*c);
            });
            l.fs.write(w);
        });
        w.str(&self.note);
    }

    pub fn read(r: &mut Reader) -> Result<Self> {
        Ok(VolumeImage {
            disk: r.u32()?,
            partition: r.opt(|r| r.u32())?,
            guid: r.array()?,
            start: r.u64()?,
            size: r.u64()?,
            fs: FsKind::read(r)?,
            label: r.str()?,
            fs_uuid: r.bytes()?,
            block: r.u32()?,
            used: r.u64()?,
            layer: match r.u8()? {
                0 => Layer::Partition,
                1 => Layer::LuksContent { data_offset: r.u64()? },
                _ => return corrupt("volume layer"),
            },
            streams: r.list(|r| Ok(Stream { chunks: read_refs(r)?, len: r.u64()?, file: r.bool()? }))?,
            extents: r.list(|r| Ok(Extent { stream: r.u32()?, stream_off: r.u64()?, vol_off: r.u64()?, len: r.u64()? }))?,
            dropped: r.list(|r| Ok(Dropped { path: r.bytes()?, ranges: r.list(|r| Ok((r.u64()?, r.u64()?)))? }))?,
            index: r.opt(read_refs)?,
            inner: r.opt(|r| Ok(Box::new(VolumeImage::read(r)?)))?,
            lvs: r.list(|r| {
                Ok(LogicalVolume {
                    name: r.str()?,
                    size: r.u64()?,
                    segments: r.list(|r| Ok((r.u64()?, r.u64()?, r.u64()?)))?,
                    fs: FsKind::read(r)?,
                })
            })?,
            note: r.str()?,
        })
    }

    // the volume's ranges the image covers, from the extent map
    pub fn covered(&self) -> RangeSet {
        RangeSet::from_ranges(self.extents.iter().map(|e| (e.vol_off, e.vol_off + e.len)))
    }

    pub fn dropped_ranges(&self) -> RangeSet {
        RangeSet::from_ranges(self.dropped.iter().flat_map(|d| d.ranges.iter().copied()))
    }

    pub fn all_chunks(&self) -> impl Iterator<Item = &ChunkRef> {
        self.streams.iter().flat_map(|s| s.chunks.iter())
    }
}

// one file as the walker found it: path components, its metadata, and its
// data's extents as (offset in the file, offset on the volume, length)
#[derive(Clone, Debug)]
pub struct FileMap {
    pub path: Vec<Vec<u8>>,
    pub entry: Entry,
    pub extents: Vec<(u64, u64, u64)>,
}

// reads a list of volume ranges as one stream
struct Pieces<'a> {
    dev: &'a dyn ReadAt,
    pieces: &'a [(u64, u64)],
    idx: usize,
    pos: u64,
}

impl Read for Pieces<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.idx < self.pieces.len() {
            let (start, len) = self.pieces[self.idx];
            if self.pos < len {
                let n = ((len - self.pos) as usize).min(buf.len()).min(1 << 20);
                self.dev.read_at(start + self.pos, &mut buf[..n])?;
                self.pos += n as u64;
                return Ok(n);
            }
            self.idx += 1;
            self.pos = 0;
        }
        Ok(0)
    }
}

pub struct Streams {
    pub streams: Vec<Stream>,
    pub extents: Vec<Extent>,
    pub dropped: Vec<Dropped>,
    pub index: Option<Vec<ChunkRef>>,
}

// cuts a volume's used blocks into streams and stores them. `drop` names
// files left out by their extents; their ranges leave the used map. The map's
// zeros are kept as one more such, without a name: a restore writes them.
pub fn write_streams(
    store: &mut dyn BackupStore,
    session: &str,
    dev: &dyn ReadAt,
    map: &UsedMap,
    files: &[FileMap],
    drop: &[Dropped],
) -> Result<Streams> {
    let mut dropped = drop.to_vec();
    if !map.zeros.is_empty() {
        dropped.push(Dropped { path: vec![], ranges: map.zeros.iter().collect() });
    }
    let mut remaining = map.used.clone();
    for d in drop {
        for &(a, b) in &d.ranges {
            remaining.remove(a, b);
        }
    }
    let mut streams = Vec::new();
    let mut extents = Vec::new();
    let mut order: Vec<&FileMap> = files.iter().collect();
    order.sort_by(|a, b| a.path.cmp(&b.path));
    for f in &order {
        if f.entry.kind != Kind::File || f.entry.size < FILE_ORDER_MIN {
            continue;
        }
        // the file's bytes in its own order, cut at its size; a block another
        // file already took (a shared extent) stays with that file
        let mut pieces = Vec::new();
        let mut exts = f.extents.clone();
        exts.sort();
        for &(logical, phys, len) in &exts {
            if logical >= f.entry.size {
                continue;
            }
            let len = len.min(f.entry.size - logical);
            for (a, b) in remaining.intersect(phys, phys + len).iter() {
                pieces.push((a, b - a));
            }
        }
        if pieces.is_empty() {
            continue;
        }
        let sid = streams.len() as u32;
        let mut off = 0;
        for &(a, l) in &pieces {
            remaining.remove(a, a + l);
            extents.push(Extent { stream: sid, stream_off: off, vol_off: a, len: l });
            off += l;
        }
        let (chunks, len) = put_stream(store, session, &mut Pieces { dev, pieces: &pieces, idx: 0, pos: 0 })?;
        streams.push(Stream { chunks, len, file: true });
    }
    // the rest in volume order
    if !remaining.is_empty() {
        let sid = streams.len() as u32;
        let pieces: Vec<(u64, u64)> = remaining.iter().map(|(a, b)| (a, b - a)).collect();
        let mut off = 0;
        for &(a, l) in &pieces {
            extents.push(Extent { stream: sid, stream_off: off, vol_off: a, len: l });
            off += l;
        }
        let (chunks, len) = put_stream(store, session, &mut Pieces { dev, pieces: &pieces, idx: 0, pos: 0 })?;
        streams.push(Stream { chunks, len, file: false });
    }
    let extents = merge_extents(extents);
    let index = if files.is_empty() { None } else { Some(write_index(store, session, files, drop, &map.zeros, &extents)?) };
    Ok(Streams { streams, extents, dropped, index })
}

fn merge_extents(mut ex: Vec<Extent>) -> Vec<Extent> {
    ex.sort_by_key(|e| (e.stream, e.stream_off));
    let mut out: Vec<Extent> = Vec::with_capacity(ex.len());
    for e in ex {
        if let Some(l) = out.last_mut() {
            if l.stream == e.stream && l.stream_off + l.len == e.stream_off && l.vol_off + l.len == e.vol_off {
                l.len += e.len;
                continue;
            }
        }
        out.push(e);
    }
    out
}

// a volume range through the extent map to stream ranges
fn locate(by_vol: &BTreeMap<u64, Extent>, mut a: u64, b: u64) -> Option<Vec<ImageLoc>> {
    let mut out: Vec<ImageLoc> = Vec::new();
    while a < b {
        let (_, e) = by_vol.range(..=a).next_back()?;
        if a >= e.vol_off + e.len {
            return None;
        }
        let n = (e.vol_off + e.len).min(b) - a;
        let loc = ImageLoc { stream: e.stream, offset: e.stream_off + (a - e.vol_off), len: n };
        match out.last_mut() {
            Some(l) if l.stream == loc.stream && l.offset + l.len == loc.offset => l.len += n,
            _ => out.push(loc),
        }
        a += n;
    }
    Some(out)
}

#[derive(Default)]
struct Node {
    entry: Option<Entry>,
    children: BTreeMap<Vec<u8>, Node>,
}

fn write_index(store: &mut dyn BackupStore, session: &str, files: &[FileMap], drop: &[Dropped], zeros: &RangeSet, extents: &[Extent]) -> Result<Vec<ChunkRef>> {
    let by_vol: BTreeMap<u64, Extent> = extents.iter().map(|e| (e.vol_off, *e)).collect();
    let dropped: Vec<Vec<u8>> = drop.iter().map(|d| d.path.clone()).collect();
    let mut root = Node::default();
    for f in files {
        if f.path.is_empty() || dropped.contains(&f.path.join(&b'/')) {
            continue;
        }
        let mut e = f.entry.clone();
        e.name = f.path.last().unwrap().clone();
        if e.kind == Kind::File {
            // a part that holds zeros is a hole: nothing was copied of it
            let mut exts: Vec<(u64, u64, u64)> = Vec::new();
            for &(logical, phys, len) in &f.extents {
                let mut held = RangeSet::from_ranges([(phys, phys + len)]);
                held.subtract(zeros);
                exts.extend(held.iter().map(|(a, b)| (logical + (a - phys), a, b - a)));
            }
            exts.sort();
            let mut locs: Vec<ImageLoc> = Vec::new();
            let mut holes = Vec::new();
            let mut pos = 0u64;
            let mut whole = true;
            for &(logical, phys, len) in &exts {
                if logical >= e.size {
                    continue;
                }
                let len = len.min(e.size - logical);
                if logical > pos {
                    holes.push((pos, logical - pos));
                }
                match locate(&by_vol, phys, phys + len) {
                    Some(l) => locs.extend(l),
                    None => whole = false,
                }
                pos = logical + len;
            }
            if pos < e.size {
                holes.push((pos, e.size - pos));
            }
            if whole {
                e.sparse = holes;
                e.content = Content::Image(locs);
            }
        }
        let mut n = &mut root;
        for c in &f.path {
            n = n.children.entry(c.clone()).or_default();
        }
        n.entry = Some(e);
    }
    fn build(tw: &mut TreeWriter, node: Node) -> Result<Vec<Entry>> {
        let mut out = Vec::new();
        for (name, child) in node.children {
            let entry = child.entry.clone().unwrap_or_else(|| Entry::new(&name, Kind::Dir));
            if child.children.is_empty() && entry.kind != Kind::Dir {
                out.push(entry);
            } else {
                let kids = build(tw, child)?;
                out.push(tw.dir(entry, kids)?);
            }
        }
        Ok(out)
    }
    let mut tw = TreeWriter::new(store, session);
    let kids = build(&mut tw, root)?;
    tw.root(kids)
}

// writes a volume back: each chunk checked before any of its bytes are
// written, each extent to its place, dropped files' ranges as zeros. Returns
// what was written, for the read-back.
pub fn restore_volume(store: &dyn BackupStore, vol: &VolumeImage, out: &mut dyn WriteAt) -> Result<RangeSet> {
    let mut written = RangeSet::new();
    let mut by_stream: BTreeMap<u32, Vec<Extent>> = BTreeMap::new();
    for e in &vol.extents {
        if e.vol_off + e.len > out.size() {
            return Err(Error::Refused("the image does not fit the target".into()));
        }
        by_stream.entry(e.stream).or_default().push(*e);
    }
    for (sid, mut exts) in by_stream {
        let s = vol.streams.get(sid as usize).ok_or_else(|| Error::Corrupt("extent names no stream".into()))?;
        exts.sort_by_key(|e| e.stream_off);
        let mut ei = 0;
        let mut pos = 0u64;
        for c in &s.chunks {
            let data = get_verified(store, c)?;
            let end = pos + data.len() as u64;
            while ei < exts.len() && exts[ei].stream_off < end {
                let e = exts[ei];
                let a = e.stream_off.max(pos);
                let b = (e.stream_off + e.len).min(end);
                if a < b {
                    let vol_at = e.vol_off + (a - e.stream_off);
                    out.write_at(vol_at, &data[(a - pos) as usize..(b - pos) as usize])?;
                    written.insert(vol_at, vol_at + (b - a));
                }
                if e.stream_off + e.len <= end {
                    ei += 1;
                } else {
                    break;
                }
            }
            pos = end;
        }
        if pos != s.len || ei < exts.len() {
            return corrupt("stream shorter than its extents");
        }
    }
    let zeros = vec![0u8; 1 << 20];
    for (a, b) in vol.dropped_ranges().iter() {
        let mut at = a;
        while at < b {
            let n = ((b - at) as usize).min(zeros.len());
            out.write_at(at, &zeros[..n])?;
            at += n as u64;
        }
        written.insert(a, b);
    }
    Ok(written)
}

// reads every stream back from the written volume and compares each chunk's
// keyed name with the one recorded; returns the chunks that differ
pub fn read_back(store: &dyn BackupStore, vol: &VolumeImage, dev: &dyn ReadAt) -> Result<Vec<ChunkRef>> {
    let bad = differs(&|d| store.name(d), vol, dev)?;
    if !all_zero(dev, &vol.dropped_ranges())? {
        return Err(Error::Refused("a dropped file's blocks were not empty after restore".into()));
    }
    Ok(bad)
}

pub(crate) fn all_zero(dev: &dyn ReadAt, ranges: &RangeSet) -> Result<bool> {
    for (a, b) in ranges.iter() {
        let mut at = a;
        while at < b {
            let n = (b - at).min(1 << 20);
            if dev.read_vec(at, n as usize)?.iter().any(|&x| x != 0) {
                return Ok(false);
            }
            at += n;
        }
    }
    Ok(true)
}

// Whether a volume as it is now holds nothing that the image of it does not:
// every block copied is the same still, the blocks noted as zeros are zeros,
// and nothing is in use that was not then. `now`: its map, taken just now
pub fn holds_nothing_more(name: &dyn Fn(&[u8]) -> ChunkId, vol: &VolumeImage, dev: &dyn ReadAt, now: &UsedMap) -> Result<bool> {
    if dev.size() != vol.size || !differs(name, vol, dev)?.is_empty() {
        return Ok(false);
    }
    let zeros = RangeSet::from_ranges(vol.dropped.iter().filter(|d| d.path.is_empty()).flat_map(|d| d.ranges.iter().copied()));
    if !all_zero(dev, &zeros)? {
        return Ok(false);
    }
    let mut more = now.used.clone();
    more.subtract(&vol.covered());
    more.subtract(&vol.dropped_ranges());
    Ok(more.is_empty())
}

// the chunks of an image that are not on the volume as recorded
fn differs(name: &dyn Fn(&[u8]) -> ChunkId, vol: &VolumeImage, dev: &dyn ReadAt) -> Result<Vec<ChunkRef>> {
    let mut bad = Vec::new();
    for (sid, s) in vol.streams.iter().enumerate() {
        let mut exts: Vec<Extent> = vol.extents.iter().filter(|e| e.stream == sid as u32).copied().collect();
        exts.sort_by_key(|e| e.stream_off);
        let pieces: Vec<(u64, u64)> = exts.iter().map(|e| (e.vol_off, e.len)).collect();
        let mut r = Pieces { dev, pieces: &pieces, idx: 0, pos: 0 };
        for c in &s.chunks {
            let mut buf = vec![0u8; c.len as usize];
            if r.read_exact(&mut buf).is_err() || name(&buf) != c.id {
                bad.push(*c);
            }
        }
    }
    Ok(bad)
}

// one file of an image, from its index entry, reading only its chunks
pub fn read_image_file(store: &dyn BackupStore, vol: &VolumeImage, e: &Entry, out: &mut dyn std::io::Write) -> Result<()> {
    let Content::Image(locs) = &e.content else {
        return Err(Error::Refused("this file's blocks are not in the image index".into()));
    };
    let mut starts: Vec<Vec<u64>> = Vec::new();
    for s in &vol.streams {
        let mut o = 0;
        starts.push(s.chunks.iter().map(|c| {
            let at = o;
            o += c.len as u64;
            at
        }).collect());
    }
    let mut data = Vec::with_capacity(e.data_len() as usize);
    for l in locs {
        let s = vol.streams.get(l.stream as usize).ok_or_else(|| Error::Corrupt("index names no stream".into()))?;
        let st = &starts[l.stream as usize];
        let mut i = st.partition_point(|&o| o <= l.offset).saturating_sub(1);
        let mut at = l.offset;
        let end = l.offset + l.len;
        while at < end {
            let c = s.chunks.get(i).ok_or_else(|| Error::Corrupt("index past the stream".into()))?;
            let d = get_verified(store, c)?;
            let a = (at - st[i]) as usize;
            let b = ((end - st[i]) as usize).min(d.len());
            data.extend_from_slice(&d[a..b]);
            at = st[i] + b as u64;
            i += 1;
        }
    }
    // holes as zeros, as a file read gives them
    let mut pos = 0usize;
    let mut logical = 0u64;
    for &(ho, hl) in &e.sparse {
        let n = (ho - logical) as usize;
        out.write_all(&data[pos..pos + n])?;
        pos += n;
        out.write_all(&vec![0u8; hl as usize])?;
        logical = ho + hl;
    }
    out.write_all(&data[pos..])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{put_bytes, MemStore};
    use proptest::prelude::*;

    const BLOCK: u64 = 4096;

    fn noise(n: usize, seed: u64) -> Vec<u8> {
        let mut x = seed.wrapping_mul(0x9e3779b97f4a7c15) | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect()
    }

    // a volume with files scattered in random fragments, and the rest of the
    // used blocks random metadata
    struct Volume {
        bytes: Vec<u8>,
        used: RangeSet,
        files: Vec<FileMap>,
        contents: Vec<Vec<u8>>,
    }

    fn make_volume(blocks: u64, sizes: &[u64], frag: &[u64], seed: u64) -> Volume {
        let mut bytes = noise((blocks * BLOCK) as usize, seed);
        let mut free: Vec<u64> = (1..blocks).collect();
        // a fixed shuffle so fragments land all over
        let mut x = seed | 1;
        for i in (1..free.len()).rev() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            free.swap(i, (x % (i as u64 + 1)) as usize);
        }
        let mut used = RangeSet::new();
        used.insert(0, BLOCK);
        let mut files = Vec::new();
        let mut contents = Vec::new();
        for (i, &size) in sizes.iter().enumerate() {
            let need = size.div_ceil(BLOCK);
            if need as usize > free.len() {
                break;
            }
            let mut blks: Vec<u64> = free.drain(..need as usize).collect();
            // fragments of random length, kept in file order
            let f = frag.get(i).copied().unwrap_or(1).max(1);
            blks.sort();
            if f > 1 {
                let k = (f as usize) % blks.len().max(1);
                blks.rotate_left(k);
            }
            let content = noise(size as usize, seed + i as u64 + 1);
            let mut extents = Vec::new();
            for (j, &b) in blks.iter().enumerate() {
                let off = j as u64 * BLOCK;
                let n = (size - off).min(BLOCK) as usize;
                bytes[(b * BLOCK) as usize..(b * BLOCK) as usize + n].copy_from_slice(&content[off as usize..off as usize + n]);
                used.insert(b * BLOCK, b * BLOCK + BLOCK);
                extents.push((off, b * BLOCK, BLOCK));
            }
            let mut e = Entry::new(format!("f{i}").as_bytes(), Kind::File);
            e.size = size;
            files.push(FileMap { path: vec![b"dir".to_vec(), format!("f{i}").into_bytes()], entry: e, extents });
            contents.push(content);
        }
        // some used blocks no file names (metadata)
        for b in free.iter().take(free.len() / 3) {
            used.insert(b * BLOCK, b * BLOCK + BLOCK);
        }
        Volume { bytes, used, files, contents }
    }

    fn image(store: &mut MemStore, v: &Volume, drop: &[Dropped]) -> VolumeImage {
        let s = write_streams(store, "s", &v.bytes, &UsedMap::plain(FsKind::Unknown, v.bytes.len() as u64, v.used.clone()), &v.files, drop).unwrap();
        let mut vol = VolumeImage::empty(FsKind::Unknown, v.bytes.len() as u64);
        vol.streams = s.streams;
        vol.extents = s.extents;
        vol.dropped = s.dropped;
        vol.index = s.index;
        vol
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]
        #[test]
        fn streams_rebuild_the_volume_bit_for_bit(
            sizes in proptest::collection::vec(1u64..400_000, 0..6),
            frag in proptest::collection::vec(1u64..9, 0..6),
            seed in any::<u64>(),
        ) {
            let v = make_volume(320, &sizes, &frag, seed);
            let mut store = MemStore::new([9; 32]);
            let vol = image(&mut store, &v, &[]);
            // exactly the used blocks, each once
            prop_assert_eq!(vol.covered(), v.used.clone());
            prop_assert_eq!(vol.extents.iter().map(|e| e.len).sum::<u64>(), v.used.total());
            // restored onto a target full of other bytes: used ranges equal, the rest untouched
            let mut target = noise(v.bytes.len(), !seed);
            let before = target.clone();
            let written = restore_volume(&store, &vol, &mut target).unwrap();
            prop_assert_eq!(&written, &v.used);
            for i in (0..v.bytes.len() as u64).step_by(BLOCK as usize) {
                let r = i as usize..(i + BLOCK) as usize;
                if v.used.contains_range(i, i + BLOCK) {
                    prop_assert_eq!(&target[r.clone()], &v.bytes[r]);
                } else {
                    prop_assert_eq!(&target[r.clone()], &before[r]);
                }
            }
            prop_assert!(read_back(&store, &vol, &target).unwrap().is_empty());
            // every file of 64 KiB or more is its own chunks, as Files would cut it
            let mut s2 = MemStore::new([9; 32]);
            for (f, c) in v.files.iter().zip(&v.contents) {
                if f.entry.size >= FILE_ORDER_MIN {
                    let own = put_bytes(&mut s2, "x", c).unwrap();
                    prop_assert!(vol.streams.iter().any(|s| s.file && s.chunks == own));
                }
            }
            // and every file reads back from the index alone
            if let Some(idx) = &vol.index {
                let mut n = 0;
                crate::tree::walk(&store, idx, &mut |path, e| {
                    if e.kind == Kind::File {
                        let i: usize = std::str::from_utf8(&path[1][1..]).unwrap().parse().unwrap();
                        let mut out = Vec::new();
                        read_image_file(&store, &vol, e, &mut out).unwrap();
                        assert_eq!(out, v.contents[i]);
                        n += 1;
                    }
                    Ok(())
                }).unwrap();
                prop_assert_eq!(n, v.files.len());
            }
        }
    }

    #[test]
    fn image_drops_device_key_file() {
        let v = make_volume(64, &[5000, 200_000], &[1, 3], 42);
        let key = &v.files[0];
        let key_ranges: Vec<(u64, u64)> = key.extents.iter().map(|&(_, p, l)| (p, p + l)).collect();
        let secret = v.contents[0].clone();
        let drop = vec![Dropped { path: b"dir/f0".to_vec(), ranges: key_ranges.clone() }];
        let mut store = MemStore::new([8; 32]);
        let vol = image(&mut store, &v, &drop);
        // dropped from the used map: no extent covers it, no chunk holds it
        for &(a, b) in &key_ranges {
            assert!(!vol.covered().overlaps(a, b));
        }
        for c in store.chunks.values() {
            assert!(!c[0].windows(64).any(|w| w == &secret[..64]));
        }
        // and it comes back empty
        let mut target = noise(v.bytes.len(), 1);
        restore_volume(&store, &vol, &mut target).unwrap();
        for &(a, b) in &key_ranges {
            assert!(target[a as usize..b as usize].iter().all(|&x| x == 0));
        }
        assert!(read_back(&store, &vol, &target).unwrap().is_empty());
        let mut names = Vec::new();
        crate::tree::walk(&store, vol.index.as_ref().unwrap(), &mut |p, _| {
            names.push(p.join(&b'/'));
            Ok(())
        })
        .unwrap();
        assert!(!names.contains(&b"dir/f0".to_vec()));
        assert!(names.contains(&b"dir/f1".to_vec()));
    }

    #[test]
    fn restore_refuses_altered_chunk() {
        let v = make_volume(64, &[100_000], &[2], 5);
        let mut store = MemStore::new([7; 32]);
        let vol = image(&mut store, &v, &[]);
        let first = vol.streams[0].chunks[0];
        // one box flipped a byte: the other copy is used
        store.alter(&first.id, 0);
        let mut target = vec![0u8; v.bytes.len()];
        restore_volume(&store, &vol, &mut target).unwrap();
        assert!(read_back(&store, &vol, &target).unwrap().is_empty());
        // every box bad: it stops, and nothing of the bad chunk is written
        store.alter(&first.id, 1);
        struct Counting(Vec<u8>, u64);
        impl WriteAt for Counting {
            fn write_at(&mut self, off: u64, d: &[u8]) -> std::io::Result<()> {
                self.1 += 1;
                self.0.write_at(off, d)
            }
            fn size(&self) -> u64 {
                self.0.len() as u64
            }
        }
        let mut c = Counting(vec![0u8; v.bytes.len()], 0);
        let err = restore_volume(&store, &vol, &mut c).unwrap_err();
        assert!(matches!(err, Error::Altered(id) if id == first.id));
        assert_eq!(c.1, 0, "nothing written before the bad chunk failed");
    }

    #[test]
    fn volume_record_round_trips() {
        let v = make_volume(32, &[70_000, 10], &[2, 1], 3);
        let mut store = MemStore::new([6; 32]);
        let mut vol = image(&mut store, &v, &[Dropped { path: b"x".to_vec(), ranges: vec![(0, 10)] }]);
        vol.inner = Some(Box::new(VolumeImage::empty(FsKind::Ext(4), 100)));
        vol.lvs = vec![LogicalVolume { name: "root".into(), size: 10, segments: vec![(0, 1, 10)], fs: FsKind::Xfs }];
        let mut w = Writer::new();
        vol.write(&mut w);
        let mut r = Reader::new(&w.buf);
        assert_eq!(VolumeImage::read(&mut r).unwrap(), vol);
        r.done().unwrap();
    }
}
