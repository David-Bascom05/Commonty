//! Excel files changed (docs/design/sheets-edit.md): those open are held in
//! the sitting's memory, so that a lock drops every one. The window names a
//! file once, to open it; what is saved goes to that file and nowhere else, as
//! its next version, with the one before kept, under the name it has by then
use crate::APP;
use commonty_app_device::device::Device;
use commonty_app_device::files::Sheet;
use commonty_app_device::sitting::OfSitting;
use commonty_sheets::{Area, Book, Changed, Order, Value as Holds};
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
        Sheet::Look { session, .. } | Sheet::Set { session, .. } | Sheet::Copy { session, .. } | Sheet::Paste { session, .. } | Sheet::Fill { session, .. } | Sheet::Undo { session } | Sheet::Redo { session } => with(d, *session, |one| of_book(&mut one.book, ask)),
    }
}

/// What is asked of a book alone, whatever file it came from
pub fn of_book(book: &mut Book, ask: &Sheet) -> Result<Value, String> {
    let changed = match ask {
        Sheet::Look { sheet, row, column, order, now, .. } => {
            let said = book.said(place(book, sheet)?, *row, *column, order_of(order)?, *now);
            return Ok(json!({ "text": said.text, "fixed": said.fixed.map(|f| f.0) }));
        }
        Sheet::Set { sheet, cells, order, now, .. } => book.set(place(book, sheet)?, cells, order_of(order)?, *now).map_err(|e| e.0)?,
        Sheet::Copy { sheet, area, cut, .. } => {
            book.copy(place(book, sheet)?, area_of(area), *cut).map_err(|e| e.0)?;
            return Ok(Value::Null);
        }
        Sheet::Paste { sheet, area, now, .. } => book.paste(place(book, sheet)?, area_of(area), *now).map_err(|e| e.0)?,
        Sheet::Fill { sheet, area, across, now, .. } => book.fill(place(book, sheet)?, area_of(area), *across, *now).map_err(|e| e.0)?,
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
    json!({ "at": c.at.map(|(s, r, k)| json!([book.sheet_name(s), r, k])), "sheets": sheets, "styles": c.styles, "undo": c.undo, "redo": c.redo, "unsaved": c.unsaved, "stale": c.stale, "kept": c.kept })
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
