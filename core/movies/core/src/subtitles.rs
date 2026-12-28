//! Subtitles (movies.md, Subtitles): sidecar SRT and WebVTT files, and the
//! text tracks inside a Matroska file (SRT, ASS/SSA, WebVTT) or an MP4
//! (timed text, tx3g), made into WebVTT for the player; ASS's styling dropped, its text kept. Image
//! tracks (PGS, VobSub) are not text: they are burned in by a converter.
//! Every input is untrusted: sizes are bounded and nothing here panics.
use std::io::Read;
use crate::probe::{be32, be64, boxes, child, language, moov, path, At};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// A subtitle file kept at most (a film's is well under a megabyte).
pub const MOST_FILE: usize = 4 << 20;
const MOST_CUES: usize = 50_000;

fn stamp(ms: u64) -> String {
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// Cues as a WebVTT file.
pub fn vtt(cues: &[Cue]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for c in cues.iter().take(MOST_CUES) {
        let text = c.text.replace("-->", "\u{2192}").replace("\r", "");
        let text: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect();
        if text.is_empty() || c.end_ms <= c.start_ms { continue; }
        out.push_str(&format!("{} --> {}\n{}\n\n", stamp(c.start_ms), stamp(c.end_ms), text.join("\n")));
    }
    out
}

// "00:01:02,345" or "01:02.345": milliseconds
fn parse_stamp(s: &str) -> Option<u64> {
    let s = s.trim().replace(',', ".");
    let (hms, frac) = s.split_once('.').unwrap_or((&s, "0"));
    let parts: Vec<u64> = hms.split(':').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    let (h, m, sec) = match parts.as_slice() { [h, m, s] => (*h, *m, *s), [m, s] => (0, *m, *s), _ => return None };
    let frac: String = frac.chars().take(3).collect();
    let ms = format!("{frac:0<3}").parse::<u64>().ok()?;
    if m >= 60 || sec >= 60 || h > 99 { return None; }
    Some(((h * 60 + m) * 60 + sec) * 1000 + ms)
}

// A file's text as the person's tools wrote it: UTF-16 with its byte order
// mark, UTF-8, else windows-1252 (what a Western file that is not UTF-8 is)
fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |b: &[u8], le: bool| -> String {
        let units: Vec<u16> = b.chunks_exact(2).map(|p| if le { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) }).collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) { return utf16(rest, true); }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) { return utf16(rest, false); }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| match b {
            0x80 => '\u{20ac}', 0x82 => '\u{201a}', 0x83 => '\u{0192}', 0x84 => '\u{201e}', 0x85 => '\u{2026}', 0x86 => '\u{2020}', 0x87 => '\u{2021}',
            0x88 => '\u{02c6}', 0x89 => '\u{2030}', 0x8a => '\u{0160}', 0x8b => '\u{2039}', 0x8c => '\u{0152}', 0x8e => '\u{017d}',
            0x91 => '\u{2018}', 0x92 => '\u{2019}', 0x93 => '\u{201c}', 0x94 => '\u{201d}', 0x95 => '\u{2022}', 0x96 => '\u{2013}', 0x97 => '\u{2014}',
            0x98 => '\u{02dc}', 0x99 => '\u{2122}', 0x9a => '\u{0161}', 0x9b => '\u{203a}', 0x9c => '\u{0153}', 0x9e => '\u{017e}', 0x9f => '\u{0178}',
            b => char::from(b),
        }).collect(),
    }
}

// "1:02:03.25": milliseconds, as ASS writes a time
fn ass_stamp(s: &str) -> Option<u64> {
    let s = s.trim();
    let (hms, frac) = s.split_once('.').unwrap_or((s, "0"));
    let p: Vec<u64> = hms.split(':').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    let [h, m, sec] = p.as_slice() else { return None };
    let frac: String = frac.chars().take(3).collect();
    // hundredths, as ASS writes them, or more digits
    let ms = format!("{frac:0<3}").parse::<u64>().ok()?;
    Some(((h * 60 + m) * 60 + sec) * 1000 + ms)
}

