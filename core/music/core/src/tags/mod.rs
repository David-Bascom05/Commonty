//! Our own tag reader (music.md, Import): ID3v1, ID3v2.2 to 2.4, FLAC and
//! Ogg Vorbis comments, Opus tags, MP4 `ilst` and APEv2, with each format's
//! stream details (codec, rate, depth, channels, length, encoder delay).
//!
//! Every file is untrusted: each length is checked against what is there
//! before it is used, nothing allocates more than the caps below, the whole
//! read touches at most `MAX_READ` bytes of the file, and no input panics
//! (property tests in tests/tags.rs).
use serde::{Deserialize, Serialize};

mod adts;
mod ape;
mod filename;
mod flac;
mod id3;
mod mp4;
mod mpeg;
mod ogg;
mod riff;
mod vorbis;

/// The most of a file the reader looks at, in bytes.
pub const MAX_READ: u64 = 32 << 20;
/// The largest picture kept from a tag.
pub const MAX_PICTURE: usize = 8 << 20;
/// Pictures kept from one file.
pub const MAX_PICTURES: usize = 4;
/// The largest tag block (ID3v2, a FLAC block, an MP4 box) read whole.
pub const MAX_BLOCK: usize = 16 << 20;
/// Frames, comments or items read from one tag.
pub const MAX_FIELDS: usize = 4096;
/// The longest lyrics kept, in bytes.
pub const MAX_LYRICS: usize = 256 << 10;

/// What the device reads a file from: its bytes by range. Reading the whole
/// file is never needed.
pub trait Source {
    fn size(&self) -> u64;
    /// Up to `len` bytes from `at`; fewer at the end; none on an error.
    fn read(&self, at: u64, len: usize) -> Option<Vec<u8>>;
}

impl Source for [u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }
    fn read(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        let at = usize::try_from(at).ok()?;
        let end = at.checked_add(len)?.min(self.len());
        (at <= self.len()).then(|| self[at..end].to_vec())
    }
}

/// A source that counts what it hands out, and stops at `MAX_READ`.
pub(crate) struct Budget<'a> {
    src: &'a dyn Source,
    left: std::cell::Cell<u64>,
}

impl<'a> Budget<'a> {
    pub(crate) fn new(src: &'a dyn Source) -> Self {
        Budget { src, left: std::cell::Cell::new(MAX_READ) }
    }
    pub(crate) fn size(&self) -> u64 {
        self.src.size()
    }
    pub(crate) fn read(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        let left = self.left.get();
        let len = len.min(usize::try_from(left).unwrap_or(usize::MAX));
        if len == 0 || at >= self.size() {
            return None;
        }
        let got = self.src.read(at, len)?;
        let got = if got.len() > len { got[..len].to_vec() } else { got };
        self.left.set(left - got.len() as u64);
        Some(got)
    }
    pub(crate) fn exact(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        self.read(at, len).filter(|b| b.len() == len)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    Mp3,
    Aac,
    Alac,
    Flac,
    Vorbis,
    Opus,
    Pcm,
    Unknown,
}

impl Codec {
    /// Lossless: the small copy is made for these and for lossy files over
    /// `quality::SMALL_ENOUGH` (music.md, Quality).
    pub fn lossless(self) -> bool {
        matches!(self, Codec::Alac | Codec::Flac | Codec::Pcm)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Container {
    Mp3,
    Mp4,
    Flac,
    Ogg,
    Wav,
    Aiff,
    Unknown,
}

/// The tags as the file has them. Empty fields are absent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tags {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub album_artists: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracks: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discs: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isrc: Option<String>,
    /// MusicBrainz recording, release, release group, artist and album
    /// artist ids, as tagged by Picard or beets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mb_recording: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mb_release: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mb_release_group: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mb_artists: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mb_album_artist: Option<String>,
    /// ReplayGain in hundredths of a dB, peaks in millionths of full scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rg_track_gain: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rg_track_peak: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rg_album_gain: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rg_album_peak: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compilation: bool,
}

impl Tags {
    /// Fill what is missing here from `other` (a tag lower in precedence).
    pub fn fill(&mut self, other: &Tags) {
        macro_rules! opt { ($($f:ident),*) => { $( if self.$f.is_none() { self.$f = other.$f.clone(); } )* } }
        macro_rules! list { ($($f:ident),*) => { $( if self.$f.is_empty() { self.$f = other.$f.clone(); } )* } }
        opt!(title, album, track, tracks, disc, discs, year, isrc, mb_recording, mb_release, mb_release_group, mb_album_artist,
             rg_track_gain, rg_track_peak, rg_album_gain, rg_album_peak);
        list!(artists, album_artists, genres, mb_artists);
        self.compilation |= other.compilation;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PictureKind {
    Front,
    Back,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub kind: PictureKind,
    pub mime: String,
    pub data: Vec<u8>,
}

/// Lyrics from the file: plain, or synced lines (milliseconds, text).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lyrics {
    pub plain: Option<String>,
    pub synced: Vec<(u32, String)>,
}

/// Everything read from one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub container: Container,
    pub codec: Codec,
    pub rate: u32,
    pub channels: u8,
    /// bits per sample, for lossless
    pub depth: Option<u8>,
    pub length_ms: Option<u64>,
    /// average, kbit/s
    pub bitrate: Option<u32>,
    /// encoder delay and padding in samples, cut for gapless play
    pub delay: u32,
    pub padding: u32,
    pub tags: Tags,
    pub pictures: Vec<Picture>,
    pub lyrics: Lyrics,
}

impl Read {
    fn new(container: Container, codec: Codec) -> Read {
        Read {
            container,
            codec,
            rate: 0,
            channels: 0,
            depth: None,
            length_ms: None,
            bitrate: None,
            delay: 0,
            padding: 0,
            tags: Tags::default(),
            pictures: Vec::new(),
            lyrics: Lyrics::default(),
        }
    }

