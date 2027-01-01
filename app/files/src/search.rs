//! Search inside the person's own files (docs/design/search.md): their texts
//! are kept on this device, in the one index every app's search uses
//! (commonty_app_device::shelf), by what is in each file, so that a file
//! renamed or moved is not read again. They are read behind the window, one
//! file at a time, the newest first, and only while nothing else is under way
use crate::APP;
use commonty_app_device::device::Device;
use commonty_app_device::files::{shown, Shown};
use commonty_app_device::hooks::Said;
use commonty_app_device::shelf::{self, Kept, Shelf, Shelved};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_storage::client::Client;
use commonty_words::{Kind, Query};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// a larger file is found by its name alone
const LARGEST: u64 = 64 << 20;
/// kept of one file's text
const LONGEST: usize = 4 << 20;
/// and of all of them, as they are kept: the oldest files are found by name
const MOST: u64 = 1 << 30;
/// texts held before they are written, and how long
const TOGETHER: usize = 1 << 20;
const HELD: Duration = Duration::from_secs(5);
/// results shown
const SHOWN: usize = 200;
/// files in a row that no box gave: the rest waits for the next sync
const AWAY: usize = 3;
/// waited before a file while others are sent
const WAITS: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 30 });
const REST: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 2_000 });

struct Files;

impl Shelved for Files {
    const APP: &'static str = APP;
    const FOLDER: &'static str = "files-search";
    const SEALED: &'static str = "commonty files search 1";
}

/// What a file's text is kept under: what is in it, and how it is read. When
/// a reader learns to read more, its number goes up and its files are read again
fn id_of(f: &Shown, kind: Kind) -> Arc<str> {
    let how = match kind {
        Kind::Text => "text1",
        Kind::Pdf => "pdf1",
        Kind::Word => "word1",
        Kind::Excel => "excel1",
        Kind::OpenText => "odt1",
        Kind::OpenSheets => "ods1",
    };
    format!("{} {how}", hex::encode(f.content)).into()
}

/// The files there are to search, by the id of their text, the newest first
struct Listed {
    all: Vec<(Arc<str>, Kind, Shown)>,
    by_id: HashMap<Arc<str>, Vec<usize>>,
}

/// The list last made, and the copy of storage it was made from
#[derive(Default)]
struct List(Option<(Weak<Client>, Arc<Listed>)>);

impl OfSitting for List {
    const APP: &'static str = APP;
}

fn listed(s: &Sitting) -> Result<Arc<Listed>, String> {
    let c = s.device().read_copy()?;
    let last = s.memory(|l: &mut List| l.0.as_ref().filter(|(of, _)| of.as_ptr() == Arc::as_ptr(&c)).map(|(_, l)| l.clone())).ok_or("locked")?;
    if let Some(l) = last {
        return Ok(l);
    }
    let mut all: Vec<_> = shown(&c).into_iter().filter_map(|f| {
        let kind = commonty_words::kind(&f.name)?;
        Some((id_of(&f, kind), kind, f))
    }).collect();
    all.sort_by_key(|(_, _, f)| std::cmp::Reverse(f.time));
    let mut by_id: HashMap<Arc<str>, Vec<usize>> = HashMap::new();
    for (n, (id, ..)) in all.iter().enumerate() {
        by_id.entry(id.clone()).or_default().push(n);
    }
    let l = Arc::new(Listed { all, by_id });
    s.memory(|m: &mut List| m.0 = Some((Arc::downgrade(&c), l.clone()))).ok_or("locked")?;
    Ok(l)
}

/// What is read behind the window in this sitting
#[derive(Default)]
struct Reading {
    going: bool,
    again: bool,
    left: usize,
    // could not be read: not again in this sitting
    not: HashSet<Arc<str>>,
    // their texts here are damaged: read again
    lost: HashSet<Arc<str>>,
}

impl OfSitting for Reading {
    const APP: &'static str = APP;
}

