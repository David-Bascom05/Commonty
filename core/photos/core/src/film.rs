//! A film as strangers are given it (links.md, Photos): its pictures and its
//! sound, and nothing else a camera wrote into the file. What is kept is named
//! here, and the rest is zeroes, so a track of places is gone whoever made the
//! camera and wherever it is: a track of its own (GoPro, DJI, phones), loose
//! between the pictures or after the end (dash cams, Insta360), subtitles, tags,
//! XMP. In place: no byte moves, no picture is made anew, and the day it was
//! made stays. A file that cannot be taken apart to the end is not given.
use std::cell::RefCell;
use std::ops::Range;

/// Reads from one byte to another.
pub type Read<'a> = &'a dyn Fn(u64, u64) -> Result<Vec<u8>, String>;

/// An index is read whole.
const MOST_INDEX: u64 = 64 << 20;
/// Parts a film may have: one of a crafted file cannot run the clock out.
const MOST_PARTS: usize = 4_000_000;
const WINDOW: u64 = 256 << 10;

/// What of a film is given.
#[derive(Debug, Default)]
pub struct Cut {
    /// In order, none touching another: what stays as it is.
    keep: Vec<Range<u64>>,
    /// Bytes of its frame that are others now, in order.
    other: Vec<(u64, Vec<u8>)>,
    /// Where what could be taken apart ends.
    end: u64,
}

impl Cut {
    /// What the film's bytes from `from` on are to a stranger.
    pub fn apply(&self, from: u64, b: &mut [u8]) {
        let to = from + b.len() as u64;
        let mut at = from;
        for r in &self.keep[self.keep.partition_point(|r| r.end <= from)..] {
            if r.start >= to {
                break;
            }
            b[(at - from) as usize..(r.start.max(at) - from) as usize].fill(0);
            at = r.end.min(to);
        }
        b[(at - from) as usize..].fill(0);
        for (start, bytes) in &self.other {
            let (x, y) = ((*start).max(from), (start + bytes.len() as u64).min(to));
            if x < y {
                b[(x - from) as usize..(y - from) as usize].copy_from_slice(&bytes[(x - start) as usize..(y - start) as usize]);
            }
        }
    }

    fn done(mut self, end: u64) -> Cut {
        self.keep.retain(|r| r.start < r.end);
        self.keep.sort_by_key(|r| r.start);
        let mut out: Vec<Range<u64>> = Vec::new();
        for r in self.keep {
            match out.last_mut() {
                Some(l) if r.start <= l.end => l.end = l.end.max(r.end),
                _ => out.push(r),
            }
        }
        Cut { keep: out, other: self.other, end }
    }
}

/// Small reads one after another, from a larger one.
struct Ahead<'a> {
    read: Read<'a>,
    total: u64,
    has: RefCell<(u64, Vec<u8>)>,
}

impl Ahead<'_> {
    fn get(&self, from: u64, len: u64) -> Result<Vec<u8>, String> {
        let to = from.checked_add(len).filter(|to| *to <= self.total).ok_or("the film is cut short")?;
        if len > WINDOW {
            return (self.read)(from, to);
        }
        let mut has = self.has.borrow_mut();
        if from < has.0 || to > has.0 + has.1.len() as u64 {
            *has = (from, (self.read)(from, (from + WINDOW).min(self.total))?);
        }
        let at = (from - has.0) as usize;
        has.1.get(at..at + len as usize).map(<[u8]>::to_vec).ok_or_else(|| "the film is cut short".into())
    }
}

/// What of a film of `total` bytes is given to strangers, or why none of it.
pub fn cut(total: u64, read: Read<'_>) -> Result<Cut, String> {
    let r = Ahead { read, total, has: RefCell::default() };
    let head = r.get(0, 12.min(total))?;
    if head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return matroska(&r);
    }
    if head.starts_with(b"RIFF") && head.ends_with(b"AVI ") {
        return avi(&r);
    }
    boxes(&r)
}

/// A film that lies in another file, from `b`'s first byte on: cleaned as far
/// as it goes. False: there is none, and nothing was touched.
pub(crate) fn inside(b: &mut [u8]) -> bool {
    let found = boxes(&Ahead { read: &|from, to| Ok(b[from as usize..to as usize].to_vec()), total: b.len() as u64, has: RefCell::default() });
    let Ok(cut) = found else { return false };
    let end = cut.end as usize;
    cut.apply(0, &mut b[..end]);
    true
}

fn n(b: &[u8], at: usize, len: usize) -> Option<u64> {
    Some(b.get(at..at.checked_add(len)?)?.iter().fold(0, |x, v| (x << 8) | u64::from(*v)))
}

