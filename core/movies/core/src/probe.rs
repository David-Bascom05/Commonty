//! What a video holds, read at import (movies.md, The library): its length
//! and its tracks (kind, codec as MediaSource names it, language, picture
//! size), from MP4/MOV boxes or Matroska/WebM elements. The caller hands the
//! bytes by range; only the index is read (an MP4's moov, a Matroska file's
//! head up to its first cluster). Files are untrusted: every size is checked
//! before it sizes anything, nesting and counts are bounded, and nothing
//! here panics on any input (tests/probe.rs).
use crate::library::Track;

/// The bytes of a file, by range.
pub trait At {
    fn size(&self) -> u64;
    /// `len` bytes from `at`, fewer only at the end; None when unreadable
    fn read_at(&self, at: u64, len: usize) -> Option<Vec<u8>>;
}

impl<T: AsRef<[u8]>> At for T {
    fn size(&self) -> u64 { self.as_ref().len() as u64 }
    fn read_at(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        let b = self.as_ref();
        let s = usize::try_from(at).ok().filter(|s| *s <= b.len())?;
        Some(b[s..b.len().min(s.saturating_add(len))].to_vec())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub duration_ms: u64,
    pub tracks: Vec<Track>,
}

/// The most of an index read: an MP4's moov, a Matroska head.
pub const MOST_INDEX: u64 = 64 << 20;
const MOST_TRACKS: usize = 64;
const MOST_DEPTH: usize = 12;

/// What the file holds, by its container ("mp4", "mkv", …); None when it
/// cannot be read as one.
pub fn probe(container: &str, f: &dyn At) -> Option<Probe> {
    match container.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" | "mov" => mp4(f),
        "mkv" | "webm" => mkv(f),
        _ => None,
    }
}

/// The MediaSource type a window is asked about for these tracks: the
/// container MSE knows them in (MP4 for all but WebM's own), and every
/// video and audio codec; None when a codec has no MSE name.
pub fn mime(tracks: &[Track], webm: bool) -> Option<String> {
    let codecs: Vec<&str> = tracks.iter().filter(|t| t.kind == "video" || t.kind == "audio").map(|t| t.codec.as_str()).collect();
    if codecs.is_empty() || codecs.iter().any(|c| c.is_empty() || c.contains('_') || c.contains(' ')) {
        return None;
    }
    Some(format!("{}; codecs=\"{}\"", if webm { "video/webm" } else { "video/mp4" }, codecs.join(", ")))
}


pub(crate) fn be32(b: &[u8], at: usize) -> Option<u32> { Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?)) }
pub(crate) fn be64(b: &[u8], at: usize) -> Option<u64> { Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?)) }
fn be16(b: &[u8], at: usize) -> Option<u16> { Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?)) }

// the boxes inside `b`: each one's type and its body
pub(crate) fn boxes(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 8 <= b.len() && out.len() < 4096 {
        let Some(size) = be32(b, at) else { break };
        let kind: [u8; 4] = match b[at + 4..at + 8].try_into() { Ok(k) => k, Err(_) => break };
        let (head, size) = match size {
            1 => match be64(b, at + 8) { Some(s) => (16usize, s), None => break },
            0 => (8, (b.len() - at) as u64),
            s => (8, u64::from(s)),
        };
        let Some(end) = usize::try_from(size).ok().and_then(|s| at.checked_add(s)).filter(|e| *e <= b.len() && size >= head as u64) else { break };
        out.push((kind, &b[at + head..end]));
        at = end;
    }
    out
}

pub(crate) fn child<'a>(b: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(b).into_iter().find(|(k, _)| k == kind).map(|(_, v)| v)
}

pub(crate) fn path<'a>(b: &'a [u8], kinds: &[&[u8; 4]]) -> Option<&'a [u8]> {
    kinds.iter().take(MOST_DEPTH).try_fold(b, |b, k| child(b, k))
}

