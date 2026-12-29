//! Excel files changed (docs/design/sheets-edit.md): those open are held in
//! the sitting's memory, so that a lock drops every one. The window names a
//! file once, to open it; what is saved goes to that file and nowhere else, as
//! its next version, with the one before kept, under the name it has by then
use crate::kept::{self, Journal, Line, Typing};
use crate::APP;
use commonty_app_device::device::Device;
use commonty_app_device::files::{free_name, Dress, Sheet};
use commonty_app_device::sitting::OfSitting;
use base64::Engine;
use commonty_sheets::{Across, Area, Book, Borders, Changed, Chart, Colour, Filter, Keep, Kind, Merge, Line as Drawn, Lines, Look, Made, Numbers, Order, Place, Seek, Size, Tab, Value as Holds};
use commonty_storage::client::{parse_version, show_version};
use commonty_storage::VersionId;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// open at once: the window has one, and closes it; past this the oldest goes
const OPEN: usize = 8;
/// as much as the page shows (shared/file/shows.js)
const LARGEST: usize = 64 << 20;

struct One {
    name: String,
    /// the name the window has for it
    shown: String,
    /// the version that was read: a save goes on top of it, or beside what replaced it
    base: Option<VersionId>,
    book: Book,
    /// what is done and not saved, on the disk (kept.rs)
    journal: Journal,
}

#[derive(Default)]
struct Open {
    last: u64,
    books: BTreeMap<u64, Arc<Mutex<One>>>,
    /// who changes the list of files with something not saved (kept.rs)
    listing: Arc<Mutex<()>>,
}
impl OfSitting for Open {
    const APP: &'static str = APP;
}

fn memory<R>(d: &Device, f: impl FnOnce(&mut Open) -> R) -> Result<R, String> {
    d.this_sitting().and_then(|s| s.memory(f)).ok_or_else(|| "locked".into())
}

pub(crate) fn listing(d: &Device) -> Result<Arc<Mutex<()>>, String> {
    memory(d, |o| o.listing.clone())
}

/// What the window asks of a spreadsheet
pub fn sheet(d: &Device, ask: &Sheet) -> Result<Value, String> {
    d.unlocked_here()?;
    match ask {
        Sheet::Open { name, sum } => open(d, name, *sum),
        Sheet::Close { session } => memory(d, |o| o.books.remove(session)).map(|_| Value::Null),
        Sheet::Save { session } => with(d, *session, |one| save(d, one)),
        Sheet::Kept { name } => Ok(json!(kept::any(d, &placed(d, name)?.0)?)),
        Sheet::Discard { session } => with(d, *session, |one| one.journal.let_go(d).map(|()| Value::Null)),
        Sheet::Typing { session, sheet, row, column, text } => with(d, *session, |one| {
            let typing = text.as_ref().map(|text| Typing { sheet: sheet.clone(), row: *row, column: *column, text: text.clone() });
            Ok(json!({ "unkept": one.journal.typed(d, typing).err() }))
        }),
        Sheet::Look { session, .. } | Sheet::Set { session, .. } | Sheet::Copy { session, .. } | Sheet::Paste { session, .. } | Sheet::Fill { session, .. } | Sheet::Series { session, .. } | Sheet::Find { session, .. } | Sheet::Replace { session, .. } | Sheet::Dress { session, .. } | Sheet::Lines { session, .. } | Sheet::Sort { session, .. } | Sheet::Filtering { session, .. } | Sheet::Filter { session, .. } | Sheet::Size { session, .. } | Sheet::Add { session, .. } | Sheet::Rename { session, .. } | Sheet::Move { session, .. } | Sheet::Delete { session, .. } | Sheet::Merge { session, .. } | Sheet::Freeze { session, .. } | Sheet::Chart { session, .. } | Sheet::ChartPut { session, .. } | Sheet::ChartDelete { session, .. } | Sheet::ChartTitle { session, .. } | Sheet::ChartKind { session, .. } | Sheet::Note { session, .. } | Sheet::Undo { session } | Sheet::Redo { session } => with(d, *session, |one| {
            let mut out = of_book(&mut one.book, ask)?;
            if changes(ask) {
                one.journal.add(&Line::Did(ask.clone()));
                // (the change is made: a disk that is full takes nothing back)
                if let Err(why) = if matches!(ask, Sheet::Copy { .. }) { Ok(()) } else { one.journal.keep(d, one.book.unsaved()) } {
                    out["unkept"] = json!(why);
                }
            }
            Ok(out)
        }),
    }
}