const ODD: &str = "the film's index cannot be read, so where it was taken could not be taken out";

// --- MP4, MOV, 3GP

/// A box of the file: its kind, where it and its content begin, and its end.
type Part = ([u8; 4], usize, usize, usize);

/// Each box in `b`.
fn parts(b: &[u8]) -> Option<Vec<Part>> {
    let (mut out, mut at) = (Vec::new(), 0);
    // four zeroes may end a list
    while at + 8 <= b.len() {
        let (head, len) = match n(b, at, 4)? {
            1 => (16, usize::try_from(n(b, at + 8, 8)?).ok()?),
            0 => (8, b.len() - at),
            len => (8, len as usize),
        };
        let end = at.checked_add(len).filter(|end| len >= head && *end <= b.len())?;
        out.push((b[at + 4..at + 8].try_into().ok()?, at, at + head, end));
        at = end;
    }
    Some(out)
}

/// A box of nothing, as long as it was.
fn free(b: &mut [u8], at: usize, body: usize, end: usize) {
    b[at + 4..at + 8].copy_from_slice(b"free");
    b[body..end].fill(0);
}

/// All but these boxes are made nothing. Given back: those that stay.
fn only(b: &mut [u8], body: usize, end: usize, stay: &[&[u8; 4]]) -> Option<Vec<([u8; 4], usize, usize)>> {
    let mut out = Vec::new();
    for (kind, at, from, to) in parts(&b[body..end])? {
        if stay.contains(&&kind) {
            out.push((kind, body + from, body + to));
        } else {
            free(b, body + at, body + from, body + to);
        }
    }
    Some(out)
}

/// What a track is called, and what made its pictures: words anyone may choose.
fn nameless(b: &mut [u8], kind: [u8; 4], from: usize, to: usize) -> Option<()> {
    if &kind == b"hdlr" {
        b[(from + 24).min(to)..to].fill(0);
    } else if &kind == b"stsd" {
        let mut at = from + 8;
        while at + 8 <= to {
            let end = at.checked_add(n(b, at, 4)? as usize).filter(|end| *end >= at + 8 && *end <= to)?;
            if end - at >= 86 {
                b[at + 50..at + 82].fill(0);
            }
            at = end;
        }
    }
    Some(())
}

#[derive(Default)]
struct Track {
    id: u64,
    /// Pictures or sound.
    shown: bool,
    /// Where each of its chunks begins, and how long it is.
    chunks: Vec<(u64, u64)>,
}

/// What a box holds under these names, one in the other.
fn find<'a>(b: &'a [u8], names: &[&[u8; 4]]) -> Option<&'a [u8]> {
    let Some((name, rest)) = names.split_first() else { return Some(b) };
    let (_, _, from, to) = parts(b)?.into_iter().find(|p| &p.0 == *name)?;
    find(&b[from..to], rest)
}

