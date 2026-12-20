//! ID3v2.2, 2.3 and 2.4 (frames, unsynchronisation, the text encodings,
//! APIC, USLT, SYLT, TXXX and UFID), and ID3v1 at the end of a file.
use super::{be32, field, gain, isrc, mbid, number_pair, peak, picture_kind, push, set, year, Budget, Found, Picture, MAX_BLOCK, MAX_FIELDS, MAX_LYRICS};
use crate::text;

/// The tag at `at` and where what follows it starts. A broken header gives
/// no tag and leaves the start where it was.
pub(crate) fn read_v2_at(b: &Budget, at: u64) -> (Option<Found>, u64) {
    let Some(h) = b.exact(at, 10) else { return (None, at) };
    if &h[0..3] != b"ID3" || h[3] < 2 || h[3] > 4 || h[6..10].iter().any(|&c| c & 0x80 != 0) {
        return (None, at);
    }
    let size = syncsafe(&h[6..10]) as usize;
    let footer = if h[3] == 4 && h[5] & 0x10 != 0 { 10 } else { 0 };
    let end = at + 10 + size as u64 + footer;
    if size > MAX_BLOCK {
        return (None, end);
    }
    let Some(body) = b.exact(at + 10, size) else { return (None, end) };
    (Some(parse_v2(h[3], h[5], &body)), end)
}

fn syncsafe(b: &[u8]) -> u32 {
    b.iter().fold(0u32, |acc, &c| (acc << 7) | u32::from(c & 0x7f))
}

/// Unsynchronisation undone: every 0xFF 0x00 becomes 0xFF.
fn resync(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        out.push(b[i]);
        if b[i] == 0xff && b.get(i + 1) == Some(&0) {
            i += 1;
        }
        i += 1;
    }
    out
}

fn parse_v2(version: u8, flags: u8, body: &[u8]) -> Found {
    let mut f = Found::default();
    let owned;
    let mut body = body;
    if version < 4 && flags & 0x80 != 0 {
        owned = resync(body);
        body = &owned;
    }
    let mut at = 0usize;
    // the extended header, skipped
    if version >= 3 && flags & 0x40 != 0 {
        let n = match version {
            3 => be32(body, 0).map(|n| n as usize + 4),
            _ => body.get(0..4).map(|s| syncsafe(s) as usize),
        };
        match n {
            Some(n) if n <= body.len() => at = n,
            _ => return f,
        }
    }
    let (id_len, head_len) = if version == 2 { (3, 6) } else { (4, 10) };
    let mut count = 0;
    while at + head_len <= body.len() && count < MAX_FIELDS {
        count += 1;
        let id = &body[at..at + id_len];
        if id[0] == 0 {
            break; // padding
        }
        let size = match version {
            2 => (usize::from(body[at + 3]) << 16) | (usize::from(body[at + 4]) << 8) | usize::from(body[at + 5]),
            3 => be32(body, at + 4).unwrap_or(0) as usize,
            _ => syncsafe(&body[at + 4..at + 8]) as usize,
        };
        let fflags = if version >= 3 { u16::from_be_bytes([body[at + 8], body[at + 9]]) } else { 0 };
        at += head_len;
        let Some(end) = at.checked_add(size).filter(|&e| e <= body.len()) else { break };
        let mut data: std::borrow::Cow<[u8]> = std::borrow::Cow::Borrowed(&body[at..end]);
        at = end;
        // compressed or encrypted frames are skipped; grouping and the data
        // length indicator are taken off; frame unsynchronisation undone
        let (compressed, encrypted, grouped, unsync, data_len) = match version {
            3 => (fflags & 0x0080 != 0, fflags & 0x0040 != 0, fflags & 0x0020 != 0, false, false),
            4 => (fflags & 0x0008 != 0, fflags & 0x0004 != 0, fflags & 0x0040 != 0, fflags & 0x0002 != 0, fflags & 0x0001 != 0),
            _ => (false, false, false, false, false),
        };
        if compressed || encrypted {
            continue;
        }
        let mut skip = 0;
        if grouped {
            skip += 1;
        }
        if data_len {
            skip += 4;
        }
        if skip > data.len() {
            continue;
        }
        if skip > 0 {
            data = std::borrow::Cow::Owned(data[skip..].to_vec());
        }
        if unsync {
            data = std::borrow::Cow::Owned(resync(&data));
        }
        let id = normal_id(id);
        frame(&mut f, &id, &data, version);
    }
    f
}

