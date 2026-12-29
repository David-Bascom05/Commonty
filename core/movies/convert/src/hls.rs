//! A conversion as a TV takes it (movies.md, Casting): HLS, the whole film
//! listed from the start, each piece of it beginning at a keyframe, so the TV
//! jumps wherever it likes and only then is that part converted. `Cuts` says
//! where the pieces begin, `Cutter` gathers ffmpeg's fragments (segments.rs)
//! into them and gives each its own time in the film.
use std::fmt::Write;

/// A piece lasts this long, or up to the next keyframe after it. A multiple
/// of what lies between two keyframes of an encoded film (plan.rs).
pub const PIECE_MS: u64 = 4000;
const _: () = assert!(PIECE_MS % (super::plan::SEGMENT_SECONDS as u64 * 1000) == 0);
/// A film whose keyframes are farther apart than this is not cut at them.
const MOST_PIECE_MS: u64 = 20_000;
/// A copy is asked for this much after the keyframe it is to begin at:
/// ffmpeg looks for one from three frames of a 23 a second film (130 ms)
/// before the time it is given, when the film has B-frames.
const PAST_KEY_MS: u64 = 140;
/// A keyframe this little before a piece's beginning is that beginning: an
/// index holds whole milliseconds.
const NEAR_S: f64 = 0.02;

/// Where a film's pieces begin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cuts { at: Vec<u64>, end: u64, copied: bool }

impl Cuts {
    /// For an encoded film: every PIECE_MS.
    pub fn even(end_ms: u64) -> Cuts {
        let mut at: Vec<u64> = (0..end_ms.max(1)).step_by(PIECE_MS as usize).collect();
        // no crumb at the end
        if at.len() > 1 && at.last().is_some_and(|l| end_ms - l < 1000) { at.pop(); }
        Cuts { at, end: end_ms.max(1), copied: false }
    }

    /// For a film copied as it is: at its own keyframes (rising); None when
    /// they are too far apart, or do not begin with the film.
    pub fn at_keyframes(keys: &[u64], end_ms: u64) -> Option<Cuts> {
        if *keys.first()? > 1000 { return None; }
        let mut at = vec![0];
        let mut last = 0;
        for (i, k) in keys.iter().enumerate() {
            // one with another right behind it: a copy could begin at that one
            if keys.get(i + 1).is_some_and(|n| n.saturating_sub(*k) <= PAST_KEY_MS) { continue; }
            if *k >= last + PIECE_MS && k + 1000 <= end_ms {
                if k - last > MOST_PIECE_MS { return None; }
                at.push(*k);
                last = *k;
            }
        }
        (end_ms > last && end_ms - last <= MOST_PIECE_MS).then_some(Cuts { at, end: end_ms, copied: true })
    }

    pub fn len(&self) -> usize { self.at.len() }
    pub fn is_empty(&self) -> bool { self.at.is_empty() }
    /// The piece holding this time of the film.
    pub fn holding(&self, secs: f64) -> usize { self.at.partition_point(|a| *a as f64 / 1000.0 <= secs).max(1) - 1 }
    /// How much of the film there is from piece `n` on.
    pub fn left_ms(&self, n: usize) -> u64 { self.end - self.at.get(n).copied().unwrap_or(self.end) }
    /// The time to ask ffmpeg for so that it begins with piece `n`.
    pub fn ask(&self, n: usize) -> f64 {
        let at = self.at.get(n).copied().unwrap_or(0);
        (if self.copied && at > 0 { at + PAST_KEY_MS } else { at }) as f64 / 1000.0
    }
    // what is added to the times ffmpeg writes: an encoded film's begin at 0
    // wherever it was asked for, a copy keeps the film's own
    fn offset(&self, n: usize) -> f64 { if self.copied { 0.0 } else { self.ask(n) } }

    /// The film's list of pieces (`i.mp4`, then `0.m4s`, `1.m4s`, ...).
    pub fn playlist(&self) -> String {
        let secs = |n: usize| (self.at.get(n + 1).copied().unwrap_or(self.end) - self.at[n]) as f64 / 1000.0;
        let longest = (0..self.len()).map(secs).fold(1.0, f64::max).ceil();
        let mut out = format!("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{longest}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-MAP:URI=\"i.mp4\"\n");
        for n in 0..self.len() { let _ = write!(out, "#EXTINF:{:.3},\n{n}.m4s\n", secs(n)); }
        out.push_str("#EXT-X-ENDLIST\n");
        out
    }
}

