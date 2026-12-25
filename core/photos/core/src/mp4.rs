//! Videos kept streamable (photos.md, Browsing): an MP4 or MOV whose index
//! (`moov`) comes after its media (`mdat`) is kept with the index first, so
//! playback starts from the first bytes and a seek reads only what it needs.
//! This is a lossless kept form (`kept::Codec`): moving `moov` changes only
//! where it sits and the chunk offsets inside it, and the original is
//! rebuilt byte for byte, which `kept::keep` checks before keeping it.
use crate::kept::{Codec, Kind};

pub const ID: u8 = 2;

// (type, start, length) of each top-level box
fn boxes(b: &[u8]) -> Option<Vec<([u8; 4], usize, usize)>> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < b.len() {
        if out.len() >= MOST_BOXES { return None; }
        let size32 = u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?);
        let kind: [u8; 4] = b.get(at + 4..at + 8)?.try_into().ok()?;
        let len = match size32 {
            0 => b.len() - at,
            1 => usize::try_from(u64::from_be_bytes(b.get(at + 8..at + 16)?.try_into().ok()?)).ok()?,
            n => n as usize,
        };
        if len < 8 || at.checked_add(len)? > b.len() { return None; }
        out.push((kind, at, len));
        at += len;
    }
    Some(out)
}

// how deep boxes nest (moov/trak/mdia/minf/stbl is 5), and how many a moov
// may hold in all: a crafted file cannot run the stack or the clock out
const MOST_DEPTH: usize = 8;
const MOST_BOXES: usize = 1 << 16;

// add `delta` to every chunk offset (stco, co64) inside a moov box, in place
fn shift(moov: &mut [u8], delta: i64) -> Option<()> {
    fn walk(b: &mut [u8], delta: i64, depth: usize, seen: &mut usize) -> Option<()> {
        if depth > MOST_DEPTH { return None; }
        let mut at = 0usize;
        while at + 8 <= b.len() {
            *seen += 1;
            if *seen > MOST_BOXES { return None; }
            let len = u32::from_be_bytes(b[at..at + 4].try_into().ok()?) as usize;
            if len < 8 || at + len > b.len() { return None; }
            let kind: [u8; 4] = b[at + 4..at + 8].try_into().ok()?;
            let body = at + 8;
            match &kind {
                b"trak" | b"mdia" | b"minf" | b"stbl" | b"edts" => walk(&mut b[body..at + len], delta, depth + 1, seen)?,
                b"stco" | b"co64" => {
                    let n = u32::from_be_bytes(b.get(body + 4..body + 8)?.try_into().ok()?) as usize;
                    let w = if &kind == b"stco" { 4 } else { 8 };
                    if body + 8 + n.checked_mul(w)? > at + len { return None; }
                    for i in 0..n {
                        let p = body + 8 + i * w;
                        if w == 4 {
                            let v = i64::from(u32::from_be_bytes(b[p..p + 4].try_into().ok()?)) + delta;
                            b[p..p + 4].copy_from_slice(&u32::try_from(v).ok()?.to_be_bytes());
                        } else {
                            let v = i64::try_from(u64::from_be_bytes(b[p..p + 8].try_into().ok()?)).ok()? + delta;
                            b[p..p + 8].copy_from_slice(&u64::try_from(v).ok()?.to_be_bytes());
                        }
                    }
                }
                _ => {}
            }
            at += len;
        }
        Some(())
    }
    let len = moov.len();
    if len < 8 { return None; }
    walk(&mut moov[8..len], delta, 1, &mut 0)
}

/// Whether a file plays from its first bytes already.
pub fn streamable(b: &[u8]) -> bool {
    let Some(bx) = boxes(b) else { return false };
    let moov = bx.iter().position(|x| &x.0 == b"moov");
    let mdat = bx.iter().position(|x| &x.0 == b"mdat");
    matches!((moov, mdat), (Some(m), Some(d)) if m < d)
}

/// A video's length in milliseconds, from its movie header (`mvhd`),
/// wherever its index sits; None for a file without one.
pub fn duration_ms(b: &[u8]) -> Option<u64> {
    let (_, at, len) = boxes(b)?.into_iter().find(|x| &x.0 == b"moov")?;
    moov_duration_ms(b.get(at..at + len)?)
}

