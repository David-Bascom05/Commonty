//! MP4 (M4A): the sound track's codec, rate, channels and length from
//! `moov`, wherever it sits, the `ilst` tags, and the encoder delay from
//! `iTunSMPB`.
use super::{be16, be32, be64, field, isrc, mbid, push, set, year, Budget, Codec, Container, Error, Found, Picture, PictureKind, Read, MAX_BLOCK, MAX_FIELDS};
use crate::text;

/// The boxes in `b`: (kind, body).
fn boxes(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 8 <= b.len() && out.len() < MAX_FIELDS {
        let Some(size) = be32(b, at) else { break };
        let kind: [u8; 4] = b[at + 4..at + 8].try_into().unwrap_or([0; 4]);
        let (head, size) = match size {
            0 => (8, b.len() - at),
            1 => match be64(b, at + 8).and_then(|s| usize::try_from(s).ok()) {
                Some(s) => (16, s),
                None => break,
            },
            s => (8, s as usize),
        };
        let Some(end) = at.checked_add(size).filter(|&e| size >= head && e <= b.len()) else { break };
        out.push((kind, &b[at + head..end]));
        at = end;
    }
    out
}

fn child<'a>(b: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(b).into_iter().find(|(k, _)| k == kind).map(|(_, v)| v)
}

/// `moov` from the top level, read alone (the file's media data is never
/// read).
fn moov(b: &Budget) -> Option<Vec<u8>> {
    let size = b.size();
    let mut at = 0u64;
    for _ in 0..MAX_FIELDS {
        let h = b.exact(at, 16).or_else(|| b.exact(at, 8))?;
        let s = u64::from(be32(&h, 0)?);
        let kind = &h[4..8];
        let (head, len) = match s {
            0 => (8, size - at),
            1 => (16, be64(&h, 8)?),
            s => (8, s),
        };
        if len < head {
            return None;
        }
        if kind == b"moov" {
            let body = usize::try_from(len - head).ok().filter(|&n| n <= MAX_BLOCK)?;
            return b.exact(at + head, body);
        }
        at = at.checked_add(len)?;
        if at >= size {
            return None;
        }
    }
    None
}

pub(crate) fn read(b: &Budget) -> Result<Read, Error> {
    let moov = moov(b).ok_or(Error::Broken)?;
    let mut r = Read::new(Container::Mp4, Codec::Unknown);
    let mut found_sound = false;
    for (k, trak) in boxes(&moov) {
        if &k != b"trak" {
            continue;
        }
        let Some(mdia) = child(trak, b"mdia") else { continue };
        let hdlr = child(mdia, b"hdlr");
        if hdlr.and_then(|h| h.get(8..12)) != Some(b"soun") {
            continue;
        }
        if let Some(mdhd) = child(mdia, b"mdhd") {
            let (scale, dur) = if mdhd.first() == Some(&1) {
                (be32(mdhd, 20), be64(mdhd, 24))
            } else {
                (be32(mdhd, 12), be32(mdhd, 16).map(u64::from))
            };
            if let (Some(scale), Some(dur)) = (scale, dur) {
                if scale > 0 && dur != u64::MAX && dur != u64::from(u32::MAX) {
                    r.length_ms = Some(dur.saturating_mul(1000) / u64::from(scale));
                }
            }
        }
        let stsd = child(mdia, b"minf").and_then(|m| child(m, b"stbl")).and_then(|s| child(s, b"stsd"));
        if let Some(entry) = stsd.and_then(|s| s.get(8..)).and_then(|e| boxes(e).into_iter().next()) {
            let (kind, body) = entry;
            r.codec = match &kind {
                b"mp4a" => Codec::Aac,
                b"alac" => Codec::Alac,
                b"fLaC" => Codec::Flac,
                b"Opus" => Codec::Opus,
                b".mp3" => Codec::Mp3,
                _ => Codec::Unknown,
            };
            // the audio sample entry: channels at 16, sample size at 18, rate (16.16) at 24
            r.channels = be16(body, 16).unwrap_or(0).min(255) as u8;
            let depth = be16(body, 18).unwrap_or(0);
            r.rate = be32(body, 24).map(|v| v >> 16).unwrap_or(0);
            if r.codec == Codec::Alac {
                // the alac box inside carries the true depth and rate
                if let Some(a) = body.get(28..).and_then(|x| child(x, b"alac")) {
                    r.depth = a.get(9).copied();
                    r.rate = be32(a, 24).unwrap_or(r.rate);
                }
                r.depth = r.depth.or(u8::try_from(depth).ok());
            }
            found_sound = true;
        }
        break;
    }
    if !found_sound {
        return Err(Error::Broken);
    }
    r.rate_from(b.size());
    let mut f = Found::default();
    let meta = child(&moov, b"udta").and_then(|u| child(u, b"meta"));
    // `meta` is a full box: four bytes of version and flags first
    if let Some(ilst) = meta.and_then(|m| m.get(4..)).and_then(|m| child(m, b"ilst")) {
        ilst_items(ilst, &mut f, &mut r);
    }
    r.tags = f.tags;
    for p in f.pictures {
        r.picture(p);
    }
    if r.lyrics.plain.is_none() {
        r.lyrics = f.lyrics;
    }
    Ok(r)
}

