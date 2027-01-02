//! The PDF viewer in the window (docs/design/pdf.md, The viewer's door): what
//! `commonty-shared-pdf` holds of the PDFs open is held here in the device's
//! memory of the sitting, so that a lock drops every one, and each picture
//! is drawn on a thread of the sitting, off the window's thread.
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_shared_pdf::{Failure, Guests, Sessions, Viewer};
use commonty_storage::{Client, VersionId};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The PDFs open in this sitting
#[derive(Default)]
struct Open(Sessions, HashMap<u64, Kept>);

/// What an open PDF was read from. The window never names what is written: a
/// save goes to the person's own file it came from and nowhere else
#[derive(Clone)]
struct Kept {
    name: String,
    // the name the window has for it
    shown: String,
    // a file of the person's own: a mail's is only read
    own: bool,
    // the version that was read: a save goes on top of it, or beside what replaced it
    base: Option<VersionId>,
    // the redacted PDF, made and not written yet
    redacted: Option<Arc<Vec<u8>>>,
}

impl OfSitting for Open {
    const APP: &'static str = "pdf";
}

fn sessions<R>(device: &Device, f: impl FnOnce(&Sessions) -> R) -> Result<R, String> {
    let s = device.this_sitting().ok_or("locked")?;
    s.memory(|o: &mut Open| f(&o.0)).ok_or_else(|| "locked".to_string())
}

/// What the window asks of a PDF an app opened with `open`
pub fn handle(device: &Device, action: &Value) -> Result<Value, String> {
    if action["do"] == "save" {
        return save(device, action);
    }
    if action["do"] == "redact" {
        return redact(device, action);
    }
    if action["do"] == "redacted" {
        return redacted(device, action);
    }
    if action["do"] == "addable" {
        return addable(device, action);
    }
    if ["bared", "flat", "sheets", "mended"].iter().any(|a| action["do"] == *a) {
        return copied(device, action);
    }
    if action["do"] == "album" {
        return album(device, action);
    }
    if action["do"] == "each" {
        return each(device, action);
    }
    if action["do"] == "numberable" || action["do"] == "numbered" {
        return numbered(device, action);
    }
    if action["do"] == "asPicture" {
        return as_picture(device, action);
    }
    if action["do"] == "attach" || action["do"] == "detach" {
        return attach(device, action);
    }
    if action["do"] == "attachment" {
        return attachment(device, action);
    }
    if action["do"] == "past" {
        return past(device, action);
    }
    if action["do"] == "add" {
        return add(device, action);
    }
    if action["do"] == "extract" {
        return extract(device, action);
    }
    if action["do"] == "lock" || action["do"] == "unlocked" {
        return password(device, action);
    }
    if action["do"] == "lighter" {
        return lighter(device, action);
    }
    if action["do"] == "pictures" {
        return own_files(device, action, &PICTURES);
    }
    if action["do"] == "picture" {
        let name = action["name"].as_str().ok_or("no such file")?;
        if !own_files(device, action, &PICTURES)?.as_array().is_some_and(|all| all.iter().any(|n| n == name)) {
            return Err("no such file".into());
        }
        return picture(device, action, &device.get_file(name)?);
    }
    sessions(device, |s| s.handle(action))?
}

/// The address of a link in an open PDF, by the link's place on its page:
/// the window names no address
pub fn link(device: &Device, action: &Value) -> Result<String, String> {
    let place = |k: &str| action[k].as_u64().and_then(|n| usize::try_from(n).ok());
    let (Some(id), Some(page), Some(index)) = (action["session"].as_u64(), place("page"), place("index")) else { return Err("no such link".into()) };
    sessions(device, |s| s.get(id))?.and_then(|v| v.address(page, index)).ok_or_else(|| "no such link".into())
}

/// What an app's own command does to show a PDF: the bytes it read its own
/// way, the session id for the window code (`mountPdf`), or why it cannot be
/// shown (the app then shows its file card)
pub fn open(device: &Device, bytes: Vec<u8>) -> Result<u64, String> {
    sessions(device, |s| s.open(bytes, &commonty_pdf::Cancel::new()).map_err(|e: Failure| e.to_string()))?
}

/// The PDF just opened, its first page begun for a window `room` wide (`Viewer::begin`) while the window is
/// told of it
pub fn begun(device: &Device, id: u64, room: Option<(f64, f64)>) -> Result<u64, String> {
    if let Some(draw) = sessions(device, |s| s.get(id))?.and_then(|v| v.begin(room)) {
        // locked meanwhile: whoever asks for the page is told so
        device.behind("pdf", move |_| draw());
    }
    Ok(id)
}

/// A mail's attachment, which is only read; `name` is what a copy of it is called
pub fn open_attached(device: &Device, name: String, bytes: Vec<u8>) -> Result<u64, String> {
    let id = open(device, bytes)?;
    keep(device, id, Kept { shown: name.clone(), name, own: false, base: None, redacted: None })?;
    Ok(id)
}

/// An open PDF as it was last saved, to give to the system's dialog: a name for it and its bytes
pub fn copy(device: &Device, action: &Value) -> Result<(String, Vec<u8>), String> {
    let id = action["session"].as_u64().ok_or("no session")?;
    let s = device.this_sitting().ok_or("locked")?;
    let (viewer, kept) = s.memory(|o: &mut Open| (o.0.get(id), o.1.get(&id).cloned())).ok_or("locked")?;
    let viewer = viewer.ok_or("this PDF is not open")?;
    Ok((copy_name(kept.as_ref().map_or("", |k| &k.name)), viewer.document().data().to_vec()))
}

// a file's own name without its folders, and always a PDF's: a mail names its attachments as its sender likes
// what a part of a PDF is called after a line of its contents list, if anything of that can stand in a name
fn part_name(title: &str) -> Option<String> {
    let plain: String = title.chars().map(|c| if c.is_control() || "<>:\"|?*/\\".contains(c) { ' ' } else { c }).collect();
    let short: String = plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    Some(short.trim_matches(['.', ' ']).to_string()).filter(|s| !s.is_empty())
}

fn copy_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let last: String = last.chars().filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c)).collect();
    let bare = last.trim_matches(['.', ' ']);
    let stem = match bare.char_indices().rev().nth(3) {
        Some((i, _)) if bare[i..].eq_ignore_ascii_case(".pdf") => &bare[..i],
        _ => bare,
    };
    let stem: String = stem.trim_matches(['.', ' ']).chars().take(120).collect();
    format!("{}.pdf", if stem.is_empty() { "document" } else { &stem })
}

/// A file of the person's own, which may be changed and saved
pub fn open_file(device: &Device, name: String) -> Result<u64, String> {
    // the version that is read, and first: one newer than it, come between or
    // still on its way, is kept beside the save. A conflict copy is stored at
    // another name; its save is a file of its own
    let base = device.read_copy()?.resolve(&name).ok().filter(|v| v.path == name.as_bytes()).map(|v| v.id);
    let id = open(device, device.get_file(&name)?)?;
    keep(device, id, Kept { shown: name.clone(), name, own: true, base, redacted: None })?;
    Ok(id)
}

fn keep(device: &Device, id: u64, kept: Kept) -> Result<(), String> {
    let s = device.this_sitting().ok_or("locked")?;
    s.memory(|o: &mut Open| {
        let Open(open, files) = o;
        // those closed since are let go
        files.retain(|id, _| open.holds(*id));
        files.insert(id, kept);
    })
    .ok_or_else(|| "locked".to_string())
}