    pub(crate) fn picture(&mut self, p: Picture) {
        if self.pictures.len() < MAX_PICTURES && !p.data.is_empty() && p.data.len() <= MAX_PICTURE {
            self.pictures.push(p);
        }
    }

    pub(crate) fn lyric_text(&mut self, s: &str) {
        if self.lyrics.plain.is_none() {
            if let Some(s) = crate::text::clean_to(s, MAX_LYRICS) {
                let synced = crate::lyrics::parse_lrc(&s);
                if !synced.is_empty() && self.lyrics.synced.is_empty() {
                    self.lyrics.synced = synced;
                }
                self.lyrics.plain = Some(s);
            }
        }
    }

    /// The length from samples at the stream's rate.
    pub(crate) fn samples(&mut self, n: u64) {
        if self.rate > 0 && n > 0 {
            self.length_ms = Some(n.saturating_mul(1000) / u64::from(self.rate));
        }
    }

    /// The average bit rate from the audio's size, when not known.
    pub(crate) fn rate_from(&mut self, audio_bytes: u64) {
        if self.bitrate.is_none() {
            if let Some(ms) = self.length_ms.filter(|&m| m > 0) {
                self.bitrate = u32::try_from(audio_bytes.saturating_mul(8) / ms).ok();
            }
        }
    }

    /// The front cover if there is one, else the first picture.
    pub fn cover(&self) -> Option<&Picture> {
        self.pictures.iter().find(|p| p.kind == PictureKind::Front).or_else(|| self.pictures.first())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// not a format we read
    Unknown,
    /// the file says it is one but is broken where it matters
    Broken,
}

/// Read a file's stream details and tags. The format is told by its bytes,
/// never its name.
pub fn read<S: Source + ?Sized>(src: &S) -> Result<Read, Error> {
    read_dyn(&Adapt(src))
}

/// Any source, sized or not, as a trait object.
struct Adapt<'a, S: ?Sized>(&'a S);

impl<S: Source + ?Sized> Source for Adapt<'_, S> {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        self.0.read(at, len)
    }
}

fn read_dyn(src: &dyn Source) -> Result<Read, Error> {
    let b = Budget::new(src);
    let head = b.read(0, 64).ok_or(Error::Unknown)?;
    // an ID3v2 tag may stand in front of MP3, FLAC, and (wrongly) others
    let (id3, start) = if head.starts_with(b"ID3") { id3::read_v2_at(&b, 0) } else { (None, 0) };
    let at = |n: usize| b.read(start, n).unwrap_or_default();
    let h = if start == 0 { head.clone() } else { at(64) };
    let mut r = if h.starts_with(b"fLaC") {
        flac::read(&b, start)?
    } else if h.starts_with(b"OggS") {
        ogg::read(&b, start)?
    } else if h.len() >= 12 && &h[4..8] == b"ftyp" {
        mp4::read(&b)?
    } else if h.len() >= 12 && &h[0..4] == b"RIFF" && &h[8..12] == b"WAVE" {
        riff::read_wav(&b)?
    } else if h.len() >= 12 && &h[0..4] == b"FORM" && (&h[8..12] == b"AIFF" || &h[8..12] == b"AIFC") {
        riff::read_aiff(&b)?
    } else if adts::looks_like(&h) {
        adts::read(&b, start)?
    } else if mpeg::looks_like(&h) || id3.is_some() {
        mpeg::read(&b, start)?
    } else {
        return Err(Error::Unknown);
    };
    // the tags kept beside the format's own, lower in precedence
    let ape = ape::read(&b);
    let v1 = if r.container == Container::Mp3 || ape.is_some() { id3::read_v1(&b) } else { None };
    if let Some(id3) = id3 {
        r.tags.fill(&id3.tags);
        for p in id3.pictures {
            r.picture(p);
        }
        if r.lyrics.plain.is_none() {
            r.lyrics.plain = id3.lyrics.plain;
        }
        if r.lyrics.synced.is_empty() {
            r.lyrics.synced = id3.lyrics.synced;
        }
    }
    if let Some(ape) = ape {
        r.tags.fill(&ape.tags);
        for p in ape.pictures {
            r.picture(p);
        }
        if r.lyrics.plain.is_none() {
            r.lyrics = ape.lyrics;
        }
    }
    if let Some(v1) = v1 {
        r.tags.fill(&v1);
    }
    Ok(r)
}