// an ASS or SSA file's Dialogue lines: their times and text, as the
// Format line of [Events] names the columns
fn parse_ass(text: &str) -> Vec<Cue> {
    let (mut start_at, mut end_at, mut text_at, mut width) = (1usize, 2usize, 9usize, 10usize);
    let mut cues = Vec::new();
    let mut events = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') { events = line.eq_ignore_ascii_case("[events]"); continue; }
        if !events { continue; }
        if let Some(f) = line.strip_prefix("Format:") {
            let cols: Vec<String> = f.split(',').map(|c| c.trim().to_ascii_lowercase()).collect();
            width = cols.len();
            start_at = cols.iter().position(|c| c == "start").unwrap_or(1);
            end_at = cols.iter().position(|c| c == "end").unwrap_or(2);
            text_at = cols.iter().position(|c| c == "text").unwrap_or(width.saturating_sub(1));
        } else if let Some(d) = line.strip_prefix("Dialogue:") {
            if cues.len() >= MOST_CUES { break; }
            let f: Vec<&str> = d.splitn(width.max(text_at + 1), ',').collect();
            let (Some(a), Some(b), Some(t)) = (f.get(start_at), f.get(end_at), f.get(text_at)) else { continue };
            let (Some(start_ms), Some(end_ms)) = (ass_stamp(a), ass_stamp(b)) else { continue };
            cues.push(Cue { start_ms, end_ms, text: strip_tags(t) });
        }
    }
    cues.sort_by_key(|c| c.start_ms);
    cues
}

/// SRT, WebVTT or ASS text (a sidecar file) as cues.
pub fn parse_text(bytes: &[u8]) -> Vec<Cue> {
    let bytes = &bytes[..bytes.len().min(MOST_FILE)];
    let text = decode_text(bytes).replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim_start_matches('\u{feff}');
    if text.contains("[Events]") && text.contains("Dialogue:") { return parse_ass(text); }
    let mut cues = Vec::new();
    for block in text.split("\n\n") {
        if cues.len() >= MOST_CUES { break; }
        let lines: Vec<&str> = block.lines().collect();
        let Some(at) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let (a, b) = lines[at].split_once("-->").unwrap_or_default();
        // WebVTT cue settings follow the end time
        let b = b.split_whitespace().next().unwrap_or_default();
        let (Some(start_ms), Some(end_ms)) = (parse_stamp(a), parse_stamp(b)) else { continue };
        let text = lines[at + 1..].join("\n");
        cues.push(Cue { start_ms, end_ms, text: strip_tags(&text) });
    }
    cues
}

// SRT's <i> and {\an8}, ASS's {\b1} and \N: the text alone
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = (0, 0);
    let s = s.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ");
    for c in s.chars() {
        match c {
            '<' => depth.0 += 1,
            '>' if depth.0 > 0 => depth.0 -= 1,
            '{' => depth.1 += 1,
            '}' if depth.1 > 0 => depth.1 -= 1,
            _ if depth == (0, 0) => out.push(c),
            _ => {}
        }
    }
    out
}

/// A text track inside a Matroska file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextTrack {
    pub number: u64,
    pub codec: String,
    pub language: String,
    pub cues: Vec<Cue>,
    // how its blocks' text is stored
    enc: Enc,
    // how much its cues came to so far
    unpacked: u64,
    /// Why its text cannot be read (compression this cannot undo), when it cannot
    pub unread: Option<String>,
}

impl TextTrack {
    // no film's words: nothing of it is kept, or read further
    fn too_much(&mut self) {
        self.cues = Vec::new();
        self.enc = Enc::Unreadable(TOO_MUCH.into());
        self.unpacked = 0;
    }
}

/// How a track's blocks are stored: as they are, deflated, with their first
/// bytes left out (kept once in the track), or in a way this cannot undo
#[derive(Clone, Debug, PartialEq, Eq)]
enum Enc {
    Plain,
    Zlib,
    Strip(Vec<u8>),
    Unreadable(String),
}