/// ID3v2.2's three-letter ids as their 2.3 names.
fn normal_id(id: &[u8]) -> String {
    let s = String::from_utf8_lossy(id).into_owned();
    match s.as_str() {
        "TT2" => "TIT2",
        "TP1" => "TPE1",
        "TP2" => "TPE2",
        "TAL" => "TALB",
        "TRK" => "TRCK",
        "TPA" => "TPOS",
        "TYE" => "TYER",
        "TCO" => "TCON",
        "TRC" => "TSRC",
        "TCP" => "TCMP",
        "TXX" => "TXXX",
        "UFI" => "UFID",
        "PIC" => "APIC2",
        "ULT" => "USLT",
        "SLT" => "SYLT",
        other => return other.to_string(),
    }
    .to_string()
}

/// Text in one of ID3's four encodings.
fn decode(enc: u8, b: &[u8]) -> String {
    match enc {
        1 => text::utf16_bom(b),
        2 => text::utf16(b, true),
        3 => text::utf8(b),
        _ => text::latin1(b),
    }
}

/// The string up to its terminator in `enc`, and the rest after it.
fn split_term(enc: u8, b: &[u8]) -> (&[u8], &[u8]) {
    if matches!(enc, 1 | 2) {
        let mut i = 0;
        while i + 1 < b.len() {
            if b[i] == 0 && b[i + 1] == 0 {
                return (&b[..i], &b[i + 2..]);
            }
            i += 2;
        }
        (b, &[])
    } else {
        match b.iter().position(|&c| c == 0) {
            Some(i) => (&b[..i], &b[i + 1..]),
            None => (b, &[]),
        }
    }
}

/// A text frame's values (2.4 separates several with NULs).
fn texts(data: &[u8]) -> Vec<String> {
    let Some((&enc, rest)) = data.split_first() else { return Vec::new() };
    let s = decode(enc, rest);
    s.split('\0').filter_map(text::clean).take(16).collect()
}

fn frame(f: &mut Found, id: &str, data: &[u8], version: u8) {
    let first = || texts(data).into_iter().next();
    let t = &mut f.tags;
    match id {
        "TIT2" => {
            if let Some(v) = first() {
                set(&mut t.title, v)
            }
        }
        "TPE1" => texts(data).into_iter().for_each(|v| push(&mut t.artists, v)),
        "TPE2" => texts(data).into_iter().for_each(|v| push(&mut t.album_artists, v)),
        "TALB" => {
            if let Some(v) = first() {
                set(&mut t.album, v)
            }
        }
        "TRCK" => {
            if let Some(v) = first() {
                let (n, total) = number_pair(&v);
                t.track = t.track.or(n);
                t.tracks = t.tracks.or(total);
            }
        }
        "TPOS" => {
            if let Some(v) = first() {
                let (n, total) = number_pair(&v);
                t.disc = t.disc.or(n);
                t.discs = t.discs.or(total);
            }
        }
        "TDRC" | "TYER" | "TDOR" | "TORY" => t.year = t.year.or_else(|| first().as_deref().and_then(year)),
        "TCON" => texts(data).into_iter().for_each(|v| {
            if let Some(g) = genre(&v) {
                push(&mut t.genres, g)
            }
        }),
        "TSRC" => t.isrc = t.isrc.take().or_else(|| first().as_deref().and_then(isrc)),
        "TCMP" => t.compilation |= first().as_deref() == Some("1"),
        "TXXX" => {
            let Some((&enc, rest)) = data.split_first() else { return };
            let (desc, value) = split_term(enc, rest);
            let desc = decode(enc, desc);
            let value = decode(enc, value);
            txxx(f, &desc, &value);
        }
        "UFID" => {
            let (owner, id) = split_term(0, data);
            if owner == b"http://musicbrainz.org" {
                t.mb_recording = t.mb_recording.take().or_else(|| mbid(&text::latin1(id)));
            }
        }
        "APIC" | "APIC2" => {
            if let Some(p) = apic(data, id == "APIC2") {
                f.picture(p);
            }
        }
        "USLT" => {
            let Some((&enc, rest)) = data.split_first() else { return };
            if rest.len() < 3 {
                return;
            }
            let (_desc, body) = split_term(enc, &rest[3..]);
            if f.lyrics.plain.is_none() {
                f.lyrics.plain = text::clean_to(&decode(enc, body), MAX_LYRICS);
            }
        }
        "SYLT" if f.lyrics.synced.is_empty() => f.lyrics.synced = sylt(data),
        _ => {}
    }
    let _ = version;
}