/// The files changed, or may have: what the search has not is read behind the
/// window, and what is gone goes
pub(crate) fn look(d: &Device) {
    let Some(s) = d.this_sitting() else { return };
    let begin = s.memory(|r: &mut Reading| {
        r.again = true;
        !std::mem::replace(&mut r.going, true)
    });
    if begin != Some(true) {
        return;
    }
    let begun = d.behind(APP, |s| {
        rest(s, REST);
        while s.memory(|r: &mut Reading| {
            r.going = std::mem::take(&mut r.again);
            r.going
        }) == Some(true) {
            if let Err(e) = pass(s) {
                eprintln!("files: what the search reads waits: {e}");
            }
            // the pictures after the texts, and only while nothing came meanwhile
            let again = || s.memory(|r: &mut Reading| r.again) != Some(false);
            if let Err(e) = crate::pictures::pass(s, &again) {
                if s.now() {
                    eprintln!("files: the pictures wait: {e}");
                }
            }
        }
    });
    if !begun {
        s.memory(|r: &mut Reading| r.going = false);
    }
}

// asleep, but no longer than the sitting
pub(crate) fn rest(s: &Sitting, long: Duration) {
    let until = Instant::now() + long;
    while s.now() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        std::thread::sleep(left.min(Duration::from_millis(200)));
    }
}

// a phone reads what it holds: the rest would be its owner's data and battery
pub(crate) const FETCHES: bool = !cfg!(any(target_os = "android", target_os = "ios"));

fn pass(s: &Sitting) -> Result<(), String> {
    let d = s.device();
    let list = listed(s)?;
    let lost = s.memory(|r: &mut Reading| std::mem::take(&mut r.lost)).ok_or("locked")?;
    shelf::tidy::<Files>(d, &|id| !list.by_id.contains_key(id) || lost.contains(id));
    let Some(shelf) = shelf::of::<Files>(d) else { return Err("no place for the texts".into()) };
    let mut seen = HashSet::new();
    let due: Vec<_> = s.memory(|r: &mut Reading| {
        list.all.iter().filter(|(id, _, f)| f.size <= LARGEST && !shelf.has(id) && !r.not.contains(id) && seen.insert(id.clone())).collect()
    }).ok_or("locked")?;
    let (mut held, mut bytes, mut since, mut away) = (Vec::new(), 0, Instant::now(), 0);
    let keep = |held: &mut Vec<Kept>, bytes: &mut usize| {
        shelf::add::<Files>(d, std::mem::take(held));
        *bytes = 0;
    };
    for (n, (id, kind, f)) in due.iter().enumerate() {
        // a file changed or another came: from the newest again, once what
        // was read is kept
        let left = due.len() - n;
        if s.memory(|r: &mut Reading| {
            r.left = left;
            r.again
        }).ok_or("locked")? {
            break;
        }
        // files on their way go before; a box that is away holds them up for
        // hours, and this only for so long
        let waits = Instant::now();
        while (d.taking_in() || d.uploading()) && s.now() && waits.elapsed() < WAITS {
            keep(&mut held, &mut bytes);
            rest(s, Duration::from_secs(1));
        }
        if shelf::of::<Files>(d).is_none_or(|s| s.size() > MOST) {
            break;
        }
        let began = Instant::now();
        match text_of(s, *kind, f) {
            Ok(Some(t)) => {
                away = 0;
                bytes += t.text.len();
                held.push(Kept { id: id.clone(), text: t.text, whole: t.whole });
            }
            // not on this phone
            Ok(None) => continue,
            Err(e) => {
                s.memory(|r: &mut Reading| r.not.insert(id.clone())).ok_or("locked")?;
                away += 1;
                if away == AWAY {
                    // asked again after the next sync
                    s.memory(|r: &mut Reading| r.not.clear());
                    eprintln!("files: the search waits for the boxes: {e}");
                    break;
                }
            }
        }
        if bytes >= TOGETHER || since.elapsed() >= HELD {
            keep(&mut held, &mut bytes);
            since = Instant::now();
        }
        // as long as it took, and on the battery three times that: half of
        // one processor at most
        let slow = if commonty_power::on_battery(std::path::Path::new("/sys/class/power_supply")).is_some() { 3 } else { 1 };
        rest(s, if cfg!(test) { Duration::ZERO } else { (began.elapsed() * slow).min(Duration::from_secs(30)) });
    }
    keep(&mut held, &mut bytes);
    s.memory(|r: &mut Reading| r.left = 0);
    Ok(())
}