/// The `data` boxes of an item: (type, value).
fn datas(item: &[u8]) -> Vec<(u32, &[u8])> {
    boxes(item).into_iter().filter(|(k, _)| k == b"data").filter_map(|(_, d)| Some((be32(d, 0)? & 0x00ff_ffff, d.get(8..)?))).collect()
}

fn ilst_items(ilst: &[u8], f: &mut Found, r: &mut Read) {
    for (key, item) in boxes(ilst) {
        if &key == b"----" {
            let name = child(item, b"name").and_then(|n| n.get(4..)).map(text::utf8).unwrap_or_default();
            let mean = child(item, b"mean").and_then(|n| n.get(4..)).map(text::utf8).unwrap_or_default();
            let Some((_, v)) = datas(item).into_iter().next() else { continue };
            let v = text::utf8(v);
            if mean == "com.apple.iTunes" && name == "iTunSMPB" {
                smpb(&v, r);
            } else if mean == "com.apple.iTunes" {
                freeform(f, &name, &v);
            }
            continue;
        }
        for (kind, v) in datas(item) {
            let s = || text::clean(&text::utf8(v));
            let t = &mut f.tags;
            match &key {
                b"\xa9nam" => {
                    if let Some(s) = s() {
                        set(&mut t.title, s)
                    }
                }
                b"\xa9ART" => {
                    if let Some(s) = s() {
                        push(&mut t.artists, s)
                    }
                }
                b"aART" => {
                    if let Some(s) = s() {
                        push(&mut t.album_artists, s)
                    }
                }
                b"\xa9alb" => {
                    if let Some(s) = s() {
                        set(&mut t.album, s)
                    }
                }
                b"\xa9day" => t.year = t.year.or_else(|| s().as_deref().and_then(year)),
                b"\xa9gen" => {
                    if let Some(s) = s() {
                        push(&mut t.genres, s)
                    }
                }
                b"trkn" | b"disk" => {
                    let n = be16(v, 2).filter(|&n| n > 0);
                    let total = be16(v, 4).filter(|&n| n > 0);
                    if &key == b"trkn" {
                        t.track = t.track.or(n);
                        t.tracks = t.tracks.or(total);
                    } else {
                        t.disc = t.disc.or(n);
                        t.discs = t.discs.or(total);
                    }
                }
                b"cpil" => t.compilation |= v.first() == Some(&1),
                b"\xa9lyr" => {
                    if f.lyrics.plain.is_none() {
                        r.lyric_text(&text::utf8(v));
                    }
                }
                b"covr" => {
                    let mime = match kind {
                        14 => "image/png",
                        27 => "image/bmp",
                        _ => "image/jpeg",
                    };
                    f.picture(Picture { kind: PictureKind::Front, mime: mime.into(), data: v.to_vec() });
                }
                _ => {}
            }
        }
    }
}

fn freeform(f: &mut Found, name: &str, v: &str) {
    match name {
        "ISRC" => f.tags.isrc = f.tags.isrc.take().or_else(|| isrc(v)),
        "MusicBrainz Track Id" => f.tags.mb_recording = f.tags.mb_recording.take().or_else(|| mbid(v)),
        "MusicBrainz Album Id" => f.tags.mb_release = f.tags.mb_release.take().or_else(|| mbid(v)),
        "MusicBrainz Release Group Id" => f.tags.mb_release_group = f.tags.mb_release_group.take().or_else(|| mbid(v)),
        "MusicBrainz Album Artist Id" => f.tags.mb_album_artist = f.tags.mb_album_artist.take().or_else(|| mbid(v)),
        "MusicBrainz Artist Id" => field(f, "MUSICBRAINZ_ARTISTID", v),
        other => field(f, other, v),
    }
}

/// iTunSMPB: " 00000000 00000840 000001CA 00000000000F6C76 ...": the delay,
/// the padding and the samples, in hex.
fn smpb(v: &str, r: &mut Read) {
    let w: Vec<&str> = v.split_whitespace().collect();
    let hex = |i: usize| w.get(i).and_then(|s| u64::from_str_radix(s, 16).ok());
    if let (Some(d), Some(p)) = (hex(1), hex(2)) {
        r.delay = u32::try_from(d).unwrap_or(0).min(1 << 20);
        r.padding = u32::try_from(p).unwrap_or(0).min(1 << 20);
    }
    if let Some(n) = hex(3).filter(|&n| n > 0) {
        r.samples(n);
    }
}