// whether it is done again when the file is opened next, a copy for the paste after it
fn changes(ask: &Sheet) -> bool {
    !matches!(ask, Sheet::Look { .. } | Sheet::Find { .. } | Sheet::Filtering { .. })
}

/// What is asked of a book alone, whatever file it came from
pub fn of_book(book: &mut Book, ask: &Sheet) -> Result<Value, String> {
    let changed = match ask {
        Sheet::Look { sheet, row, column, order, now, .. } => {
            let said = book.said(place(book, sheet)?, *row, *column, order_of(order)?, *now);
            return Ok(json!({ "text": said.text, "fixed": said.fixed.map(|f| f.0), "style": said.style }));
        }
        Sheet::Set { sheet, cells, order, now, .. } => book.set(place(book, sheet)?, cells, order_of(order)?, *now).map_err(|e| e.0)?,
        Sheet::Copy { sheet, area, cut, .. } => {
            book.copy(place(book, sheet)?, area_of(area), *cut).map_err(|e| e.0)?;
            return Ok(Value::Null);
        }
        Sheet::Paste { sheet, area, now, .. } => book.paste(place(book, sheet)?, area_of(area), *now).map_err(|e| e.0)?,
        Sheet::Fill { sheet, area, across, now, .. } => book.fill(place(book, sheet)?, area_of(area), *across, *now).map_err(|e| e.0)?,
        Sheet::Series { sheet, area, to, other, now, .. } => {
            let (changed, a) = book.series(place(book, sheet)?, area_of(area), to.as_ref().map(area_of), *other, *now).map_err(|e| e.0)?;
            let mut out = told(book, &changed);
            out["area"] = json!([a.top, a.left, a.bottom, a.right]);
            return Ok(out);
        }
        Sheet::Find { sheet, what, case, whole, order, now, .. } => {
            let seek = Seek { what: what.clone(), case: *case, whole: *whole };
            let (cells, more) = book.find(place(book, sheet)?, &seek, order_of(order)?, *now).map_err(|e| e.0)?;
            return Ok(json!({ "cells": cells, "more": more }));
        }
        Sheet::Replace { sheet, cells, what, with, case, whole, order, now, .. } => {
            let seek = Seek { what: what.clone(), case: *case, whole: *whole };
            let (changed, n, left) = book.replace(place(book, sheet)?, cells, &seek, with, order_of(order)?, *now).map_err(|e| e.0)?;
            let mut out = told(book, &changed);
            out["replaced"] = json!([n, left]);
            return Ok(out);
        }
        Sheet::Dress { sheet, area, look, now, .. } => {
            let (look, numbers, borders) = look_of(look)?;
            book.dress(place(book, sheet)?, area_of(area), look, numbers, borders, *now).map_err(|e| e.0)?
        }
        Sheet::Lines { sheet, columns, at, count, gone, now, .. } => book.lines(Lines { sheet: place(book, sheet)?, columns: *columns, at: *at, count: *count, gone: *gone }, *now).map_err(|e| e.0)?,
        Sheet::Sort { sheet, area, column, down, now, .. } => {
            let sheet = place(book, sheet)?;
            let meant = book.to_sort(sheet, area_of(area), *column).map_err(|e| e.0)?;
            book.sort(sheet, meant, *column, *down, *now).map_err(|e| e.0)?
        }
        Sheet::Filtering { sheet, area, column, .. } => {
            let a = book.to_filter(place(book, sheet)?, area_of(area), *column).map_err(|e| e.0)?;
            return Ok(json!({ "area": [a.top, a.left, a.bottom, a.right] }));
        }
        Sheet::Filter { sheet, area, column, keep, hidden, now, .. } => {
            let keep = keep.as_ref().map(|k| Keep { texts: k.texts.clone(), blank: k.blank, days: k.days.clone() });
            book.filter(&Filter { sheet: place(book, sheet)?, area: area_of(area), column: *column, keep, hidden: hidden.clone() }, *now).map_err(|e| e.0)?
        }
        Sheet::Size { sheet, columns, sizes, hidden, now, .. } => book.size(&Size { sheet: place(book, sheet)?, columns: *columns, sizes: sizes.clone(), hidden: *hidden }, *now).map_err(|e| e.0)?,
        Sheet::Add { sheet, now, .. } => tab(book, &Tab::Add { after: place(book, sheet)? }, *now)?,
        Sheet::Rename { sheet, name, now, .. } => tab(book, &Tab::Rename { sheet: place(book, sheet)?, name: name.clone() }, *now)?,
        Sheet::Move { sheet, before, now, .. } => tab(book, &Tab::Move { sheet: place(book, sheet)?, to: before.as_ref().map(|b| place(book, b)).transpose()? }, *now)?,
        Sheet::Delete { sheet, now, .. } => tab(book, &Tab::Delete { sheet: place(book, sheet)? }, *now)?,
        Sheet::Merge { sheet, area, how, now, .. } => {
            let how = match how.as_str() {
                "center" => Merge::Center,
                "one" => Merge::One,
                "rows" => Merge::Rows,
                "apart" => Merge::Apart,
                _ => return Err("no such way".into()),
            };
            let (changed, lost) = book.merge(place(book, sheet)?, area_of(area), how, *now).map_err(|e| e.0)?;
            let mut out = told(book, &changed);
            out["lost"] = json!(lost);
            return Ok(out);
        }
        Sheet::Freeze { sheet, rows, columns, now, .. } => book.freeze(place(book, sheet)?, *rows, *columns, *now).map_err(|e| e.0)?,
        Sheet::Chart { sheet, area, kind, place: at, now, .. } => {
            let what = Chart::Add { area: area_of(area), kind: kind_of(kind)?, place: corners(at)? };
            let (changed, made) = book.chart(place(book, sheet)?, &what, *now).map_err(|e| e.0)?;
            let mut out = told(book, &changed);
            out["chart"] = json!(made);
            return Ok(out);
        }
        Sheet::ChartPut { sheet, chart, place: at, now, .. } => book.chart(place(book, sheet)?, &Chart::Put { chart: chart.clone(), place: corners(at)? }, *now).map_err(|e| e.0)?.0,
        Sheet::ChartDelete { sheet, chart, now, .. } => book.chart(place(book, sheet)?, &Chart::Delete { chart: chart.clone() }, *now).map_err(|e| e.0)?.0,
        Sheet::ChartTitle { sheet, chart, text, now, .. } => book.chart(place(book, sheet)?, &Chart::Title { chart: chart.clone(), text: text.clone() }, *now).map_err(|e| e.0)?.0,
        Sheet::ChartKind { sheet, chart, kind, now, .. } => book.chart(place(book, sheet)?, &Chart::Kind { chart: chart.clone(), kind: kind_of(kind)? }, *now).map_err(|e| e.0)?.0,
        Sheet::Note { sheet, row, column, text, now, .. } => book.note(place(book, sheet)?, *row, *column, text, *now).map_err(|e| e.0)?,
        Sheet::Undo { .. } => book.undo(),
        Sheet::Redo { .. } => book.redo(),
        Sheet::Open { .. } | Sheet::Save { .. } | Sheet::Close { .. } | Sheet::Kept { .. } | Sheet::Typing { .. } | Sheet::Discard { .. } => return Err("not of a book".into()),
    };
    Ok(told(book, &changed))
}

