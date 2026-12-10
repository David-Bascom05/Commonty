//! What TMDB says about a title (movies.md, Metadata), asked from the device
//! with the title and year alone, once per title. Kept, it is asked again
//! at five months and, past six (TMDB's terms), not shown at all until it
//! has been. Copied from the old system's `shelf.js`.
use crate::library::Kind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const DAY: i64 = 86_400;
/// Asked again after this.
pub const REFRESH: i64 = 150 * DAY;
/// Past this, nothing of TMDB's is shown.
pub const EXPIRE: i64 = 180 * DAY;
/// A look-up dated further than this past the device's clock means the
/// clocks disagree: its age is unknown, so it is asked again and not shown.
pub const SKEW: i64 = DAY;
pub const API: &str = "https://api.themoviedb.org/3";
pub const IMAGES: &str = "https://image.tmdb.org/t/p";
pub const CREDIT: &str = "This product uses the TMDB API but is not endorsed or certified by TMDB.";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Episode {
    pub name: String,
    #[serde(default)]
    pub overview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<u32>,
    /// the still, kept as an art name
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub tmdb: u64,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(default)]
    pub overview: String,
    /// kept pictures, as art names
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<String>,
    /// seasons looked up so far, by number: their episodes by number
    #[serde(default)]
    pub seasons: BTreeMap<u32, BTreeMap<u32, Episode>>,
}

/// One title's look-up: when, and what was found (None: TMDB knew nothing,
/// kept so it is not asked again until due).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub looked: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<Found>,
}

fn age(d: &Details, now: i64) -> Option<i64> {
    let a = now.saturating_sub(d.looked);
    (a >= -SKEW).then_some(a.max(0))
}

/// Whether to ask TMDB about this title now.
pub fn due(d: Option<&Details>, now: i64) -> bool {
    match d { None => true, Some(d) => age(d, now).is_none_or(|a| a >= REFRESH) }
}

/// What of TMDB's may be shown now: nothing past six months.
pub fn shown(d: Option<&Details>, now: i64) -> Option<&Found> {
    let d = d?;
    age(d, now).filter(|&a| a < EXPIRE)?;
    d.found.as_ref()
}

/// Whether the screen shows TMDB's credit: anything of theirs is on it.
pub fn credit<'a>(all: impl IntoIterator<Item = &'a Details>, now: i64) -> bool {
    all.into_iter().any(|d| shown(Some(d), now).is_some())
}

fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { o.push(b as char) } else { o.push_str(&format!("%{b:02X}")) }
    }
    o
}

/// The search for a title: the address, without the key. Only the title
/// and year go.
pub fn search(kind: Kind, title: &str, year: Option<u32>) -> String {
    let (path, y) = match kind { Kind::Film => ("search/movie", "year"), Kind::Show => ("search/tv", "first_air_date_year") };
    let mut u = format!("{API}/{path}?query={}&include_adult=false", enc(title));
    if let Some(year) = year { u.push_str(&format!("&{y}={year}")); }
    u
}

/// A show's season: the address, without the key.
pub fn season(tmdb: u64, season: u32) -> String { format!("{API}/tv/{tmdb}/season/{season}") }

/// A picture's address at one of TMDB's sizes ("w500", "w780", "w300").
pub fn image(path: &str, size: &str) -> Option<String> {
    let ok = path.starts_with('/') && path.len() < 128 && path[1..].bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'));
    ok.then(|| format!("{IMAGES}/{size}{path}"))
}

/// The key goes in a header when it is a read token (long), else in the
/// address (an API key).
pub fn with_key(url: &str, key: &str) -> (String, Option<String>) {
    if key.len() > 60 { (url.to_string(), Some(format!("Bearer {key}"))) }
    else { (format!("{url}{}api_key={}", if url.contains('?') { '&' } else { '?' }, enc(key)), None) }
}

/// The first result of a search, with its picture paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit { pub found: Found, pub poster_path: Option<String>, pub backdrop_path: Option<String> }

pub fn first_hit(kind: Kind, body: &Value, asked_year: Option<u32>) -> Option<Hit> {
    let hit = body.get("results")?.as_array()?.first()?;
    let s = |k: &str| hit.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let (title, date) = match kind { Kind::Film => (s("title"), s("release_date")), Kind::Show => (s("name"), s("first_air_date")) };
    let year = date.get(..4).and_then(|y| y.parse().ok()).or(asked_year);
    Some(Hit {
        found: Found { tmdb: hit.get("id")?.as_u64()?, title, year, overview: s("overview"), poster: None, backdrop: None, seasons: BTreeMap::new() },
        poster_path: Some(s("poster_path")).filter(|p| !p.is_empty()),
        backdrop_path: Some(s("backdrop_path")).filter(|p| !p.is_empty()),
    })
}

/// A season's episodes by number, with their still paths.
pub fn episodes(body: &Value) -> BTreeMap<u32, (Episode, Option<String>)> {
    let mut out = BTreeMap::new();
    for e in body.get("episodes").and_then(Value::as_array).into_iter().flatten() {
        let Some(n) = e.get("episode_number").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()) else { continue };
        let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let ep = Episode { name: s("name"), overview: s("overview"), runtime: e.get("runtime").and_then(Value::as_u64).and_then(|r| u32::try_from(r).ok()), still: None };
        out.insert(n, (ep, Some(s("still_path")).filter(|p| !p.is_empty())));
    }
    out
}