fn txxx(f: &mut Found, desc: &str, value: &str) {
    let t = &mut f.tags;
    match desc.to_ascii_uppercase().as_str() {
        "MUSICBRAINZ ALBUM ID" => t.mb_release = t.mb_release.take().or_else(|| mbid(value)),
        "MUSICBRAINZ RELEASE GROUP ID" => t.mb_release_group = t.mb_release_group.take().or_else(|| mbid(value)),
        "MUSICBRAINZ ALBUM ARTIST ID" => t.mb_album_artist = t.mb_album_artist.take().or_else(|| value.split(['\0', '/', ';']).find_map(mbid)),
        "MUSICBRAINZ ARTIST ID" => {
            for id in value.split(['\0', '/', ';']).filter_map(mbid) {
                if t.mb_artists.len() < 16 && !t.mb_artists.contains(&id) {
                    t.mb_artists.push(id);
                }
            }
        }
        "REPLAYGAIN_TRACK_GAIN" => t.rg_track_gain = t.rg_track_gain.or_else(|| gain(value)),
        "REPLAYGAIN_TRACK_PEAK" => t.rg_track_peak = t.rg_track_peak.or_else(|| peak(value)),
        "REPLAYGAIN_ALBUM_GAIN" => t.rg_album_gain = t.rg_album_gain.or_else(|| gain(value)),
        "REPLAYGAIN_ALBUM_PEAK" => t.rg_album_peak = t.rg_album_peak.or_else(|| peak(value)),
        "ARTISTS" => push(&mut t.artists, value.to_string()),
        _ => field(f, desc, value),
    }
}

fn apic(data: &[u8], v22: bool) -> Option<Picture> {
    let (&enc, rest) = data.split_first()?;
    let (mime, rest) = if v22 {
        let fmt = rest.get(0..3)?;
        let m = match fmt {
            b"PNG" | b"png" => "image/png",
            _ => "image/jpeg",
        };
        (m.to_string(), &rest[3..])
    } else {
        let (m, r) = split_term(0, rest);
        (text::latin1(m), r)
    };
    let (&kind, rest) = rest.split_first()?;
    let (_desc, data) = split_term(enc, rest);
    Some(Picture { kind: picture_kind(u32::from(kind)), mime: if mime.is_empty() { "image/jpeg".into() } else { mime }, data: data.to_vec() })
}

/// SYLT with millisecond stamps: (ms, line) pairs.
fn sylt(data: &[u8]) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    if data.len() < 6 || data[4] != 2 {
        return out;
    }
    let enc = data[0];
    let (_desc, mut rest) = split_term(enc, &data[6..]);
    let mut used = 0usize;
    while !rest.is_empty() && out.len() < MAX_FIELDS {
        let (line, after) = split_term(enc, rest);
        let Some(ms) = be32(after, 0) else { break };
        let line = decode(enc, line);
        used += line.len();
        if used > MAX_LYRICS {
            break;
        }
        out.push((ms, line.trim_start_matches('\n').to_string()));
        rest = &after[4..];
    }
    out.sort_by_key(|l| l.0);
    out
}

/// A genre as ID3 writes it: a name, "(17)", "(17)Rock" or "17".
fn genre(s: &str) -> Option<String> {
    let s = s.trim();
    let num = |n: &str| n.parse::<usize>().ok().and_then(|i| GENRES.get(i)).map(|g| g.to_string());
    if let Some(rest) = s.strip_prefix('(') {
        if let Some((n, after)) = rest.split_once(')') {
            return text::clean(after).or_else(|| num(n));
        }
    }
    if s.chars().all(|c| c.is_ascii_digit()) {
        return num(s);
    }
    text::clean(s)
}