/// What a tag block gave: tags, pictures and lyrics.
#[derive(Default)]
pub(crate) struct Found {
    pub tags: Tags,
    pub pictures: Vec<Picture>,
    pub lyrics: Lyrics,
}

impl Found {
    pub(crate) fn picture(&mut self, p: Picture) {
        if self.pictures.len() < MAX_PICTURES && !p.data.is_empty() && p.data.len() <= MAX_PICTURE {
            self.pictures.push(p);
        }
    }
}

/// "3", "3/12", "03 of 12": the number and the total.
pub(crate) fn number_pair(s: &str) -> (Option<u16>, Option<u16>) {
    let mut parts = s.split(['/', ' ']).filter(|p| !p.is_empty() && *p != "of");
    let n = parts.next().and_then(|p| p.trim().parse::<u16>().ok()).filter(|&n| n > 0);
    let t = parts.next().and_then(|p| p.trim().parse::<u16>().ok()).filter(|&n| n > 0);
    (n, t)
}

/// "1997", "1997-05-21", "1997-05": the year.
pub(crate) fn year(s: &str) -> Option<i32> {
    let d: String = s.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    (d.len() == 4).then(|| d.parse().ok()).flatten().filter(|&y| (1000..=9999).contains(&y))
}

/// "-6.48 dB": hundredths of a dB.
pub(crate) fn gain(s: &str) -> Option<i32> {
    let t = s.trim().trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace()).trim();
    let v: f64 = t.parse().ok()?;
    (v.is_finite() && v.abs() < 100.0).then(|| (v * 100.0).round() as i32)
}

/// "0.988553": millionths of full scale.
pub(crate) fn peak(s: &str) -> Option<u32> {
    let v: f64 = s.trim().parse().ok()?;
    (v.is_finite() && (0.0..100.0).contains(&v)).then(|| (v * 1_000_000.0).round() as u32)
}

/// A MusicBrainz id: 36 characters of hex and dashes, lower case.
pub(crate) fn mbid(s: &str) -> Option<String> {
    let t = s.trim().to_ascii_lowercase();
    (t.len() == 36 && t.chars().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() }))
        .then_some(t)
}

/// An ISRC: 12 letters and digits, upper case, dashes dropped.
pub(crate) fn isrc(s: &str) -> Option<String> {
    let t: String = s.trim().chars().filter(|c| *c != '-').collect::<String>().to_ascii_uppercase();
    (t.len() == 12 && t.chars().all(|c| c.is_ascii_alphanumeric())).then_some(t)
}

