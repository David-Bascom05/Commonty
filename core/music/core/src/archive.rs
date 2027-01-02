//! The Internet Archive's audio as a free catalogue (music.md, Sources
//! beyond the library): the search asked for, the item's files read, and the
//! address of one file. No I/O. What the Archive says is somebody else's
//! text: lengths are bounded, a name that could leave the item's folder is
//! dropped, and only its own https addresses are built here.

use serde_json::Value;

pub const MOST_ITEMS: usize = 25;
pub const MOST_FILES: usize = 300;
const MOST_TEXT: usize = 200;

/// An item of audio found: its identifier, title and creator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub creator: String,
}

/// One playable file of an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub title: String,
    pub track: Option<u32>,
    pub seconds: Option<u64>,
    pub bytes: Option<u64>,
    pub format: String,
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.chars().filter(|c| !c.is_control()).take(MOST_TEXT).collect(),
        Value::Array(a) => a.first().map(text).unwrap_or_default(),
        _ => String::new(),
    }
}

/// An identifier the Archive uses: letters, digits, `-`, `_`, `.`, not a path.
pub fn ok_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && !id.starts_with('.') && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// A file name inside an item: no folder climbing, no control characters.
pub fn ok_file(name: &str) -> bool {
    !name.is_empty() && name.len() <= 300 && !name.starts_with('/') && !name.split('/').any(|p| p == ".." || p == "." || p.is_empty()) && !name.chars().any(|c| c.is_control() || c == '\\')
}

/// The search for `words` among audio items, as JSON (only the words are sent).
pub fn search_url(words: &str) -> String {
    let w: String = words.chars().filter(|c| !c.is_control() && !"\"\\()[]{}:^~*?".contains(*c)).take(100).collect();
    format!("https://archive.org/advancedsearch.php?q={}&fl%5B%5D=identifier&fl%5B%5D=title&fl%5B%5D=creator&rows={MOST_ITEMS}&sort%5B%5D=downloads+desc&output=json",
        encode(&format!("({}) AND mediatype:audio", w.trim())))
}

pub fn read_search(answer: &str) -> Result<Vec<Item>, String> {
    let v: Value = serde_json::from_str(answer).map_err(|_| "the Archive did not answer as expected".to_string())?;
    let docs = v["response"]["docs"].as_array().ok_or("the Archive did not answer as expected")?;
    Ok(docs.iter().filter_map(|d| {
        let id = d["identifier"].as_str().filter(|i| ok_id(i))?;
        let title = text(&d["title"]);
        Some(Item { id: id.into(), title: if title.is_empty() { id.into() } else { title }, creator: text(&d["creator"]) })
    }).take(MOST_ITEMS).collect())
}

pub fn metadata_url(id: &str) -> Option<String> { ok_id(id).then(|| format!("https://archive.org/metadata/{id}")) }

/// The address of an item's own picture (the Archive's tile for it).
pub fn cover_url(id: &str) -> Option<String> { ok_id(id).then(|| format!("https://archive.org/services/img/{id}")) }

/// The address of one file of an item.
pub fn file_url(id: &str, name: &str) -> Option<String> {
    (ok_id(id) && ok_file(name)).then(|| format!("https://archive.org/download/{id}/{}", name.split('/').map(encode).collect::<Vec<_>>().join("/")))
}

fn number(v: &Value) -> Option<u64> { v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())) }

/// A file's length as the Archive writes it: seconds ("269.4"), or clock time ("04:29", "1:04:29").
pub fn seconds(v: &Value) -> Option<u64> {
    let s = v.as_str()?.trim();
    if !s.contains(':') { return s.parse::<f64>().ok().filter(|x| (0.0..1e7).contains(x)).map(|x| x as u64); }
    let parts: Vec<u64> = s.split(':').map(|p| p.parse::<f64>().ok().filter(|x| (0.0..1e5).contains(x)).map(|x| x as u64)).collect::<Option<_>>()?;
    (parts.len() <= 3).then(|| parts.iter().fold(0, |t, p| t * 60 + p))
}

/// The item's title and its audio files in track order (the originals the
/// Archive kept and its MP3 and Ogg copies; its spectrograms, images and
/// text are not audio).
pub fn read_item(answer: &str) -> Result<(Item, Vec<File>), String> {
    let v: Value = serde_json::from_str(answer).map_err(|_| "the Archive did not answer as expected".to_string())?;
    let id = v["metadata"]["identifier"].as_str().filter(|i| ok_id(i)).ok_or("no such item")?;
    let item = Item { id: id.into(), title: { let t = text(&v["metadata"]["title"]); if t.is_empty() { id.into() } else { t } }, creator: text(&v["metadata"]["creator"]) };
    let audio = |f: &str| matches!(f, "VBR MP3" | "MP3" | "128Kbps MP3" | "64Kbps MP3" | "Ogg Vorbis" | "Flac" | "FLAC" | "24bit Flac" | "Apple Lossless Audio" | "AIFF" | "WAVE");
    let mut files: Vec<File> = v["files"].as_array().ok_or("no such item")?.iter().filter_map(|f| {
        let (name, format) = (f["name"].as_str().filter(|n| ok_file(n))?, text(&f["format"]));
        if !audio(&format) { return None; }
        let title = text(&f["title"]);
        Some(File { name: name.into(), title: if title.is_empty() { name.rsplit('/').next().unwrap_or(name).into() } else { title },
            track: number(&f["track"]).map(|n| n as u32), seconds: seconds(&f["length"]), bytes: number(&f["size"]), format })
    }).take(MOST_FILES).collect();
    // one copy of each recording: the best the Archive holds (lossless, then Ogg, then MP3)
    let rank = |f: &str| match f { "Flac" | "FLAC" | "24bit Flac" | "Apple Lossless Audio" | "AIFF" | "WAVE" => 0, "Ogg Vorbis" => 1, _ => 2 };
    let stem = |n: &str| n.rsplit_once('.').map_or(n.to_string(), |p| p.0.to_string());
    files.sort_by_key(|f| (stem(&f.name), rank(&f.format)));
    files.dedup_by(|b, a| stem(&a.name) == stem(&b.name));
    files.sort_by_key(|f| (f.track.unwrap_or(u32::MAX), f.name.clone()));
    Ok((item, files))
}