/// The same from the moov box alone.
pub fn moov_duration_ms(b: &[u8]) -> Option<u64> {
    let (at, len) = (0usize, b.len());
    // the moov's own header is 8 bytes unless its size is in 64 bits
    let head = if u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) == 1 { 16 } else { 8 };
    let moov = b.get(at + head..at + len)?;
    let mut i = 0usize;
    while i + 8 <= moov.len() {
        let size = u32::from_be_bytes(moov[i..i + 4].try_into().ok()?) as usize;
        if size < 8 || i + size > moov.len() { return None; }
        if &moov[i + 4..i + 8] == b"mvhd" {
            let m = &moov[i + 8..i + size];
            let (scale, dur) = match m.first()? {
                0 => (u64::from(u32::from_be_bytes(m.get(12..16)?.try_into().ok()?)), u64::from(u32::from_be_bytes(m.get(16..20)?.try_into().ok()?))),
                1 => (u64::from(u32::from_be_bytes(m.get(20..24)?.try_into().ok()?)), u64::from_be_bytes(m.get(24..32)?.try_into().ok()?)),
                _ => return None,
            };
            if scale == 0 || dur == u64::from(u32::MAX) || dur == u64::MAX { return None; }
            return u128::from(dur).saturating_mul(1000).checked_div(u128::from(scale)).and_then(|v| u64::try_from(v).ok());
        }
        i += size;
    }
    None
}

/// When a video was made, from its movie header (`mvhd`, seconds since
/// 1904 UTC), wherever its index sits: what dates a video with no other
/// record of it, rather than when its file was copied. None for a file
/// without one, or a clock never set (0, before 1995, after 2100).
pub fn created(b: &[u8]) -> Option<i64> {
    let (_, at, len) = boxes(b)?.into_iter().find(|x| &x.0 == b"moov")?;
    moov_created(b.get(at..at + len)?)
}

/// The same from a file's first bytes only (a file too large to read
/// whole): its index must start in them, its movie header with it.
pub fn created_head(b: &[u8]) -> Option<i64> {
    let mut at = 0usize;
    for _ in 0..MOST_BOXES {
        let size32 = u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?);
        if b.get(at + 4..at + 8)? == b"moov" { return moov_created(&b[at..]); }
        let len = match size32 {
            1 => usize::try_from(u64::from_be_bytes(b.get(at + 8..at + 16)?.try_into().ok()?)).ok()?,
            n if n >= 8 => n as usize,
            _ => return None,
        };
        at = at.checked_add(len)?;
    }
    None
}

/// The same from the moov box alone.
pub fn moov_created(b: &[u8]) -> Option<i64> {
    let head = if u32::from_be_bytes(b.get(..4)?.try_into().ok()?) == 1 { 16 } else { 8 };
    let moov = b.get(head..)?;
    let mut i = 0usize;
    while i + 8 <= moov.len() {
        let size = u32::from_be_bytes(moov[i..i + 4].try_into().ok()?) as usize;
        if size < 8 || i + size > moov.len() { return None; }
        if &moov[i + 4..i + 8] == b"mvhd" {
            let m = &moov[i + 8..i + size];
            let t = match m.first()? {
                0 => i64::from(u32::from_be_bytes(m.get(4..8)?.try_into().ok()?)),
                1 => i64::try_from(u64::from_be_bytes(m.get(4..12)?.try_into().ok()?)).ok()?,
                _ => return None,
            };
            let unix = t - 2_082_844_800;
            return (788_918_400..4_102_444_800).contains(&unix).then_some(unix);
        }
        i += size;
    }
    None
}

/// Where a kept video's playable file starts inside its kept form's body:
/// a streamable kept form carries the original moov's place first.
pub fn playable_at(codec: u8) -> u64 { if codec == ID { 8 } else { 0 } }

/// A video too large to hold whole, kept streamable as `Faststart` keeps
/// one: where its index and media sit, found by reading only the boxes'
/// headers and the index, and the index moved first. Its kept body is the
/// index's old place (8 bytes), the file up to its media, this index, the
/// file from its media to the old index, and what followed the index.
pub struct Streamed {
    /// Where the moov was, how long it is, where the mdat starts.
    pub ms: u64,
    pub ml: u64,
    pub ds: u64,
    /// The moov with its chunk offsets moved by its own length.
    pub moov: Vec<u8>,
    pub duration_ms: Option<u64>,
}