// the top-level moov, wherever it sits
pub(crate) fn moov(f: &dyn At) -> Option<Vec<u8>> {
    let size = f.size();
    let mut at = 0u64;
    for _ in 0..1024 {
        if at.checked_add(16)? > size && at + 8 > size { return None; }
        let h = f.read_at(at, 16)?;
        let small = u64::from(be32(&h, 0)?);
        let kind = h.get(4..8)?;
        let (head, len) = match small { 1 => (16, be64(&h, 8)?), 0 => (8, size - at), s => (8, s) };
        if len < head { return None; }
        if kind == b"moov" {
            if len > MOST_INDEX { return None; }
            let b = f.read_at(at + head, usize::try_from(len - head).ok()?)?;
            return (b.len() as u64 == len - head).then_some(b);
        }
        at = at.checked_add(len)?;
    }
    None
}

pub(crate) fn language(code: u16) -> String {
    // ISO 639-2/T packed in three five-bit letters; "und" says nothing
    let l: String = [(code >> 10) & 31, (code >> 5) & 31, code & 31].iter().map(|c| char::from(b'`' + *c as u8)).collect();
    if l == "und" || !l.chars().all(|c| c.is_ascii_lowercase()) { String::new() } else { l }
}

fn mp4(f: &dyn At) -> Option<Probe> {
    let m = moov(f)?;
    let mut p = Probe::default();
    if let Some(h) = child(&m, b"mvhd") {
        let (scale, dur) = if h.first() == Some(&1) { (be32(h, 20)?, be64(h, 24)?) } else { (be32(h, 12)?, u64::from(be32(h, 16)?)) };
        if scale > 0 { p.duration_ms = dur.saturating_mul(1000) / u64::from(scale); }
    }
    for (k, trak) in boxes(&m) {
        if &k != b"trak" || p.tracks.len() >= MOST_TRACKS { continue; }
        let Some(mdia) = child(trak, b"mdia") else { continue };
        let handler = child(mdia, b"hdlr").and_then(|h| h.get(8..12)).unwrap_or_default();
        let kind = match handler { b"vide" => "video", b"soun" => "audio", b"text" | b"sbtl" | b"subt" => "text", _ => continue };
        let lang = child(mdia, b"mdhd").and_then(|h| be16(h, if h.first() == Some(&1) { 32 } else { 20 })).map(language).unwrap_or_default();
        let stsd = path(mdia, &[b"minf", b"stbl", b"stsd"]);
        // stsd: version and flags, a count, then the sample entries
        let entry = stsd.and_then(|s| s.get(8..)).and_then(|s| boxes(s).into_iter().next());
        let (codec, w, h) = match entry {
            Some((fourcc, body)) => sample_entry(kind, &fourcc, body),
            None => (String::new(), 0, 0),
        };
        p.tracks.push(Track { kind: kind.into(), codec, language: lang, width: w, height: h });
    }
    Some(p)
}

// a sample entry's codec string and picture size
fn sample_entry(kind: &str, fourcc: &[u8; 4], body: &[u8]) -> (String, u32, u32) {
    let name = String::from_utf8_lossy(fourcc).trim().to_string();
    match kind {
        "video" => {
            // the visual sample entry's fields are 78 bytes before its boxes
            let (w, h) = (be16(body, 24).unwrap_or(0) as u32, be16(body, 26).unwrap_or(0) as u32);
            let inner = body.get(78..).unwrap_or_default();
            let codec = match fourcc {
                b"avc1" | b"avc3" => child(inner, b"avcC").and_then(|c| avc(fourcc, c)),
                b"hvc1" | b"hev1" => child(inner, b"hvcC").and_then(|c| hevc(fourcc, c)),
                b"av01" => child(inner, b"av1C").and_then(av1),
                b"vp09" => child(inner, b"vpcC").and_then(|c| vp9(c.get(4..)?)),
                _ => None,
            };
            (codec.unwrap_or(name), w, h)
        }
        "audio" => {
            let inner = body.get(28..).unwrap_or_default();
            let codec = match fourcc {
                b"mp4a" => child(inner, b"esds").and_then(esds),
                b"ac-3" => Some("ac-3".into()),
                b"ec-3" => Some("ec-3".into()),
                b"Opus" => Some("opus".into()),
                b"fLaC" => Some("flac".into()),
                _ => None,
            };
            (codec.unwrap_or(name), 0, 0)
        }
        _ => (name, 0, 0),
    }
}

fn avc(fourcc: &[u8; 4], c: &[u8]) -> Option<String> {
    Some(format!("{}.{:02x}{:02x}{:02x}", String::from_utf8_lossy(fourcc), c.get(1)?, c.get(2)?, c.get(3)?))
}

