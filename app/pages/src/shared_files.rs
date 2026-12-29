// The files of a page other people see (docs/design/pages.md, Files of a page): each is
// an object of the page's shared content under the name its block has, so whoever has the
// page has it. One put in here is on this device's disk first, sealed, as in one's own
// pages; one that stood in one's own page goes from there. The words go first, then each
// file in a turn of its own: a film holds nobody's words up
use super::*;
use crate::attach::{is_page_file, is_picture, kept, SHOW_MOST};
use crate::pages::file_parts;
use std::io::{Read as _, Write};

// one's own files that a page here names, until they stand in shared content
const WANTED: &str = "wanted";
// the pictures one look at a page brings along, all together
const PICTURES_MOST: u64 = 40 << 20;

pub(super) fn wanted(dir: &Path, key: &dyn DeviceKey) -> Result<BTreeSet<String>, String> {
    Ok(read_sealed(&dir.join(WANTED), key)?.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default())
}

/// The page files a change from the window names
pub(super) fn named(v: &Value, to: &mut BTreeSet<String>) {
    match v {
        Value::String(s) if is_page_file(s) => { to.insert(s.clone()); }
        Value::Array(l) => l.iter().for_each(|v| named(v, to)),
        Value::Object(o) => o.values().for_each(|v| named(v, to)),
        _ => {}
    }
}

impl Place {
    fn has_file(&self, path: &str) -> bool { self.names.as_ref().is_some_and(|n| n.contains(path)) }

    /// These are to go with the page, where they are not there. Only what this person put
    /// in themselves: a name somebody else wrote brings nothing out of one's own files
    pub(super) fn want(&mut self, files: BTreeSet<String>) -> Result<(), String> {
        let k = kept(&self.open.dir);
        let new: Vec<String> = files.into_iter().filter(|f| !self.has_file(f) && !self.wanted.contains(f) && k.at(f).is_none()).collect();
        if new.is_empty() { return Ok(()); }
        self.wanted.extend(new);
        self.keep_wanted()
    }
    fn keep_wanted(&self) -> Result<(), String> {
        keep_file(&self.open.dir, &self.open.seal, WANTED, json!(self.wanted).to_string().as_bytes(), None)
    }
}

// the shared content a file is in, or waits to go to
fn place_of(d: &Device, path: &str) -> Option<(Namespace, PathBuf)> {
    let s = d.this_sitting()?;
    load(d, &s).ok()?;
    s.memory(|p: &mut Places| p.all.values().find(|x| !x.left && (x.has_file(path) || kept(&x.open.dir).at(path).is_some())).map(|x| (x.ns.clone(), x.open.dir.clone())))?
}

/// Where a file put into this page is kept until it is sent; None: a page of one's own
pub(crate) fn takes(d: &Device, page: &str) -> Option<Result<(PathBuf, Key), String>> {
    let s = d.this_sitting()?;
    if let Err(e) = load(d, &s) { return Some(Err(e)); }
    s.memory(|p: &mut Places| {
        let at = p.holding(page)?.clone();
        let x = p.all.get_mut(&at)?;
        if !x.has.may { return Some(Err("You can read this page, not change it".into())); }
        Some(x.open.pages.takes_files(page).map(|()| (x.open.dir.clone(), x.open.seal)))
    })?
}

/// A file a shared page names: whether this device has it (None: not in shared content yet),
/// and whether it is this device's to send there still
pub(crate) type States = Vec<(String, Option<bool>, bool)>;

/// The files a shared page names; None: a page of one's own
pub(crate) fn states(d: &Device, page: &str) -> Option<Result<States, String>> {
    let s = d.this_sitting()?;
    if let Err(e) = load(d, &s) { return Some(Err(e)); }
    s.memory(|p: &mut Places| {
        let at = p.holding(page)?.clone();
        let x = p.all.get_mut(&at)?;
        let k = kept(&x.open.dir);
        Some(x.open.pages.files_of(page).map(|l| l.into_iter().map(|f| {
            let is = if k.at(&f).is_some() { Some(true) } else { x.has_file(&f).then_some(false) };
            let waits = !x.has_file(&f) && (is == Some(true) || x.wanted.contains(&f));
            (f, is, waits)
        }).collect()))
    })?
}

/// Why a file kept here did not go to the shared content its page is in, when that was tried last
pub(crate) fn why(d: &Device, path: &str) -> Option<String> { kept(&place_of(d, path)?.1).why(path) }

/// The photos and files of somebody's own that this shared page names: no copy of them went
/// along, so nobody else sees them. Only said, never copied later by itself: anybody who
/// writes here may write a name of the person's Files
pub(crate) fn loose(d: &Device, page: &str) -> Vec<Value> {
    d.this_sitting().and_then(|s| s.memory(|p: &mut Places| {
        let at = p.holding(page)?.clone();
        let x = p.all.get_mut(&at).filter(|x| x.has.may && (x.has.whose != Whose::Mine || x.has.people > 0))?;
        Some(x.open.pages.loose(page).ok()?.into_iter().filter(|l| l["page"] == *page).collect())
    })).flatten().unwrap_or_default()
}