/// The plan to keep a seekable file of `len` bytes streamable; None when
/// it already is, is not an MP4 or MOV this can move, or anything is off
/// (it is then kept as it came, which is never a loss).
pub fn streamed(r: &mut (impl std::io::Read + std::io::Seek), len: u64) -> Option<Streamed> {
    use std::io::SeekFrom;
    let mut found: Vec<([u8; 4], u64, u64)> = Vec::new();
    let mut at = 0u64;
    while at < len {
        if found.len() >= MOST_BOXES { return None; }
        r.seek(SeekFrom::Start(at)).ok()?;
        let mut h = [0u8; 16];
        r.read_exact(&mut h[..8]).ok()?;
        let size32 = u32::from_be_bytes(h[..4].try_into().ok()?);
        let kind: [u8; 4] = h[4..8].try_into().ok()?;
        let n = match size32 {
            // a box to the file's end: moving another past it would change it
            0 => return None,
            1 => { r.read_exact(&mut h[8..16]).ok()?; u64::from_be_bytes(h[8..16].try_into().ok()?) }
            n => u64::from(n),
        };
        if n < 8 || at.checked_add(n)? > len { return None; }
        found.push((kind, at, n));
        at += n;
    }
    let mi = found.iter().position(|x| &x.0 == b"moov")?;
    let di = found.iter().position(|x| &x.0 == b"mdat")?;
    if found.iter().filter(|x| &x.0 == b"moov").count() != 1 || mi < di { return None; }
    let (_, ms, ml) = found[mi];
    let (_, ds, _) = found[di];
    // the index is read whole: a crafted size never sizes more than this
    if ml > 256 << 20 { return None; }
    let mut moov = vec![0u8; usize::try_from(ml).ok()?];
    r.seek(SeekFrom::Start(ms)).ok()?;
    r.read_exact(&mut moov).ok()?;
    if u64::from(u32::from_be_bytes(moov[..4].try_into().ok()?)) != ml { return None; }
    let duration_ms = moov_duration_ms(&moov);
    let before = moov.clone();
    shift(&mut moov, i64::try_from(ml).ok()?)?;
    // the rebuild gives the index back exactly, or nothing is moved
    let mut back = moov.clone();
    shift(&mut back, -i64::try_from(ml).ok()?)?;
    if back != before { return None; }
    Some(Streamed { ms, ml, ds, moov, duration_ms })
}

/// A moved index put back (`Streamed::moov` by its length `ml`): false when
/// it does not walk.
pub fn unshift(moov: &mut [u8], ml: u64) -> bool {
    i64::try_from(ml).ok().and_then(|d| shift(moov, -d)).is_some()
}

/// A kept form read by range: `read(at, len)` gives exactly those bytes or
/// an error.
pub type ReadAt<'a> = dyn FnMut(u64, u64) -> Result<Vec<u8>, String> + 'a;

/// Where a streamable kept body (`Faststart`, past its 8-byte prefix) holds
/// its original's bytes: the moved index at `s`, `l` long, and the original
/// index's place `ms`. The original's index itself is held, put back.
pub struct Layout {
    s: u64,
    l: u64,
    ms: u64,
    len: u64,
    moov: Vec<u8>,
}

/// A streamable kept body's layout, from its prefix, the headers of the
/// boxes before its index, and the index: never its media. `body_len` is
/// the body's length with its prefix.
pub fn layout(read: &mut ReadAt, body_len: u64) -> Result<Layout, String> {
    let bad = || "a damaged streamable video".to_string();
    let ms = u64::from_be_bytes(read(0, 8)?.try_into().map_err(|_| bad())?);
    let len = body_len.checked_sub(8).ok_or_else(bad)?;
    let mut at = 0u64;
    for _ in 0..MOST_BOXES {
        if at.checked_add(8).is_none_or(|e| e > len) { return Err(bad()); }
        let h = read(8 + at, 8)?;
        let size32 = u32::from_be_bytes(h.get(..4).ok_or_else(bad)?.try_into().map_err(|_| bad())?);
        let moov = h.get(4..8) == Some(b"moov".as_slice());
        let n = match size32 {
            0 => return Err(bad()),
            // the index is never moved with a 64-bit size (`Faststart`)
            1 if moov => return Err(bad()),
            1 => u64::from_be_bytes(read(8 + at + 8, 8)?.try_into().map_err(|_| bad())?),
            n => u64::from(n),
        };
        if n < 8 || at.checked_add(n).is_none_or(|e| e > len) { return Err(bad()); }
        if moov {
            if n > 256 << 20 || ms < at || ms > len - n { return Err(bad()); }
            let mut index = read(8 + at, n)?;
            if !unshift(&mut index, n) { return Err(bad()); }
            return Ok(Layout { s: at, l: n, ms, len, moov: index });
        }
        at += n;
    }
    Err(bad())
}

