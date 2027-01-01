//! PMTiles v3 (github.com/protomaps/PMTiles, spec/v3): the map's one file of
//! vector tiles, read by ranges. A tile is found through the root directory
//! and at most three levels of leaf directories, by its Hilbert tile id; the
//! directories this device has read are kept in memory.
use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex};

pub const HEADER: u64 = 127;
const MOST_DEPTH: usize = 4;
const LEAVES_KEPT: usize = 64;
// a directory, compressed or not, is never larger than this (the spec keeps them small)
const MOST_DIR: u64 = 16 << 20;
// nor a tile
const MOST_TILE: u64 = 8 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    None,
    Gzip,
}

fn compression(b: u8) -> Result<Compression, String> {
    match b {
        1 => Ok(Compression::None),
        2 => Ok(Compression::Gzip),
        _ => Err(format!("a PMTiles compression this device does not read ({b})")),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub root: (u64, u64),
    pub metadata: (u64, u64),
    pub leaves: (u64, u64),
    pub data: (u64, u64),
    pub internal: Compression,
    pub tiles: Compression,
    /// 1 vector (MVT), 2 PNG, 3 JPEG, 4 WebP, 5 AVIF
    pub tile_type: u8,
    pub min_zoom: u8,
    pub max_zoom: u8,
    /// west, south, east, north in degrees
    pub bounds: [f64; 4],
    pub center: (u8, f64, f64),
}

fn u64_at(b: &[u8], at: usize) -> u64 { u64::from_le_bytes(b[at..at + 8].try_into().unwrap_or_default()) }
fn i32_at(b: &[u8], at: usize) -> f64 { i32::from_le_bytes(b[at..at + 4].try_into().unwrap_or_default()) as f64 / 1e7 }

impl Header {
    pub fn parse(b: &[u8]) -> Result<Header, String> {
        if b.len() < HEADER as usize || &b[..7] != b"PMTiles" || b[7] != 3 {
            return Err("not a PMTiles v3 file".into());
        }
        Ok(Header {
            root: (u64_at(b, 8), u64_at(b, 16)),
            metadata: (u64_at(b, 24), u64_at(b, 32)),
            leaves: (u64_at(b, 40), u64_at(b, 48)),
            data: (u64_at(b, 56), u64_at(b, 64)),
            internal: compression(b[97])?,
            tiles: compression(b[98])?,
            tile_type: b[99],
            min_zoom: b[100],
            max_zoom: b[101],
            bounds: [i32_at(b, 102), i32_at(b, 106), i32_at(b, 110), i32_at(b, 114)],
            center: (b[118], i32_at(b, 119), i32_at(b, 123)),
        })
    }
}

/// The tile id of z/x/y: the tiles of every lower zoom, then the tile's
/// place along this zoom's Hilbert curve.
pub fn tile_id(z: u8, x: u32, y: u32) -> Option<u64> {
    if z > 31 || (x as u64) >> z != 0 || (y as u64) >> z != 0 {
        return None;
    }
    let n = 1u64 << z;
    let below = (n * n - 1) / 3;
    let (mut x, mut y) = (x as u64, y as u64);
    let mut d = 0u64;
    let mut s = n / 2;
    while s > 0 {
        let rx = u64::from(x & s > 0);
        let ry = u64::from(y & s > 0);
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                x = n - 1 - x;
                y = n - 1 - y;
            }
            std::mem::swap(&mut x, &mut y);
        }
        s /= 2;
    }
    Some(below + d)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tile_id: u64,
    pub offset: u64,
    pub length: u32,
    /// 0: a leaf directory, else the tiles from tile_id on that share these bytes
    pub run_length: u32,
}

fn varint(b: &[u8], at: &mut usize) -> Result<u64, String> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*at).ok_or("a PMTiles directory ends early")?;
        *at += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err("a PMTiles varint too long".into())
}

fn inflate(c: Compression, b: Vec<u8>, most: u64) -> Result<Vec<u8>, String> {
    match c {
        Compression::None => Ok(b),
        Compression::Gzip => {
            let mut out = Vec::new();
            flate2::read::GzDecoder::new(&b[..]).take(most + 1).read_to_end(&mut out).map_err(|e| format!("a PMTiles part does not unzip: {e}"))?;
            if out.len() as u64 > most {
                return Err("a PMTiles part unzips too large".into());
            }
            Ok(out)
        }
    }
}