fn hevc(fourcc: &[u8; 4], c: &[u8]) -> Option<String> {
    // ISO/IEC 14496-15 E.3: profile space, profile, compatibility flags
    // (bit-reversed), tier and level, then the constraint bytes
    let b1 = *c.get(1)?;
    let space = ["", "A", "B", "C"][usize::from(b1 >> 6)];
    let tier = if b1 & 0x20 != 0 { 'H' } else { 'L' };
    let compat = be32(c, 2)?.reverse_bits();
    let level = *c.get(12)?;
    let mut s = format!("{}.{space}{}.{compat:x}.{tier}{level}", String::from_utf8_lossy(fourcc), b1 & 31);
    let cons = c.get(6..12)?;
    let last = cons.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
    for b in &cons[..last] { s.push_str(&format!(".{b:x}")); }
    Some(s)
}

fn av1(c: &[u8]) -> Option<String> {
    let (b1, b2) = (*c.get(1)?, *c.get(2)?);
    let (profile, level, tier) = (b1 >> 5, b1 & 31, if b2 & 0x80 != 0 { 'H' } else { 'M' });
    let depth = if b2 & 0x40 != 0 { if profile == 2 && b2 & 0x20 != 0 { 12 } else { 10 } } else { 8 };
    Some(format!("av01.{profile}.{level:02}{tier}.{depth:02}"))
}

fn vp9(c: &[u8]) -> Option<String> {
    Some(format!("vp09.{:02}.{:02}.{:02}", c.first()?, c.get(1)?, c.get(2)? >> 4))
}

// an ES descriptor's object type, and for AAC its audio object type
fn esds(b: &[u8]) -> Option<String> {
    // full box head, then descriptors (tag, a length in up to four bytes)
    let mut at = 4usize;
    let mut oti = None;
    for _ in 0..8 {
        let tag = *b.get(at)?;
        at += 1;
        let mut len = 0usize;
        for _ in 0..4 {
            let x = *b.get(at)?;
            at += 1;
            len = (len << 7) | usize::from(x & 0x7f);
            if x & 0x80 == 0 { break; }
        }
        match tag {
            // ES: id, flags (and what they add), then its own descriptors
            3 => {
                let flags = *b.get(at + 2)?;
                at += 3;
                if flags & 0x80 != 0 { at += 2; }
                if flags & 0x40 != 0 { at += 1 + usize::from(*b.get(at)?); }
                if flags & 0x20 != 0 { at += 2; }
            }
            4 => {
                oti = Some(*b.get(at)?);
                at += 13;
            }
            5 => {
                let aot = b.get(at)? >> 3;
                return Some(format!("mp4a.{:x}.{aot}", oti?));
            }
            _ => at = at.checked_add(len)?,
        }
    }
    oti.map(|o| format!("mp4a.{o:x}"))
}


// an element id (its marker bits kept) and where its body starts
pub(crate) fn ebml_id(b: &[u8], at: usize) -> Option<(u32, usize)> {
    let first = *b.get(at)?;
    let n = first.leading_zeros() as usize + 1;
    if n > 4 { return None; }
    let mut v = 0u32;
    for i in 0..n { v = (v << 8) | u32::from(*b.get(at + i)?); }
    Some((v, at + n))
}

// a size, or None for "unknown"; and where it ends
pub(crate) fn ebml_size(b: &[u8], at: usize) -> Option<(Option<u64>, usize)> {
    let first = *b.get(at)?;
    let n = first.leading_zeros() as usize + 1;
    if n > 8 { return None; }
    let mut v = u64::from(first) & (0xff >> n);
    let mut all = v == (0xff >> n);
    for i in 1..n {
        let x = *b.get(at + i)?;
        all &= x == 0xff;
        v = (v << 8) | u64::from(x);
    }
    Some((if all { None } else { Some(v) }, at + n))
}

// the elements inside `b`: id and body; an unknown size runs to the end
pub(crate) fn elements(b: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < b.len() && out.len() < 4096 {
        let Some((id, a)) = ebml_id(b, at) else { break };
        let Some((size, body)) = ebml_size(b, a) else { break };
        let end = match size {
            Some(s) => match usize::try_from(s).ok().and_then(|s| body.checked_add(s)) { Some(e) => e.min(b.len()), None => break },
            None => b.len(),
        };
        out.push((id, &b[body..end]));
        at = end;
    }
    out
}