impl Layout {
    /// The original's length.
    pub fn len(&self) -> u64 { self.len }

    pub fn is_empty(&self) -> bool { self.len == 0 }

    /// The original's bytes `start..end` (within its length): each part read
    /// from where the kept body holds it, the index from memory.
    pub fn read(&self, read: &mut ReadAt, start: u64, end: u64) -> Result<Vec<u8>, String> {
        let (s, l, ms) = (self.s, self.l, self.ms);
        let mut out = Vec::with_capacity(usize::try_from(end.saturating_sub(start)).unwrap_or(0));
        let part = |from: u64, to: u64, out: &mut Vec<u8>, at: &mut dyn FnMut(u64, u64) -> Result<Vec<u8>, String>| -> Result<(), String> {
            let (a, b) = (start.max(from), end.min(to));
            if a < b { out.extend_from_slice(&at(a, b - a)?); }
            Ok(())
        };
        // before the moved index, as it was; then the media the index
        // stood after; then the index; then what followed it
        part(0, s, &mut out, &mut |a, n| read(8 + a, n))?;
        part(s, ms, &mut out, &mut |a, n| read(8 + l + a, n))?;
        part(ms, ms + l, &mut out, &mut |a, n| Ok(self.moov[(a - ms) as usize..(a - ms + n) as usize].to_vec()))?;
        part(ms + l, self.len, &mut out, &mut |a, n| read(8 + a, n))?;
        Ok(out)
    }
}

pub struct Faststart;