fn open(d: &Device, name: &str, sum: u32) -> Result<Value, String> {
    // the version that is read, and first: one newer than it, come between or
    // still on its way, is kept beside the save (app/tauri/src/pdf.rs, open_file)
    let (at, base) = placed(d, name)?;
    let bytes = d.get_file(&at)?;
    if commonty_sheets::sum(&bytes) != sum {
        return Err("This file has changed since it was opened. Open it again to change it.".into());
    }
    if bytes.len() > LARGEST {
        return Err("This spreadsheet is too large to be changed here.".into());
    }
    // what was not saved when the app ended or was locked is done again
    let fresh = |bytes| Ok::<_, String>(One { shown: at.clone(), journal: Journal::new(&at, base), name: at.clone(), base, book: Book::open(bytes).map_err(|e| e.0)? });
    let (mut one, back) = match kept::find(d, &at)? {
        Some(found) => match again(d, &at, base, &bytes, found)? {
            Some(back) => back,
            // it stays where it is; what is done now is kept beside it
            None => (fresh(bytes)?, json!({ "waits": true })),
        },
        None => (fresh(bytes)?, Value::Null),
    };
    one.shown = name.into();
    let one = Arc::new(Mutex::new(one));
    memory(d, |o| {
        o.last += 1;
        o.books.insert(o.last, one);
        while o.books.len() > OPEN {
            o.books.pop_first();
        }
        json!({ "session": o.last, "back": back })
    })
}

