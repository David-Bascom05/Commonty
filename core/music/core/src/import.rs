//! Reading a playlist someone exported or pasted (music.md, Playlist import):
//! M3U/M3U8, PLS, XSPF, Exportify and TuneMyMusic CSVs, Spotify's "Download
//! your data" JSON, and plain "artist - title" lines. The format is told by
//! the text, never a name. What comes out is `Wanted` lines for the matcher;
//! nothing is read from a path or a URL the text holds. Bounded: a list of
//! at most `MOST_LINES`, from text of at most `MOST_TEXT`.

use crate::matching::Wanted;
use serde_json::Value;

pub const MOST_TEXT: usize = 8 << 20;
pub const MOST_LINES: usize = 10_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    /// the list's own name, where the format gives one
    pub name: Option<String>,
    pub lines: Vec<Wanted>,
}

/// The playlist `text` holds, or why it is not read.
pub fn read(text: &str) -> Result<Imported, String> {
    if text.len() > MOST_TEXT { return Err("that list is too big to read".into()); }
    let t = text.trim_start_matches('\u{feff}').trim();
    if t.is_empty() { return Err("nothing to read".into()); }
    let mut got = if t.get(..10).is_some_and(|h| h.eq_ignore_ascii_case("[playlist]")) {
        pls(t)
    } else if t.starts_with('{') || t.starts_with('[') {
        json(t)?
    } else if t.starts_with("<?xml") || t.starts_with("<playlist") {
        xspf(t)
    } else if t.starts_with("#EXTM3U") || t.lines().any(|l| l.trim_start().starts_with("#EXTINF")) {
        m3u(t)
    } else if looks_csv(t) {
        csv(t)?
    } else {
        lines(t)
    };
    got.lines.retain(|w| !w.title.trim().is_empty());
    got.lines.truncate(MOST_LINES);
    if got.lines.is_empty() { return Err("no songs found in that list".into()); }
    Ok(got)
}

fn clean(s: &str) -> String { s.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string() }

/// "Artist - Title" (the first " - " splits; a line with none is a title).
fn artist_title(s: &str) -> Wanted {
    match s.split_once(" - ").or_else(|| s.split_once(" – ")) {
        Some((a, t)) => Wanted { artist: clean(a), title: clean(t), ..Default::default() },
        None => Wanted { title: clean(s), ..Default::default() },
    }
}

fn lines(t: &str) -> Imported {
    Imported { name: None, lines: t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(artist_title).collect() }
}

fn m3u(t: &str) -> Imported {
    let mut out = Imported::default();
    let mut pending: Option<Wanted> = None;
    for l in t.lines().map(str::trim) {
        if let Some(rest) = l.strip_prefix("#EXTINF:") {
            let (len, name) = rest.split_once(',').unwrap_or((rest, ""));
            let mut w = artist_title(name);
            w.length_ms = len.trim().parse::<i64>().ok().filter(|n| *n > 0).map(|n| n as u64 * 1000);
            pending = Some(w);
        } else if let Some(n) = l.strip_prefix("#PLAYLIST:") {
            out.name = Some(clean(n));
        } else if l.is_empty() || l.starts_with('#') {
            continue;
        } else {
            // a path or a URL line: its file name is the fallback title, never opened
            let w = pending.take().unwrap_or_else(|| {
                let file = l.rsplit(['/', '\\']).next().unwrap_or(l);
                artist_title(file.rsplit_once('.').map_or(file, |(s, _)| s))
            });
            out.lines.push(w);
        }
    }
    out
}

fn pls(t: &str) -> Imported {
    let mut files: std::collections::BTreeMap<u32, (Option<String>, Option<u64>)> = Default::default();
    for l in t.lines().map(str::trim) {
        let Some((k, v)) = l.split_once('=') else { continue };
        let k = k.to_lowercase();
        let (kind, n) = k.split_at(k.find(|c: char| c.is_ascii_digit()).unwrap_or(k.len()));
        let Ok(n) = n.parse::<u32>() else { continue };
        let e = files.entry(n).or_default();
        match kind {
            "title" => e.0 = Some(v.to_string()),
            "length" => e.1 = v.trim().parse::<i64>().ok().filter(|n| *n > 0).map(|n| n as u64 * 1000),
            _ => {}
        }
    }
    Imported { name: None, lines: files.into_values().filter_map(|(t, len)| t.map(|t| { let mut w = artist_title(&t); w.length_ms = len; w })).collect() }
}