fn track(trak: &[u8]) -> Option<Track> {
    let tkhd = find(trak, &[b"tkhd"])?;
    let id = n(tkhd, if tkhd.first()? == &1 { 20 } else { 12 }, 4)?;
    let kind = find(trak, &[b"mdia", b"hdlr"])?.get(8..12)?;
    let Some(stbl) = find(trak, &[b"mdia", b"minf", b"stbl"]) else { return Some(Track { id, ..Track::default() }) };
    let list = |name: &[u8; 4], width: usize| -> Option<(usize, &[u8])> {
        let b = find(stbl, &[name])?;
        let many = n(b, 4, 4)? as usize;
        Some((many, b.get(8..8 + many.checked_mul(width)?)?))
    };
    let starts: Vec<u64> = match (list(b"stco", 4), list(b"co64", 8)) {
        (Some((_, b)), _) => b.chunks_exact(4).filter_map(|c| n(c, 0, 4)).collect(),
        (_, Some((_, b))) => b.chunks_exact(8).filter_map(|c| n(c, 0, 8)).collect(),
        _ => return None,
    };
    let stsd = find(stbl, &[b"stsd"])?;
    let codec = stsd.get(12..16);
    // how long each of its samples is, or so many bytes for so many
    let (samples, each): (u64, Box<dyn Fn(u64) -> Option<u64> + '_>) = if let Some(b) = find(stbl, &[b"stsz"]) {
        let (len, many) = (n(b, 4, 4)?, n(b, 8, 4)?);
        if len == 0 {
            (many, Box::new(move |i| n(b, 12 + usize::try_from(i).ok()? * 4, 4)))
        } else {
            (many, Box::new(move |_| Some(len)))
        }
    } else {
        let b = find(stbl, &[b"stz2"])?;
        let bits = n(b, 4, 4)? & 0xff;
        let at = move |i: u64| -> Option<u64> {
            let i = usize::try_from(i).ok()?;
            match bits {
                4 => n(b, 12 + i / 2, 1).map(|v| if i % 2 == 0 { v >> 4 } else { v & 15 }),
                8 | 16 => n(b, 12 + i * bits as usize / 8, bits as usize / 8),
                _ => None,
            }
        };
        (n(b, 8, 4)?, Box::new(at))
    };
    let same = find(stbl, &[b"stsz"]).and_then(|b| n(b, 4, 4)).filter(|len| *len > 0);
    // a small picture of the film, with an EXIF of its own, is no film
    let cover = matches!(codec, Some(b"jpeg" | b"mjpa" | b"mjpb" | b"png ")) && samples <= 4;
    let shown = matches!(kind, b"vide" | b"soun" | b"auxv" | b"pict") && !cover;
    let (bytes, of) = if kind == b"soun" { plain_sound(stsd).unwrap_or((0, 1)) } else { (0, 1) };
    let (_, runs) = list(b"stsc", 12)?;
    let runs: Vec<(u64, u64)> = runs.chunks_exact(12).filter_map(|c| Some((n(c, 0, 4)?, n(c, 4, 4)?))).collect();
    let (mut at, mut sample, mut chunks) = (0, 0u64, Vec::with_capacity(starts.len()));
    for (i, start) in starts.iter().enumerate() {
        while runs.get(at + 1).is_some_and(|r| r.0 <= i as u64 + 1) {
            at += 1;
        }
        let many = runs.get(at)?.1;
        let len = match same {
            // QuickTime counts plain sound by the sample, and says 1 for its length
            Some(len) => many.checked_mul(len)?.max(many.checked_mul(bytes)?.div_ceil(of)),
            None => {
                let to = sample.checked_add(many).filter(|to| *to <= samples)?;
                (sample..to).try_fold(0u64, |sum, i| sum.checked_add(each(i)?))?
            }
        };
        sample = sample.saturating_add(many);
        chunks.push((*start, len));
    }
    Some(Track { id, shown, chunks })
}

/// So many bytes for so many samples of QuickTime's plain sound.
fn plain_sound(stsd: &[u8]) -> Option<(u64, u64)> {
    let e = stsd.get(8..)?;
    match n(e, 16, 2)? {
        0 => Some(((n(e, 24, 2)? * n(e, 26, 2)?).div_ceil(8), 1)),
        1 => Some((n(e, 44, 4)?, n(e, 36, 4)?.max(1))),
        2 => Some((n(e, 64, 4)?, n(e, 68, 4)?.max(1))),
        _ => None,
    }
}

/// The index, of pictures and sound alone; and where every track's parts lie.
fn index(b: &mut [u8], body: usize) -> Option<Vec<Track>> {
    let mut tracks = Vec::new();
    let end = b.len();
    for (kind, from, to) in only(b, body, end, &[b"mvhd", b"trak", b"mvex"])? {
        if &kind != b"trak" {
            if &kind == b"mvex" {
                only(b, from, to, &[b"mehd", b"trex"])?;
            }
            continue;
        }
        let t = track(&b[from..to])?;
        let pictures = find(&b[from..to], &[b"mdia", b"hdlr"])?.get(8..12)? != b"soun";
        if !t.shown {
            let head = if n(b, from - 16, 4) == Some(1) && &b[from - 12..from - 8] == b"trak" { 16 } else { 8 };
            free(b, from - head, from, to);
            tracks.push(t);
            continue;
        }
        tracks.push(t);
        for (kind, from, to) in only(b, from, to, &[b"tkhd", b"edts", b"mdia", b"tapt"])? {
            if &kind != b"mdia" {
                continue;
            }
            for (kind, from, to) in only(b, from, to, &[b"mdhd", b"hdlr", b"minf", b"elng"])? {
                nameless(b, kind, from, to)?;
                if &kind != b"minf" {
                    continue;
                }
                for (kind, from, to) in only(b, from, to, &[b"vmhd", b"smhd", b"hdlr", b"dinf", b"stbl"])? {
                    nameless(b, kind, from, to)?;
                    if &kind == b"stbl" {
                        let stays = only(b, from, to, &[b"stsd", b"stts", b"ctts", b"cslg", b"stsc", b"stsz", b"stz2", b"stco", b"co64", b"stss", b"stps", b"sgpd", b"sbgp", b"sdtp"])?;
                        // sound's has other facts in that place
                        for (kind, from, to) in stays.into_iter().filter(|_| pictures) {
                            nameless(b, kind, from, to)?;
                        }
                    }
                }
            }
        }
    }
    Some(tracks)
}

