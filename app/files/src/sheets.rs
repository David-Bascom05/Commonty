//! Excel files changed (docs/design/sheets-edit.md): those open are held in
//! the sitting's memory, so that a lock drops every one. The window names a
//! file once, to open it; what is saved goes to that file and nowhere else, as
//! its next version, with the one before kept, under the name it has by then
use crate::APP;
use commonty_app_device::device::Device;
use commonty_app_device::files::{Dress, Sheet};
use commonty_app_device::sitting::OfSitting;
use base64::Engine;
use commonty_sheets::{Across, Area, Book, Changed, Colour, Filter, Keep, Lines, Look, Made, Numbers, Order, Seek, Size, Value as Holds};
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
}

#[derive(Default)]
struct Open {
    last: u64,
    books: BTreeMap<u64, Arc<Mutex<One>>>,
}
impl OfSitting for Open {
    const APP: &'static str = APP;
}

fn memory<R>(d: &Device, f: impl FnOnce(&mut Open) -> R) -> Result<R, String> {
    d.this_sitting().and_then(|s| s.memory(f)).ok_or_else(|| "locked".into())
}

/// What the window asks of a spreadsheet
pub fn sheet(d: &Device, ask: &Sheet) -> Result<Value, String> {
    d.unlocked_here()?;
    match ask {
        Sheet::Open { name, sum } => open(d, name, *sum),
        Sheet::Close { session } => memory(d, |o| o.books.remove(session)).map(|_| Value::Null),
        Sheet::Save { session } => with(d, *session, |one| save(d, one)),
        Sheet::Look { session, .. } | Sheet::Set { session, .. } | Sheet::Copy { session, .. } | Sheet::Paste { session, .. } | Sheet::Fill { session, .. } | Sheet::Series { session, .. } | Sheet::Find { session, .. } | Sheet::Replace { session, .. } | Sheet::Dress { session, .. } | Sheet::Lines { session, .. } | Sheet::Sort { session, .. } | Sheet::Filtering { session, .. } | Sheet::Filter { session, .. } | Sheet::Size { session, .. } | Sheet::Undo { session } | Sheet::Redo { session } => with(d, *session, |one| of_book(&mut one.book, ask)),
    }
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
        Sheet::Dress { sheet, area, look, .. } => {
            let (look, numbers) = look_of(look)?;
            book.dress(place(book, sheet)?, area_of(area), look, numbers).map_err(|e| e.0)?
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
        Sheet::Undo { .. } => book.undo(),
        Sheet::Redo { .. } => book.redo(),
        Sheet::Open { .. } | Sheet::Save { .. } | Sheet::Close { .. } => return Err("not of a book".into()),
    };
    Ok(told(book, &changed))
}

fn open(d: &Device, name: &str, sum: u32) -> Result<Value, String> {
    // the version that is read, and first: one newer than it, come between or
    // still on its way, is kept beside the save (app/tauri/src/pdf.rs, open_file)
    let (at, base) = {
        let c = d.read_copy()?;
        match c.resolve(name) {
            Ok(v) => (name.to_string(), (v.path == name.as_bytes()).then_some(v.id)),
            // renamed since the window drew it: what was there last, where it is now
            Err(_) => c.versions_of(name).iter().filter(|v| !v.deleted).max_by_key(|v| (v.time, v.id)).map_or((name.to_string(), None), |v| c.followed(name, v.id)),
        }
    };
    let bytes = d.get_file(&at)?;
    if commonty_sheets::sum(&bytes) != sum {
        return Err("This file has changed since it was opened. Open it again to change it.".into());
    }
    if bytes.len() > LARGEST {
        return Err("This spreadsheet is too large to be changed here.".into());
    }
    let book = Book::open(bytes).map_err(|e| e.0)?;
    let one = Arc::new(Mutex::new(One { name: at, shown: name.into(), base, book }));
    memory(d, |o| {
        o.last += 1;
        o.books.insert(o.last, one);
        while o.books.len() > OPEN {
            o.books.pop_first();
        }
        json!({ "session": o.last })
    })
}

// one of those open, worked on outside the sitting's memory
fn with(d: &Device, session: u64, f: impl FnOnce(&mut One) -> Result<Value, String>) -> Result<Value, String> {
    let one = memory(d, |o| o.books.get(&session).cloned())?.ok_or("This spreadsheet is not open.")?;
    // one that ended the app's work half way is not gone on with
    let mut one = one.lock().map_err(|_| "This spreadsheet can't be changed any more. Open it again.")?;
    f(&mut one)
}

fn place(book: &Book, sheet: &str) -> Result<usize, String> {
    book.sheet(sheet).ok_or_else(|| "This sheet can't be changed here.".into())
}
fn area_of([top, left, bottom, right]: &[u32; 4]) -> Area {
    Area { top: *top, left: *left, bottom: *bottom, right: *right }
}
fn colour_of(s: &str) -> Result<Option<Colour>, String> {
    let digits = s.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()));
    match digits.and_then(|d| u32::from_str_radix(d, 16).ok()) {
        Some(n) => Ok(Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])),
        None if s.is_empty() => Ok(None),
        None => Err("no such colour".into()),
    }
}
fn look_of(d: &Dress) -> Result<(Look, Option<Numbers>), String> {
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
    let colour = |c: &Option<String>| c.as_deref().map(colour_of).transpose();
    Ok((Look { bold: d.bold, italic: d.italic, under: d.under, colour: colour(&d.colour)?, ground: colour(&d.ground)?, across, format: None }, numbers))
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
    // (the file to be shown anew, once rows or columns came or went)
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
    let mut out = json!({ "beside": beside });
    if let Some(n) = named {
        out["named"] = json!(n);
    }
    Ok(out)
}

// the device they run on is made on Unix alone, as for the other tests here
#[cfg(all(test, unix))]
mod tests;