// a track's ContentEncodings (0x6D80): the one compression that applies to
// its blocks; anything else (encryption, several in a row, bzip2, lzo)
// cannot be undone here, and is said
fn encoding_of(track: &[u8]) -> Enc {
    let mut found = Vec::new();
    let mut i = 0;
    while i < track.len() {
        let Some((k, a)) = ebml_id(track, i) else { break };
        let Some((Some(l), b)) = ebml_size(track, a) else { break };
        let e = b.saturating_add(l as usize).min(track.len());
        if k == 0x6D80 {
            let body = &track[b..e];
            let mut j = 0;
            while j < body.len() {
                let Some((k2, a2)) = ebml_id(body, j) else { break };
                let Some((Some(l2), b2)) = ebml_size(body, a2) else { break };
                let e2 = b2.saturating_add(l2 as usize).min(body.len());
                if k2 == 0x6240 { found.push(&body[b2..e2]); }
                j = e2;
            }
        }
        i = e;
    }
    match found.as_slice() {
        [] => Enc::Plain,
        [one] => {
            let (mut scope, mut kind, mut algo, mut settings) = (1u64, 0u64, 0u64, Vec::new());
            let mut j = 0;
            while j < one.len() {
                let Some((k, a)) = ebml_id(one, j) else { break };
                let Some((Some(l), b)) = ebml_size(one, a) else { break };
                let e = b.saturating_add(l as usize).min(one.len());
                match k {
                    0x5032 => scope = uint(&one[b..e]),
                    0x5033 => kind = uint(&one[b..e]),
                    0x5034 => {
                        let c = &one[b..e];
                        let mut m = 0;
                        while m < c.len() {
                            let Some((ck, ca)) = ebml_id(c, m) else { break };
                            let Some((Some(cl), cb)) = ebml_size(c, ca) else { break };
                            let ce = cb.saturating_add(cl as usize).min(c.len());
                            match ck { 0x4254 => algo = uint(&c[cb..ce]), 0x4255 => settings = c[cb..ce].to_vec(), _ => {} }
                            m = ce;
                        }
                    }
                    _ => {}
                }
                j = e;
            }
            // not for the blocks' data: nothing done to their text
            if scope & 1 == 0 { return Enc::Plain; }
            match (kind, algo) {
                (0, 0) => Enc::Zlib,
                (0, 3) => Enc::Strip(settings),
                (0, 1) => Enc::Unreadable("bzip2 compression".into()),
                (0, 2) => Enc::Unreadable("lzo compression".into()),
                (1, _) => Enc::Unreadable("encryption".into()),
                _ => Enc::Unreadable("an encoding this cannot read".into()),
            }
        }
        _ => Enc::Unreadable("several encodings in a row".into()),
    }
}

/// Whether a track's codec is text this reads.
pub fn is_text(codec: &str) -> bool {
    matches!(codec, "S_TEXT/UTF8" | "S_TEXT/ASS" | "S_TEXT/SSA" | "S_TEXT/WEBVTT" | "S_ASS" | "S_SSA")
}

/// Whether a track's codec is a picture a converter burns in.
pub fn is_image(codec: &str) -> bool {
    matches!(codec, "S_HDMV/PGS" | "S_VOBSUB" | "S_DVBSUB")
}

fn ebml_id(b: &[u8], at: usize) -> Option<(u32, usize)> {
    let first = *b.get(at)?;
    let n = first.leading_zeros() as usize + 1;
    if n > 4 { return None; }
    let mut v = 0u32;
    for i in 0..n { v = (v << 8) | u32::from(*b.get(at + i)?); }
    Some((v, at + n))
}

fn ebml_size(b: &[u8], at: usize) -> Option<(Option<u64>, usize)> {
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

fn uint(b: &[u8]) -> u64 { b.iter().take(8).fold(0, |v, x| (v << 8) | u64::from(*x)) }

// an element's id, size and where its body starts, read at `at` of the file
fn head_at(f: &dyn At, at: u64) -> Option<(u32, Option<u64>, u64)> {
    let h = f.read_at(at, 12)?;
    let (id, a) = ebml_id(&h, 0)?;
    let (size, body) = ebml_size(&h, a)?;
    Some((id, size, at + body as u64))
}

const SEGMENT: u32 = 0x1853_8067;
const CLUSTER: u32 = 0x1F43_B675;
const TRACKS: u32 = 0x1654_AE6B;
const INFO: u32 = 0x1549_A966;
/// The most of a block's text read: a cue is a few lines.
const MOST_BLOCK: u64 = 64 << 10;
/// The most text a track comes to, and all of a film's together: the longest
/// films hold a few hundred kilobytes, and a small file can say it holds gigabytes
const MOST_UNPACKED: u64 = 16 << 20;
const MOST_TEXT: u64 = 64 << 20;
const TOO_MUCH: &str = "more text than a film has";

// one cue inflated; an error says whether it was too large for a cue
fn inflate(data: &[u8]) -> Result<Vec<u8>, bool> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data).take(MOST_BLOCK + 1).read_to_end(&mut out).map_err(|_| false)?;
    if out.len() as u64 > MOST_BLOCK { Err(true) } else { Ok(out) }
}