/// A fragment's runs: of which track, where, how long. `usual`: a sample's
/// length by its track, where the run does not say it.
fn fragment(b: &mut [u8], body: usize, at: u64, shown: &[u64], usual: &[(u64, u64)]) -> Option<Vec<(u64, u64, u64)>> {
    let mut out = Vec::new();
    // without a place of its own a run follows the one before
    let mut next = at;
    let end = b.len();
    for (kind, from, to) in only(b, body, end, &[b"mfhd", b"traf"])? {
        if &kind != b"traf" {
            continue;
        }
        let tfhd = find(&b[from..to], &[b"tfhd"])?;
        let (flags, id) = (n(tfhd, 1, 3)?, n(tfhd, 4, 4)?);
        let mut p = 8;
        let base = match flags {
            f if f & 1 != 0 => { p += 8; n(tfhd, 8, 8)? }
            f if f & 0x20000 != 0 => at,
            _ => next,
        };
        p += if flags & 2 != 0 { 4 } else { 0 } + if flags & 8 != 0 { 4 } else { 0 };
        let size = if flags & 0x10 != 0 { n(tfhd, p, 4)? } else { usual.iter().find(|u| u.0 == id).map_or(0, |u| u.1) };
        next = base;
        for (_, _, x, y) in parts(&b[from..to])?.into_iter().filter(|p| &p.0 == b"trun") {
            let run = &b[from + x..from + y];
            let (flags, many) = (n(run, 1, 3)?, n(run, 4, 4)?);
            let mut p = 8;
            if flags & 1 != 0 {
                next = base.checked_add_signed(i64::from(n(run, p, 4)? as u32 as i32))?;
                p += 4;
            }
            p += if flags & 4 != 0 { 4 } else { 0 };
            let has = |f: u64| usize::from(flags & f != 0) * 4;
            let len = if flags & 0x200 == 0 { many.checked_mul(size)? } else {
                let wide = has(0x100) + has(0x200) + has(0x400) + has(0x800);
                (0..many as usize).try_fold(0u64, |sum, i| sum.checked_add(n(run, p + i * wide + has(0x100), 4)?))?
            };
            out.push((id, next, len));
            next = next.checked_add(len)?;
        }
        if shown.contains(&id) {
            only(b, from, to, &[b"tfhd", b"tfdt", b"trun", b"sbgp", b"sgpd", b"saiz", b"saio"])?;
        } else {
            free(b, from - 8, from, to);
        }
    }
    Some(out)
}

fn boxes(r: &Ahead<'_>) -> Result<Cut, String> {
    let mut cut = Cut::default();
    let mut tracks: Option<Vec<Track>> = None;
    let mut fragments = Vec::new();
    let (mut at, mut seen) = (0, 0);
    while at + 8 <= r.total {
        let h = r.get(at, 16.min(r.total - at))?;
        let (head, len) = match n(&h, 0, 4).ok_or(ODD)? {
            1 => (16, n(&h, 8, 8).ok_or(ODD)?),
            0 => (8, r.total - at),
            len => (8, len),
        };
        let kind = &h[4..8];
        // what follows the last box is not the film's
        let Some(end) = at.checked_add(len).filter(|end| len >= head && *end <= r.total && kind.iter().all(|c| (b' '..=b'~').contains(c) || *c == 0xa9)) else { break };
        seen += 1;
        if seen > MOST_PARTS {
            return Err(ODD.into());
        }
        cut.keep.push(at..at + head);
        match kind {
            b"ftyp" | b"styp" | b"sidx" if len <= WINDOW => cut.keep.push(at..end),
            b"mdat" | b"wide" => {}
            b"moov" if tracks.is_none() => {
                if len > MOST_INDEX {
                    return Err(ODD.into());
                }
                let mut b = r.get(at, len)?;
                tracks = Some(index(&mut b, head as usize).ok_or(ODD)?);
                cut.other.push((at, b));
            }
            b"moof" => {
                if len > MOST_INDEX {
                    return Err(ODD.into());
                }
                fragments.push((at, head, len));
            }
            _ => cut.other.push((at + 4, b"free".to_vec())),
        }
        at = end;
    }
    let tracks = tracks.filter(|t| t.iter().any(|t| t.shown)).ok_or(ODD)?;
    let mut runs: Vec<(bool, u64, u64)> = tracks.iter().flat_map(|t| t.chunks.iter().map(|(at, len)| (t.shown, *at, *len))).collect();
    if !fragments.is_empty() {
        let moov = &cut.other.iter().find(|o| o.1.get(4..8) == Some(b"moov")).ok_or(ODD)?.1;
        let mvex = find(moov, &[b"moov", b"mvex"]).ok_or(ODD)?;
        let usual: Vec<(u64, u64)> = parts(mvex).ok_or(ODD)?.into_iter().filter(|p| &p.0 == b"trex").filter_map(|p| Some((n(&mvex[p.2..p.3], 4, 4)?, n(&mvex[p.2..p.3], 16, 4)?))).collect();
        let shown: Vec<u64> = tracks.iter().filter(|t| t.shown).map(|t| t.id).collect();
        for (at, head, len) in fragments {
            let mut b = r.get(at, len)?;
            let found = fragment(&mut b, head as usize, at, &shown, &usual).ok_or(ODD)?;
            runs.extend(found.into_iter().map(|(id, at, len)| (shown.contains(&id), at, len)));
            cut.other.push((at, b));
        }
    }
    // a part ends where the next begins, whatever its track says of it
    let mut starts: Vec<u64> = runs.iter().map(|r| r.1).collect();
    starts.sort_unstable();
    for (_, at, len) in runs.iter().filter(|r| r.0) {
        let next = starts.get(starts.partition_point(|s| s <= at)).copied().unwrap_or(u64::MAX);
        cut.keep.push(*at..at.saturating_add(*len).min(next).min(r.total));
    }
    cut.other.sort_by_key(|o| o.0);
    Ok(cut.done(at))
}