pub(crate) fn uint(b: &[u8]) -> u64 { b.iter().take(8).fold(0, |v, x| (v << 8) | u64::from(*x)) }

fn float(b: &[u8]) -> f64 {
    match b.len() {
        4 => f64::from(f32::from_be_bytes([b[0], b[1], b[2], b[3]])),
        8 => f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
        _ => 0.0,
    }
}

const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const CLUSTER: u32 = 0x1F43_B675;

fn mkv(f: &dyn At) -> Option<Probe> {
    let head = f.read_at(0, f.size().min(4 << 20) as usize)?;
    let top = elements(&head);
    if top.first().map(|e| e.0) != Some(0x1A45_DFA3) { return None; }
    let seg = top.iter().find(|e| e.0 == SEGMENT)?.1;
    let mut p = Probe::default();
    let mut scale = 1_000_000u64;
    let mut found = false;
    // the head's elements, stopping at the first cluster (the index is before)
    let mut at = 0;
    while at < seg.len() {
        let Some((id, a)) = ebml_id(seg, at) else { break };
        let Some((size, body)) = ebml_size(seg, a) else { break };
        if id == CLUSTER { break; }
        let Some(end) = size.and_then(|s| usize::try_from(s).ok()).and_then(|s| body.checked_add(s)) else { break };
        let b = &seg[body..end.min(seg.len())];
        match id {
            INFO => {
                let mut dur = 0.0;
                for (k, v) in elements(b) {
                    match k { 0x2A_D7B1 => scale = uint(v).max(1), 0x4489 => dur = float(v), _ => {} }
                }
                if dur.is_finite() && dur > 0.0 { p.duration_ms = (dur * scale as f64 / 1e6) as u64; }
            }
            TRACKS => {
                found = true;
                for (k, e) in elements(b) {
                    if k == 0xAE && p.tracks.len() < MOST_TRACKS {
                        if let Some(t) = mkv_track(e) { p.tracks.push(t); }
                    }
                }
            }
            _ => {}
        }
        at = end;
    }
    found.then_some(p)
}

fn mkv_track(e: &[u8]) -> Option<Track> {
    let (mut kind, mut id, mut lang, mut private, mut w, mut h) = (0u64, String::new(), String::from("eng"), &[][..], 0u32, 0u32);
    for (k, v) in elements(e) {
        match k {
            0x83 => kind = uint(v),
            0x86 => id = String::from_utf8_lossy(v).trim_end_matches('\0').to_string(),
            0x22_B59C => lang = String::from_utf8_lossy(v).trim_end_matches('\0').to_string(),
            0x63A2 => private = v,
            0xE0 => for (vk, vv) in elements(v) {
                match vk { 0xB0 => w = uint(vv).min(u64::from(u32::MAX)) as u32, 0xBA => h = uint(vv).min(u64::from(u32::MAX)) as u32, _ => {} }
            },
            _ => {}
        }
    }
    let kind = match kind { 1 => "video", 2 => "audio", 17 => "text", _ => return None };
    let codec = match id.as_str() {
        "V_MPEG4/ISO/AVC" => avc(b"avc1", private),
        "V_MPEGH/ISO/HEVC" => hevc(b"hvc1", private),
        "V_AV1" => av1(private),
        "V_VP9" => Some("vp09.00.10.08".into()),
        "V_VP8" => Some("vp8".into()),
        "A_AAC" | "A_AAC/MPEG4/LC" => Some(format!("mp4a.40.{}", private.first().map_or(2, |b| b >> 3))),
        "A_AC3" => Some("ac-3".into()),
        "A_EAC3" => Some("ec-3".into()),
        "A_OPUS" => Some("opus".into()),
        "A_VORBIS" => Some("vorbis".into()),
        "A_FLAC" => Some("flac".into()),
        "A_MPEG/L3" => Some("mp3".into()),
        _ => None,
    }
    .unwrap_or(id);
    let lang = if lang == "und" { String::new() } else { lang };
    Some(Track { kind: kind.into(), codec, language: lang, width: w, height: h })
}