/// Every text track of a Matroska file, its cues read from the clusters:
/// each element's head and the text tracks' blocks, never the picture or
/// the sound.
pub fn mkv_text(f: &dyn At) -> Vec<TextTrack> {
    mkv_text_inner(f).unwrap_or_default()
}

fn mkv_text_inner(f: &dyn At) -> Option<Vec<TextTrack>> {
    let size = f.size();
    let (id, ebml_len, body) = head_at(f, 0)?;
    if id != 0x1A45_DFA3 { return None; }
    let (id, seg_len, seg) = head_at(f, body.checked_add(ebml_len?)?)?;
    if id != SEGMENT { return None; }
    let seg_end = seg_len.and_then(|l| seg.checked_add(l)).unwrap_or(size).min(size);
    let mut tracks: Vec<TextTrack> = Vec::new();
    let mut scale = 1_000_000u64;
    let mut at = seg;
    let mut steps = 0u64;
    while at < seg_end {
        steps += 1;
        if steps > 10_000_000 { break; }
        let (id, len, body) = head_at(f, at)?;
        if id == CLUSTER {
            // a cluster: its time, then its blocks; an unknown size runs on
            // to the next cluster
            let end = len.and_then(|l| body.checked_add(l)).unwrap_or(seg_end).min(seg_end);
            let mut time = 0u64;
            let mut c = body;
            while c < end {
                steps += 1;
                if steps > 10_000_000 { break; }
                let Some((cid, clen, cbody)) = head_at(f, c) else { break };
                if cid == CLUSTER { break; }
                let Some(cend) = clen.and_then(|l| cbody.checked_add(l)) else { break };
                match cid {
                    0xE7 => if let Some(b) = f.read_at(cbody, clen.unwrap_or(0).min(8) as usize) { time = uint(&b) },
                    0xA3 if !tracks.is_empty() => block(f, cbody, clen?, None, time, scale, &mut tracks),
                    0xA0 if !tracks.is_empty() && clen? <= MOST_BLOCK * 2 => group(f, cbody, clen?, time, scale, &mut tracks)?,
                    _ => {}
                }
                c = cend;
            }
            at = end;
            continue;
        }
        let Some(len) = len else { break };
        if id == TRACKS || id == INFO {
            if len > 16 << 20 { return None; }
            let b = f.read_at(body, len as usize)?;
            if id == INFO {
                let mut i = 0;
                while i < b.len() {
                    let Some((k, a)) = ebml_id(&b, i) else { break };
                    let Some((Some(l), vb)) = ebml_size(&b, a) else { break };
                    let ve = vb.saturating_add(l as usize).min(b.len());
                    if k == 0x2A_D7B1 { scale = uint(&b[vb..ve]).max(1); }
                    i = ve;
                }
            } else {
                tracks = text_tracks(&b);
                if tracks.is_empty() { return Some(tracks); }
            }
        }
        at = body.checked_add(len)?;
    }
    for t in &mut tracks {
        t.cues.sort_by_key(|c| c.start_ms);
        if let Enc::Unreadable(why) = &t.enc { t.unread = Some(why.clone()); }
    }
    Some(tracks)
}