/// The PDF with its pages or marks as the window has them, as a new version of its
/// file: made and read back first, then given to storage, which keeps the
/// version before. `beside`: another device had changed the file meanwhile,
/// and both are kept
fn save(device: &Device, action: &Value) -> Result<Value, String> {
    let (id, viewer, kept) = own(device, action)?;
    let guests = guests(device, action)?;
    let new = viewer.changed(action, &guests, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
    put(device, id, kept, new)
}

// the other PDFs whose pages are to be put into this one
fn guests(device: &Device, action: &Value) -> Result<Guests, String> {
    sessions(device, |s| s.guests(action))?.map_err(|e| e.to_string())
}

/// The person's own PDFs, whose pages can be put into one of them; with `"pictures"`, those too, each a page
fn addable(device: &Device, action: &Value) -> Result<Value, String> {
    if action["any"] == true {
        return own_files(device, action, &[]);
    }
    let all = [&["pdf"][..], if action["pictures"] == true { &PICTURES } else { &[] }].concat();
    own_files(device, action, &all)
}

/// One of the person's own files put into the open PDF, or the `"n"`th of its attached files taken out: saved, and the
/// files it has then
fn attach(device: &Device, action: &Value) -> Result<Value, String> {
    let (id, viewer, kept) = own(device, action)?;
    let cancel = commonty_pdf::Cancel::new();
    let new = if action["do"] == "detach" {
        viewer.changed(&json!({ "detach": action["n"].as_u64().ok_or("no such file")? }), &Guests::default(), &cancel)
    } else {
        let name = action["name"].as_str().ok_or("no such file")?;
        if !own_files(device, action, &[])?.as_array().is_some_and(|all| all.iter().any(|n| n == name)) {
            return Err("no such file".into());
        }
        viewer.with_file(last(name), &device.get_file(name)?, &cancel)
    }.map_err(|e| e.to_string())?;
    let files = new.files(&cancel).map_err(|e| e.to_string())?;
    let mut done = put(device, id, kept, new)?;
    done["files"] = files;
    Ok(done)
}

/// An attached file as a file of its own beside the PDF, under a name that is safe on every system
fn attachment(device: &Device, action: &Value) -> Result<Value, String> {
    let (_, viewer, kept) = own(device, action)?;
    let n = action["n"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("no such file")?;
    let (name, bytes) = viewer.file(n, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
    let name = commonty_app_core::message::safe_file_name(&name);
    let folder = kept.name.rsplit_once('/').map_or(String::new(), |(f, _)| format!("{f}/"));
    let (stem, end) = name.rsplit_once('.').map_or((&name[..], String::new()), |(s, e)| (s, format!(".{e}")));
    let name = device.by("pdf").with_client_mut(|c| {
        let name = (1u32..).map(|n| if n == 1 { format!("{folder}{stem}{end}") } else { format!("{folder}{stem} ({n}){end}") }).find(|n| c.versions_of(n).is_empty()).unwrap_or_default();
        c.put_on(&name, &bytes, None).map_err(|e| device.write_failed(e))?;
        Ok(name)
    })?;
    Ok(json!({ "name": last(&name) }))
}

/// The actions that write a file: what they wrote is synced soon
pub const WRITES: [&str; 17] = ["each", "numbered", "mended", "sheets", "save", "redacted", "extract", "bared", "flat", "album", "asPicture", "lock", "unlocked", "lighter", "attach", "detach", "attachment"];

fn is_picture(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, end)| PICTURES.iter().any(|p| end.eq_ignore_ascii_case(p)))
}

/// Some of the person's own pictures (`"names"`) as a new PDF beside the first, a page each
fn album(device: &Device, action: &Value) -> Result<Value, String> {
    let names: Vec<String> = serde_json::from_value(action["names"].clone()).map_err(|_| "no such file")?;
    let first = names.first().ok_or("no such file")?.clone();
    let there: std::collections::HashSet<String> = device.things()?.into_iter().filter(|t| t.namespace.is_none() && !t.name.starts_with(".commonty/")).map(|t| t.name).collect();
    if names.len() > MOST_PICTURES {
        return Err(format!("Up to {MOST_PICTURES} pictures at a time."));
    }
    if names.iter().any(|n| !is_picture(n) || !there.contains(n)) {
        return Err("no such file".into());
    }
    let files = names.iter().map(|n| Ok((last(n).to_string(), device.get_file(n)?)));
    let bytes = commonty_shared_pdf::of_pictures(files, &commonty_pdf::Cancel::new())?;
    let name = device.by("pdf").with_client_mut(|c| {
        let stem = first.rsplit_once('.').map_or(&first[..], |(s, _)| s);
        let name = (1u32..).map(|n| if n == 1 { format!("{stem}.pdf") } else { format!("{stem} ({n}).pdf") }).find(|n| c.versions_of(n).is_empty()).unwrap_or_default();
        c.put_on(&name, &bytes, None).map_err(|e| device.write_failed(e))?;
        Ok(name)
    })?;
    Ok(json!({ "name": name }))
}

// one of several PDFs picked in Files, by its name among the person's own
fn picked<'a>(device: &Device, action: &'a Value, cancel: &commonty_pdf::Cancel) -> Result<(&'a str, Viewer), String> {
    let name = action["name"].as_str().ok_or("no such file")?;
    let pdf = name.rsplit_once('.').is_some_and(|(_, end)| end.eq_ignore_ascii_case("pdf"));
    if !pdf || name.starts_with(".commonty/") || !device.things()?.iter().any(|t| t.namespace.is_none() && t.name == name) {
        return Err("no such file".into());
    }
    Ok((name, Viewer::open(device.get_file(name)?, cancel).map_err(|e| e.to_string())?))
}

/// One of several PDFs the same is done to: a copy of it beside it that takes less room (`"what": "smaller"`), opens
/// with a password (`"locked"`) or has a watermark (`"watermark"`). The PDF itself stays as it is
fn each(device: &Device, action: &Value) -> Result<Value, String> {
    let cancel = commonty_pdf::Cancel::new();
    let (name, viewer) = picked(device, action, &cancel)?;
    let (made, what) = match action["what"].as_str() {
        Some("smaller") => (viewer.made_lighter(action["low"] == true, &cancel), "smaller"),
        Some("locked") => (viewer.with_password(action["password"].as_str().ok_or("no password")?, &*seal()?, &cancel), "locked"),
        Some("watermark") => (viewer.watermarked(action["text"].as_str().ok_or("no words")?, &cancel), "watermark"),
        _ => return Err("not a change for several".into()),
    };
    let bytes = made.map_err(|e| e.to_string())?;
    let made = device.by("pdf").with_client_mut(|c| {
        let made = beside(c, name, what);
        c.put_on(&made, &bytes, None).map_err(|e| device.write_failed(e))?;
        Ok(made)
    })?;
    Ok(json!({ "name": last(&made), "signed": viewer.signed(&cancel) }))
}

/// One of several PDFs of the person's own that are numbered on, one after the other: how many pages it has
/// (`numberable`), or a copy with its numbers beside it (`numbered`) and the number the next one begins with.
/// The PDF itself stays as it is
fn numbered(device: &Device, action: &Value) -> Result<Value, String> {
    let cancel = commonty_pdf::Cancel::new();
    let (name, viewer) = picked(device, action, &cancel)?;
    if action["do"] == "numberable" {
        return Ok(json!({ "pages": viewer.numberable(&cancel).map_err(|e| e.to_string())? }));
    }
    let (bytes, next) = viewer.numbered(action, &cancel).map_err(|e| e.to_string())?;
    let made = device.by("pdf").with_client_mut(|c| {
        let made = beside(c, name, "numbered");
        c.put_on(&made, &bytes, None).map_err(|e| device.write_failed(e))?;
        Ok(made)
    })?;
    Ok(json!({ "name": last(&made), "next": next }))
}