impl Codec for Faststart {
    fn id(&self) -> u8 { ID }
    fn kind(&self) -> Kind { Kind::Video }
    fn shrink(&self, original: &[u8]) -> Option<Vec<u8>> {
        let bx = boxes(original)?;
        let mi = bx.iter().position(|x| &x.0 == b"moov")?;
        let di = bx.iter().position(|x| &x.0 == b"mdat")?;
        if bx.iter().filter(|x| &x.0 == b"moov").count() != 1 || mi < di { return None; }
        let (_, ms, ml) = bx[mi];
        let (_, ds, _) = bx[di];
        // a 64-bit moov header stays as it is; only 32-bit sizes are walked
        if u32::from_be_bytes(original[ms..ms + 4].try_into().ok()?) as usize != ml { return None; }
        let mut moov = original[ms..ms + ml].to_vec();
        shift(&mut moov, i64::try_from(ml).ok()?)?;
        let mut out = Vec::with_capacity(original.len() + 8);
        out.extend_from_slice(&(ms as u64).to_be_bytes());
        out.extend_from_slice(&original[..ds]);
        out.extend_from_slice(&moov);
        out.extend_from_slice(&original[ds..ms]);
        out.extend_from_slice(&original[ms + ml..]);
        Some(out)
    }
    fn restore(&self, kept: &[u8]) -> Result<Vec<u8>, String> {
        let bad = || "a damaged streamable video".to_string();
        let ms = usize::try_from(u64::from_be_bytes(kept.get(..8).ok_or_else(bad)?.try_into().map_err(|_| bad())?)).map_err(|_| bad())?;
        let body = &kept[8..];
        let bx = boxes(body).ok_or_else(bad)?;
        let mi = bx.iter().position(|x| &x.0 == b"moov").ok_or_else(bad)?;
        let (_, s, l) = bx[mi];
        let mut moov = body[s..s + l].to_vec();
        shift(&mut moov, -i64::try_from(l).map_err(|_| bad())?).ok_or_else(bad)?;
        let rest: Vec<u8> = [&body[..s], &body[s + l..]].concat();
        if ms < s || ms > rest.len() { return Err(bad()); }
        Ok([&rest[..ms], &moov[..], &rest[ms..]].concat())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::kept::{head, restore};

    // A video kept streamed, read in parts, is the kept form `keep_streamable`
    // makes whole, byte for byte, and rebuilds the original
    #[test]
    fn a_streamed_video_is_kept_as_a_whole_one_is() {
        let v = sample();
        let s = streamed(&mut std::io::Cursor::new(&v), v.len() as u64).expect("a moov after its mdat");
        let (ms, ml, ds) = (s.ms as usize, s.ml as usize, s.ds as usize);
        let body = [&s.ms.to_be_bytes()[..], &v[..ds], &s.moov, &v[ds..ms], &v[ms + ml..]].concat();
        let whole = crate::kept::keep_streamable(&v, &Faststart);
        assert_eq!(&whole[crate::kept::HEAD..], &body[..]);
        assert_eq!(restore(&whole, &[&Faststart]).unwrap(), v);
        assert_eq!(s.duration_ms, duration_ms(&v));
        // one already streamable, or cut short, is kept as it came
        let fast = Faststart.shrink(&v).unwrap();
        assert!(streamed(&mut std::io::Cursor::new(&fast[8..]), (fast.len() - 8) as u64).is_none());
        assert!(streamed(&mut std::io::Cursor::new(&v), v.len() as u64 + 3).is_none());
    }

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&((body.len() + 8) as u32).to_be_bytes()[..], kind, body].concat()
    }
    // ftyp, mdat (two chunks), then moov with one trak's stco pointing at them
    pub fn sample() -> Vec<u8> {
        let ftyp = bx(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
        let mdat = bx(b"mdat", &[7u8; 100]);
        let chunk0 = (ftyp.len() + 8) as u32;
        let stco = bx(b"stco", &[&[0u8; 4][..], &2u32.to_be_bytes(), &chunk0.to_be_bytes(), &(chunk0 + 50).to_be_bytes()].concat());
        let moov = bx(b"moov", &bx(b"trak", &bx(b"mdia", &bx(b"minf", &bx(b"stbl", &stco)))));
        [ftyp, mdat, moov].concat()
    }

    fn offsets(file: &[u8]) -> Vec<u32> {
        let i = file.windows(4).position(|w| w == b"stco").unwrap() + 4;
        let n = u32::from_be_bytes(file[i + 4..i + 8].try_into().unwrap()) as usize;
        (0..n).map(|k| u32::from_be_bytes(file[i + 8 + 4 * k..i + 12 + 4 * k].try_into().unwrap())).collect()
    }

    #[test]
    fn a_video_is_kept_index_first_and_rebuilt_byte_for_byte() {
        let original = sample();
        assert!(!streamable(&original));
        let fast = Faststart.shrink(&original).unwrap();
        let body = &fast[8..];
        assert!(streamable(body));
        // every chunk offset still points at the same media bytes
        for (a, b) in offsets(&original).iter().zip(offsets(body)) {
            assert_eq!(original[*a as usize..*a as usize + 4], body[b as usize..b as usize + 4]);
        }
        assert_eq!(Faststart.restore(&fast).unwrap(), original);
        // already streamable: nothing to do
        assert!(Faststart.shrink(body).is_none());
    }

    #[test]
    fn kept_streamable_through_keep_and_restore() {
        let original = sample();
        // `keep` takes a kept form only when smaller; videos go through
        // `kept::keep_streamable`, which takes it when it rebuilds exactly
        let k = crate::kept::keep_streamable(&original, &Faststart);
        assert_eq!(head(&k).unwrap().0, ID);
        assert_eq!(restore(&k, &[&Faststart]).unwrap(), original);
        let mut broken = k.clone();
        let last = broken.len() - 1;
        broken[last] ^= 1;
        assert!(restore(&broken, &[&Faststart]).is_err());
    }

    #[test]
    fn a_video_says_how_long_it_is() {
        // mvhd version 0: timescale 600, duration 7230 (12.05 s)
        let mut v0 = vec![0u8; 100];
        v0[12..16].copy_from_slice(&600u32.to_be_bytes());
        v0[16..20].copy_from_slice(&7230u32.to_be_bytes());
        let file = [bx(b"ftyp", b"isom"), bx(b"moov", &bx(b"mvhd", &v0)), bx(b"mdat", &[1; 8])].concat();
        assert_eq!(duration_ms(&file), Some(12_050));
        // version 1, 64-bit duration, moov after mdat
        let mut v1 = vec![0u8; 112];
        v1[0] = 1;
        v1[20..24].copy_from_slice(&1000u32.to_be_bytes());
        v1[24..32].copy_from_slice(&90_500u64.to_be_bytes());
        let file = [bx(b"ftyp", b"isom"), bx(b"mdat", &[1; 8]), bx(b"moov", &[bx(b"trak", &[]), bx(b"mvhd", &v1)].concat())].concat();
        assert_eq!(duration_ms(&file), Some(90_500));
        // none, a zero timescale, junk
        assert_eq!(duration_ms(&sample()), None);
        v0[12..16].copy_from_slice(&0u32.to_be_bytes());
        assert_eq!(duration_ms(&[bx(b"ftyp", b"isom"), bx(b"moov", &bx(b"mvhd", &v0))].concat()), None);
        assert_eq!(duration_ms(b"not a video"), None);
    }

    #[test]
    fn a_video_says_when_it_was_made() {
        // 2024-09-24 18:00 UTC, in seconds since 1904, version 0 and 1
        let at: i64 = 1_727_200_800;
        let mut v0 = vec![0u8; 100];
        v0[4..8].copy_from_slice(&((at + 2_082_844_800) as u32).to_be_bytes());
        let file = [bx(b"ftyp", b"isom"), bx(b"moov", &bx(b"mvhd", &v0)), bx(b"mdat", &[1; 8])].concat();
        assert_eq!(created(&file), Some(at));
        let mut v1 = vec![0u8; 112];
        v1[0] = 1;
        v1[4..12].copy_from_slice(&((at + 2_082_844_800) as u64).to_be_bytes());
        let file = [bx(b"ftyp", b"isom"), bx(b"mdat", &[1; 8]), bx(b"moov", &[bx(b"trak", &[]), bx(b"mvhd", &v1)].concat())].concat();
        assert_eq!(created(&file), Some(at));
        // a clock never set: 1904, 1970
        v0[4..8].copy_from_slice(&0u32.to_be_bytes());
        assert_eq!(created(&[bx(b"ftyp", b"isom"), bx(b"moov", &bx(b"mvhd", &v0))].concat()), None);
        v0[4..8].copy_from_slice(&2_082_844_800u32.to_be_bytes());
        assert_eq!(created(&[bx(b"ftyp", b"isom"), bx(b"moov", &bx(b"mvhd", &v0))].concat()), None);
        assert_eq!(created(b"not a video"), None);
        // the first bytes of a file too large to read whole, its index first
        v0[4..8].copy_from_slice(&((at + 2_082_844_800) as u32).to_be_bytes());
        let file = [bx(b"ftyp", b"isom"), bx(b"moov", &[bx(b"mvhd", &v0), bx(b"trak", &[0; 4000])].concat()), bx(b"mdat", &[1; 8])].concat();
        assert_eq!(created(&file[..300]), None);
        assert_eq!(created_head(&file[..300]), Some(at));
        assert_eq!(created_head(b"not a video at all"), None);
    }

    #[test]
    fn deeply_nested_boxes_are_refused_not_a_crash() {
        let mut inner = bx(b"stco", &[0u8; 8]);
        for _ in 0..10_000 { inner = bx(b"trak", &inner); }
        let file = [bx(b"ftyp", b"isom"), bx(b"mdat", &[1; 8]), bx(b"moov", &inner)].concat();
        assert!(Faststart.shrink(&file).is_none());
    }

    #[test]
    fn junk_is_refused_never_mangled() {
        assert!(Faststart.shrink(b"not a video at all").is_none());
        let mut s = sample();
        let n = s.len();
        s[n - 9] = 0xff; // an stco offset past 4 GB after the shift
        s[n - 10] = 0xff; s[n - 11] = 0xff; s[n - 12] = 0xff;
        assert!(Faststart.shrink(&s).is_none());
        assert!(Faststart.restore(&[0; 4]).is_err());
    }
}