/// The same tracks found by the file's own index (its Cues), as mkvmerge and
/// ffmpeg write one for every subtitle: a few small reads, for a film that is
/// not on this device's disk. A track the index does not list is said.
pub fn mkv_text_by_index(f: &dyn At) -> Vec<TextTrack> {
    let mut tracks = Vec::new();
    // what was found stands only when nothing on the way was out of reach
    if by_index(f, &mut tracks).is_none() {
        for t in &mut tracks { t.cues.clear(); t.unread = Some(UNREACHED.into()); }
        return tracks;
    }
    for t in &mut tracks {
        t.cues.sort_by_key(|c| c.start_ms);
        if let Enc::Unreadable(why) = &t.enc { t.unread = Some(why.clone()); }
        else if t.cues.is_empty() { t.unread = Some("not listed in the film's index".into()); }
    }
    tracks
}

// the elements inside `b`: each one's id and body
fn inside(b: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let Some((id, a)) = ebml_id(b, i) else { break };
        let Some((Some(len), s)) = ebml_size(b, a) else { break };
        let e = s.saturating_add(usize::try_from(len).unwrap_or(usize::MAX)).min(b.len());
        out.push((id, &b[s.min(e)..e]));
        i = e;
    }
    out
}

fn by_index(f: &dyn At, tracks: &mut Vec<TextTrack>) -> Option<()> {
    const SEEK_HEAD: u32 = 0x114D_9B74;
    const CUES: u32 = 0x1C53_BB6B;
    let (id, ebml_len, body) = head_at(f, 0)?;
    if id != 0x1A45_DFA3 { return Some(()); }
    let (id, _, seg) = head_at(f, body.checked_add(ebml_len?)?)?;
    if id != SEGMENT { return Some(()); }
    let whole = |at: u64, len: u64| -> Option<Vec<u8>> {
        if len > 16 << 20 { return None; }
        f.read_at(at, len as usize).filter(|b| b.len() as u64 == len)
    };
    let mut scale = 1_000_000u64;
    let mut cues = None;
    let mut at = seg;
    // the film's head: everything before its first pictures
    for _ in 0..64 {
        if at >= f.size() { break; }
        let (id, len, body) = head_at(f, at)?;
        let (true, Some(len)) = (id != CLUSTER, len) else { break };
        match id {
            TRACKS => *tracks = text_tracks(&whole(body, len)?),
            INFO => if let Some(s) = inside(&whole(body, len)?).iter().find(|e| e.0 == 0x2A_D7B1) { scale = uint(s.1).max(1); },
            CUES => cues = Some(at),
            SEEK_HEAD => for (_, one) in inside(&whole(body, len)?).iter().filter(|e| e.0 == 0x4DBB) {
                let one = inside(one);
                let get = |k: u32| one.iter().find(|e| e.0 == k).map(|e| uint(e.1));
                if get(0x53AB) == Some(u64::from(CUES)) { cues = get(0x53AC).and_then(|p| seg.checked_add(p)); }
            },
            _ => {}
        }
        at = body.checked_add(len)?;
    }
    if tracks.is_empty() { return Some(()); }
    // none: each track is said not to be in it
    let Some(cues) = cues else { return Some(()) };
    let (id, len, body) = head_at(f, cues)?;
    if id != CUES { return Some(()); }
    let index = whole(body, len?)?;
    // a cluster's own time, read once for the cues in it
    let mut cluster: Option<(u64, u64, u64)> = None;
    let mut left = MOST_CUES;
    for (_, point) in inside(&index).iter().filter(|e| e.0 == 0xBB) {
        for (_, place) in inside(point).iter().filter(|e| e.0 == 0xB7) {
            let place = inside(place);
            let get = |k: u32| place.iter().find(|e| e.0 == k).map(|e| uint(e.1));
            let (Some(track), Some(from), Some(rel)) = (get(0xF7), get(0xF1), get(0xF0)) else { continue };
            if !tracks.iter().any(|t| t.number == track) { continue; }
            if left == 0 { return Some(()); }
            left -= 1;
            let from = seg.checked_add(from)?;
            if cluster.is_none_or(|c| c.0 != from) {
                let (id, _, body) = head_at(f, from)?;
                if id != CLUSTER { continue; }
                let time = inside(&f.read_at(body, 64)?).iter().find(|e| e.0 == 0xE7).map_or(0, |e| uint(e.1));
                cluster = Some((from, body, time));
            }
            let Some((_, body, time)) = cluster else { continue };
            let (id, len, b) = head_at(f, body.checked_add(rel)?)?;
            let len = len.filter(|l| *l <= MOST_BLOCK * 2)?;
            // read whole here, so a part out of reach is never a line left out
            let words = whole(b, len)?;
            match id {
                0xA3 => block(&words, 0, len, None, time, scale, tracks),
                0xA0 => group(&words, 0, len, time, scale, tracks)?,
                _ => {}
            }
        }
    }
    Some(())
}