/// An empty spreadsheet among the person's files. A name that is taken gets a
/// number: nothing is written over
pub fn new_sheet(d: &Device, name: &str) -> Result<Value, String> {
    d.unlocked_here()?;
    let name = if name.to_lowercase().ends_with(".xlsx") { name.to_string() } else { format!("{name}.xlsx") };
    let bytes = commonty_sheets::empty().map_err(|e| e.0)?;
    let made = d.by(APP).with_client_mut(|c| {
        let made = free_name(c, &name);
        let at = d.place(c, &made)?;
        c.put(&at, &bytes).map_err(|e| d.write_failed(e))?;
        Ok(made)
    })?;
    // `name` is what is opened, `names` what what still waits goes by (screens/files/store.js)
    Ok(json!({ "name": made, "names": [made] }))
}

// where the file is that the window has under this name, and its version
fn placed(d: &Device, name: &str) -> Result<(String, Option<VersionId>), String> {
    let c = d.read_copy()?;
    Ok(match c.resolve(name) {
        Ok(v) => (name.to_string(), (v.path == name.as_bytes()).then_some(v.id)),
        // renamed since the window drew it: what was there last, where it is now
        Err(_) => c.versions_of(name).iter().filter(|v| !v.deleted).max_by_key(|v| (v.time, v.id)).map_or((name.to_string(), None), |v| c.followed(name, v.id)),
    })
}