// the text of the first <tag>…</tag> in `s`, entities decoded
fn tag(s: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let a = s.find(&open)? + open.len();
    let b = s[a..].find(&format!("</{name}>"))? + a;
    Some(clean(&unescape(&s[a..b])))
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn xspf(t: &str) -> Imported {
    let mut out = Imported { name: tag(t.split("<trackList>").next().unwrap_or(t), "title"), lines: Vec::new() };
    for chunk in t.split("<track>").skip(1) {
        let body = chunk.split("</track>").next().unwrap_or(chunk);
        let w = Wanted {
            title: tag(body, "title").unwrap_or_default(),
            artist: tag(body, "creator").unwrap_or_default(),
            album: tag(body, "album"),
            length_ms: tag(body, "duration").and_then(|d| d.parse::<u64>().ok()).filter(|n| *n > 0),
            ..Default::default()
        };
        out.lines.push(w);
    }
    out
}

fn looks_csv(t: &str) -> bool {
    let first = t.lines().next().unwrap_or("").to_lowercase();
    first.contains(',') && (first.contains("track") || first.contains("title") || first.contains("artist") || first.contains("isrc"))
}

/// One CSV record's fields (RFC 4180: quotes, doubled quotes, commas and newlines inside quotes).
fn records(t: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut field, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => { field.push('"'); chars.next(); }
            ('"', _) => quoted = !quoted,
            (',', false) => row.push(std::mem::take(&mut field)),
            ('\r', false) => {}
            ('\n', false) => { row.push(std::mem::take(&mut field)); rows.push(std::mem::take(&mut row)); }
            (c, _) => field.push(c),
        }
        if rows.len() > MOST_LINES + 1 { break; }
    }
    if !field.is_empty() || !row.is_empty() { row.push(field); rows.push(row); }
    rows
}

fn csv(t: &str) -> Result<Imported, String> {
    let rows = records(t);
    let head: Vec<String> = rows.first().ok_or("an empty table")?.iter().map(|h| h.trim().to_lowercase()).collect();
    // a header named exactly, in the order of the names, before one that only starts with a name
    let col = |names: &[&str]| names.iter().find_map(|n| head.iter().position(|h| h == n)).or_else(|| names.iter().find_map(|n| head.iter().position(|h| h.starts_with(n))));
    let title = col(&["track name", "track", "title", "song"]).ok_or("no column of track names")?;
    let artist = col(&["artist name", "artist", "artists"]);
    let album = col(&["album name", "album"]);
    let isrc = col(&["isrc"]);
    let ms = col(&["duration (ms)", "duration_ms"]);
    let get = |r: &Vec<String>, i: Option<usize>| i.and_then(|i| r.get(i)).map(|s| clean(s)).filter(|s| !s.is_empty());
    let lines = rows.iter().skip(1).map(|r| Wanted {
        title: get(r, Some(title)).unwrap_or_default(),
        // Exportify joins several artists with ";": the matcher splits them
        artist: get(r, artist).unwrap_or_default(),
        album: get(r, album),
        isrc: get(r, isrc),
        length_ms: get(r, ms).and_then(|d| d.parse::<u64>().ok()).filter(|n| *n > 0),
        ..Default::default()
    }).collect();
    Ok(Imported { name: None, lines })
}

fn json(t: &str) -> Result<Imported, String> {
    let v: Value = serde_json::from_str(t).map_err(|_| "that looks like JSON but is not")?;
    // Spotify's data: {"playlists": [{"name", "items": [{"track": {...}}]}]} (the first playlist),
    // or one playlist {"name", "items"}, or a bare list of items
    let list = v["playlists"].as_array().and_then(|p| p.first()).unwrap_or(&v);
    let items = list["items"].as_array().or_else(|| list["tracks"].as_array()).or_else(|| v.as_array()).ok_or("no songs in that JSON")?;
    let s = |x: &Value, k: &[&str]| k.iter().find_map(|k| x[*k].as_str()).map(clean).filter(|s| !s.is_empty());
    let lines = items.iter().filter_map(|i| {
        let t = if i["track"].is_object() { &i["track"] } else { i };
        Some(Wanted {
            title: s(t, &["trackName", "name", "title"])?,
            artist: s(t, &["artistName", "artist"]).unwrap_or_default(),
            album: s(t, &["albumName", "album"]),
            ..Default::default()
        })
    }).collect();
    Ok(Imported { name: s(list, &["name"]), lines })
}