// --- Matroska, WebM

/// An element's name and length, and how long they are to read; no length: it
/// goes on until something that is not its own.
fn element(r: &Ahead<'_>, at: u64) -> Result<(u64, Option<u64>, u64), String> {
    let h = r.get(at, 12.min(r.total - at))?;
    let first = |i: usize| h.get(i).map(|b| b.leading_zeros() as usize + 1).ok_or(ODD);
    let a = first(0)?;
    let b = first(a)?;
    if a > 4 || b > 8 {
        return Err(ODD.into());
    }
    let most = (1u64 << (7 * b)) - 1;
    let len = n(&h, a, b).ok_or(ODD)? & most;
    Ok((n(&h, 0, a).ok_or(ODD)?, (len != most).then_some(len), (a + b) as u64))
}

/// What a player needs of the film's own facts: how time is counted, how long
/// it is, and the day. Not its title, nor what made it.
const FACTS: [u64; 3] = [0x2a_d7b1, 0x4489, 0x4461];
/// And of a track: everything but its name and what is not known here.
const TRACK: [u64; 20] = [
    0xd7, 0x73c5, 0x83, 0xb9, 0x88, 0x55aa, 0x9c, 0x23_e383, 0x23_4e7a, 0x55ee, 0x6de7, 0x6df8, 0x22_b59c, 0x22_b59d, 0x86, 0x63a2, 0x56aa, 0x56bb, 0xe0, 0xe1,
];

/// An element of nothing, as long as the one that was there.
fn void(all: u64) -> Vec<u8> {
    if all - 2 < 127 { vec![0xec, 0x80 | (all - 2) as u8] } else { [&[0xec, 1][..], &(all - 9).to_be_bytes()[1..]].concat() }
}

/// The elements from `at` to `end`: those of `kept` stay, nothing of the others.
fn elements(r: &Ahead<'_>, cut: &mut Cut, mut at: u64, end: u64, kept: &[u64]) -> Result<(), String> {
    while at < end {
        let (name, len, head) = element(r, at)?;
        let to = len.and_then(|len| (at + head).checked_add(len)).filter(|to| *to <= end).ok_or(ODD)?;
        if kept.contains(&name) { cut.keep.push(at..to) } else { cut.other.push((at, void(to - at))) }
        at = to;
    }
    Ok(())
}