// The steps kept, on the version they were made on: so each does what it did.
// Where that is gone for good, those since the last save on what is there now,
// which the person is told. None where it is only out of reach: nothing is changed
fn again(d: &Device, name: &str, now: Option<VersionId>, bytes: &[u8], found: kept::Found) -> Result<Option<(One, Value)>, String> {
    let follow = |name: &str, base: Option<VersionId>| -> Result<_, String> { Ok(match base {
        Some(b) => d.read_copy()?.followed(name, b),
        None => (name.to_string(), None),
    }) };
    // (renamed and else as it was, its bytes are those that are there)
    let same = found.lines.is_empty() || now.is_some() && follow(&found.name, found.base)?.1 == now;
    let first = match found.base.filter(|_| !same).map(|v| version(d, &found.name, v)).transpose()? {
        Some(Old::Away) => return Ok(None),
        Some(Old::Here(b)) => Some(b),
        Some(Old::Gone) | None => None,
    };
    let moved = !same && first.is_none();
    // where what the file is based on was, and which version that is
    let (mut at, mut base) = if moved { (name.to_string(), now) } else { (found.name.clone(), found.base) };
    let mut lines = &found.lines[..];
    if moved {
        lines = &lines[lines.iter().rposition(|l| matches!(l, Line::Saved(..))).map_or(0, |i| i + 1)..];
    }
    let mut done = 0;
    let mut book = Book::open(first.unwrap_or_else(|| bytes.to_vec())).map_err(|e| e.0)?;
    let mut short = found.short;
    for line in lines {
        match line {
            Line::Did(ask) if changes(ask) && of_book(&mut book, ask).is_ok() => {}
            Line::Saved(n, v) => {
                book.kept(book.mark());
                (at, base) = (n.clone(), parse_version(v).or(base));
            }
            // nothing after it is what it was then
            Line::Did(_) => { short = true; break }
        }
        done += 1;
    }
    let mut journal = if moved { Journal::new(&at, base) } else { Journal::again(&found, done) };
    if moved {
        lines[..done].iter().for_each(|l| journal.add(l));
    }
    if !(same && base.is_none()) {
        base = follow(&at, base)?.1;
    }
    // it was saved, and the app ended before it could say so
    if base != now && book.unsaved() && book.save().is_ok_and(|b| b == bytes) {
        book.kept(book.mark());
        base = now;
        journal.add(&Line::Saved(name.into(), now.as_ref().map(show_version).unwrap_or_default()));
    }
    let unkept = if moved {
        let kept = journal.keep(d, book.unsaved()).and_then(|()| found.typing.as_ref().map_or(Ok(()), |t| journal.typed(d, Some(t.clone()))));
        // the old ones go once the new ones are on the disk, and not before
        if kept.is_ok() && (&found.name, found.base) != (&at, now) {
            kept::drop_of(d, &found.name, found.base)?;
        }
        kept.err()
    } else {
        journal.stands(d, book.unsaved(), short, found.typing.clone()).err()
    };
    let mut back = back(&book, json!(found.typing));
    back["short"] = json!(short);
    back["moved"] = json!(moved);
    back["beside"] = json!(base != now);
    back["unkept"] = json!(unkept);
    Ok(Some((One { name: name.into(), shown: name.into(), base, book, journal }, back)))
}

/// What a page is told of a book that comes back not saved, and of the cell
/// that was being typed in
pub fn back(book: &Book, typing: Value) -> Value {
    let mut out = told(book, &book.shown());
    // (typed in a cell alone: the page has the rest)
    if !book.unsaved() && !out["undo"].as_bool().unwrap_or(false) {
        out["file"] = Value::Null;
    }
    out["typing"] = typing;
    out
}

enum Old {
    Here(Vec<u8>),
    /// let go of, or none that is known: it won't be had again
    Gone,
    /// on no box that answers now
    Away,
}

fn version(d: &Device, name: &str, id: VersionId) -> Result<Old, String> {
    let (c, name) = (d.read_copy()?, name.to_string());
    let Some(v) = c.versions_of(&name).into_iter().find(|v| v.id == id && !c.is_forgotten(id)) else { return Ok(Old::Gone) };
    // (a file on no box that answers is not waited for)
    Ok(commonty_app_device::reads::within(commonty_app_device::reads::READ_DEADLINE, move || c.read_version(&v).map_err(|e| e.to_string())).map_or(Old::Away, Old::Here))
}

// one of those open, worked on outside the sitting's memory
fn with(d: &Device, session: u64, f: impl FnOnce(&mut One) -> Result<Value, String>) -> Result<Value, String> {
    let one = memory(d, |o| o.books.get(&session).cloned())?.ok_or("This spreadsheet is not open.")?;
    // one that ended the app's work half way is not gone on with
    let mut one = one.lock().map_err(|_| "This spreadsheet can't be changed any more. Open it again.")?;
    f(&mut one)
}

