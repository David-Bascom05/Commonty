//! The tables of an export. Every text is in quotes, and one that a
//! spreadsheet would run as a formula begins with ' instead.
use super::{Library, Photo};

fn text(s: &str) -> String {
    // what LibreOffice and Excel take for a formula's start, also after
    // spaces and in the wide forms
    let first = s.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}').chars().next();
    let formula = matches!(first, Some('=' | '+' | '-' | '@' | '|' | '%' | '＝' | '＋' | '－' | '＠')) || s.starts_with(['\t', '\r', '\n']);
    format!("\"{}{}\"", if formula { "'" } else { "" }, s.replace('"', "\"\""))
}
fn table(head: &[&str], rows: impl Iterator<Item = Vec<String>>) -> Vec<u8> {
    // the mark that tells Excel it is UTF-8
    let mut out = format!("\u{feff}{}\r\n", head.join(","));
    for r in rows { out.push_str(&r.join(",")); out.push_str("\r\n"); }
    out.into_bytes()
}

pub fn photos(l: &Library) -> Vec<u8> {
    let row = |p: &Photo| vec![
        text(&p.file), text(&p.name), text(&p.taken), text(&p.sure), text(p.file_taken.as_deref().unwrap_or_default()),
        p.place.as_ref().map_or(String::new(), |x| x.lat.to_string()), p.place.as_ref().map_or(String::new(), |x| x.lon.to_string()),
        text(p.caption.as_deref().unwrap_or_default()), p.favourite.to_string(), p.hidden.to_string(), p.archived.to_string(),
        text(&p.people.join("; ")), text(&p.albums.join("; ")), text(p.camera.as_deref().unwrap_or_default()),
        text(&p.kind), p.width.to_string(), p.height.to_string(), p.duration_ms.to_string(), p.bytes.to_string(), text(&p.sha256),
        text(p.edited.as_deref().unwrap_or_default()),
    ];
    table(&["file", "name", "taken", "sure", "file_taken", "latitude", "longitude", "caption", "favourite", "hidden", "archived", "people", "albums", "camera", "kind", "width", "height", "duration_ms", "bytes", "sha256", "edited"],
        l.photos.iter().map(row))
}

pub fn albums(l: &Library, file_of: &dyn Fn(&str) -> Option<String>) -> Vec<u8> {
    table(&["album", "about", "number", "file"], l.albums.iter().flat_map(|a| {
        a.photos.iter().filter_map(|p| file_of(p)).enumerate()
            .map(|(n, f)| vec![text(&a.name), text(&a.about), (n + 1).to_string(), text(&f)]).collect::<Vec<_>>()
    }))
}