/// A file of a shared page, whole, or an error where it holds more than `most`; None: it
/// is not in shared content
pub(crate) fn file(d: &Device, path: &str, most: u64) -> Option<Result<Vec<u8>, String>> {
    let (ns, dir) = place_of(d, path)?;
    let (k, large) = (kept(&dir), || Err("too large to show here: save it to open it".to_string()));
    let here = || k.at(path).map(|f| if f.metadata().is_ok_and(|m| m.len() > most) { large() } else { k.read(d, path) });
    if let Some(r) = here() { return Some(r); }
    // one picture of a page after the other is asked for: the first brings them all
    let looking = d.this_sitting()?.memory(|p: &mut Places| p.looking.clone())?;
    let _one = looking.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = here() { return Some(r); }
    let page = file_parts(path)?.0.to_string();
    Some(d.with_shared_device(ns, false, |c, key| {
        let size = |p: &str| c.entries().into_iter().find(|e| e.name == p).map(|e| e.size);
        if size(path).ok_or("no such file")? > most { return large(); }
        checked(c.author(path))?;
        let bytes = c.get(path)?;
        if !is_picture(path) { return Ok(bytes); }
        let keep = |p: &str, b: &[u8]| if let Err(e) = k.keep(&key.seal_public(), p, &mut &*b) { eprintln!("pages: a picture is not kept on this device: {e}"); };
        keep(path, &bytes);
        let mut left = PICTURES_MOST.saturating_sub(bytes.len() as u64);
        for e in c.entries() {
            if e.size > left.min(SHOW_MOST) || !is_picture(&e.name) || file_parts(&e.name).is_none_or(|(p, _)| p != page) || k.at(&e.name).is_some() { continue; }
            // the one asked for is had: another that does not come is asked for by itself
            let Ok(b) = checked(c.author(&e.name)).and_then(|()| c.get(&e.name)) else { continue };
            left -= b.len() as u64;
            keep(&e.name, &b);
        }
        Ok(bytes)
    }))
}

// a file somebody wrote who may write there: one of anybody else is as if it were not there
fn checked(author: Result<Option<Key>, String>) -> Result<(), String> {
    if matches!(author, Ok(Some(_))) { Ok(()) } else { Err("no such file".into()) }
}

/// The same into `to`, never whole in memory
pub(crate) fn file_to(d: &Device, path: &str, to: &mut dyn Write) -> Option<Result<(), String>> {
    let (ns, dir) = place_of(d, path)?;
    let k = kept(&dir);
    if k.at(path).is_some() { return Some(k.read_to(d, path, to)); }
    Some(d.with_shared(ns, false, |c| { checked(c.author(path))?; std::io::copy(&mut c.reader(path)?, to).map(|_| ()).map_err(|e| e.to_string()) }))
}

/// Whether a file waits to go out
pub(super) fn waits(d: &Device, x: &Place) -> bool { !x.left && x.has.may && x.names.is_some() && !going(d, x).is_empty() }

// what is to be sent, and on this device or in one's own storage: `Err` a file kept here,
// by its random part, `Ok` one's own by its name
fn going(d: &Device, x: &Place) -> Vec<Result<String, String>> {
    let ids: BTreeSet<&str> = x.names.iter().flatten().filter_map(|n| file_parts(n)).map(|(_, id)| id).collect();
    let here = kept(&x.open.dir).list().unwrap_or_default();
    let here = here.iter().filter(|f| f.extension().is_none()).filter_map(|f| f.file_name()?.to_str()).filter(|id| !ids.contains(id)).map(|id| Err(id.to_string()));
    let own = d.read_copy().ok();
    let own = |f: &str| kept(&d.dir.join("pages")).at(f).is_some() || own.as_ref().is_some_and(|c| c.resolve(f).is_ok());
    here.chain(x.wanted.iter().filter(|f| x.has_file(f) || own(f)).cloned().map(Ok)).collect()
}

/// Sends the files that wait, each in a turn of its own
pub(super) fn send(d: &Device, s: &Sitting, at: &str) -> Result<(), String> {
    let ready = |p: &mut Places| p.all.get(at).filter(|x| waits(d, x)).map(|x| (x.ns.clone(), x.open.dir.clone(), going(d, x)));
    let Some((ns, dir, list)) = s.memory(ready).ok_or("locked")? else { return Ok(()) };
    let (key, here, mut failed) = (key_of(d)?, kept(&dir), Ok(()));
    for one in list {
        let path = match one { Ok(f) => Ok(f), Err(id) => here.name_of(&id, key.clone()) };
        let done = path.and_then(|path| { let done = send_one(d, s, at, &ns, &here, &path); here.sent(&path, &done); done });
        if let Err(e) = done { failed = Err(e); }
    }
    failed
}

fn send_one(d: &Device, s: &Sitting, at: &str, ns: &Namespace, here: &commonty_app_device::kept::KeptFiles, path: &str) -> Result<(), String> {
    let mut tries = 0;
    loop {
        let done = d.with_shared_client(ns.clone(), true, |c, client, key| {
            if c.entries().iter().any(|e| e.name == path) { return Ok(()); }
            let now = now_ms() / 1000;
            let mut from = here.open(path, key.clone())?;
            if from.is_none() { from = kept(&d.dir.join("pages")).open(path, key.clone())?; }
            match from {
                Some(mut f) => c.put_reader(path, &mut f, now)?,
                None => c.put_reader(path, &mut client.reader(path).map_err(|e| e.to_string())?.by_ref(), now)?,
            }
            c.commit().map(|_| ())
        });
        match done {
            Ok(()) => break,
            Err(e) => {
                tries += 1;
                if tries >= TRIES { return Err(e); }
                // somebody else's turn in between
                std::thread::sleep(Duration::from_millis(200 * tries as u64));
            }
        }
    }
    s.memory(|p: &mut Places| {
        let Some(x) = p.all.get_mut(at) else { return Ok(()) };
        if let Some(n) = &mut x.names { n.insert(path.to_string()); }
        if x.wanted.remove(path) { x.keep_wanted()?; }
        // a picture stays, to be shown at once; a film is read from the boxes
        if let Some(f) = here.at(path).filter(|f| f.metadata().is_ok_and(|m| m.len() > SHOW_MOST)) { std::fs::remove_file(f).map_err(|e| e.to_string())?; }
        Ok(())
    }).ok_or("locked")?
}