/// ID3v1's 128 bytes at the end: title, artist, album, year, track, genre.
pub(crate) fn read_v1(b: &Budget) -> Option<super::Tags> {
    let size = b.size();
    if size < 128 {
        return None;
    }
    let t = b.exact(size - 128, 128)?;
    if &t[0..3] != b"TAG" {
        return None;
    }
    let s = |r: std::ops::Range<usize>| text::clean(&text::latin1(t[r].split(|&c| c == 0).next().unwrap_or(&[])));
    let mut tags = super::Tags { title: s(3..33), album: s(63..93), ..Default::default() };
    if let Some(a) = s(33..63) {
        tags.artists.push(a);
    }
    tags.year = s(93..97).as_deref().and_then(year);
    if t[125] == 0 && t[126] != 0 {
        tags.track = Some(u16::from(t[126]));
    }
    if let Some(g) = GENRES.get(usize::from(t[127])) {
        tags.genres.push(g.to_string());
    }
    Some(tags)
}

/// ID3v1's genre list (the 80 of the standard and Winamp's to 147).
const GENRES: [&str; 148] = [
    "Blues", "Classic Rock", "Country", "Dance", "Disco", "Funk", "Grunge", "Hip-Hop", "Jazz", "Metal", "New Age", "Oldies",
    "Other", "Pop", "R&B", "Rap", "Reggae", "Rock", "Techno", "Industrial", "Alternative", "Ska", "Death Metal", "Pranks",
    "Soundtrack", "Euro-Techno", "Ambient", "Trip-Hop", "Vocal", "Jazz+Funk", "Fusion", "Trance", "Classical", "Instrumental",
    "Acid", "House", "Game", "Sound Clip", "Gospel", "Noise", "Alternative Rock", "Bass", "Soul", "Punk", "Space",
    "Meditative", "Instrumental Pop", "Instrumental Rock", "Ethnic", "Gothic", "Darkwave", "Techno-Industrial", "Electronic",
    "Pop-Folk", "Eurodance", "Dream", "Southern Rock", "Comedy", "Cult", "Gangsta", "Top 40", "Christian Rap", "Pop/Funk",
    "Jungle", "Native American", "Cabaret", "New Wave", "Psychedelic", "Rave", "Showtunes", "Trailer", "Lo-Fi", "Tribal",
    "Acid Punk", "Acid Jazz", "Polka", "Retro", "Musical", "Rock & Roll", "Hard Rock", "Folk", "Folk-Rock", "National Folk",
    "Swing", "Fast Fusion", "Bebop", "Latin", "Revival", "Celtic", "Bluegrass", "Avantgarde", "Gothic Rock",
    "Progressive Rock", "Psychedelic Rock", "Symphonic Rock", "Slow Rock", "Big Band", "Chorus", "Easy Listening", "Acoustic",
    "Humour", "Speech", "Chanson", "Opera", "Chamber Music", "Sonata", "Symphony", "Booty Bass", "Primus", "Porn Groove",
    "Satire", "Slow Jam", "Club", "Tango", "Samba", "Folklore", "Ballad", "Power Ballad", "Rhythmic Soul", "Freestyle", "Duet",
    "Punk Rock", "Drum Solo", "A Cappella", "Euro-House", "Dance Hall", "Goa", "Drum & Bass", "Club-House", "Hardcore Techno",
    "Terror", "Indie", "BritPop", "Negerpunk", "Polsk Punk", "Beat", "Christian Gangsta Rap", "Heavy Metal", "Black Metal",
    "Crossover", "Contemporary Christian", "Christian Rock", "Merengue", "Salsa", "Thrash Metal", "Anime", "J-Pop", "Synthpop",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::PictureKind;

    #[test]
    fn genres() {
        assert_eq!(genre("(17)").as_deref(), Some("Rock"));
        assert_eq!(genre("(17)Rock & Roll").as_deref(), Some("Rock & Roll"));
        assert_eq!(genre("13").as_deref(), Some("Pop"));
        assert_eq!(genre("Shoegaze").as_deref(), Some("Shoegaze"));
        assert_eq!(genre("(999)"), None);
    }

    #[test]
    fn resync_undoes() {
        assert_eq!(resync(&[0xff, 0x00, 0xe0, 0xff, 0x00]), vec![0xff, 0xe0, 0xff]);
    }

    #[test]
    fn front_kind() {
        assert_eq!(picture_kind(3), PictureKind::Front);
    }
}
