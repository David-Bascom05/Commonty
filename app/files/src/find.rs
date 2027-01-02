//! Files in the one search (docs/design/search.md): by their names and
//! folders first, then by what is in them (search.rs). A shared space's files
//! are found by name alone.
use crate::{search, APP};
use commonty_app_device::find::{narrowing, Ask, Finder, Found, Hit, How, Line};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_storage::client::Client;
use commonty_words::Query;
use serde_json::json;
use std::collections::HashSet;
use std::sync::{Arc, Weak};

/// chips of one kind
const CHIPS: usize = 4;

pub(crate) struct Finds;

struct File {
    name: String,
    // in small letters, as they are compared
    small: String,
    time: u64,
    // the shared item it is of, in a space
    namespace: Option<String>,
    label: Option<String>,
}

/// The person's own files last listed, the newest first, and the copy of
/// storage they were listed from
#[derive(Default)]
struct Names(Option<(Weak<Client>, Arc<Vec<File>>)>);

impl OfSitting for Names {
    const APP: &'static str = APP;
}

fn files(s: &Sitting, space: &str) -> Result<Arc<Vec<File>>, String> {
    let of = |all: Vec<commonty_app_core::commands::Thing>| {
        let mut all: Vec<File> = all.into_iter().filter(|t| !t.name.ends_with('/')).map(|t| {
            File { small: t.label.as_ref().unwrap_or(&t.name).to_lowercase(), name: t.name, time: t.time, namespace: t.namespace, label: t.label }
        }).collect();
        all.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.name.cmp(&b.name)));
        Arc::new(all)
    };
    if !space.is_empty() {
        return Ok(of(s.device().space_things(space)?));
    }
    let c = s.device().read_copy()?;
    let last = s.memory(|n: &mut Names| n.0.as_ref().filter(|(of, _)| of.as_ptr() == Arc::as_ptr(&c)).map(|(_, l)| l.clone())).ok_or("locked")?;
    if let Some(l) = last {
        return Ok(l);
    }
    let l = of(s.device().personal_things()?);
    s.memory(|n: &mut Names| n.0 = Some((Arc::downgrade(&c), l.clone()))).ok_or("locked")?;
    Ok(l)
}

/// What kind of file its name says it is, as a chip
fn kind(small: &str) -> Option<&'static str> {
    Some(match small.rsplit_once('.')?.1 {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "avif" | "svg" | "tif" | "tiff" | "bmp" => "Pictures",
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => "Videos",
        "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" => "Audio",
        "pdf" => "PDF",
        "doc" | "docx" | "odt" | "rtf" | "txt" | "md" => "Documents",
        "xls" | "xlsx" | "ods" | "csv" => "Sheets",
        "zip" | "7z" | "rar" | "tar" | "gz" => "Archives",
        _ => return None,
    })
}

fn chips_of(name: &str, small: &str) -> impl Iterator<Item = (&'static str, String)> {
    let folder = name.split_once('/').map(|(f, _)| ("folder", f.to_string()));
    kind(small).map(|k| ("kind", k.to_string())).into_iter().chain(folder)
}

impl Finder for Finds {
    fn ready(&self, device: &commonty_app_device::device::Device) {
        commonty_app_looks::ready(device);
    }

    fn find(&self, ask: &Ask) -> Result<Found, String> {
        let all = files(ask.sitting(), &ask.space)?;
        let query = Query::of(&ask.words);
        let allowed = |name: &str, small: &str| ask.chips.is_empty() || {
            let is: Vec<_> = chips_of(name, small).collect();
            ask.chips.iter().all(|c| is.iter().any(|(k, v)| *k == c.kind && *v == c.value))
        };
        let mut named: Vec<&File> = Vec::new();
        for (n, f) in all.iter().enumerate() {
            if n % 4096 == 0 && ask.ended() {
                return Ok(Found::default());
            }
            if query.without(&f.small).is_empty() && allowed(&f.name, &f.small) {
                named.push(f);
            }
        }
        // the texts know of the person's own files only
        let mut told = search::Told::default();
        if ask.space.is_empty() && !query.is_empty() {
            loop {
                told = search::said(ask.device(), &ask.words, usize::MAX, &|| ask.ended())?;
                if ask.ended() {
                    return Ok(Found::default());
                }
                // Files' own page searched meanwhile, and took the turn
                if !told.old {
                    break;
                }
            }
        }
        let by_name: HashSet<&str> = named.iter().map(|f| f.name.as_str()).collect();
        let lines: std::collections::HashMap<&str, &commonty_words::Found> = told.hits.iter().map(|(f, l)| (f.name.as_str(), l)).collect();
        let said: Vec<_> = told.hits.iter().filter(|(f, _)| !by_name.contains(f.name.as_str()) && allowed(&f.name, &f.name.to_lowercase())).collect();
        // what only looks like the words comes last
        let known: HashSet<&str> = by_name.iter().copied().chain(said.iter().map(|(f, _)| f.name.as_str())).collect();
        let like = if ask.space.is_empty() && !query.is_empty() && !ask.ended() { crate::pictures::like(ask.sitting(), &ask.words, &known) } else { Vec::new() };
        let like: Vec<_> = like.into_iter().filter(|f| allowed(&f.name, &f.name.to_lowercase())).collect();
        let n = named.len() + said.len() + like.len();
        let found = named.iter().map(|f| (f.name.as_str(), f.small.clone())).chain(said.iter().map(|(f, _)| (f.name.as_str(), f.name.to_lowercase()))).chain(like.iter().map(|f| (f.name.as_str(), f.name.to_lowercase())));
        let chips = narrowing(n, found.flat_map(|(name, small)| chips_of(name, &small)), &["kind", "folder"], CHIPS, &ask.chips);
        let hit = |name: &str, label: Option<&String>, time: u64, namespace: Option<&String>, how: How| {
            let shown = label.map_or(name, String::as_str);
            let (folder, title) = shown.rsplit_once('/').unwrap_or(("", shown));
            let line = lines.get(name).map(|l| Line { line: l.line.clone(), number: Some(l.number.into()), page: l.page.map(Into::into), sheet: l.sheet.clone(), row: l.row.map(Into::into) });
            let found = line.as_ref().map(|l| json!({ "query": ask.words, "line": l.line, "number": l.number, "page": l.page, "sheet": l.sheet, "row": l.row }));
            Hit {
                id: namespace.map_or_else(|| name.to_string(), |n| format!("{n}/{name}")), title: title.to_string(), under: folder.to_string(), at: Some(time as i64), how, line, picture: None,
                open: ("file".into(), json!({ "name": name, "namespace": namespace, "found": found })),
            }
        };
        let hits = named.iter().map(|f| hit(&f.name, f.label.as_ref(), f.time, f.namespace.as_ref(), How::Named))
            .chain(said.iter().map(|(f, _)| hit(&f.name, None, f.time, None, How::Said)))
            .chain(like.iter().map(|f| hit(&f.name, None, f.time, None, How::Looks))).take(ask.most).collect();
        Ok(Found { n: Some(n), more: n > ask.most, hits, chips, left: told.left, ended: false })
    }
}
