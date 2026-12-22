//! Radio stations from the Radio Browser directory (music.md, Sources beyond
//! the library): the search asked and the stations taken from its answer. No
//! I/O: the app makes the request. A station is kept only with an http or
//! https stream address and a name; what the directory says of itself (clicks,
//! votes) is not kept. Each service learns only the search text.

use serde_json::Value;

pub const MOST_STATIONS: usize = 100;

/// A station the directory names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    /// the directory's id for it
    pub id: String,
    pub name: String,
    /// the stream's address (http or https)
    pub stream: String,
    pub codec: String,
    pub kbps: u32,
    pub country: String,
    pub tags: Vec<String>,
    pub favicon: Option<String>,
}

/// The percent-encoded path segment.
fn enc(s: &str) -> String { crate::lookup::encode(s) }

/// The directory's search for a name (and a tag when given), the most
/// listened first, broken streams left out.
pub fn search_url(server: &str, name: &str, tag: Option<&str>, limit: usize) -> String {
    let mut u = format!("{}/json/stations/search?hidebroken=true&order=clickcount&reverse=true&limit={}", server.trim_end_matches('/'), limit.clamp(1, MOST_STATIONS));
    if !name.trim().is_empty() { u.push_str(&format!("&name={}", enc(name.trim()))); }
    if let Some(t) = tag.filter(|t| !t.trim().is_empty()) { u.push_str(&format!("&tag={}", enc(t.trim()))); }
    u
}

fn web(u: &str) -> Option<String> {
    let u = u.trim();
    (u.len() <= 2048 && (u.starts_with("https://") || u.starts_with("http://")) && !u.chars().any(|c| c.is_control() || c == ' ')).then(|| u.to_string())
}

fn clean(s: &str, most: usize) -> String { s.chars().filter(|c| !c.is_control()).take(most).collect::<String>().trim().to_string() }

/// The stations an answer lists, those working and with a stream we can open.
pub fn take_stations(answer: &Value) -> Vec<Station> {
    let Some(list) = answer.as_array() else { return Vec::new() };
    let mut out: Vec<Station> = Vec::new();
    for s in list {
        if s["lastcheckok"].as_u64() == Some(0) { continue; }
        let (Some(id), Some(name)) = (s["stationuuid"].as_str(), s["name"].as_str()) else { continue };
        let Some(stream) = s["url_resolved"].as_str().and_then(web).or_else(|| s["url"].as_str().and_then(web)) else { continue };
        let name = clean(name, 120);
        if name.is_empty() || out.iter().any(|o| o.id == id || o.stream == stream) { continue; }
        out.push(Station {
            id: clean(id, 64), name, stream,
            codec: clean(s["codec"].as_str().unwrap_or(""), 16).to_lowercase(),
            kbps: s["bitrate"].as_u64().and_then(|b| u32::try_from(b).ok()).unwrap_or(0),
            country: clean(s["country"].as_str().unwrap_or(""), 60),
            tags: s["tags"].as_str().unwrap_or("").split(',').map(|t| clean(t, 40)).filter(|t| !t.is_empty()).take(8).collect(),
            favicon: s["favicon"].as_str().and_then(web),
        });
        if out.len() >= MOST_STATIONS { break; }
    }
    out
}