fn matroska(r: &Ahead<'_>) -> Result<Cut, String> {
    let mut cut = Cut::default();
    let (mut at, mut seen, mut tracks) = (0, 0, 0);
    while at < r.total {
        seen += 1;
        if seen > MOST_PARTS {
            return Err(ODD.into());
        }
        let (name, len, head) = element(r, at)?;
        // the film itself, and a group of pictures as long as nobody knew
        if name == 0x1853_8067 || name == 0x1f43_b675 && len.is_none() {
            cut.keep.push(at..at + head);
            at += head;
            continue;
        }
        let end = len.and_then(|len| (at + head).checked_add(len)).filter(|end| *end <= r.total).ok_or(ODD)?;
        match name {
            // pictures and sound, in groups or loose; where each is; what made it
            0x1a45_dfa3 | 0x1f43_b675 | 0x1c53_bb6b | 0x114d_9b74 | 0xe7 | 0xa3 | 0xa0 | 0xa7 | 0xab => cut.keep.push(at..end),
            0x1549_a966 => {
                cut.keep.push(at..at + head);
                elements(r, &mut cut, at + head, end, &FACTS)?;
            }
            0x1654_ae6b => {
                cut.keep.push(at..at + head);
                let mut track = at + head;
                while track < end {
                    let (name, len, head) = element(r, track)?;
                    let to = len.map(|len| track + head + len).filter(|to| *to <= end).ok_or(ODD)?;
                    let mut inner = track + head;
                    while name == 0xae && inner < to {
                        let (name, len, head) = element(r, inner)?;
                        // one of words or of anything else is in among the pictures
                        if name == 0x83 && !matches!(r.get(inner + head, 1)?[0], 1 | 2) {
                            return Err("there is more than pictures and sound in the film, which could say where it was taken".into());
                        }
                        tracks += usize::from(name == 0x83);
                        inner += head + len.ok_or(ODD)?;
                    }
                    if name == 0xae {
                        cut.keep.push(track..track + head);
                        elements(r, &mut cut, track + head, to, &TRACK)?;
                    } else {
                        cut.other.push((track, void(to - track)));
                    }
                    track = to;
                }
            }
            // tags, files beside it, chapters
            _ => {
                cut.other.push((at, void(end - at)));
            }
        }
        at = end;
    }
    if tracks == 0 { Err(ODD.into()) } else { Ok(cut.done(at)) }
}

// --- AVI