/// A gzip file the app carries, of at most `most` bytes unzipped.
pub fn gunzip(b: &[u8], most: u64) -> Result<Vec<u8>, String> { inflate(Compression::Gzip, b.to_vec(), most) }

/// The most entries one directory may hold (a planet's leaves hold a few thousand).
pub const MOST_ENTRIES: u64 = 1 << 20;

pub fn parse_directory(b: &[u8]) -> Result<Vec<Entry>, String> {
    let mut at = 0;
    let n = varint(b, &mut at)?;
    // each entry takes at least four bytes (one varint per field), and no
    // directory of a real planet comes near MOST_ENTRIES
    if n > MOST_ENTRIES || n.saturating_mul(4) > (b.len() - at) as u64 {
        return Err("a PMTiles directory with more entries than its bytes or the cap allow".into());
    }
    let n = n as usize;
    let mut e = vec![Entry { tile_id: 0, offset: 0, length: 0, run_length: 0 }; n];
    let mut last = 0u64;
    for x in e.iter_mut() {
        last = last.checked_add(varint(b, &mut at)?).ok_or("a PMTiles tile id overflows")?;
        x.tile_id = last;
    }
    for x in e.iter_mut() {
        x.run_length = u32::try_from(varint(b, &mut at)?).map_err(|_| "a PMTiles run too long")?;
    }
    for x in e.iter_mut() {
        x.length = u32::try_from(varint(b, &mut at)?).map_err(|_| "a PMTiles entry too long")?;
    }
    for i in 0..n {
        let v = varint(b, &mut at)?;
        e[i].offset = if v == 0 && i > 0 { e[i - 1].offset.checked_add(e[i - 1].length as u64).ok_or("a PMTiles offset overflows")? } else { v.checked_sub(1).ok_or("a PMTiles offset of 0 first")? };
    }
    Ok(e)
}

/// The entry for `id`: the last whose tile id is not after it, when that is
/// a leaf or its run covers `id`.
pub fn find(entries: &[Entry], id: u64) -> Option<Entry> {
    let at = entries.partition_point(|e| e.tile_id <= id).checked_sub(1)?;
    let e = entries[at];
    (e.run_length == 0 || id < e.tile_id.saturating_add(e.run_length as u64)).then_some(e)
}

/// Where the file's bytes come from: the fleet's public file (storage
/// public::Reader) on a device, a Vec in tests.
pub trait Source: Send + Sync {
    fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, String>;
}

impl Source for Vec<u8> {
    fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        let from = (offset as usize).min(self.len());
        let to = (offset.saturating_add(len) as usize).min(self.len());
        Ok(self[from..to].to_vec())
    }
}

// leaf directories read so far, by their (offset, length)
type Leaves = Mutex<HashMap<(u64, u64), Arc<Vec<Entry>>>>;

pub struct PmTiles<S: Source> {
    src: S,
    pub header: Header,
    root: Arc<Vec<Entry>>,
    leaves: Leaves,
}

impl<S: Source> PmTiles<S> {
    pub fn open(src: S) -> Result<PmTiles<S>, String> {
        let head = src.read(0, HEADER)?;
        let header = Header::parse(&head)?;
        if header.root.1 > MOST_DIR {
            return Err("a PMTiles root directory too large".into());
        }
        let root = parse_directory(&inflate(header.internal, src.read(header.root.0, header.root.1)?, MOST_DIR)?)?;
        Ok(PmTiles { src, header, root: Arc::new(root), leaves: Mutex::new(HashMap::new()) })
    }

    pub fn metadata(&self) -> Result<serde_json::Value, String> {
        let (at, len) = self.header.metadata;
        if len > MOST_DIR {
            return Err("PMTiles metadata too large".into());
        }
        let b = inflate(self.header.internal, self.src.read(at, len)?, MOST_DIR)?;
        serde_json::from_slice(&b).map_err(|e| e.to_string())
    }