// a BlockGroup: its block, and how long it stands
fn group(f: &dyn At, at: u64, len: u64, time: u64, scale: u64, tracks: &mut [TextTrack]) -> Option<()> {
    let g = f.read_at(at, len as usize)?;
    let (mut blk, mut dur) = (None, None);
    let mut i = 0;
    while i < g.len() {
        let Some((gid, a)) = ebml_id(&g, i) else { break };
        let Some((Some(gl), gb)) = ebml_size(&g, a) else { break };
        let ge = gb.saturating_add(gl as usize).min(g.len());
        match gid { 0xA1 => blk = Some((gb, ge)), 0x9B => dur = Some(uint(&g[gb..ge])), _ => {} }
        i = ge;
    }
    if let Some((s, e)) = blk { block(f, at + s as u64, (e - s) as u64, dur, time, scale, tracks); }
    Some(())
}

fn text_tracks(b: &[u8]) -> Vec<TextTrack> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() && out.len() < 64 {
        let Some((k, a)) = ebml_id(b, i) else { break };
        let Some((Some(l), eb)) = ebml_size(b, a) else { break };
        let ee = eb.saturating_add(l as usize).min(b.len());
        if k == 0xAE {
            let e = &b[eb..ee];
            let (mut number, mut codec, mut lang) = (0, String::new(), String::from("eng"));
            let mut j = 0;
            while j < e.len() {
                let Some((tk, ta)) = ebml_id(e, j) else { break };
                let Some((Some(tl), tb)) = ebml_size(e, ta) else { break };
                let te = tb.saturating_add(tl as usize).min(e.len());
                let v = &e[tb..te];
                match tk {
                    0xD7 => number = uint(v),
                    0x86 => codec = String::from_utf8_lossy(v).trim_end_matches('\0').to_string(),
                    0x22_B59C => lang = String::from_utf8_lossy(v).trim_end_matches('\0').to_string(),
                    _ => {}
                }
                j = te;
            }
            if is_text(&codec) && number > 0 {
                let enc = encoding_of(e);
                out.push(TextTrack { number, codec, language: if lang == "und" { String::new() } else { lang }, cues: Vec::new(), enc, unpacked: 0, unread: None });
            }
        }
        i = ee;
    }
    out
}

// one block: its track (a variable-length number), its time against the
// cluster's, flags, then the text (no lacing for text)
fn block(f: &dyn At, at: u64, len: u64, dur: Option<u64>, cluster: u64, scale: u64, tracks: &mut [TextTrack]) {
    let Some(h) = f.read_at(at, 12) else { return };
    let Some((Some(track), a)) = ebml_size(&h, 0) else { return };
    let others: u64 = tracks.iter().map(|t| t.unpacked).sum();
    let Some(t) = tracks.iter_mut().find(|t| t.number == track) else { return };
    let most = MOST_UNPACKED.min((MOST_TEXT + t.unpacked).saturating_sub(others));
    if t.cues.len() >= MOST_CUES || len > MOST_BLOCK || h.len() < a + 3 { return; }
    let rel = i16::from_be_bytes([h[a], h[a + 1]]);
    let flags = h[a + 2];
    if flags & 0x06 != 0 { return; }
    let skip = a as u64 + 3;
    if skip > len { return; }
    let Some(data) = f.read_at(at + skip, (len - skip) as usize) else { return };
    let data = match &t.enc {
        Enc::Plain => data,
        Enc::Zlib => match inflate(&data) {
            Ok(d) => d,
            Err(false) => return,
            Err(true) => { t.too_much(); return; }
        },
        Enc::Strip(head) if t.unpacked + (head.len() + data.len()) as u64 > most => { t.too_much(); return; }
        Enc::Strip(head) => [head.as_slice(), &data].concat(),
        // said by the track (`unread`), never shown as noise
        Enc::Unreadable(_) => return,
    };
    if t.unpacked + data.len() as u64 > most { t.too_much(); return; }
    t.unpacked += data.len() as u64;
    let ms = |ticks: u64| ticks.saturating_mul(scale) / 1_000_000;
    let start = ms(cluster.saturating_add_signed(i64::from(rel)));
    let end = start.saturating_add(dur.map(ms).unwrap_or(4000));
    let text = String::from_utf8_lossy(&data).to_string();
    let text = if t.codec.contains("ASS") || t.codec.contains("SSA") {
        // ReadOrder, Layer, Style, Name, MarginL, MarginR, MarginV, Effect, Text
        text.splitn(9, ',').nth(8).unwrap_or_default().to_string()
    } else {
        text
    };
    t.cues.push(Cue { start_ms: start, end_ms: end, text: strip_tags(&text) });
}

