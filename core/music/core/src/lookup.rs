//! What the look-up services are asked and what is taken from their answers
//! (music.md, Metadata and lyrics): MusicBrainz for an album's release, the
//! Cover Art Archive for its front cover, LRCLIB for a song's lyrics. No I/O
//! here: the app makes the requests (one a second to MusicBrainz, with a
//! User-Agent naming Commonty) and gives the answers to these. Each service
//! learns only what it is asked: names, an album's track count, a length.

use crate::lyrics::parse_lrc;
use crate::text::plain;
use serde_json::Value;

/// The User-Agent every look-up names Commonty with (MusicBrainz asks for one).
pub const USER_AGENT: &str = concat!("Commonty/", env!("CARGO_PKG_VERSION"), " ( https://commonty.org )");
/// Most a service's answer may be.
pub const MOST_ANSWER: usize = 2 << 20;
/// Most lyrics lines or characters kept of one answer.
pub const MOST_LYRICS: usize = 64 * 1024;

/// `text` percent-encoded for a query value.
pub fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { out.push(b as char); } else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}

// a Lucene phrase: quotes and backslashes escaped, control characters gone
fn phrase(s: &str) -> String {
    let inner: String = s.chars().filter(|c| !c.is_control()).map(|c| if c == '"' || c == '\\' { format!("\\{c}") } else { c.to_string() }).collect();
    format!("\"{inner}\"")
}

/// The MusicBrainz search for an album's release.
pub fn release_url(artist: &str, album: &str, tracks: Option<u16>) -> String {
    let mut q = format!("release:{}", phrase(album));
    if !artist.trim().is_empty() { q.push_str(&format!(" AND artist:{}", phrase(artist))); }
    if let Some(n) = tracks.filter(|n| *n > 0) { q.push_str(&format!(" AND tracks:{n}")); }
    format!("https://musicbrainz.org/ws/2/release/?query={}&fmt=json&limit=5", encode(&q))
}

/// A release MusicBrainz named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub mbid: String,
    pub title: String,
    pub artist: String,
    pub year: Option<i32>,
    pub tracks: Option<u16>,
}

fn mbid_ok(s: &str) -> bool { s.len() == 36 && s.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') }

/// The release a MusicBrainz search answer names best for the album asked: a
/// score of at least 90, the title the same (case and marks aside), and where
/// the track count is known, the same. None when no release fits.
pub fn pick_release(answer: &Value, artist: &str, album: &str, tracks: Option<u16>) -> Option<Release> {
    let mut best: Option<(u64, Release)> = None;
    for r in answer["releases"].as_array()? {
        let (Some(id), Some(title)) = (r["id"].as_str(), r["title"].as_str()) else { continue };
        let score = r["score"].as_u64().unwrap_or(0);
        if !mbid_ok(id) || score < 90 || plain(title) != plain(album) { continue; }
        let count = r["track-count"].as_u64().and_then(|n| u16::try_from(n).ok());
        if let (Some(want), Some(got)) = (tracks, count) { if want != got { continue; } }
        let by: String = r["artist-credit"].as_array().map(|a| a.iter().filter_map(|c| c["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        if !artist.trim().is_empty() && !by.is_empty() && !plain(&by).contains(&plain(artist)) && !plain(artist).contains(&plain(&by)) { continue; }
        let year = r["date"].as_str().and_then(|d| d.get(..4)).and_then(|y| y.parse::<i32>().ok());
        let rel = Release { mbid: id.to_string(), title: title.to_string(), artist: by, year, tracks: count };
        if best.as_ref().is_none_or(|(s, _)| score > *s) { best = Some((score, rel)); }
    }
    best.map(|(_, r)| r)
}

/// The Cover Art Archive's front cover of a release, at 500 or 1200 pixels.
pub fn cover_url(mbid: &str, large: bool) -> Option<String> {
    mbid_ok(mbid).then(|| format!("https://coverartarchive.org/release/{mbid}/front-{}", if large { 1200 } else { 500 }))
}

/// A picture is what a JPEG or PNG begins with.
pub fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF]) || bytes.starts_with(&[0x89, b'P', b'N', b'G'])
}

/// LRCLIB's exact lookup for a song.
pub fn lyrics_url(artist: &str, title: &str, album: &str, length_ms: Option<u64>) -> String {
    let mut u = format!("https://lrclib.net/api/get?artist_name={}&track_name={}", encode(artist), encode(title));
    if !album.trim().is_empty() { u.push_str(&format!("&album_name={}", encode(album))); }
    if let Some(ms) = length_ms.filter(|m| *m > 0) { u.push_str(&format!("&duration={}", ms.div_ceil(1000))); }
    u
}

/// Lyrics taken from an LRCLIB answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub plain: Option<String>,
    pub synced: Vec<(u32, String)>,
}

/// The lyrics an LRCLIB answer holds, synced lines preferred; None for an
/// instrumental, an answer with neither, or one too long to keep.
pub fn take_lyrics(answer: &Value) -> Option<Found> {
    if answer["instrumental"].as_bool() == Some(true) { return None; }
    let synced = answer["syncedLyrics"].as_str().filter(|s| s.len() <= MOST_LYRICS).map(parse_lrc).unwrap_or_default();
    let plain_text = answer["plainLyrics"].as_str().filter(|s| !s.trim().is_empty() && s.len() <= MOST_LYRICS).map(str::to_string);
    if synced.is_empty() && plain_text.is_none() { return None; }
    Some(Found { plain: plain_text, synced })
}

/// At most one request a second, as MusicBrainz asks.
#[derive(Debug, Default)]
pub struct Pace(Option<std::time::Instant>);

impl Pace {
    /// How long to wait before the next request, which is then counted as made at `now`.
    pub fn wait(&mut self, now: std::time::Instant) -> std::time::Duration {
        let gap = std::time::Duration::from_secs(1);
        let wait = self.0.map_or(std::time::Duration::ZERO, |last| (last + gap).saturating_duration_since(now));
        self.0 = Some(now + wait);
        wait
    }
}