    fn leaf(&self, offset: u64, len: u64) -> Result<Arc<Vec<Entry>>, String> {
        let key = (offset, len);
        if let Some(l) = self.leaves.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Ok(l.clone());
        }
        if len > MOST_DIR {
            return Err("a PMTiles leaf directory too large".into());
        }
        let b = self.src.read(self.header.leaves.0.checked_add(offset).ok_or("a PMTiles leaf past any file")?, len)?;
        let l = Arc::new(parse_directory(&inflate(self.header.internal, b, MOST_DIR)?)?);
        let mut kept = self.leaves.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() >= LEAVES_KEPT {
            kept.clear();
        }
        kept.insert(key, l.clone());
        Ok(l)
    }

    /// The tile at z/x/y, unzipped; None where the file has none.
    pub fn tile(&self, z: u8, x: u32, y: u32) -> Result<Option<Vec<u8>>, String> {
        if z < self.header.min_zoom || z > self.header.max_zoom {
            return Ok(None);
        }
        let Some(id) = tile_id(z, x, y) else { return Ok(None) };
        let mut dir: Arc<Vec<Entry>> = self.root.clone();
        for _ in 0..MOST_DEPTH {
            let Some(e) = find(&dir, id) else { return Ok(None) };
            if e.run_length > 0 {
                if e.length as u64 > MOST_TILE {
                    return Err("a PMTiles tile too large".into());
                }
                let b = self.src.read(self.header.data.0.checked_add(e.offset).ok_or("a PMTiles tile past any file")?, e.length as u64)?;
                return inflate(self.header.tiles, b, MOST_TILE * 8).map(Some);
            }
            dir = self.leaf(e.offset, e.length as u64)?;
        }
        Err("PMTiles directories nested too deep".into())
    }
}

#[cfg(test)]
pub(crate) mod write {
    //! A small PMTiles writer, for tests: tiles by id, gzip inside, and the
    //! root split into leaves when asked.
    use super::*;
    use std::io::Write;