/// The list a TV is given first: the film (`v.m3u8`), what it is made of, and
/// its subtitles (`t0.m3u8`, ...) by their languages, `on` the one shown.
pub fn master(bits: u64, codecs: &str, subs: &[String], on: Option<usize>) -> String {
    let mut out = String::from("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n");
    for (n, lang) in subs.iter().enumerate() {
        let lang: String = lang.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(16).collect();
        let shown = if on == Some(n) { "YES" } else { "NO" };
        let language = if lang.is_empty() { String::new() } else { format!(",LANGUAGE=\"{lang}\"") };
        let _ = writeln!(out, "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"{} {lang}\"{language},DEFAULT={shown},AUTOSELECT={shown},FORCED=NO,URI=\"t{n}.m3u8\"", n + 1);
    }
    let with = if subs.is_empty() { "" } else { ",SUBTITLES=\"s\"" };
    let codecs: String = codecs.chars().filter(|c| c.is_ascii_alphanumeric() || ".,- ".contains(*c)).collect();
    let _ = write!(out, "#EXT-X-STREAM-INF:BANDWIDTH={},CODECS=\"{codecs}\"{with}\nv.m3u8\n", bits.max(1));
    out
}

/// One subtitle's list: all of it in one piece (`t0.vtt`).
pub fn subtitle(n: usize, end_ms: u64) -> String {
    let secs = end_ms.max(1) as f64 / 1000.0;
    format!("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:{secs:.3},\nt{n}.vtt\n#EXT-X-ENDLIST\n", secs.ceil())
}

// a box's type and body inside `b[at..end]`, one after the other
fn boxes(b: &[u8], mut at: usize, end: usize) -> Vec<([u8; 4], usize, usize)> {
    let mut out = Vec::new();
    while at + 8 <= end {
        let (Some(size), Some(kind)) = (be32(b, at), b.get(at + 4..at + 8).and_then(|k| k.try_into().ok())) else { break };
        let size = size as usize;
        if size < 8 || size > end - at { break; }
        out.push((kind, at + 8, at + size));
        at += size;
    }
    out
}
fn inside(b: &[u8], (at, end): (usize, usize), kind: &[u8; 4]) -> Option<(usize, usize)> {
    boxes(b, at, end).into_iter().find(|x| &x.0 == kind).map(|x| (x.1, x.2))
}
fn be32(b: &[u8], at: usize) -> Option<u32> { Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?)) }
fn be64(b: &[u8], at: usize) -> Option<u64> { Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?)) }

struct Track { id: u32, scale: u32, video: bool, flags: u32 }

/// ffmpeg's output from one piece on, gathered into the film's pieces.
pub struct Cutter {
    cuts: Cuts,
    // the piece being gathered, and what of it is here
    n: usize,
    held: Vec<u8>,
    offset: f64,
    tracks: Vec<Track>,
}

impl Cutter {
    /// For a conversion asked for with `cuts.ask(from)`.
    pub fn new(cuts: &Cuts, from: usize) -> Cutter { Cutter { n: from, held: Vec::new(), offset: cuts.offset(from), tracks: Vec::new(), cuts: cuts.clone() } }

    /// The piece being gathered: those before it have all been given.
    pub fn at(&self) -> usize { self.n }

    /// The init segment, read, and given back without its edit lists: they
    /// say where in the film this conversion began, which the pieces' own
    /// times say, and a player that heeds them would add it twice. Two
    /// conversions alike in all else then have the same one.
    pub fn init(&mut self, mut b: Vec<u8>) -> Result<Vec<u8>, String> {
        let moov = inside(&b, (0, b.len()), b"moov").ok_or("no index in the conversion")?;
        let mut edits = Vec::new();
        for (kind, at, end) in boxes(&b, moov.0, moov.1) {
            if &kind == b"trak" {
                let id = inside(&b, (at, end), b"tkhd").and_then(|(h, _)| be32(&b, h + if b[h] == 1 { 20 } else { 12 })).ok_or("a track without a number")?;
                let mdia = inside(&b, (at, end), b"mdia").ok_or("a track without media")?;
                let scale = inside(&b, mdia, b"mdhd").and_then(|(h, _)| be32(&b, h + if b[h] == 1 { 20 } else { 12 })).filter(|s| *s > 0).ok_or("a track without a clock")?;
                let video = inside(&b, mdia, b"hdlr").and_then(|(h, _)| b.get(h + 8..h + 12)) == Some(b"vide");
                self.tracks.push(Track { id, scale, video, flags: 0 });
                edits.extend(inside(&b, (at, end), b"edts"));
            }
        }
        for (kind, at, end) in inside(&b, moov, b"mvex").map(|(a, e)| boxes(&b, a, e)).unwrap_or_default() {
            if &kind != b"trex" || end < at + 24 { continue; }
            let (id, flags) = (be32(&b, at + 4), be32(&b, at + 20));
            if let Some(t) = self.tracks.iter_mut().find(|t| Some(t.id) == id) { t.flags = flags.unwrap_or(0); }
        }
        for (at, end) in edits {
            b[at - 4..at].copy_from_slice(b"free");
            b[at..end].fill(0);
        }
        Ok(b)
    }

