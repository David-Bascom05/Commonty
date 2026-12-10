//! Subtitles (movies.md, Subtitles): sidecar SRT and WebVTT files, and the
//! text tracks inside a Matroska file (SRT, ASS/SSA, WebVTT), made into
//! WebVTT for the player; ASS's styling dropped, its text kept. Image
//! tracks (PGS, VobSub) are not text: they are burned in by a converter.
//! Every input is untrusted: sizes are bounded and nothing here panics.
use crate::probe::At;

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

/// SRT or WebVTT text (a sidecar file) as cues.
pub fn parse_text(bytes: &[u8]) -> Vec<Cue> {
    let bytes = &bytes[..bytes.len().min(MOST_FILE)];
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim_start_matches('\u{feff}');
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
                    0xA0 if !tracks.is_empty() && clen? <= MOST_BLOCK * 2 => {
                        let g = f.read_at(cbody, clen? as usize)?;
                        let (mut blk, mut dur) = (None, None);
                        let mut i = 0;
                        while i < g.len() {
                            let Some((gid, a)) = ebml_id(&g, i) else { break };
                            let Some((Some(gl), gb)) = ebml_size(&g, a) else { break };
                            let ge = gb.saturating_add(gl as usize).min(g.len());
                            match gid { 0xA1 => blk = Some((gb, ge)), 0x9B => dur = Some(uint(&g[gb..ge])), _ => {} }
                            i = ge;
                        }
                        if let Some((s, e)) = blk { block(f, cbody + s as u64, (e - s) as u64, dur, time, scale, &mut tracks); }
                    }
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
    for t in &mut tracks { t.cues.sort_by_key(|c| c.start_ms); }
    Some(tracks)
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
                out.push(TextTrack { number, codec, language: if lang == "und" { String::new() } else { lang }, cues: Vec::new() });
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
    let Some(t) = tracks.iter_mut().find(|t| t.number == track) else { return };
    if t.cues.len() >= MOST_CUES || len > MOST_BLOCK || h.len() < a + 3 { return; }
    let rel = i16::from_be_bytes([h[a], h[a + 1]]);
    let flags = h[a + 2];
    if flags & 0x06 != 0 { return; }
    let skip = a as u64 + 3;
    if skip > len { return; }
    let Some(data) = f.read_at(at + skip, (len - skip) as usize) else { return };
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