    fn put_varint(out: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            out.push((v as u8) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    pub fn directory(e: &[Entry]) -> Vec<u8> {
        let mut out = Vec::new();
        put_varint(&mut out, e.len() as u64);
        let mut last = 0;
        for x in e {
            put_varint(&mut out, x.tile_id - last);
            last = x.tile_id;
        }
        for x in e { put_varint(&mut out, x.run_length as u64); }
        for x in e { put_varint(&mut out, x.length as u64); }
        for (i, x) in e.iter().enumerate() {
            let follows = i > 0 && x.offset == e[i - 1].offset + e[i - 1].length as u64;
            put_varint(&mut out, if follows { 0 } else { x.offset + 1 });
        }
        out
    }

    pub fn gz(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    /// `tiles` sorted by id; `per_leaf` 0 puts every entry in the root.
    pub fn file(tiles: &[(u64, Vec<u8>)], per_leaf: usize, max_zoom: u8) -> Vec<u8> {
        let mut data = Vec::new();
        let mut entries: Vec<Entry> = Vec::new();
        for (id, t) in tiles {
            // a tile the same as the one before it with the next id: one entry, a longer run
            if let Some(last) = entries.last_mut() {
                let same = data[last.offset as usize..(last.offset + last.length as u64) as usize] == gz(t)[..];
                if same && last.tile_id + last.run_length as u64 == *id {
                    last.run_length += 1;
                    continue;
                }
            }
            let z = gz(t);
            entries.push(Entry { tile_id: *id, offset: data.len() as u64, length: z.len() as u32, run_length: 1 });
            data.extend(z);
        }
        let (root, leaves) = if per_leaf == 0 {
            (gz(&directory(&entries)), Vec::new())
        } else {
            let mut leaves = Vec::new();
            let mut root = Vec::new();
            for part in entries.chunks(per_leaf) {
                let l = gz(&directory(part));
                root.push(Entry { tile_id: part[0].tile_id, offset: leaves.len() as u64, length: l.len() as u32, run_length: 0 });
                leaves.extend(l);
            }
            (gz(&directory(&root)), leaves)
        };
        let meta = gz(br#"{"name":"test"}"#);
        let mut h = vec![0u8; HEADER as usize];
        h[..7].copy_from_slice(b"PMTiles");
        h[7] = 3;
        let root_at = HEADER;
        let meta_at = root_at + root.len() as u64;
        let leaves_at = meta_at + meta.len() as u64;
        let data_at = leaves_at + leaves.len() as u64;
        for (i, v) in [root_at, root.len() as u64, meta_at, meta.len() as u64, leaves_at, leaves.len() as u64, data_at, data.len() as u64].iter().enumerate() {
            h[8 + i * 8..16 + i * 8].copy_from_slice(&v.to_le_bytes());
        }
        h[97] = 2;
        h[98] = 2;
        h[99] = 1;
        h[100] = 0;
        h[101] = max_zoom;
        let mut out = h;
        out.extend(root);
        out.extend(meta);
        out.extend(leaves);
        out.extend(data);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the inverse of tile_id, as the spec's reference code has it
    fn zxy(id: u64) -> (u8, u32, u32) {
        let mut z = 0u8;
        let mut below = 0u64;
        while below + (1u64 << (2 * z)) <= id {
            below += 1u64 << (2 * z);
            z += 1;
        }
        let n = 1u64 << z;
        let (mut x, mut y) = (0u64, 0u64);
        let mut t = id - below;
        let mut s = 1u64;
        while s < n {
            let rx = 1 & (t / 2);
            let ry = 1 & (t ^ rx);
            if ry == 0 {
                if rx == 1 {
                    x = s - 1 - x;
                    y = s - 1 - y;
                }
                std::mem::swap(&mut x, &mut y);
            }
            x += s * rx;
            y += s * ry;
            t /= 4;
            s *= 2;
        }
        (z, x as u32, y as u32)
    }

    #[test]
    fn tile_ids_follow_the_spec() {
        assert_eq!(tile_id(0, 0, 0), Some(0));
        assert_eq!([tile_id(1, 0, 0), tile_id(1, 0, 1), tile_id(1, 1, 1), tile_id(1, 1, 0)], [Some(1), Some(2), Some(3), Some(4)]);
        assert_eq!(tile_id(2, 0, 0), Some(5));
        assert_eq!(tile_id(1, 2, 0), None);
        for id in 0..5000u64 {
            let (z, x, y) = zxy(id);
            assert_eq!(tile_id(z, x, y), Some(id), "{z}/{x}/{y}");
        }
        assert_eq!(tile_id(14, 16383, 16383).map(zxy), Some((14, 16383, 16383)));
    }

    #[test]
    fn tiles_are_found_through_the_root_and_through_leaves() {
        let tiles: Vec<(u64, Vec<u8>)> = (0..341u64).filter(|i| i % 7 != 3).map(|i| (i, if (40..60).contains(&i) { b"sea".to_vec() } else { format!("tile {i}").into_bytes() })).collect();
        for per_leaf in [0, 5, 64] {
            let p = PmTiles::open(write::file(&tiles, per_leaf, 4)).unwrap();
            assert_eq!(p.metadata().unwrap()["name"], "test");
            for id in 0..341u64 {
                let (z, x, y) = zxy(id);
                let want = tiles.iter().find(|t| t.0 == id).map(|t| t.1.clone());
                assert_eq!(p.tile(z, x, y).unwrap(), want, "{id} with {per_leaf} a leaf");
            }
            assert_eq!(p.tile(5, 0, 0).unwrap(), None);
        }
    }

    #[test]
    fn damaged_files_are_errors_not_panics() {
        let tiles: Vec<(u64, Vec<u8>)> = (0..85u64).map(|i| (i, vec![i as u8; 30])).collect();
        let good = write::file(&tiles, 9, 3);
        assert!(PmTiles::open(good[..50].to_vec()).is_err());
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x5a;
            if let Ok(p) = PmTiles::open(bad) {
                for id in 0..85 {
                    let (z, x, y) = zxy(id);
                    let _ = p.tile(z, x, y);
                }
            }
        }
    }

    #[test]
    fn a_directory_claiming_more_entries_than_it_holds_is_refused() {
        let e = vec![Entry { tile_id: 1, offset: 0, length: 10, run_length: 1 }; 3];
        assert_eq!(parse_directory(&write::directory(&e)).unwrap(), e);
        // a count past its bytes (four per entry), past the cap, or a varint's worth of entries in a few bytes
        for n in [4u64, 1000, MOST_ENTRIES + 1, u64::MAX >> 1] {
            let mut b = Vec::new();
            let mut v = n;
            while v >= 0x80 { b.push((v as u8) | 0x80); v >>= 7; }
            b.push(v as u8);
            // the one past the cap has all the bytes it would need
            b.extend(vec![0u8; if n == MOST_ENTRIES + 1 { (n * 4) as usize } else { 12 }]);
            assert!(parse_directory(&b).is_err(), "{n}");
        }
    }
}