fn avi(r: &Ahead<'_>) -> Result<Cut, String> {
    let mut cut = Cut::default();
    let le = |b: &[u8], at: usize| b.get(at..at + 4).and_then(|x| x.try_into().ok()).map(|x| u64::from(u32::from_le_bytes(x)));
    // lists are entered: what is in them stands on its own
    let (mut at, mut seen, mut streams) = (0, 0, 0);
    while at + 8 <= r.total {
        seen += 1;
        if seen > MOST_PARTS {
            return Err(ODD.into());
        }
        let h = r.get(at, 12.min(r.total - at))?;
        let (kind, len) = (&h[..4], le(&h, 4).ok_or(ODD)?);
        if matches!(kind, b"RIFF" | b"LIST") && matches!(h.get(8..12), Some(b"AVI " | b"AVIX" | b"hdrl" | b"strl" | b"odml" | b"movi" | b"rec ")) {
            cut.keep.push(at..at + 12);
            at += 12;
            continue;
        }
        if !kind.iter().all(|c| (b' '..=b'~').contains(c)) {
            break;
        }
        let end = at + 8 + len;
        // one that broke off as it was written still has its pictures
        let end = end.min(r.total);
        cut.keep.push(at..(at + 8).min(end));
        let part = |k: &[u8]| k[..2].iter().all(u8::is_ascii_hexdigit) && matches!(&k[2..], b"dc" | b"db" | b"wb");
        match kind {
            b"strh" => {
                if !matches!(&r.get(at + 8, 4)?[..], b"vids" | b"auds") {
                    return Err("there is more than pictures and sound in the film, which could say where it was taken".into());
                }
                streams += 1;
                cut.keep.push(at..end);
            }
            b"avih" | b"strf" | b"vprp" | b"dmlh" | b"indx" | b"idx1" => cut.keep.push(at..end),
            k if part(k) || k.starts_with(b"ix") => cut.keep.push(at..end),
            _ => cut.other.push((at, b"JUNK".to_vec())),
        }
        at = end + (len & 1);
    }
    if streams == 0 { Err(ODD.into()) } else { Ok(cut.done(at.min(r.total))) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const PLACE: &[u8] = b"+46.5196+006.6322/";

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat()
    }

    fn words(n: &[u32]) -> Vec<u8> {
        n.iter().flat_map(|n| n.to_be_bytes()).collect()
    }

    fn trak(id: u32, kind: &[u8; 4], codec: &[u8; 4], stbl: &[u8]) -> Vec<u8> {
        let stsd = bx(b"stsd", &[&words(&[0, 1, 64])[..], codec, &[0; 56]].concat());
        let minf = bx(b"minf", &bx(b"stbl", &[&stsd[..], stbl].concat()));
        let hdlr = bx(b"hdlr", &[&[0; 8][..], kind, &[0; 12]].concat());
        bx(b"trak", &[bx(b"tkhd", &words(&[0, 0, 0, id, 0])), bx(b"mdia", &[bx(b"mdhd", &[0; 24]), hdlr, minf].concat()), bx(b"udta", &bx(b"name", PLACE))].concat())
    }

    /// One chunk of two samples.
    fn lies(at: u32, len: u32) -> Vec<u8> {
        [bx(b"stsc", &words(&[0, 1, 1, 2, 1])), bx(b"stsz", &words(&[0, 0, 2, len / 2, len - len / 2])), bx(b"stco", &words(&[0, 1, at]))].concat()
    }

    /// As an action camera, a phone and a dash cam write it, all at once.
    /// Given back too: where the pictures and the sound are.
    pub(crate) fn film(codec: &[u8; 4]) -> (Vec<u8>, [Range<usize>; 2]) {
        let media = |base: u32| {
            let moov = bx(b"moov", &[
                bx(b"mvhd", &[1; 100]),
                trak(1, b"vide", b"avc1", &lies(base, 50)),
                trak(2, b"meta", codec, &lies(base + 50, 40)),
                trak(3, b"soun", b"mp4a", &lies(base + 90, 30)),
                trak(4, b"text", b"tx3g", &lies(base + 120, 20)),
                bx(b"udta", &[bx(b"\xa9xyz", PLACE), bx(b"GPMF", PLACE)].concat()),
                bx(b"gps ", PLACE),
                bx(b"meta", PLACE),
            ].concat());
            [bx(b"ftyp", b"mp42\0\0\0\0isom"), moov, bx(b"uuid", PLACE)].concat()
        };
        let base = media(0).len() + 8;
        let pad = |b: &[u8], len: usize| [b, &vec![b'g'; len - b.len()]].concat();
        // and loose after the last of them, in no track at all
        let mdat = [vec![b'v'; 50], pad(PLACE, 40), vec![b'a'; 30], pad(PLACE, 20), [b"freeGPS ", PLACE].concat()].concat();
        let b = [media(base as u32), bx(b"mdat", &mdat), bx(b"free", PLACE), b"\0\0\0\x06tail".to_vec(), PLACE.to_vec()].concat();
        (b, [base..base + 50, base + 90..base + 120])
    }

    fn given(b: &[u8]) -> Result<Vec<u8>, String> {
        let cut = cut(b.len() as u64, &|x, y| Ok(b[x as usize..y as usize].to_vec()))?;
        let mut whole = b.to_vec();
        cut.apply(0, &mut whole);
        // read from the middle, it is the same film
        for step in [1, 7, 64] {
            let mut again = Vec::new();
            for (i, part) in b.chunks(step).enumerate() {
                let mut part = part.to_vec();
                cut.apply((i * step) as u64, &mut part);
                again.extend(part);
            }
            assert!(again == whole, "in steps of {step}");
        }
        Ok(whole)
    }

    pub(crate) fn says(b: &[u8]) -> bool {
        b.windows(6).any(|w| w == b"6.6322") || b.windows(4).any(|w| w == b"gggg")
    }

    #[test]
    fn the_track_a_camera_writes_goes_whoever_made_the_camera() {
        // GoPro's, an iPhone's, Android's, DJI's, and one nobody has heard of
        for codec in [b"gpmd", b"mebx", b"camm", b"djmd", b"zzzz"] {
            let (b, stays) = film(codec);
            assert!(says(&b));
            let now = given(&b).unwrap();
            assert!(!says(&now), "{codec:?}");
            assert_eq!(now.len(), b.len());
            for r in stays {
                assert!(now[r.clone()] == b[r], "the film itself is harmed");
            }
            assert_eq!(crate::mp4::moov_created(&bx(b"moov", &bx(b"mvhd", &[1; 100]))), crate::mp4::created(&now), "the day it was made");
            let moov = find(&now, &[b"moov"]).unwrap();
            assert_eq!(parts(moov).unwrap().iter().filter(|p| &p.0 == b"trak").count(), 2);
        }
    }

    #[test]
    fn a_film_in_pieces_keeps_its_pictures_alone() {
        let index = |id, kind, codec| trak(id, kind, codec, &[bx(b"stsc", &words(&[0, 0])), bx(b"stsz", &words(&[0, 0, 0])), bx(b"stco", &words(&[0, 0]))].concat());
        let trex = |id| bx(b"trex", &words(&[0, id, 1, 0, 7, 0]));
        let head = [bx(b"ftyp", b"iso5\0\0\0\0isom"), bx(b"moov", &[bx(b"mvhd", &[0; 100]), index(1, b"vide", b"avc1"), index(2, b"meta", b"gpmd"), bx(b"mvex", &[trex(1), trex(2)].concat())].concat())].concat();
        let moof = |len: u32| {
            let traf = |id, run: Vec<u8>| bx(b"traf", &[bx(b"tfhd", &words(&[0x20000, id])), run].concat());
            // one by the track's usual length, one that says each
            bx(b"moof", &[bx(b"mfhd", &words(&[0, 1])), traf(1, bx(b"trun", &words(&[1, 3, len + 8]))), traf(2, bx(b"trun", &words(&[0x201, 2, len + 29, 9, 9])))].concat())
        };
        let moof = moof(moof(0).len() as u32);
        let b = [&head[..], &moof, &bx(b"mdat", &[&[b'v'; 21][..], PLACE].concat()), &bx(b"mfra", PLACE)].concat();
        let now = given(&b).unwrap();
        let at = head.len() + moof.len() + 8;
        assert!(says(&b) && !says(&now) && now[at..at + 21] == [b'v'; 21]);
        assert!(now[at + 21..at + 39].iter().all(|c| *c == 0));
    }

    fn el(name: &[u8], body: &[u8]) -> Vec<u8> {
        [name, &[0x80 | body.len() as u8], body].concat()
    }

    #[test]
    fn a_webm_loses_its_tags_and_one_with_words_in_it_is_not_given() {
        let with = |kind: u8| {
            let tracks = el(&[0x16, 0x54, 0xae, 0x6b], &[el(&[0xae], &el(&[0x83], &[1])), el(&[0xae], &el(&[0x83], &[kind]))].concat());
            let group = [&[0x1f, 0x43, 0xb6, 0x75, 0xff][..], &el(&[0xe7], &[0]), &el(&[0xa3], b"pictures")].concat();
            let tags = el(&[0x12, 0x54, 0xc3, 0x67], PLACE);
            [&el(&[0x1a, 0x45, 0xdf, 0xa3], b"webm")[..], &[0x18, 0x53, 0x80, 0x67, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff], &tracks, &tags, &group, &tags].concat()
        };
        let b = with(2);
        let now = given(&b).unwrap();
        assert!(says(&b) && !says(&now) && now.len() == b.len() && now.windows(8).any(|w| w == b"pictures"));
        assert!(given(&with(17)).is_err());
    }

    #[test]
    fn an_avi_keeps_its_pictures_and_nothing_loose() {
        let ck = |kind: &[u8; 4], body: &[u8]| [&kind[..], &(body.len() as u32).to_le_bytes(), body, &vec![0; body.len() % 2]].concat();
        let list = |kind: &[u8; 4], body: &[u8]| ck(b"LIST", &[&kind[..], body].concat());
        let with = |kind: &[u8]| {
            let hdrl = list(b"hdrl", &[ck(b"avih", &[0; 56]), list(b"strl", &[ck(b"strh", &[kind, &[0; 52]].concat()), ck(b"strd", PLACE)].concat())].concat());
            let movi = list(b"movi", &[ck(b"00dc", b"pictures"), ck(b"JUNK", PLACE)].concat());
            ck(b"RIFF", &[&b"AVI "[..], &hdrl, &list(b"INFO", &ck(b"IPLC", PLACE)), &movi, &ck(b"gps0", PLACE)].concat())
        };
        let b = with(b"vids");
        let now = given(&b).unwrap();
        assert!(says(&b) && !says(&now) && now.len() == b.len() && now.windows(8).any(|w| w == b"pictures"));
        assert!(given(&with(b"txts")).is_err());
    }

    #[test]
    fn what_cannot_be_taken_apart_is_not_given() {
        let (b, _) = film(b"gpmd");
        for bad in [&b""[..], b"\0\0\x01\xba an old camcorder's", &bx(b"ftyp", b"isom"), &[bx(b"ftyp", b"isom"), bx(b"moov", &bx(b"mvhd", &[0; 100])), bx(b"mdat", PLACE)].concat()] {
            assert!(given(bad).is_err());
        }
        // and nothing made up runs the clock or the stack out
        for cut in 0..b.len() {
            let _ = given(&b[..cut]);
        }
        for n in 0..b.len() {
            for bit in [0x01, 0x80, 0xff] {
                let mut b = b.clone();
                b[n] ^= bit;
                let _ = given(&b);
            }
        }
    }
}