fn tab(book: &mut Book, what: &Tab, now: f64) -> Result<Changed, String> {
    book.tab(what, now).map_err(|e| e.0.into())
}
fn place(book: &Book, sheet: &str) -> Result<usize, String> {
    book.sheet(sheet).ok_or_else(|| "This sheet can't be changed here.".into())
}
fn area_of([top, left, bottom, right]: &[u32; 4]) -> Area {
    Area { top: *top, left: *left, bottom: *bottom, right: *right }
}
fn kind_of(s: &str) -> Result<Kind, String> {
    Ok(match s {
        "columns" => Kind::Columns,
        "bars" => Kind::Bars,
        "lines" => Kind::Lines,
        "areas" => Kind::Areas,
        "pie" => Kind::Pie,
        "ring" => Kind::Ring,
        "dots" => Kind::Dots,
        _ => return Err("no such chart".into()),
    })
}
fn corners(of: &[f64; 8]) -> Result<Place, String> {
    let whole = |n: f64| if n.fract() == 0.0 && (0.0..=1_048_576.0).contains(&n) { Ok(n as u32) } else { Err("no such place".to_string()) };
    let one = |i: usize| Ok::<_, String>((whole(of[i])?, of[i + 1], whole(of[i + 2])?, of[i + 3]));
    Ok(Place { from: one(0)?, to: one(4)? })
}
fn colour_of(s: &str) -> Result<Option<Colour>, String> {
    let digits = s.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()));
    match digits.and_then(|d| u32::from_str_radix(d, 16).ok()) {
        Some(n) => Ok(Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])),
        None if s.is_empty() => Ok(None),
        None => Err("no such colour".into()),
    }
}
fn look_of(d: &Dress) -> Result<(Look, Option<Numbers>, Option<Borders>), String> {
    let across = match d.across.as_deref() {
        None => None,
        Some("") => Some(None),
        Some("left") => Some(Some(Across::Left)),
        Some("center") => Some(Some(Across::Center)),
        Some("right") => Some(Some(Across::Right)),
        Some(_) => return Err("no such side".into()),
    };
    let numbers = d.numbers.as_deref().map(|n| match n {
        "general" => Ok(Numbers::General),
        "number" => Ok(Numbers::Number),
        "percent" => Ok(Numbers::Percent),
        "dollars" => Ok(Numbers::Dollars),
        "euros" => Ok(Numbers::Euros),
        "pounds" => Ok(Numbers::Pounds),
        "date" => Ok(Numbers::Date),
        "time" => Ok(Numbers::Time),
        "text" => Ok(Numbers::Text),
        "more" => Ok(Numbers::More),
        "fewer" => Ok(Numbers::Fewer),
        _ => Err("no such format".to_string()),
    }).transpose()?;
    let borders = d.borders.as_deref().map(|b| match b {
        "none" => Ok(Borders::None),
        "all" => Ok(Borders::All),
        "outside" => Ok(Borders::Outside),
        "thick" => Ok(Borders::Thick),
        "left" => Ok(Borders::Left),
        "right" => Ok(Borders::Right),
        "top" => Ok(Borders::Top),
        "bottom" => Ok(Borders::Bottom),
        _ => Err("no such lines".to_string()),
    }).transpose()?;
    // (what is no size becomes none that can be)
    let size = d.size.map(|n| (n * 2.0).round().clamp(0.0, 9999.0) as u16);
    let colour = |c: &Option<String>| c.as_deref().map(colour_of).transpose();
    Ok((Look { bold: d.bold, italic: d.italic, under: d.under, colour: colour(&d.colour)?, ground: colour(&d.ground)?, across, size, ..Look::default() }, numbers, borders))
}
// a style the page does not know yet: which one it is like, and what is
// another in it, null for what was taken off
fn made(m: &Made) -> Value {
    let (l, mut out) = (&m.look, serde_json::Map::new());
    for (name, on) in [("bold", l.bold), ("italic", l.italic), ("under", l.under)] {
        out.extend(on.map(|on| (name.to_string(), json!(on))));
    }
    for (name, c) in [("colour", l.colour), ("ground", l.ground)] {
        out.extend(c.map(|c| (name.to_string(), json!(c.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))))));
    }
    out.extend(l.across.map(|a| ("across".to_string(), json!(a.map(Across::name)))));
    out.extend(l.size.map(|n| ("size".to_string(), json!(f64::from(n) / 2.0))));
    // as the page draws a line: how wide, which, its color
    for (side, e) in ["left", "right", "top", "bottom"].into_iter().zip(l.edges) {
        out.extend(e.map(|e| (side.to_string(), json!(e.map(|l| json!([if l == Drawn::Thin { 1 } else { 2 }, "solid", "#000000"]))))));
    }
    out.extend(l.format.map(|id| ("format".to_string(), json!(id))));
    out.extend(m.code.as_ref().map(|c| ("code".to_string(), json!(c))));
    json!([m.style, m.like, out])
}
fn order_of(s: &str) -> Result<Order, String> {
    match s {
        "mdy" => Ok(Order::Mdy),
        "dmy" => Ok(Order::Dmy),
        "ymd" => Ok(Order::Ymd),
        _ => Err("no such order".into()),
    }
}