/// One key and value from a Vorbis comment or APE item, by the names the
/// common taggers write.
pub(crate) fn field(t: &mut Found, key: &str, value: &str) {
    let key = key.to_ascii_uppercase();
    if matches!(key.as_str(), "LYRICS" | "UNSYNCEDLYRICS" | "UNSYNCED LYRICS") {
        if t.lyrics.plain.is_none() {
            if let Some(v) = crate::text::clean_to(value, MAX_LYRICS) {
                let synced = crate::lyrics::parse_lrc(&v);
                if !synced.is_empty() {
                    t.lyrics.synced = synced;
                }
                t.lyrics.plain = Some(v);
            }
        }
        return;
    }
    let Some(v) = crate::text::clean(value) else { return };
    let tags = &mut t.tags;
    match key.as_str() {
        "TITLE" => set(&mut tags.title, v),
        "ARTIST" => push(&mut tags.artists, v),
        "ARTISTS" => push(&mut tags.artists, v),
        "ALBUM" => set(&mut tags.album, v),
        "ALBUMARTIST" | "ALBUM ARTIST" | "ALBUM_ARTIST" => push(&mut tags.album_artists, v),
        "TRACKNUMBER" | "TRACK" => {
            let (n, total) = number_pair(&v);
            tags.track = tags.track.or(n);
            tags.tracks = tags.tracks.or(total);
        }
        "TRACKTOTAL" | "TOTALTRACKS" => tags.tracks = tags.tracks.or(number_pair(&v).0),
        "DISCNUMBER" | "DISC" => {
            let (n, total) = number_pair(&v);
            tags.disc = tags.disc.or(n);
            tags.discs = tags.discs.or(total);
        }
        "DISCTOTAL" | "TOTALDISCS" => tags.discs = tags.discs.or(number_pair(&v).0),
        "DATE" | "YEAR" | "ORIGINALDATE" => tags.year = tags.year.or(year(&v)),
        "GENRE" => push(&mut tags.genres, v),
        "ISRC" => tags.isrc = tags.isrc.take().or(isrc(&v)),
        "MUSICBRAINZ_TRACKID" | "MUSICBRAINZ TRACK ID" => tags.mb_recording = tags.mb_recording.take().or(mbid(&v)),
        "MUSICBRAINZ_ALBUMID" | "MUSICBRAINZ ALBUM ID" => tags.mb_release = tags.mb_release.take().or(mbid(&v)),
        "MUSICBRAINZ_RELEASEGROUPID" | "MUSICBRAINZ RELEASE GROUP ID" => {
            tags.mb_release_group = tags.mb_release_group.take().or(mbid(&v))
        }
        "MUSICBRAINZ_ARTISTID" | "MUSICBRAINZ ARTIST ID" => {
            for id in v.split([';', '/']).filter_map(mbid) {
                if tags.mb_artists.len() < 16 && !tags.mb_artists.contains(&id) {
                    tags.mb_artists.push(id);
                }
            }
        }
        "MUSICBRAINZ_ALBUMARTISTID" | "MUSICBRAINZ ALBUM ARTIST ID" => {
            tags.mb_album_artist = tags.mb_album_artist.take().or(v.split(';').find_map(mbid))
        }
        "REPLAYGAIN_TRACK_GAIN" => tags.rg_track_gain = tags.rg_track_gain.or(gain(&v)),
        "REPLAYGAIN_TRACK_PEAK" => tags.rg_track_peak = tags.rg_track_peak.or(peak(&v)),
        "REPLAYGAIN_ALBUM_GAIN" => tags.rg_album_gain = tags.rg_album_gain.or(gain(&v)),
        "REPLAYGAIN_ALBUM_PEAK" => tags.rg_album_peak = tags.rg_album_peak.or(peak(&v)),
        // Opus: Q7.8 dB against -23 LUFS; ReplayGain's reference is 5 dB louder
        "R128_TRACK_GAIN" => tags.rg_track_gain = tags.rg_track_gain.or(r128(&v)),
        "R128_ALBUM_GAIN" => tags.rg_album_gain = tags.rg_album_gain.or(r128(&v)),
        "COMPILATION" | "ITUNESCOMPILATION" => tags.compilation |= v == "1" || v.eq_ignore_ascii_case("true"),
        _ => {}
    }
}

fn r128(s: &str) -> Option<i32> {
    let q: i32 = s.trim().parse().ok()?;
    (-32768..=32767).contains(&q).then(|| q * 100 / 256 + 500)
}

pub(crate) fn set(slot: &mut Option<String>, v: String) {
    if slot.is_none() {
        *slot = Some(v);
    }
}

/// Add a value (or several, split as taggers join them) without repeats.
pub(crate) fn push(list: &mut Vec<String>, v: String) {
    for part in v.split(['\0', ';']).filter_map(crate::text::clean) {
        if list.len() < 16 && !list.contains(&part) {
            list.push(part);
        }
    }
}

pub(crate) fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
pub(crate) fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
pub(crate) fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}
pub(crate) fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
pub(crate) fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
pub(crate) fn le64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// The FLAC picture block's layout, also used base64-encoded in Vorbis
/// comments (`METADATA_BLOCK_PICTURE`).
pub(crate) fn flac_picture(b: &[u8]) -> Option<Picture> {
    let kind = be32(b, 0)?;
    let ml = be32(b, 4)? as usize;
    let mime = crate::text::latin1(b.get(8..8usize.checked_add(ml)?)?);
    let mut at = 8 + ml;
    let dl = be32(b, at)? as usize;
    at = at.checked_add(4 + dl)?.checked_add(16)?;
    let len = be32(b, at)? as usize;
    at += 4;
    let data = b.get(at..at.checked_add(len)?)?.to_vec();
    Some(Picture { kind: picture_kind(kind), mime, data })
}

pub(crate) fn picture_kind(n: u32) -> PictureKind {
    match n {
        3 => PictureKind::Front,
        4 => PictureKind::Back,
        _ => PictureKind::Other,
    }
}