// A sample table's numbers, each `width` bytes, after a full box's head and its count
fn table(b: Option<&[u8]>, skip: usize, width: usize) -> Vec<&[u8]> {
    let Some(b) = b else { return Vec::new() };
    let n = be32(b, skip).unwrap_or(0) as usize;
    b.get(skip + 4..).unwrap_or_default().chunks_exact(width).take(n).collect()
}

/// Every text track of a file, by its container ("mp4", "mkv", …).
pub fn texts(container: &str, f: &dyn At) -> Vec<TextTrack> {
    match container {
        "mkv" | "webm" => mkv_text(f),
        "mp4" | "m4v" | "mov" => mp4_text(f),
        _ => Vec::new(),
    }
}

/// A track whose words could not be fetched whole just now.
pub const UNREACHED: &str = "words that could not be reached";

/// Every timed text track (tx3g) of an MP4, its cues read from its samples.
/// A track of another kind of text is said (`unread`).
pub fn mp4_text(f: &dyn At) -> Vec<TextTrack> {
    let Some(m) = moov(f) else { return Vec::new() };
    let film = child(&m, b"mvhd").and_then(|h| be32(h, if h.first() == Some(&1) { 20 } else { 12 })).unwrap_or(0);
    let mut out = Vec::new();
    let mut left = MOST_TEXT;
    for (number, (_, trak)) in (1u64..).zip(boxes(&m).into_iter().filter(|(k, _)| k == b"trak").take(64)) {
        let Some(mdia) = child(trak, b"mdia") else { continue };
        if !matches!(child(mdia, b"hdlr").and_then(|h| h.get(8..12)), Some(b"text" | b"sbtl" | b"subt")) { continue; }
        let Some(stbl) = path(mdia, &[b"minf", b"stbl"]) else { continue };
        let Some((kind, _)) = child(stbl, b"stsd").and_then(|s| s.get(8..)).and_then(|s| boxes(s).into_iter().next()) else { continue };
        // QuickTime's "text" is a film's chapter names, no words of it
        if &kind == b"text" { continue; }
        let codec = String::from_utf8_lossy(&kind).trim().to_string();
        let head = child(mdia, b"mdhd").unwrap_or_default();
        let long = head.first() == Some(&1);
        let lang = head.get(if long { 32..34 } else { 20..22 }).map(|l| language(u16::from_be_bytes([l[0], l[1]]))).unwrap_or_default();
        let mut t = TextTrack { number, codec, language: lang, cues: Vec::new(), enc: Enc::Plain, unpacked: 0, unread: None };
        if &kind == b"tx3g" {
            let ticks = be32(head, if long { 20 } else { 12 }).unwrap_or(0);
            if ticks > 0 {
                match mp4_cues(f, stbl, ticks, starts(trak, ticks, film), &mut left) {
                    Ok(c) => t.cues = c,
                    Err(why) => t.unread = Some(why.into()),
                }
            }
            // a film written in pieces keeps its samples' places with each piece
            if t.cues.is_empty() && t.unread.is_none() && child(&m, b"mvex").is_some() { t.unread = Some("subtitles of a film stored in pieces".into()); }
        } else {
            t.unread = Some(format!("{} subtitles", t.codec));
        }
        out.push(t);
    }
    out
}