// each cell as [row, column, what it holds, style, 1 where it is out of date
// and 2 where it shows what was last saved],
// by the name of its sheet: a change may reach hundreds of thousands
fn told(book: &Book, c: &Changed) -> Value {
    let mut sheets: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    for x in &c.cells {
        let holds = match &x.value {
            Holds::Empty => Value::Null,
            Holds::Number(n) => json!(n),
            Holds::Text(s) => json!(s),
            Holds::Bool(b) => json!(b),
            Holds::Error(s) => json!({ "error": s }),
        };
        sheets.entry(book.sheet_name(x.sheet)).or_default().push(json!([x.row, x.column, holds, x.style, u8::from(x.stale) + u8::from(x.kept)]));
    }
    // (the file to be shown anew, once rows, columns or sheets came or went)
    let file = c.file.as_ref().map(|b| base64::engine::general_purpose::STANDARD.encode(b));
    json!({ "file": file, "at": c.at.map(|(s, r, k)| json!([book.sheet_name(s), r, k])), "sheets": sheets, "styles": c.styles.iter().map(made).collect::<Vec<_>>(), "undo": c.undo, "redo": c.redo, "unsaved": c.unsaved, "stale": c.stale, "kept": c.kept })
}

/// The file as its next version: made and read back first, then given to
/// storage. `beside`: another device had changed it meanwhile, and both are
/// kept; `named`: its new name, where it was renamed since the window last heard
fn save(d: &Device, one: &mut One) -> Result<Value, String> {
    let bytes = one.book.save().map_err(|e| e.0)?;
    let (name, version, beside) = d.by(APP).with_client_mut(|c| {
        let (name, base) = one.base.map_or_else(|| (one.name.clone(), None), |b| c.followed(&one.name, b));
        let beside = c.heads_of(&name).first().map(|v| v.id) != base;
        let v = c.put_on(&name, &bytes, base).map_err(|e| d.write_failed(e))?;
        Ok((name, v, beside))
    })?;
    let named = (name != one.shown).then(|| name.clone());
    (one.name, one.shown, one.base) = (name.clone(), name, Some(version));
    let mark = one.book.mark();
    one.book.kept(mark);
    one.journal.add(&Line::Saved(one.name.clone(), show_version(&version)));
    // (left there it is found to be saved when the file is opened next)
    if let Err(e) = one.journal.let_go(d) {
        eprintln!("files: changes that are saved stay on this disk: {e}");
    }
    let mut out = json!({ "beside": beside });
    if let Some(n) = named {
        out["named"] = json!(n);
    }
    Ok(out)
}

// the device they run on is made on Unix alone, as for the other tests here
#[cfg(all(test, unix))]
mod kept_tests;
#[cfg(all(test, unix))]
mod tests;