fn text_of(s: &Sitting, kind: Kind, f: &Shown) -> Result<Option<commonty_words::Text>, String> {
    let d = s.device();
    let c = d.read_copy()?;
    if !FETCHES && !c.is_here(&f.stored) {
        return Ok(None);
    }
    commonty_app_device::net::after_people();
    let b = commonty_app_device::plans::read(d, &f.stored, 0, f.size)?;
    // another version came while it was read: the next pass has it
    if b.len() as u64 != f.size || c.resolve(&f.stored).map(|v| v.content).ok() != Some(f.content) {
        return Err("it changed".into());
    }
    drop(c);
    let t = commonty_words::read(kind, &b, LONGEST, &|| s.now());
    if s.now() { Ok(Some(t)) } else { Err("locked".into()) }
}

/// The last search of this sitting: what it found, for one typed on from it
#[derive(Default)]
struct Last {
    // each search's number: one that is no longer the newest gives up
    asked: u64,
    query: Query,
    turn: u64,
    // looked through so many parts, and the texts that said it
    parts: usize,
    hits: HashSet<Arc<str>>,
}

impl OfSitting for Last {
    const APP: &'static str = APP;
}

type Hit = (usize, commonty_words::Found);

/// What a search of the texts found
#[derive(Default)]
pub(crate) struct Told {
    /// the newest first
    pub(crate) hits: Vec<(Shown, commonty_words::Found)>,
    /// how many there are
    pub(crate) n: usize,
    /// files still to be read
    pub(crate) left: usize,
    /// another search took its place
    pub(crate) old: bool,
}

/// The person's files that say every word of `typed`, in their text and their
/// name together, each with the line found; the newest first. Only what is
/// on this device is read: it is the same without a network
pub(crate) fn said(d: &Device, typed: &str, most: usize, ended: &(dyn Fn() -> bool + Sync)) -> Result<Told, String> {
    if typed.chars().count() > 200 {
        return Err("that search is too long".into());
    }
    let s = d.this_sitting().ok_or("locked")?;
    let query = Query::of(typed);
    let list = listed(&s)?;
    look(d);
    let left = s.memory(|r: &mut Reading| r.left).ok_or("locked")?;
    let Some(shelf) = shelf::of::<Files>(d).filter(|_| !query.is_empty()) else { return Ok(Told { left, ..Told::default() }) };
    let (mine, before) = s.memory(|l: &mut Last| {
        l.asked += 1;
        let on = l.turn == shelf.turn() && !l.query.is_empty() && l.query.widens(&query);
        (l.asked, on.then(|| (l.parts, l.hits.clone())))
    }).ok_or("locked")?;
    let newest = || s.memory(|l: &mut Last| l.asked) == Some(mine) && !ended();
    // a part none of whose texts said the shorter words is not opened again
    let parts: Vec<usize> = (0..shelf.parts()).filter(|n| before.as_ref().is_none_or(|(to, hits)| n >= to || shelf.ids_in(*n).any(|id| hits.contains(id)))).collect();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).div_ceil(2).clamp(1, 4);
    let (next, missed) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicBool::new(false));
    let work = || {
        let (mut found, mut said) = (Vec::new(), Vec::new());
        while let Some(part) = parts.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            if !newest() {
                break;
            }
            if in_part(&shelf, *part, &list, &query, &mut found, &mut said).is_none() {
                // written anew meanwhile, or damaged
                missed.store(true, std::sync::atomic::Ordering::Relaxed);
                if shelf::of::<Files>(d).is_some_and(|now| now.turn() == shelf.turn()) {
                    s.memory(|r: &mut Reading| r.lost.extend(shelf.ids_in(*part).cloned()));
                }
            }
        }
        (found, said)
    };
    let (mut found, mut hits): (Vec<Hit>, HashSet<Arc<str>>) = Default::default();
    std::thread::scope(|t| {
        let all: Vec<_> = (0..cores.min(parts.len())).map(|_| t.spawn(work)).collect();
        for one in all {
            let (f, h) = one.join().map_err(|_| "the search stopped")?;
            found.extend(f);
            hits.extend(h);
        }
        Ok::<_, String>(())
    })?;
    let missed = missed.into_inner();
    if missed && shelf::of::<Files>(d).is_some_and(|now| now.turn() != shelf.turn()) && newest() {
        return said(d, typed, most, ended);
    }
    if missed {
        look(d);
    }
    let over = ended();
    let kept = s.memory(|l: &mut Last| {
        if l.asked != mine || over {
            return false;
        }
        (l.query, l.turn, l.parts, l.hits) = (query, shelf.turn(), shelf.parts(), hits);
        true
    }).ok_or("locked")?;
    if !kept {
        // typed on meanwhile: nobody waits for this one
        return Ok(Told { left, old: true, ..Told::default() });
    }
    found.sort_by_key(|(n, _)| *n);
    let n = found.len();
    let hits = found.into_iter().take(most).map(|(n, f)| (list.all[n].2.clone(), f)).collect();
    Ok(Told { hits, n, left, old: false })
}