/// A page as a picture beside the PDF
fn as_picture(device: &Device, action: &Value) -> Result<Value, String> {
    let (_, viewer, kept) = own(device, action)?;
    let page = action["page"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("no page")?;
    let jpeg = action["jpeg"] == true;
    let bytes = viewer.as_picture(page, action["dots"].as_f64().ok_or("no size")?, jpeg, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
    let name = device.by("pdf").with_client_mut(|c| {
        let name = beside_as(c, &kept.name, &format!("page {}", page + 1), if jpeg { ".jpg" } else { ".png" });
        c.put_on(&name, &bytes, None).map_err(|e| device.write_failed(e))?;
        Ok(name)
    })?;
    Ok(json!({ "name": last(&name) }))
}

/// The endings of the pictures that can be put on a page
pub const PICTURES: [&str; 3] = ["jpg", "jpeg", "png"];
// made into one PDF at a time
const MOST_PICTURES: usize = 500;

/// A picture for a page of an open PDF of the person's own, held until it is saved
pub fn picture(device: &Device, action: &Value, file: &[u8]) -> Result<Value, String> {
    own(device, action)?.1.hold(file, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())
}

/// Whether a picture can be put into it, asked before the person picks one
pub fn takes_pictures(device: &Device, action: &Value) -> Result<(), String> {
    own(device, action).map(drop)
}

// the person's own files with one of these endings
// (no endings: every file)
fn own_files(device: &Device, action: &Value, endings: &[&str]) -> Result<Value, String> {
    own(device, action)?;
    let mut names: Vec<String> = device.things()?.into_iter().filter(|t| t.namespace.is_none() && !t.name.starts_with(".commonty/")).map(|t| t.name).collect();
    names.retain(|n| endings.is_empty() || n.rsplit_once('.').is_some_and(|(_, end)| endings.iter().any(|e| end.eq_ignore_ascii_case(e))));
    Ok(json!(names))
}

/// A copy beside the original: without what its pages do not show ("bared"), with its form made part of them ("flat"), with `"each"` pages on a sheet ("sheets"; 0: a booklet), or a damaged one made whole ("mended")
fn copied(device: &Device, action: &Value) -> Result<Value, String> {
    let (_, viewer, kept) = own(device, action)?;
    let cancel = commonty_pdf::Cancel::new();
    // what a mended one lacks, and whether it was signed: the damaged one cannot be asked
    let (mut lost, mut signed) = (Value::Null, None);
    let (bytes, what) = match action["do"].as_str() {
        Some("mended") => (viewer.made_mended(&cancel).map(|(bytes, says, was)| {
            (lost, signed) = (json!(says), Some(was));
            bytes
        }), "mended".to_string()),
        Some("flat") => (viewer.made_flat(&cancel), "form fixed".to_string()),
        Some("sheets") => {
            let how = action["each"].as_u64().and_then(commonty_shared_pdf::Sheets::each).ok_or("no such sheet")?;
            (viewer.made_sheets(how, &cancel), if let commonty_shared_pdf::Sheets::Of(n) = how { format!("{n} on a sheet") } else { "booklet".into() })
        }
        _ => (viewer.made_bare(&cancel), "no hidden information".into()),
    };
    let bytes = bytes.map_err(|e| e.to_string())?;
    let name = device.by("pdf").with_client_mut(|c| {
        let name = beside(c, &kept.name, &what);
        c.put_on(&name, &bytes, None).map_err(|e| device.write_failed(e))?;
        Ok(name)
    })?;
    let mut out = json!({ "name": last(&name), "signed": signed.unwrap_or_else(|| viewer.signed(&cancel)) });
    if !lost.is_null() {
        out["lost"] = lost;
    }
    Ok(out)
}

/// The versions of an open PDF from before the one that is open, the newest first: `[{ version, time }]`
fn past(device: &Device, action: &Value) -> Result<Value, String> {
    let (_, _, kept) = own(device, action)?;
    let c = device.read_copy()?;
    let mut all = c.history(&kept.name).map_err(|e| e.to_string())?;
    all.retain(|h| !h.deleted && Some(h.version) != kept.base);
    all.sort_by_key(|h| std::cmp::Reverse(h.time));
    Ok(all.iter().map(|h| json!({ "version": spelt(h.version), "time": h.time })).collect())
}

fn spelt(v: VersionId) -> String {
    format!("{:x}.{:x}", v.device, v.seq)
}

/// One of them, or an earlier `"version"` of the open one, opened for its pages: an id of its own, only to be read, until
/// the window closes it. `"read"`: it is only looked at, and may be one that cannot be changed
fn add(device: &Device, action: &Value) -> Result<Value, String> {
    let (_, to, kept) = own(device, action)?;
    let (name, bytes) = if let Some(version) = action["version"].as_str() {
        let c = device.read_copy()?;
        // of this file's own past, and no other's
        let which = c.history(&kept.name).map_err(|e| e.to_string())?.into_iter().find(|h| !h.deleted && spelt(h.version) == version).ok_or("no such version")?;
        let v = c.versions_of(&which.path).into_iter().find(|v| v.id == which.version).ok_or("This version is not kept any more.")?;
        (kept.name.clone(), c.read_version(&v).map_err(|e| e.to_string())?)
    } else {
        let name = action["name"].as_str().ok_or("no such file")?;
        let mut list = action.clone();
        list["pictures"] = json!(action["read"] != true);
        if !addable(device, &list)?.as_array().is_some_and(|all| all.iter().any(|n| n == name)) {
            return Err("no such file".into());
        }
        let file = device.get_file(name)?;
        // a picture is a PDF of one page
        (name.to_string(), if is_picture(name) { commonty_shared_pdf::of_pictures([Ok((last(name).to_string(), file))], &commonty_pdf::Cancel::new())? } else { file })
    };
    let read = action["read"] == true;
    let cannot = |e: String| format!("“{}” cannot be {}: {e}", last(&name), if read { "compared" } else { "added" });
    let id = open(device, bytes).map_err(cannot)?;
    if sessions(device, |s| s.locked(id))? {
        sessions(device, |s| s.close(id))?;
        return Err(cannot(Failure::Encrypted.to_string()));
    }
    let viewer = sessions(device, |s| s.get(id))?.ok_or("locked")?;
    if let Err(e) = if read { Ok(()) } else if viewer.has_lock() { Err(Failure::Encrypted) } else { viewer.may_arrange(&commonty_pdf::Cancel::new()) } {
        sessions(device, |s| s.close(id))?;
        return Err(cannot(e.to_string()));
    }
    Ok(json!({ "session": id, "pages": viewer.info().sizes(), "signed": to.signed(&commonty_pdf::Cancel::new()) }))
}

// an open PDF that is a file of the person's own
fn own(device: &Device, action: &Value) -> Result<(u64, Arc<Viewer>, Kept), String> {
    let id = action["session"].as_u64().ok_or("no session")?;
    let s = device.this_sitting().ok_or("locked")?;
    let (viewer, kept) = s.memory(|o: &mut Open| (o.0.get(id), o.1.get(&id).cloned())).ok_or("locked")?;
    let (viewer, mut kept) = (viewer.ok_or("this PDF is not open")?, kept.filter(|k| k.own).ok_or("This PDF cannot be saved here.")?);
    // renamed since it was opened: what is made of it lies beside it, where it is now
    if let Some(b) = kept.base {
        (kept.name, kept.base) = device.read_copy()?.followed(&kept.name, b);
    }
    Ok((id, viewer, kept))
}

// `new` as the file's next version, under the name it has by now, and open in
// the place of `id`. `named`: that name, where the window has another
fn put(device: &Device, id: u64, Kept { name, shown, base, .. }: Kept, new: Viewer) -> Result<Value, String> {
    let s = device.this_sitting().ok_or("locked")?;
    let (name, version, beside) = device.by("pdf").with_client_mut(|c| {
        let (name, base) = base.map_or_else(|| (name.clone(), None), |b| c.followed(&name, b));
        let beside = c.heads_of(&name).first().map(|v| v.id) != base;
        let v = c.put_on(&name, new.document().data(), base).map_err(|e| device.write_failed(e))?;
        Ok((name, v, beside))
    })?;
    let pages = new.info().sizes();
    let session = s.memory(|o: &mut Open| o.0.replace(id, new)).flatten().ok_or("locked")?;
    let mut out = json!({ "session": session, "pages": pages, "beside": beside });
    if name != shown {
        out["named"] = json!(name);
    }
    keep(device, session, Kept { shown: name.clone(), name, own: true, base: Some(version), redacted: None })?;
    Ok(out)
}

/// A new PDF without what the window's boxes cover, made and read back and kept
/// in memory: nothing is written before the person has seen what it still says
fn redact(device: &Device, action: &Value) -> Result<Value, String> {
    let (id, viewer, kept) = own(device, action)?;
    let (bytes, left) = viewer.redacted(action, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
    let name = beside(&*device.read_copy()?, &kept.name, "redacted");
    keep(device, id, Kept { redacted: Some(Arc::new(bytes)), ..kept })?;
    Ok(json!({ "left": left, "name": last(&name) }))
}

/// The PDF `redact` made, written: as a file of its own beside the original,
/// or, only where the person says `replace`, as the original's next version
fn redacted(device: &Device, action: &Value) -> Result<Value, String> {
    let (id, viewer, mut kept) = own(device, action)?;
    let bytes = kept.redacted.take().ok_or("Nothing is redacted yet.")?;
    if action["replace"] == true {
        let new = viewer.made(bytes.to_vec(), &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return put(device, id, kept, new);
    }
    let name = device.by("pdf").with_client_mut(|c| {
        let name = beside(c, &kept.name, "redacted");
        c.put_on(&name, &bytes, None).map_err(|e| device.write_failed(e))?;
        Ok(name)
    })?;
    keep(device, id, kept)?;
    Ok(json!({ "name": last(&name) }))
}

/// Some of its pages as a file of their own beside it, which stays as it is.
/// `signed`: the PDF is, and a signature is good for the whole of it alone
fn extract(device: &Device, action: &Value) -> Result<Value, String> {
    let (_, viewer, kept) = own(device, action)?;
    let cancel = commonty_pdf::Cancel::new();
    let (new, mut what) = viewer.extracted(action, &guests(device, action)?, &cancel).map_err(|e| e.to_string())?;
    what = action["called"].as_str().and_then(part_name).unwrap_or(what);
    let name = device.by("pdf").with_client_mut(|c| {
        let name = beside(c, &kept.name, &what);
        c.put_on(&name, new.document().data(), None).map_err(|e| device.write_failed(e))?;
        Ok(name)
    })?;
    Ok(json!({ "name": last(&name), "signed": viewer.signed(&cancel) }))
}

/// A copy beside it that takes less room, its photos with fewer dots; the PDF itself stays as it is
fn lighter(device: &Device, action: &Value) -> Result<Value, String> {
    let (_, viewer, kept) = own(device, action)?;
    let cancel = commonty_pdf::Cancel::new();
    let bytes = viewer.made_lighter(action["low"] == true, &cancel).map_err(|e| e.to_string())?;
    let (name, was) = device.by("pdf").with_client_mut(|c| {
        let was = c.get(&kept.name).map(|b| b.len()).unwrap_or(0);
        let name = beside(c, &kept.name, "smaller");
        c.put_on(&name, &bytes, None).map_err(|e| device.write_failed(e))?;
        Ok((name, was))
    })?;
    Ok(json!({ "name": last(&name), "was": was, "now": bytes.len(), "signed": viewer.signed(&cancel) }))
}

// what a password's lock starts from: new for each PDF
fn seal() -> Result<zeroize::Zeroizing<[u8; commonty_shared_pdf::SEAL_RANDOM]>, String> {
    let mut random = zeroize::Zeroizing::new([0u8; commonty_shared_pdf::SEAL_RANDOM]);
    getrandom::getrandom(&mut random[..]).map_err(|_| "No random numbers from the system. Try again.")?;
    Ok(random)
}

/// A copy beside it that opens with a password (`lock`), or without the one it has (`unlocked`). The PDF itself
/// stays as it is: a password that is forgotten takes nothing with it
fn password(device: &Device, action: &Value) -> Result<Value, String> {
    let (_, viewer, kept) = own(device, action)?;
    let cancel = commonty_pdf::Cancel::new();
    let (made, what) = if action["do"] == "lock" {
        (viewer.with_password(action["password"].as_str().ok_or("no password")?, &*seal()?, &cancel), "locked")
    } else {
        (viewer.without_password(&cancel), "unlocked")
    };
    let bytes = made.map_err(|e| e.to_string())?;
    let name = device.by("pdf").with_client_mut(|c| {
        // "lease (locked).pdf" freed is "lease (unlocked).pdf"
        let of = if what == "unlocked" { kept.name.replace(" (locked).pdf", ".pdf") } else { kept.name.clone() };
        let name = beside(c, &of, what);
        c.put_on(&name, &bytes, None).map_err(|e| device.write_failed(e))?;
        Ok(name)
    })?;
    Ok(json!({ "name": last(&name), "signed": viewer.signed(&cancel) }))
}

/// "Taxes/lease (redacted).pdf" for "Taxes/lease.pdf": a name no file has or ever had
fn beside(c: &Client, name: &str, what: &str) -> String {
    beside_as(c, name, what, "")
}
// `as_a`: another ending than the file has
fn beside_as(c: &Client, name: &str, what: &str, as_a: &str) -> String {
    let (stem, end) = match name.char_indices().rev().nth(3) {
        Some((i, _)) if name[i..].eq_ignore_ascii_case(".pdf") => name.split_at(i),
        _ => (name, ".pdf"),
    };
    let end = if as_a.is_empty() { end } else { as_a };
    (1u32..).map(|n| if n == 1 { format!("{stem} ({what}){end}") } else { format!("{stem} ({what}, {n}){end}") }).find(|n| c.versions_of(n).is_empty()).unwrap_or_default()
}

fn last(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

// pages being drawn at once: the rest wait their turn, so that scrolling a long
// PDF does not draw a screenful of pages together
static DRAWING: AtomicUsize = AtomicUsize::new(0);
const AT_ONCE: usize = 3;
const WAIT_MS: u64 = 10_000;

/// A page's turn to be drawn, over when it is dropped
pub struct Turn;

impl Drop for Turn {
    fn drop(&mut self) {
        DRAWING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Waits until fewer than `AT_ONCE` pages are drawn; None: it took too long,
/// or nobody waits for it `still`
pub fn turn(still: impl Fn() -> bool) -> Option<Turn> {
    let waited = std::time::Instant::now();
    while DRAWING.fetch_add(1, Ordering::SeqCst) >= AT_ONCE {
        DRAWING.fetch_sub(1, Ordering::SeqCst);
        if !still() || waited.elapsed().as_millis() as u64 > WAIT_MS {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Some(Turn)
}

/// One page's picture for what reads scans (app/reading), at `scale` pixels a point
pub fn page(device: &Device, action: &Value) -> Result<Vec<u8>, String> {
    let (id, n) = (action["session"].as_u64().ok_or("no session")?, action["page"].as_u64().ok_or("no page")?);
    let sitting = device.this_sitting().ok_or("locked")?;
    let viewer = sitting.memory(|o: &mut Open| o.0.get(id)).flatten().ok_or("not open")?;
    let _mine = turn(|| sitting.now()).ok_or("busy")?;
    viewer.tile(n as usize, action["scale"].as_f64().unwrap_or(2.0), &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())
}

/// The `pdf:` scheme: "/<session>/<page>/<scale>" (and "/whole", with its marks), or "/<session>/begun", answers with that page as a
/// PNG, drawn on a thread of this sitting, stoppable and bounded in time
pub fn scheme(device: Device, path: String, responder: tauri::UriSchemeResponder) {
    let responder = Arc::new(std::sync::Mutex::new(Some(responder)));
    let answer = {
        let responder = responder.clone();
        move |status: u16, body: Vec<u8>| {
            let taken = responder.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(r) = taken {
                let mut b = tauri::http::Response::builder().status(status);
                if status == 200 {
                    b = b.header("content-type", "image/png").header("cache-control", "no-store");
                }
                if let Ok(resp) = b.body(body) {
                    r.respond(resp);
                }
            }
        }
    };
    let started = {
        let answer = answer.clone();
        device.behind("pdf", move |sitting| {
            let Some((id, which)) = commonty_shared_pdf::asked(&path) else { return answer(404, b"bad address".to_vec()) };
            // the viewer is taken out of the sitting's memory, and drawn outside it
            let Some(Some(viewer)) = sitting.memory(|o: &mut Open| o.0.get(id)) else { return answer(404, b"not open".to_vec()) };
            let Some(mine) = turn(|| sitting.now()) else { return answer(503, b"busy".to_vec()) };
            let out = viewer.picture(which, &commonty_pdf::Cancel::new());
            drop(mine);
            match out {
                Ok(png) if sitting.now() => answer(200, png),
                Ok(_) => answer(404, b"locked".to_vec()),
                Err(e) => answer(404, e.to_string().into_bytes()),
            }
        })
    };
    if !started {
        answer(404, b"locked".to_vec());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_app_core::lock::Why;
    use commonty_app_device::testing::{alone, second, until_whole, with_slow_box, PIN};

    const N: &str = "Taxes/lease.pdf";

    fn device(dir: &std::path::Path) -> (Device, Vec<u8>) {
        let d = alone(dir);
        d.unlock(Some(PIN)).unwrap();
        let file = crate::walk_pdf::file(3);
        d.save_file(N, &file).unwrap();
        (d, file)
    }
    #[test]
    fn a_copy_is_what_was_last_saved_under_a_name_that_can_do_no_harm() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let id = open_file(&d, N.into()).unwrap();
        let of = |session: &Value| copy(&d, &json!({ "session": session }));
        assert_eq!(of(&json!(id)), Ok(("lease.pdf".into(), file.clone())));
        let saved = handle(&d, &without_the_first(&json!(id))).unwrap();
        let (name, now) = of(&saved["session"]).unwrap();
        assert_eq!((name.as_str(), &now, now == file), ("lease.pdf", &d.get_file(N).unwrap(), false));
        assert!(of(&json!(id)).is_err());
        // a mail's can be copied, and still not saved
        let mail = json!(open_attached(&d, "../../.bashrc".into(), file.clone()).unwrap());
        assert_eq!(of(&mail), Ok(("bashrc.pdf".into(), file)));
        assert!(handle(&d, &without_the_first(&mail)).is_err());
        d.lock(Why::Asked);
        assert!(of(&mail).is_err());
        for (from, to) in [("", "document.pdf"), ("a/", "document.pdf"), ("x.PDF", "x.pdf"), ("run.exe", "run.exe.pdf"), ("C:\\x\\y.pdf", "y.pdf"), (".pdf", "pdf.pdf"), ("Zoë\n?.pdf", "Zoë.pdf"), ("é.pdf", "é.pdf")] {
            assert_eq!(copy_name(from), to, "{from}");
        }
    }

    fn without_the_first(session: &Value) -> Value {
        json!({ "do": "save", "session": session, "pages": [{ "page": 1, "turn": 0 }, { "page": 2, "turn": 1 }] })
    }
    fn heads(d: &Device) -> usize {
        d.with_client(|c| Ok(c.heads_of(N).len())).unwrap()
    }

    #[test]
    fn a_save_is_a_new_version_and_the_one_before_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let first = d.with_client(|c| Ok(c.heads_of(N)[0].id)).unwrap();
        let id = open_file(&d, N.into()).unwrap();
        let out = handle(&d, &without_the_first(&json!(id))).unwrap();
        assert_eq!((&out["beside"], &out["pages"]), (&json!(false), &json!([{ "w": 595.0, "h": 842.0 }, { "w": 842.0, "h": 595.0 }])));
        let new = d.get_file(N).unwrap();
        // the page taken out is not in it, and is in the version before
        let says = |f: &[u8], what: &str| f.windows(what.len()).any(|w| w == what.as_bytes());
        assert!(says(&file, "(Page 1)") && !says(&new, "(Page 1)") && says(&new, "(Page 2)"));
        d.with_client(|c| {
            assert!(c.versions_of(N).iter().any(|v| v.id == first) && !c.is_forgotten(first));
            Ok(())
        }).unwrap();
        // the old session is gone; the new one is saved again, on top
        assert!(handle(&d, &without_the_first(&json!(id))).is_err());
        let again = json!({ "do": "save", "session": out["session"], "pages": [{ "page": 1, "turn": 0 }] });
        assert_eq!(handle(&d, &again).unwrap()["beside"], json!(false));
        let last = d.get_file(N).unwrap();
        assert!(!says(&last, "(Page 2)") && says(&last, "(Page 3)"));
        assert_eq!(heads(&d), 1);
    }

    #[test]
    fn a_highlight_is_saved_into_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let id = open_file(&d, N.into()).unwrap();
        let new = json!([{ "page": 1, "kind": "highlight", "color": "#ffe66d", "text": "", "boxes": [[72, 80, 200, 120]] }]);
        let out = handle(&d, &json!({ "do": "save", "session": id, "marks": { "gone": [], "new": new } })).unwrap();
        assert!(d.get_file(N).unwrap().starts_with(&file));
        let marks = handle(&d, &json!({ "do": "marks", "session": out["session"], "page": 1 })).unwrap();
        assert_eq!(marks["marks"][0]["boxes"], json!([[72.0, 80.0, 200.0, 120.0]]));
    }

    #[test]
    fn a_line_changed_is_looked_at_first_and_then_saved() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let id = open_file(&d, N.into()).unwrap();
        let line = |session: &Value| handle(&d, &json!({ "do": "typed", "session": session, "page": 1 })).unwrap()["lines"][0]["text"].clone();
        assert_eq!(line(&json!(id)), "Page 2");
        let lines = json!([[1, 0, "Leaf 7"]]);
        let draft = handle(&d, &json!({ "do": "retype", "session": id, "lines": lines })).unwrap()["session"].clone();
        // the draft says it, the file does not yet, and the draft is no file to save
        assert_eq!((line(&draft), line(&json!(id)), d.get_file(N).unwrap()), (json!("Leaf 7"), json!("Page 2"), file));
        assert!(handle(&d, &json!({ "do": "save", "session": draft, "lines": lines })).is_err());
        let out = handle(&d, &json!({ "do": "save", "session": id, "lines": lines })).unwrap();
        assert_eq!(line(&out["session"]), "Leaf 7");
        assert_eq!(heads(&d), 1);
        assert!(handle(&d, &json!({ "do": "retype", "session": out["session"], "lines": [[1, 0, "W".repeat(200)]] })).unwrap_err().contains("run off the page"));
    }

    #[test]
    fn a_form_filled_in_is_saved_and_the_version_before_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _) = device(tmp.path());
        let first = d.with_client(|c| Ok(c.heads_of(N)[0].id)).unwrap();
        let id = open_file(&d, N.into()).unwrap();
        assert_eq!(handle(&d, &json!({ "do": "info", "session": id })).unwrap()["form"], json!(true));
        let of = |session: &Value| handle(&d, &json!({ "do": "fields", "session": session })).unwrap()["pages"][2][0].clone();
        let field = of(&json!(id));
        assert_eq!((&field["name"], &field["value"]), (&json!("Full name"), &json!("")));
        let fill = |session: &Value, of: &Value, v: &str| handle(&d, &json!({ "do": "save", "session": session, "fields": [[of, v]] }));
        assert!(fill(&json!(id), &field["of"], "Łucja").unwrap_err().contains('Ł'));
        assert!(fill(&json!(id), &json!("x"), "Zoë").is_err() && fill(&json!(id), &json!(1), "Zoë").is_err());
        assert_eq!(heads(&d), 1);
        let out = fill(&json!(id), &field["of"], "Zoë").unwrap();
        assert_eq!(of(&out["session"])["value"], json!("Zoë"));
        // a copy with the answer part of the page, and the original still to be filled in
        let got = handle(&d, &json!({ "do": "flat", "session": out["session"] })).unwrap();
        assert_eq!(got, json!({ "name": "lease (form fixed).pdf", "signed": false }));
        let copy = json!(open_file(&d, "Taxes/lease (form fixed).pdf".into()).unwrap());
        assert_eq!(handle(&d, &json!({ "do": "info", "session": copy })).unwrap()["form"], json!(false));
        assert!(handle(&d, &json!({ "do": "text", "session": copy, "page": 2 })).unwrap().to_string().contains("Zo"));
        assert!(handle(&d, &json!({ "do": "flat", "session": copy })).unwrap_err().contains("has no form"));
        assert_eq!(of(&out["session"])["value"], json!("Zoë"));
        d.with_client(|c| {
            assert!(c.versions_of(N).iter().any(|v| v.id == first) && !c.is_forgotten(first));
            Ok(())
        }).unwrap();
    }

    #[test]
    fn a_damaged_one_is_mended_beside_the_original_which_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _) = device(tmp.path());
        let ask = |a: Value| handle(&d, &a);
        let whole = open_file(&d, N.into()).unwrap();
        assert_eq!(ask(json!({ "do": "info", "session": whole })).unwrap()["damaged"], json!(false));
        assert!(ask(json!({ "do": "mended", "session": whole })).unwrap_err().contains("not damaged"));
        const TORN: &str = "Taxes/torn.pdf";
        let torn = d.with_client_mut(|c| {
            let f = c.get(N).map_err(|e| e.to_string())?;
            let at = f.windows(9).rposition(|w| w == b"startxref").unwrap();
            let torn = f[..at].to_vec();
            c.put_on(TORN, &torn, None).map_err(|e| e.to_string())?;
            Ok(torn)
        }).unwrap();
        let id = open_file(&d, TORN.into()).unwrap();
        let info = ask(json!({ "do": "info", "session": id })).unwrap();
        assert_eq!([&info["damaged"], &info["fixed"]], [&json!(true); 2]);
        assert!(ask(json!({ "do": "arrange", "session": id })).unwrap_err().contains("Save a mended copy"));
        assert_eq!(ask(json!({ "do": "mended", "session": id })).unwrap(), json!({ "name": "torn (mended).pdf", "signed": false, "lost": "Everything in it could be saved." }));
        // a second one is not laid over the first
        assert_ne!(ask(json!({ "do": "mended", "session": id })).unwrap()["name"], json!("torn (mended).pdf"));
        assert_eq!(d.with_client(|c| c.get(TORN).map_err(|e| e.to_string())).unwrap(), torn);
        let copy = open_file(&d, "Taxes/torn (mended).pdf".into()).unwrap();
        assert_eq!(ask(json!({ "do": "info", "session": copy })).unwrap()["damaged"], json!(false));
        ask(json!({ "do": "arrange", "session": copy })).unwrap();
    }

    fn covered(session: &Value) -> Value {
        // the words "Page 1"
        json!({ "do": "redact", "session": session, "boxes": [[0, [60, 80, 300, 135]]] })
    }
    const NEW: &str = "Taxes/lease (redacted).pdf";
    fn says(f: &[u8], what: &str) -> bool {
        let d = commonty_pdf::Document::open(f.to_vec(), commonty_pdf::Limits::default(), &commonty_pdf::Cancel::new()).unwrap();
        let c = commonty_pdf::Cancel::new();
        d.pages(&c).unwrap().iter().any(|p| d.page_text(p, &c).unwrap().plain().contains(what)) || f.windows(what.len()).any(|w| w == what.as_bytes())
    }

    #[test]
    fn a_copy_has_several_pages_on_a_sheet() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _) = device(tmp.path());
        let id = json!(open_file(&d, N.into()).unwrap());
        let pages = |s: &Value| handle(&d, &json!({ "do": "info", "session": s })).unwrap()["pages"].as_array().unwrap().len();
        let all = pages(&id);
        for (each, name, sheets) in [(2, "lease (2 on a sheet).pdf", all.div_ceil(2)), (0, "lease (booklet).pdf", all.next_multiple_of(4) / 2)] {
            assert_eq!(handle(&d, &json!({ "do": "sheets", "session": id, "each": each })).unwrap(), json!({ "name": name, "signed": false }));
            assert_eq!(pages(&json!(open_file(&d, format!("Taxes/{name}")).unwrap())), sheets);
        }
        for bad in [json!(3), json!(-1), json!("2"), Value::Null] {
            assert!(handle(&d, &json!({ "do": "sheets", "session": id, "each": bad })).is_err());
        }
    }

    #[test]
    fn a_file_is_attached_saved_out_again_and_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _) = device(tmp.path());
        d.save_file("Plans/house.txt", b"SECRET plan").unwrap();
        d.save_file("empty", b"").unwrap();
        let ask = |s: &Value, a: Value| { let mut a = a; a["session"] = s.clone(); handle(&d, &a) };
        let id = json!(open_file(&d, N.into()).unwrap());
        assert_eq!(ask(&id, json!({ "do": "attached" })).unwrap(), json!({ "files": [] }));
        let all = ask(&id, json!({ "do": "addable", "any": true })).unwrap().to_string();
        assert!(all.contains("Plans/house.txt") && all.contains("empty"));
        for bad in ["gone.txt", "../Plans/house.txt", ".commonty/x"] {
            assert!(ask(&id, json!({ "do": "attach", "name": bad })).is_err());
        }
        let got = ask(&id, json!({ "do": "attach", "name": "Plans/house.txt" })).unwrap();
        assert_eq!(got["files"], json!([{ "name": "house.txt", "about": "", "size": 11, "page": null }]));
        let id = got["session"].clone();
        for want in ["house.txt", "house (2).txt"] {
            assert_eq!(ask(&id, json!({ "do": "attachment", "n": 0 })).unwrap(), json!({ "name": want }));
            assert_eq!(d.get_file(&format!("Taxes/{want}")).unwrap(), b"SECRET plan");
        }
        let id = ask(&id, json!({ "do": "attach", "name": "empty" })).unwrap()["session"].clone();
        assert_eq!(ask(&id, json!({ "do": "attachment", "n": 0 })).unwrap(), json!({ "name": "empty" }));
        assert!(ask(&id, json!({ "do": "attachment", "n": 2 })).is_err() && ask(&id, json!({ "do": "detach", "n": 2 })).is_err() && ask(&id, json!({ "do": "detach" })).is_err());
        let got = ask(&id, json!({ "do": "detach", "n": 1 })).unwrap();
        assert_eq!(got["files"].as_array().unwrap().len(), 1);
        // a name that leads elsewhere is only a name
        let mean = commonty_pdf::Cancel::new();
        let doc = Viewer::open(d.get_file(N).unwrap(), &mean).unwrap().with_file("../../.commonty/x:y.txt", b"z", &mean).unwrap();
        d.save_file("mean.pdf", doc.document().data()).unwrap();
        let id = json!(open_file(&d, "mean.pdf".into()).unwrap());
        assert_eq!(ask(&id, json!({ "do": "attachment", "n": 0 })).unwrap(), json!({ "name": "xy.txt" }));
        assert_eq!(d.get_file("xy.txt").unwrap(), b"z");
    }

    #[test]
    fn the_same_is_done_to_each_and_the_originals_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, was) = device(tmp.path());
        let photo = crate::walk_pdf::photo();
        d.save_file("Taxes/photo.pdf", &photo).unwrap();
        let ask = |name: &str, more: Value| { let mut a = json!({ "do": "each", "name": name }); a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); handle(&d, &a) };
        assert_eq!(ask("Taxes/photo.pdf", json!({ "what": "smaller", "low": true })).unwrap(), json!({ "name": "photo (smaller).pdf", "signed": false }));
        assert!(d.get_file("Taxes/photo (smaller).pdf").unwrap().len() < photo.len());
        for name in [N, "Taxes/photo.pdf"] {
            let stem = name.trim_end_matches(".pdf");
            assert!(ask(name, json!({ "what": "watermark", "text": "Draft" })).is_ok());
            let id = open_file(&d, format!("{stem} (watermark).pdf")).unwrap();
            assert!(handle(&d, &json!({ "do": "text", "session": id, "page": 0 })).unwrap().to_string().contains("Draft"));
            assert!(ask(name, json!({ "what": "locked", "password": "walnut" })).is_ok());
            let locked = d.get_file(&format!("{stem} (locked).pdf")).unwrap();
            let open = |p: &str| Viewer::open_with(locked.clone(), p, &commonty_pdf::Cancel::new());
            assert!(open("").is_err() && open("walnuts").is_err() && open("walnut").is_ok());
        }
        let count = d.things().unwrap().len();
        // refused, and nothing written: one that wants a password, what is no PDF of the person's, and what is no change for several
        for (name, more) in [("Taxes/lease (locked).pdf", json!({ "what": "watermark", "text": "Draft" })), ("gone.pdf", json!({ "what": "smaller" })), (".commonty/x.pdf", json!({ "what": "smaller" })),
            (N, json!({ "what": "locked", "password": "" })), (N, json!({ "what": "locked" })), (N, json!({ "what": "watermark", "text": " " })), (N, json!({ "what": "mended" })), (N, json!({}))] {
            let why = ask(name, more).unwrap_err();
            assert!(!why.contains("walnut"), "{why}");
        }
        assert_eq!(d.things().unwrap().len(), count);
        assert_eq!((d.get_file(N).unwrap(), d.get_file("Taxes/photo.pdf").unwrap()), (was, photo));
    }

    #[test]
    fn numbers_run_on_over_several_pdfs_and_the_originals_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, was) = device(tmp.path());
        let second = crate::walk_pdf::file(2);
        d.save_file("Taxes/receipt.PDF", &second).unwrap();
        let ask = |what: &str, name: &str, first: u64| handle(&d, &json!({ "do": what, "name": name, "text": "Smith {n:6}", "top": false, "side": 2, "size": 10, "first": first }));
        assert_eq!(ask("numberable", N, 0).unwrap(), json!({ "pages": 3 }));
        assert_eq!(ask("numbered", N, 9).unwrap(), json!({ "name": "lease (numbered).pdf", "next": 12 }));
        assert_eq!(ask("numbered", "Taxes/receipt.PDF", 12).unwrap(), json!({ "name": "receipt (numbered).PDF", "next": 14 }));
        let mut all = vec![];
        for n in ["Taxes/lease (numbered).pdf", "Taxes/receipt (numbered).PDF"] {
            let id = open_file(&d, n.into()).unwrap();
            let pages = handle(&d, &json!({ "do": "info", "session": id })).unwrap()["pages"].as_array().unwrap().len();
            for page in 0..pages {
                all.push(handle(&d, &json!({ "do": "text", "session": id, "page": page })).unwrap().to_string());
            }
        }
        assert_eq!(all.len(), 5);
        for (i, says) in all.iter().enumerate() {
            assert!(says.contains(&format!("{:06}", 9 + i)), "{i}: {says}");
        }
        assert_eq!((d.get_file(N).unwrap(), d.get_file("Taxes/receipt.PDF").unwrap()), (was, second));
        // numbered once more, a copy is another file
        assert_eq!(ask("numbered", N, 1).unwrap()["name"], "lease (numbered, 2).pdf");
        // what cannot be is told before anything is written
        let heads = d.things().unwrap().len();
        let id = open_file(&d, N.into()).unwrap();
        handle(&d, &json!({ "do": "lock", "session": id, "password": "walnut" })).unwrap();
        d.save_file("torn.pdf", &crate::walk_pdf::file(2)[..700]).unwrap();
        for bad in ["Taxes/lease (locked).pdf", "torn.pdf", "gone.pdf", "../Taxes/lease.pdf", ".commonty/x.pdf"] {
            assert!(ask("numberable", bad, 1).is_err() && ask("numbered", bad, 1).is_err(), "{bad}");
        }
        assert!(handle(&d, &json!({ "do": "numbered", "name": N, "text": "no number", "top": false, "side": 2, "size": 10, "first": 1 })).is_err());
        assert_eq!(d.things().unwrap().len(), heads + 2);
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(ask("numbered", N, 1).is_err());
    }

    #[test]
    fn pictures_become_a_pdf_and_pages_become_pictures() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _) = device(tmp.path());
        let png = commonty_pdf::raster::Bitmap::new(30, 20, 1000).unwrap().to_png().unwrap();
        d.save_file("Holiday/Beach.PNG", &png).unwrap();
        d.save_file("torn.jpg", b"no picture").unwrap();
        let make = |names: Value| handle(&d, &json!({ "do": "album", "names": names }));
        assert_eq!(make(json!(["Holiday/Beach.PNG", "Holiday/Beach.PNG"])).unwrap(), json!({ "name": "Holiday/Beach.pdf" }));
        assert_eq!(make(json!(["Holiday/Beach.PNG"])).unwrap(), json!({ "name": "Holiday/Beach (2).pdf" }));
        let made = open_file(&d, "Holiday/Beach.pdf".into()).unwrap();
        assert_eq!(handle(&d, &json!({ "do": "info", "session": made })).unwrap()["pages"].as_array().unwrap().len(), 2);
        assert!(make(json!(["torn.jpg"])).unwrap_err().starts_with("“torn.jpg”: "));
        for bad in [json!([]), json!([N]), json!(["gone.png"]), json!(["../Holiday/Beach.PNG"]), json!("Holiday/Beach.PNG"), json!([1])] {
            assert!(make(bad).is_err());
        }
        // a page as a picture beside it, as large as asked
        let id = json!(open_file(&d, N.into()).unwrap());
        let ask = |a: Value| { let mut a = a; a["session"] = id.clone(); handle(&d, &a) };
        let page = |more: Value| { let mut a = json!({ "do": "asPicture", "page": 1, "dots": 144 }); a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); ask(a) };
        assert_eq!(page(json!({})).unwrap(), json!({ "name": "lease (page 2).png" }));
        assert_eq!(page(json!({ "jpeg": true })).unwrap(), json!({ "name": "lease (page 2).jpg" }));
        assert_eq!(page(json!({})).unwrap(), json!({ "name": "lease (page 2, 2).png" }));
        let size = |n: &str| { let p = commonty_pdf::photo::raw(&d.get_file(n).unwrap(), 1 << 26).unwrap(); (p.width, p.height) };
        let want = { let p = &ask(json!({ "do": "info" })).unwrap()["pages"][1]; (p["w"].as_f64().unwrap() * 2.0, p["h"].as_f64().unwrap() * 2.0) };
        for n in ["Taxes/lease (page 2).png", "Taxes/lease (page 2).jpg"] {
            let (w, h) = size(n);
            assert!((w as f64 - want.0).abs() < 2.0 && (h as f64 - want.1).abs() < 2.0, "{w} {h} {want:?}");
        }
        for bad in [json!({ "page": 9 }), json!({ "dots": 1 }), json!({ "dots": 1e9 }), json!({ "dots": "x" }), json!({ "page": -1 })] {
            assert!(page(bad).is_err());
        }
        // and a picture among the pages of a PDF
        let names = ask(json!({ "do": "addable", "pictures": true })).unwrap().to_string();
        assert!(names.contains("Beach.PNG") && !ask(json!({ "do": "addable" })).unwrap().to_string().contains("Beach.PNG"));
        let got = ask(json!({ "do": "add", "name": "Holiday/Beach.PNG" })).unwrap();
        assert_eq!(got["pages"].as_array().unwrap().len(), 1);
        assert!(ask(json!({ "do": "add", "name": "torn.jpg" })).is_err());
        assert!(ask(json!({ "do": "add", "read": true, "name": "Holiday/Beach.PNG" })).is_err());
    }

    #[test]
    fn a_picture_of_the_persons_own_goes_onto_a_page_and_nothing_else_does() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let png = commonty_pdf::raster::Bitmap::new(30, 20, 1000).unwrap().to_png().unwrap();
        d.save_file("Holiday/Beach.PNG", &png).unwrap();
        d.save_file("torn.jpg", b"no picture").unwrap();
        d.save_file("notes.txt", b"words").unwrap();
        let id = json!(open_file(&d, N.into()).unwrap());
        let ask = |a: Value| { let mut a = a; a["session"] = id.clone(); handle(&d, &a) };
        let names = ask(json!({ "do": "pictures" })).unwrap();
        let mut names: Vec<&str> = names.as_array().unwrap().iter().filter_map(Value::as_str).collect();
        names.sort();
        assert_eq!(names, ["Holiday/Beach.PNG", "torn.jpg"]);
        for name in ["notes.txt", N, "gone.png", "../Holiday/Beach.PNG"] {
            assert!(ask(json!({ "do": "picture", "name": name })).is_err(), "{name}");
        }
        assert!(ask(json!({ "do": "picture", "name": "torn.jpg" })).unwrap_err().contains("Only JPEG and PNG"));
        assert_eq!(ask(json!({ "do": "picture", "name": "Holiday/Beach.PNG" })).unwrap(), json!({ "picture": 0, "w": 30, "h": 20 }));
        let mark = json!({ "page": 0, "kind": "picture", "color": "#000000", "text": "", "picture": 0, "from": [10, 20], "to": [70, 60] });
        let new = ask(json!({ "do": "save", "marks": { "gone": [], "new": [mark] } })).unwrap();
        assert_eq!(handle(&d, &json!({ "do": "marks", "session": new["session"], "page": 0 })).unwrap()["marks"][0]["kind"], "picture");
        assert!(d.get_file(N).unwrap().starts_with(&file) && d.get_file("Holiday/Beach.PNG").unwrap() == png);
        // a mail's PDF takes none, nor does one that is closed
        let mail = open_attached(&d, "lease.pdf".into(), file).unwrap();
        for session in [json!(mail), id.clone(), json!(null)] {
            for a in [json!({ "do": "pictures", "session": session }), json!({ "do": "picture", "name": "Holiday/Beach.PNG", "session": session })] {
                assert!(handle(&d, &a).is_err(), "{a}");
            }
            assert!(takes_pictures(&d, &json!({ "session": session })).is_err());
        }
    }

    #[test]
    fn a_pdf_is_given_a_title_and_a_copy_has_none() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _) = device(tmp.path());
        let id = json!(open_file(&d, N.into()).unwrap());
        let new = handle(&d, &json!({ "do": "save", "session": id, "details": ["The lease", "Ann Lee", "", ""] })).unwrap()["session"].clone();
        let of = |id: &Value| handle(&d, &json!({ "do": "details", "session": id })).unwrap()["said"].clone();
        assert_eq!(of(&new), json!(["The lease", "Ann Lee", "", ""]));
        let got = handle(&d, &json!({ "do": "bared", "session": new })).unwrap();
        assert_eq!(got, json!({ "name": "lease (no hidden information).pdf", "signed": false }));
        let copy = d.get_file("Taxes/lease (no hidden information).pdf").unwrap();
        assert!(!says(&copy, "The lease") && !says(&copy, "Ann Lee"));
        assert_eq!(of(&json!(open_file(&d, "Taxes/lease (no hidden information).pdf".into()).unwrap())), json!(["", "", "", ""]));
        assert!(says(&d.get_file(N).unwrap(), "The lease"));
        for bad in [json!(["a"]), json!("a"), json!([1, 2, 3, 4])] {
            assert!(handle(&d, &json!({ "do": "save", "session": new, "details": bad })).is_err());
        }
    }

    #[test]
    fn a_pdf_is_held_against_what_it_was_and_against_another() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        d.save_file("other.pdf", &crate::walk_pdf::file(2)).unwrap();
        let ask = |s: &Value, a: Value| { let mut a = a; a["session"] = s.clone(); handle(&d, &a) };
        let id = json!(open_file(&d, N.into()).unwrap());
        assert_eq!(ask(&id, json!({ "do": "past" })).unwrap(), json!([]));
        let id = handle(&d, &without_the_first(&id)).unwrap()["session"].clone();
        let past = ask(&id, json!({ "do": "past" })).unwrap();
        assert_eq!(past.as_array().unwrap().len(), 1);
        let was = ask(&id, json!({ "do": "add", "read": true, "version": past[0]["version"] })).unwrap();
        let got = ask(&id, json!({ "do": "compare", "with": was["session"] })).unwrap();
        // the first page went, and the others are the same ones
        assert_eq!(got["pages"], json!([[1, 0], [2, 1]]), "{got}");
        assert!(got["changes"].as_array().unwrap().iter().all(|c| c["was"]["page"] == 0 && c["now"]["text"] == ""), "{got}");
        assert!(ask(&id, json!({ "do": "add", "read": true, "name": "other.pdf" })).is_ok());
        // no version of another file, and none that is not there
        let theirs = json!(open_file(&d, "other.pdf".into()).unwrap());
        for version in [past[0]["version"].clone(), json!("1.1"), json!("x"), json!("")] {
            assert!(ask(&theirs, json!({ "do": "add", "read": true, "version": version })).is_err(), "{version}");
        }
        let mail = json!(open_attached(&d, "lease.pdf".into(), file).unwrap());
        assert!(ask(&mail, json!({ "do": "past" })).is_err());
        assert!(ask(&id, json!({ "do": "compare", "with": 999_999 })).is_err());
    }

    #[test]
    fn pages_of_another_pdf_are_put_in_and_it_stays_as_it_is() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let two = "receipt.PDF";
        let other = String::from_utf8(crate::walk_pdf::file(2)).unwrap().replace("(Page ", "(Leaf ").into_bytes();
        d.save_file(two, &other).unwrap();
        d.save_file("torn.pdf", &file[..file.len() / 2]).unwrap();
        d.save_file("notes.txt", b"no PDF").unwrap();
        let id = json!(open_file(&d, N.into()).unwrap());
        let ask = |mut a: Value| {
            a["session"] = if a["session"].is_null() { id.clone() } else { a["session"].clone() };
            handle(&d, &a)
        };
        let names = ask(json!({ "do": "addable" })).unwrap();
        let mut names: Vec<&str> = names.as_array().unwrap().iter().filter_map(Value::as_str).collect();
        names.sort();
        assert_eq!(names, [N, two, "torn.pdf"]);
        let why = ask(json!({ "do": "add", "name": "torn.pdf" })).unwrap_err();
        assert!(why.starts_with("“torn.pdf” cannot be added: "), "{why}");
        // only what is on the list
        for name in ["notes.txt", "gone.pdf", "../receipt.PDF"] {
            assert!(ask(json!({ "do": "add", "name": name })).is_err(), "{name}");
        }
        let got = ask(json!({ "do": "add", "name": two })).unwrap();
        let from = got["session"].clone();
        assert_eq!((got["pages"].as_array().unwrap().len(), &got["signed"]), (2, &json!(false)));
        // it is there for its pages: not to be saved
        assert!(handle(&d, &json!({ "do": "save", "session": from, "pages": [{ "page": 0, "turn": 1 }] })).is_err());
        let mixed = json!([{ "page": 1, "turn": 1, "from": from }, { "page": 2, "turn": 0 }, { "page": 0, "turn": 0, "from": from }, { "page": 0, "turn": 0 }]);
        let says = |f: &[u8]| {
            let v = Viewer::open(f.to_vec(), &commonty_pdf::Cancel::new()).unwrap();
            (0..v.info().pages.len()).map(|i| v.document().page_text(&v.document().pages(&commonty_pdf::Cancel::new()).unwrap()[i], &commonty_pdf::Cancel::new()).unwrap().lines()[0].text.clone()).collect::<Vec<_>>()
        };
        // some of them as a PDF of their own
        let part = ask(json!({ "do": "extract", "pages": [mixed[0], mixed[1]] })).unwrap();
        assert_eq!(part["name"], json!("lease (2 pages).pdf"));
        assert_eq!(says(&d.get_file("Taxes/lease (2 pages).pdf").unwrap()), ["Leaf 2", "Page 3"]);
        let out = ask(json!({ "do": "save", "pages": mixed })).unwrap();
        assert_eq!(out["pages"].as_array().unwrap().len(), 4);
        let new = d.get_file(N).unwrap();
        assert_eq!(says(&new), ["Leaf 2", "Page 3", "Leaf 1", "Page 1"]);
        assert!(!new.windows(8).any(|w| w == b"(Page 2)"));
        assert_eq!(d.get_file(two).unwrap(), other);
        // one of its own twice, an empty one, and a page of the other twice; which is the empty one is found
        let more = json!([{ "page": 0, "turn": 0 }, { "page": 0, "turn": 1, "copy": true }, { "blank": [300, 200], "turn": 0 }, { "page": 1, "turn": 0, "from": from }, { "page": 1, "turn": 0, "from": from }]);
        let part = ask(json!({ "do": "extract", "session": out["session"], "pages": more })).unwrap();
        let part = json!(open_file(&d, format!("Taxes/{}", part["name"].as_str().unwrap())).unwrap());
        assert_eq!(ask(json!({ "do": "blanks", "session": part })).unwrap(), json!({ "pages": [2], "next": null }));
        assert_eq!(ask(json!({ "do": "info", "session": part })).unwrap()["pages"].as_array().unwrap().len(), 5);
        for bad in [json!([1]), json!("x"), json!([0, 5]), json!([-3, 5])] {
            assert!(ask(json!({ "do": "extract", "session": out["session"], "pages": [{ "blank": bad, "turn": 0 }] })).is_err());
        }
        // one no longer open is never taken for a page of the file's own
        let now = out["session"].clone();
        ask(json!({ "do": "close", "session": from })).unwrap();
        for bad in [json!([{ "page": 0, "turn": 1, "from": from }]), json!([{ "page": 0, "turn": 1, "from": "x" }]), json!([{ "page": 7, "turn": 0 }])] {
            for how in ["save", "extract"] {
                assert!(handle(&d, &json!({ "do": how, "session": now, "pages": bad })).is_err());
            }
        }
        d.lock(Why::Asked);
        assert!(ask(json!({ "do": "addable", "session": now })).is_err() && ask(json!({ "do": "add", "session": now, "name": two })).is_err());
    }

    #[test]
    fn pages_become_a_pdf_of_their_own_and_the_original_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let id = json!(open_file(&d, N.into()).unwrap());
        let ask = |pages: Value| handle(&d, &json!({ "do": "extract", "session": id, "pages": pages }));
        let two = json!([{ "page": 1, "turn": 0 }, { "page": 2, "turn": 1 }]);
        assert_eq!(ask(two.clone()).unwrap(), json!({ "name": "lease (pages 2 to 3).pdf", "signed": false }));
        let new = d.get_file("Taxes/lease (pages 2 to 3).pdf").unwrap();
        let says = |f: &[u8], what: &str| f.windows(what.len()).any(|w| w == what.as_bytes());
        assert!(!says(&new, "(Page 1)") && says(&new, "(Page 2)") && says(&new, "(Page 3)"));
        assert_eq!(Viewer::open(new, &commonty_pdf::Cancel::new()).unwrap().info().sizes(), json!([{ "w": 595.0, "h": 842.0 }, { "w": 842.0, "h": 595.0 }]));
        assert_eq!(d.get_file(N).unwrap(), file);
        // the same again never takes the place of the first
        assert_eq!(ask(two.clone()).unwrap()["name"], json!("lease (pages 2 to 3, 2).pdf"));
        assert_eq!(ask(json!([{ "page": 2, "turn": 0 }])).unwrap()["name"], json!("lease (page 3).pdf"));
        assert_eq!(ask(json!([{ "page": 2, "turn": 0 }, { "page": 0, "turn": 0 }])).unwrap()["name"], json!("lease (2 pages).pdf"));
        // called after a line of the contents list, and nothing of that leads elsewhere
        let called = |called: &str| handle(&d, &json!({ "do": "extract", "session": id, "pages": [{ "page": 0, "turn": 0 }], "called": called })).unwrap()["name"].clone();
        assert_eq!(called("1. Rent: how\u{7} much?"), json!("lease (1. Rent how much).pdf"));
        assert_eq!(called("../../x"), json!("lease (x).pdf"));
        assert_eq!(called(" /.. "), json!("lease (page 1).pdf"));
        // all, none, one twice, one that is not there
        for bad in [json!([{ "page": 0, "turn": 0 }, { "page": 1, "turn": 0 }, { "page": 2, "turn": 0 }]), json!([]), json!([{ "page": 1, "turn": 0 }, { "page": 1, "turn": 0 }]), json!([{ "page": 9, "turn": 0 }])] {
            assert!(ask(bad).is_err());
        }
        // what a mail brought is only read
        let mail = json!(open_attached(&d, "x.pdf".into(), file).unwrap());
        assert!(handle(&d, &json!({ "do": "extract", "session": mail, "pages": two })).is_err());
        d.lock(Why::Asked);
        assert!(ask(json!([{ "page": 1, "turn": 0 }])).is_err());
    }

    #[test]
    fn a_redacted_pdf_is_a_file_of_its_own_and_the_original_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let id = json!(open_file(&d, N.into()).unwrap());
        let write = json!({ "do": "redacted", "session": id, "replace": false });
        assert!(handle(&d, &write).is_err());
        let made = handle(&d, &covered(&id)).unwrap();
        // the word stands on the other two pages as well, which the person is told
        assert_eq!(made, json!({ "left": [{ "text": "Page", "pages": [1, 2] }], "name": "lease (redacted).pdf" }));
        // nothing is written before the person says where it goes
        assert!(d.get_file(NEW).is_err());
        assert_eq!(handle(&d, &write).unwrap(), json!({ "name": "lease (redacted).pdf" }));
        let new = d.get_file(NEW).unwrap();
        assert!(says(&file, "Page 1") && !says(&new, "Page 1") && says(&new, "Page 2") && says(&new, "Page 3"));
        assert_eq!((d.get_file(N).unwrap(), heads(&d)), (file.clone(), 1));
        d.with_client(|c| { assert_eq!(c.versions_of(NEW).len(), 1); Ok(()) }).unwrap();
        // written once; the next is another file, and the first stays
        assert!(handle(&d, &write).is_err());
        assert_eq!(handle(&d, &covered(&id)).unwrap()["name"], json!("lease (redacted, 2).pdf"));
        handle(&d, &write).unwrap();
        assert_eq!(d.get_file(NEW).unwrap(), new);
        assert!(d.get_file("Taxes/lease (redacted, 2).pdf").is_ok());
        // a window that names a place is not listened to, nor one for a mail's
        let mail = json!(open_attached(&d, "x.pdf".into(), file.clone()).unwrap());
        assert_eq!(handle(&d, &covered(&mail)), Err("This PDF cannot be saved here.".into()));
        for boxes in [json!([]), json!(null), json!([[9, [0, 0, 9, 9]]]), json!([[0, [0, 0, "x", 9]]])] {
            assert!(handle(&d, &json!({ "do": "redact", "session": id, "boxes": boxes })).is_err());
        }
        // what was made is let go with a lock
        handle(&d, &covered(&id)).unwrap();
        d.lock(Why::Asked);
        assert_eq!(handle(&d, &write), Err("locked".into()));
        d.unlock(Some(PIN)).unwrap();
        assert!(handle(&d, &write).is_err());
        assert_eq!(d.get_file(N).unwrap(), file);
    }

    #[test]
    fn a_copy_with_a_password_is_beside_the_original_and_so_is_one_freed_of_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let id = json!(open_file(&d, N.into()).unwrap());
        let ask = |a: Value| handle(&d, &a);
        assert!(ask(json!({ "do": "unlocked", "session": id })).unwrap_err().contains("no password"));
        assert!(ask(json!({ "do": "lock", "session": id, "password": "" })).is_err());
        let made = ask(json!({ "do": "lock", "session": id, "password": "open sesame" })).unwrap();
        assert_eq!((&made["name"], &made["signed"], d.get_file(N).unwrap()), (&json!("lease (locked).pdf"), &json!(false), file.clone()));
        let there = N.replace("lease.pdf", "lease (locked).pdf");
        let id = json!(open_file(&d, there.clone()).unwrap());
        assert_eq!(ask(json!({ "do": "info", "session": id })).unwrap(), json!({ "locked": true }));
        // nothing is made of one that is still shut
        assert!(ask(json!({ "do": "unlocked", "session": id })).is_err());
        assert_eq!(ask(json!({ "do": "unlock", "session": id, "password": "open sesame" })).unwrap()["open"], true);
        assert_eq!(ask(json!({ "do": "info", "session": id })).unwrap()["password"], true);
        let free = ask(json!({ "do": "unlocked", "session": id })).unwrap();
        assert_eq!(free["name"], "lease (unlocked).pdf");
        // changed as any other, and what is saved wants the password still
        let shut = |f: &[u8]| Viewer::open(f.to_vec(), &commonty_pdf::Cancel::new()).err() == Some(Failure::Encrypted)
            && Viewer::open_with(f.to_vec(), "open sesame", &commonty_pdf::Cancel::new()).is_ok();
        let turned = ask(json!({ "do": "save", "session": id, "pages": [{ "page": 1, "turn": 1 }] })).unwrap();
        assert_eq!(turned["pages"].as_array().map(Vec::len), Some(1));
        assert!(shut(&d.get_file(&there).unwrap()));
        // redacted in its place it is locked, and stays open here
        ask(json!({ "do": "redact", "session": turned["session"], "boxes": [[0, [0, 0, 90, 90]]] })).unwrap();
        let done = ask(json!({ "do": "redacted", "session": turned["session"], "replace": true })).unwrap();
        assert_eq!(ask(json!({ "do": "info", "session": done["session"] })).unwrap()["password"], true);
        assert!(shut(&d.get_file(&there).unwrap()));
        assert_eq!(d.get_file(N).unwrap(), file);
        let id = json!(open_file(&d, N.replace("lease.pdf", "lease (unlocked).pdf")).unwrap());
        let info = ask(json!({ "do": "info", "session": id })).unwrap();
        assert_eq!((info["pages"].as_array().map(Vec::len), &info["password"]), (Some(3), &json!(false)));
    }

    #[test]
    fn a_smaller_copy_is_beside_the_original() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let ask = |a: Value| handle(&d, &a);
        let id = json!(open_file(&d, N.into()).unwrap());
        assert!(ask(json!({ "do": "lighter", "session": id })).unwrap_err().contains("hardly get smaller"));
        let photo = crate::walk_pdf::photo();
        d.save_file("Taxes/photo.pdf", &photo).unwrap();
        let id = json!(open_file(&d, "Taxes/photo.pdf".into()).unwrap());
        let made = ask(json!({ "do": "lighter", "session": id, "low": true })).unwrap();
        let new = d.get_file("Taxes/photo (smaller).pdf").unwrap();
        assert_eq!((&made["name"], &made["was"], &made["now"]), (&json!("photo (smaller).pdf"), &json!(photo.len()), &json!(new.len())));
        assert!(new.len() * 10 < photo.len());
        assert_eq!((d.get_file("Taxes/photo.pdf").unwrap(), d.get_file(N).unwrap()), (photo.clone(), file));
        // a mail's is not kept here, so there is no place beside it
        let mail = json!(open_attached(&d, "x.pdf".into(), photo).unwrap());
        assert!(ask(json!({ "do": "lighter", "session": mail })).is_err());
    }

    #[test]
    fn a_redacted_pdf_replaces_the_original_only_when_the_person_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _) = device(tmp.path());
        let first = d.with_client(|c| Ok(c.heads_of(N)[0].id)).unwrap();
        let id = json!(open_file(&d, N.into()).unwrap());
        handle(&d, &covered(&id)).unwrap();
        let out = handle(&d, &json!({ "do": "redacted", "session": id, "replace": true })).unwrap();
        assert_eq!((&out["beside"], out["pages"].as_array().map(Vec::len)), (&json!(false), Some(3)));
        assert!(!says(&d.get_file(N).unwrap(), "Page 1") && d.get_file(NEW).is_err() && heads(&d) == 1);
        // the version before is still kept, as the screen says
        d.with_client(|c| { assert!(c.versions_of(N).iter().any(|v| v.id == first) && !c.is_forgotten(first)); Ok(()) }).unwrap();
        // and the new one is open in its place
        assert_eq!(handle(&d, &json!({ "do": "text", "session": out["session"], "page": 0 })).unwrap()["lines"], json!([]));
        assert!(handle(&d, &json!({ "do": "info", "session": id })).is_err());
    }

    #[test]
    fn what_another_device_saved_meanwhile_is_kept_beside_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _) = device(tmp.path());
        let id = open_file(&d, N.into()).unwrap();
        d.save_file(N, &crate::walk_pdf::file(5)).unwrap();
        let out = handle(&d, &without_the_first(&json!(id))).unwrap();
        assert_eq!(out["beside"], json!(true));
        assert_eq!(heads(&d), 2);
    }

    // the other device tells of its version before the contents are up
    #[test]
    fn a_version_still_on_its_way_is_kept_beside_the_save() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = with_slow_box(&tmp.path().join("a"));
        d.unlock(Some(PIN)).unwrap();
        d.save_file(N, &crate::walk_pdf::file(3)).unwrap();
        until_whole(&d);
        let mut other = second(&d, &tmp.path().join("b"), &slow);
        let newer = crate::walk_pdf::file(5);
        other.upload_elsewhere = true;
        other.put(N, &newer).unwrap();
        other.sync().unwrap();
        d.sync_whole().unwrap();
        assert!(d.with_client(|c| Ok(c.on_its_way(N))).unwrap());

        let id = open_file(&d, N.into()).unwrap();
        let out = handle(&d, &without_the_first(&json!(id))).unwrap();
        let mine = d.get_file(N).unwrap();
        other.upload_elsewhere = false;
        other.sync().unwrap();
        until_whole(&d);
        let listed: Vec<Vec<u8>> = d.with_client(|c| Ok(c.list().iter().filter(|l| l.path == N).map(|l| c.get(&l.name).unwrap()).collect())).unwrap();
        assert!(listed.len() == 2 && listed.contains(&mine) && listed.contains(&newer), "{} listed", listed.len());
        assert_eq!(out["beside"], json!(true));
    }

    // renamed while it is open, here or on another device: the save goes into
    // it, and what is made of it lies beside it there
    #[test]
    fn a_save_goes_into_the_file_under_its_new_name() {
        const TO: &str = "Home/lease 2027.pdf";
        for elsewhere in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let (d, slow) = with_slow_box(&tmp.path().join("a"));
            let file = crate::walk_pdf::file(3);
            d.save_file(N, &file).unwrap();
            until_whole(&d);
            let mut other = second(&d, &tmp.path().join("b"), &slow);
            let id = open_file(&d, N.into()).unwrap();
            if elsewhere {
                other.rename(N, TO).unwrap();
                other.sync().unwrap();
                until_whole(&d);
            } else {
                d.with_client_mut(|c| c.rename(N, TO).map_err(|e| e.to_string())).unwrap();
            }
            let taken = handle(&d, &json!({ "do": "extract", "session": id, "pages": [{ "page": 0, "turn": 0 }] })).unwrap();
            assert!(d.get_file(&format!("Home/{}", taken["name"].as_str().unwrap())).is_ok(), "{taken}, elsewhere {elsewhere}");
            let out = handle(&d, &without_the_first(&json!(id))).unwrap();
            assert_eq!((&out["beside"], &out["named"]), (&json!(false), &json!(TO)), "elsewhere {elsewhere}");
            assert!(heads(&d) == 0 && d.get_file(TO).unwrap() != file);
            let again = handle(&d, &json!({ "do": "save", "session": out["session"], "pages": [{ "page": 0, "turn": 0 }] })).unwrap();
            assert_eq!((&again["beside"], &again["named"]), (&json!(false), &Value::Null));
            assert_eq!(d.with_client(|c| Ok(c.heads_of(TO).len())).unwrap(), 1);
        }
    }

    // it is stored at another name than it is shown under
    #[test]
    fn a_conflict_copy_says_nothing_of_another_device() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _) = device(tmp.path());
        let id = open_file(&d, N.into()).unwrap();
        d.save_file(N, &crate::walk_pdf::file(5)).unwrap();
        handle(&d, &without_the_first(&json!(id))).unwrap();
        let copy = d.with_client(|c| Ok(c.list().into_iter().find(|l| l.conflict).unwrap().name)).unwrap();
        let id = open_file(&d, copy).unwrap();
        assert_eq!(handle(&d, &without_the_first(&json!(id))).unwrap()["beside"], json!(false));
        assert_eq!(heads(&d), 2);
    }

    #[test]
    fn nothing_is_written_for_a_refusal_a_mail_or_a_locked_app() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, file) = device(tmp.path());
        let id = open_file(&d, N.into()).unwrap();
        for pages in [json!([]), json!([{ "page": 9, "turn": 0 }]), json!(null)] {
            assert!(handle(&d, &json!({ "do": "save", "session": id, "pages": pages })).is_err());
        }
        // opened by Mail: no file of the person's, and no name taken from the window
        let mail = open(&d, file.clone()).unwrap();
        let mut asked = without_the_first(&json!(mail));
        asked["name"] = json!(N);
        assert_eq!(handle(&d, &asked), Err("This PDF cannot be saved here.".into()));
        d.lock(Why::Asked);
        assert_eq!(handle(&d, &without_the_first(&json!(id))), Err("locked".into()));
        d.unlock(Some(PIN)).unwrap();
        assert_eq!(d.get_file(N).unwrap(), file);
        assert_eq!(heads(&d), 1);
    }
}