    /// The next fragment: the pieces it shows to be whole, by number. A
    /// piece no keyframe fell in is empty.
    pub fn push(&mut self, mut b: Vec<u8>) -> Result<Vec<(usize, Vec<u8>)>, String> {
        let mut begins = None;
        for (kind, at, end) in boxes(&b, 0, b.len()) {
            if &kind != b"moof" { continue; }
            for (kind, at, end) in boxes(&b, at, end) {
                if &kind != b"traf" { continue; }
                let t = self.moved(&mut b, (at, end))?;
                if begins.is_none() { begins = t; }
            }
        }
        let mut out = Vec::new();
        if let Some(t) = begins {
            let to = self.cuts.holding(t + NEAR_S);
            while self.n < to {
                out.push((self.n, std::mem::take(&mut self.held)));
                self.n += 1;
            }
        }
        self.held.append(&mut b);
        Ok(out)
    }

    /// ffmpeg ended: what is left, the last of this conversion.
    pub fn end(&mut self) -> (usize, Vec<u8>) { (self.n, std::mem::take(&mut self.held)) }

    // one track's part of a fragment moved to its time in the film; that
    // time, if it is the picture's and begins with a keyframe
    fn moved(&self, b: &mut [u8], traf: (usize, usize)) -> Result<Option<f64>, String> {
        let bad = "a damaged fragment";
        let (h, he) = inside(b, traf, b"tfhd").ok_or(bad)?;
        let id = be32(b, h + 4).ok_or(bad)?;
        let track = self.tracks.iter().find(|t| t.id == id).ok_or("a fragment of no known track")?;
        let (d, _) = inside(b, traf, b"tfdt").ok_or(bad)?;
        let add = (self.offset * f64::from(track.scale)).round() as u64;
        let time = if b[d] == 1 {
            let t = be64(b, d + 4).and_then(|t| t.checked_add(add)).ok_or(bad)?;
            b[d + 4..d + 12].copy_from_slice(&t.to_be_bytes());
            t
        } else {
            let t = be32(b, d + 4).and_then(|t| t.checked_add(u32::try_from(add).ok()?)).ok_or(bad)?;
            b[d + 4..d + 8].copy_from_slice(&t.to_be_bytes());
            u64::from(t)
        };
        if !track.video { return Ok(None); }
        // the first picture's flags: its own, else the fragment's, else the track's
        let mut flags = track.flags;
        let has = be32(b, h).ok_or(bad)? & 0xff_ffff;
        if has & 0x20 != 0 {
            let at = h + 8 + [(0x1, 8), (0x2, 4), (0x8, 4), (0x10, 4)].iter().filter(|(bit, _)| has & bit != 0).map(|x| x.1).sum::<usize>();
            flags = be32(b, at).filter(|_| at + 4 <= he).ok_or(bad)?;
        }
        let Some((r, _)) = inside(b, traf, b"trun") else { return Ok(None) };
        let has = be32(b, r).ok_or(bad)?;
        if be32(b, r + 4).ok_or(bad)? == 0 { return Ok(None); }
        let mut at = r + 8 + if has & 0x1 != 0 { 4 } else { 0 };
        let mut own = None;
        if has & 0x4 != 0 { own = be32(b, at); at += 4; }
        for bit in [0x100, 0x200] { if has & bit != 0 { at += 4; } }
        if has & 0x400 != 0 { own = own.or(be32(b, at)); at += 4; }
        let later = if has & 0x800 != 0 { be32(b, at).ok_or(bad)? as i32 } else { 0 };
        let key = own.unwrap_or(flags) & 0x1_0000 == 0;
        Ok(key.then(|| (time as f64 + f64::from(later)) / f64::from(track.scale)))
    }
}