/// The same for Files' own page
pub fn search(d: &Device, typed: &str) -> Result<Value, String> {
    let told = said(d, typed, SHOWN, &|| false)?;
    if told.old {
        return Ok(json!({ "hits": [], "left": told.left, "old": true }));
    }
    let known = told.hits.iter().map(|(f, _)| f.name.as_str()).collect();
    let s = d.this_sitting().ok_or("locked")?;
    let like = if Query::of(typed).is_empty() { Vec::new() } else { crate::pictures::like(&s, typed, &known) };
    let mut hits: Vec<Value> = told.hits.iter().map(|(file, f)| {
        json!({ "name": file.name, "size": file.size, "time": file.time, "line": f.line, "number": f.number, "page": f.page, "sheet": f.sheet, "row": f.row })
    }).collect();
    // what only looks like the words is last, and has no line
    let more = told.n > SHOWN || hits.len() + like.len() > SHOWN;
    let room = SHOWN.saturating_sub(hits.len());
    hits.extend(like.iter().take(room).map(|f| json!({ "name": f.name, "size": f.size, "time": f.time })));
    Ok(json!({ "hits": hits, "more": more, "left": told.left }))
}

fn in_part(shelf: &Shelf, part: usize, list: &Listed, query: &Query, found: &mut Vec<Hit>, said: &mut Vec<Arc<str>>) -> Option<()> {
    shelf.each(part, &mut |id, text| {
        let mut any = false;
        for n in list.by_id.get(id).into_iter().flatten() {
            let needed = query.without(&list.all[*n].2.name.to_lowercase());
            if let Some(f) = commonty_words::find(text, &needed, query) {
                found.push((*n, f));
                any = true;
            }
        }
        if any {
            said.push(id.clone());
        }
    })
}

/// The files' texts, for a question asked of them (hooks.rs, `texts`): those
/// read here so far, the last read first
pub(crate) fn texts(d: &Device, wanted: Option<&HashSet<String>>, take: &mut dyn FnMut(Said<'_>) -> bool) -> Result<(), String> {
    let s = d.this_sitting().ok_or("locked")?;
    let list = listed(&s)?;
    let Some(shelf) = shelf::of::<Files>(d) else { return Ok(()) };
    // one text of several files goes by the newest one's name
    let of = |id: &Arc<str>| list.by_id.get(id).and_then(|all| all.iter().map(|n| &list.all[*n].2).find(|f| wanted.is_none_or(|w| w.contains(&f.name))));
    for part in (0..shelf.parts()).rev() {
        if !shelf.ids_in(part).any(|id| of(id).is_some()) {
            continue;
        }
        let mut on = true;
        shelf.each(part, &mut |id, text| {
            if let Some(f) = of(id).filter(|_| on) {
                let title = f.name.rsplit('/').next().unwrap_or(&f.name);
                on = take(Said { id: &f.name, title, text: &commonty_words::written(text) });
            }
        });
        if !on {
            break;
        }
    }
    Ok(())
}

// (the device's test helpers are there on Unix only)
#[cfg(all(test, unix))]
mod tests;