// when a track's time 0 is in the film, ms: its edit list may begin with
// nothing for a while, then from a place of its own
fn starts(trak: &[u8], ticks: u32, film: u32) -> i64 {
    let Some(e) = path(trak, &[b"edts", b"elst"]) else { return 0 };
    let long = e.first() == Some(&1);
    let mut wait = 0i64;
    for one in table(Some(e), 4, if long { 20 } else { 12 }) {
        let (len, from) = if long { (be64(one, 0), be64(one, 8).map(|v| v as i64)) } else { (be32(one, 0).map(u64::from), be32(one, 4).map(|v| i64::from(v as i32))) };
        let (Some(len), Some(from)) = (len, from) else { return 0 };
        if from >= 0 { return wait.saturating_sub(from.saturating_mul(1000) / i64::from(ticks)); }
        if film > 0 { wait = wait.saturating_add(i64::try_from(len.saturating_mul(1000) / u64::from(film)).unwrap_or(0)); }
    }
    0
}

// Why not, when a sample cannot be read (half a film's words are not passed off
// as all) or they come to more than a film's. `left`: what all tracks may yet take
fn mp4_cues(f: &dyn At, stbl: &[u8], ticks: u32, start: i64, left: &mut u64) -> Result<Vec<Cue>, &'static str> {
    let mut mine = MOST_UNPACKED.min(*left);
    let n32 = |b: &[u8], at: usize| be32(b, at).unwrap_or(0);
    let stsz = child(stbl, b"stsz");
    // one size for all, or each its own
    let same = stsz.and_then(|b| be32(b, 4)).unwrap_or(0);
    let count = (stsz.and_then(|b| be32(b, 8)).unwrap_or(0) as usize).min(MOST_CUES * 2);
    let sizes = table(stsz, 8, 4);
    let chunks: Vec<u64> = match child(stbl, b"co64") {
        Some(b) => table(Some(b), 4, 8).iter().map(|c| be64(c, 0).unwrap_or(0)).collect(),
        None => table(child(stbl, b"stco"), 4, 4).iter().map(|c| u64::from(n32(c, 0))).collect(),
    };
    let per = table(child(stbl, b"stsc"), 4, 12);
    let mut lasts = table(child(stbl, b"stts"), 4, 8).into_iter().flat_map(|e| std::iter::repeat_n(n32(e, 4), (n32(e, 0) as usize).min(count)));
    let ms = |t: u64| start.saturating_add(i64::try_from(t.saturating_mul(1000) / u64::from(ticks)).unwrap_or(i64::MAX)).max(0) as u64;
    let mut cues = Vec::new();
    let (mut i, mut time, mut run) = (0usize, 0u64, 0usize);
    for (c, at) in chunks.iter().enumerate() {
        // which run of chunks this one is in, and so how many samples it holds
        while per.get(run + 1).is_some_and(|r| n32(r, 0) as usize <= c + 1) { run += 1; }
        let mut at = *at;
        for _ in 0..per.get(run).map_or(0, |r| n32(r, 4)) {
            if i >= count || cues.len() >= MOST_CUES { return Ok(cues); }
            let size = if same > 0 { u64::from(same) } else { sizes.get(i).map_or(0, |s| u64::from(n32(s, 0))) };
            let end = time.saturating_add(u64::from(lasts.next().unwrap_or(0)));
            // a sample with no words is the pause between two
            if size > 2 && size <= MOST_BLOCK {
                mine = mine.checked_sub(size).ok_or(TOO_MUCH)?;
                *left = left.saturating_sub(size);
                let sample = f.read_at(at, size as usize).filter(|b| b.len() as u64 == size).ok_or(UNREACHED)?;
                if let Some(text) = Some(sample.as_slice()).and_then(|b| b.get(2..2 + usize::from(u16::from_be_bytes([b[0], b[1]])))).map(decode_text) {
                    if !text.trim().is_empty() { cues.push(Cue { start_ms: ms(time), end_ms: ms(end), text }); }
                }
            }
            time = end;
            at = at.saturating_add(size);
            i += 1;
        }
    }
    Ok(cues)
}
