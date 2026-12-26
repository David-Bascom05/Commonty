//! Files put into a page from this device (docs/design/pages.md, Files of a
//! page). One is on this device's disk, whole and sealed to its key, when the
//! call returns, so it waits for no sync and no box; it goes to storage behind
//! that, as `.commonty/pages/<page>/f/<random>/<name>`. Only then does the
//! window write the block that names it
use crate::pages::{file_name, file_parts, file_path, ROOT};
use crate::{Docs, PagesExt};
use base64::Engine as _;
use commonty_app_core::message::{mime_for, safe_file_name};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::Sitting;
use commonty_storage::boxes::sync_dir;
use commonty_storage::keys::{seal_to, DeviceKey, Key};
use commonty_storage::Client;
use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufReader, Error, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What one drop or paste may hold: it goes through the window's memory
pub const DROP_MOST: usize = 100_000_000;
/// The largest picture shown in the page itself; a film or a sound goes through
/// the window's memory as a drop does
const SHOW_MOST: u64 = 20_000_000;
const FOLDER: &str = "files";
const PART: &str = ".part";
// what is sealed at once, so a file larger than memory passes
const PIECE: usize = 1 << 20;
const SEALED_MOST: usize = PIECE + 1024;

fn say(e: impl std::fmt::Display) -> String { e.to_string() }

// a piece: whether it is the last, its number, its bytes; the first holds the path
fn write_piece(f: &mut File, seal: &Key, last: bool, n: u64, bytes: &[u8]) -> Result<(), Error> {
    let mut plain = vec![last as u8];
    plain.extend(n.to_le_bytes());
    plain.extend(bytes);
    let sealed = seal_to(seal, &plain).map_err(Error::other)?;
    f.write_all(&(sealed.len() as u32).to_le_bytes())?;
    f.write_all(&sealed)
}

// Keeps what `from` gives in `dir`, under the random part of `path`: whole, or not at all
pub(crate) fn keep(dir: &Path, seal: &Key, path: &str, from: &mut dyn Read) -> Result<u64, String> {
    let dir = dir.join(FOLDER);
    let (_, id) = file_parts(path).ok_or("not a page's file")?;
    std::fs::create_dir_all(&dir).map_err(say)?;
    let part = dir.join(format!("{id}{PART}"));
    let done = write_all(&part, seal, path, from).and_then(|size| {
        std::fs::rename(&part, dir.join(id))?;
        sync_dir(&dir).map(|()| size)
    });
    done.map_err(|e| {
        let _ = std::fs::remove_file(&part);
        match e.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "this device's disk is full".to_string(),
            _ => e.to_string(),
        }
    })
}

fn write_all(part: &Path, seal: &Key, path: &str, from: &mut dyn Read) -> Result<u64, Error> {
    let mut f = File::create(part)?;
    write_piece(&mut f, seal, false, 0, path.as_bytes())?;
    let (mut size, mut n, mut buf) = (0, 1, Vec::with_capacity(PIECE));
    loop {
        buf.clear();
        (&mut *from).take(PIECE as u64).read_to_end(&mut buf)?;
        size += buf.len() as u64;
        let last = buf.len() < PIECE;
        write_piece(&mut f, seal, last, n, &buf)?;
        if last { break; }
        n += 1;
    }
    f.sync_all()?;
    Ok(size)
}

// a file kept here, read piece by piece
struct Kept {
    from: BufReader<File>,
    key: Arc<dyn DeviceKey>,
    path: String,
    n: u64,
    last: bool,
    piece: Vec<u8>,
    at: usize,
}

impl Kept {
    fn open(file: &Path, key: Arc<dyn DeviceKey>) -> Result<Kept, Error> {
        let mut k = Kept { from: BufReader::new(File::open(file)?), key, path: String::new(), n: 0, last: false, piece: vec![], at: 0 };
        k.piece_in()?;
        k.path = String::from_utf8(std::mem::take(&mut k.piece)).map_err(Error::other)?;
        k.at = 0;
        let of = file.file_name().and_then(|n| n.to_str());
        if file_parts(&k.path).map(|p| p.1) != of { return Err(Error::other("another file's")); }
        Ok(k)
    }
    fn piece_in(&mut self) -> Result<(), Error> {
        let mut len = [0u8; 4];
        self.from.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len) as usize;
        if len > SEALED_MOST { return Err(Error::other("not a piece")); }
        let mut sealed = vec![0u8; len];
        self.from.read_exact(&mut sealed)?;
        let mut plain = self.key.unseal(&sealed).map_err(Error::other)?;
        if plain.len() < 9 || plain[1..9] != self.n.to_le_bytes() { return Err(Error::other("a piece out of its place")); }
        self.last = plain[0] == 1;
        plain.drain(..9);
        (self.n, self.at, self.piece) = (self.n + 1, 0, plain);
        Ok(())
    }
}

impl Read for Kept {
    fn read(&mut self, out: &mut [u8]) -> Result<usize, Error> {
        while self.at == self.piece.len() {
            if self.last { return Ok(0); }
            self.piece_in()?;
        }
        let n = out.len().min(self.piece.len() - self.at);
        out[..n].copy_from_slice(&self.piece[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

fn kept_at(dir: &Path, path: &str) -> Option<PathBuf> {
    #[cfg(test)]
    tests::meanwhile("before");
    let at = file_parts(path).map(|(_, id)| dir.join(FOLDER).join(id)).filter(|p| p.is_file());
    #[cfg(test)]
    tests::meanwhile("after");
    at
}

// what the folder holds: nothing only where there is none, an unreadable one is an error
fn folder(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    match std::fs::read_dir(dir.join(FOLDER)) {
        Ok(files) => files.map(|f| f.map(|f| f.path())).collect(),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}

/// The app ended while one was written, a day ago or more: no block names it
pub(crate) fn tidy(dir: &Path) {
    let files = match folder(dir) {
        Ok(files) => files,
        Err(e) => { eprintln!("pages: the files kept here cannot be listed: {e}"); return; }
    };
    for f in files {
        let old = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d.as_secs() > 86_400));
        if old && f.extension().is_some() { let _ = std::fs::remove_file(f); }
    }
}

// What is kept here goes to storage: those that are there now, each with its path, to
// leave the folder once reads see them there. One that does not go now stays, and is
// read from here
type Stored = (Vec<(PathBuf, String)>, Result<(), String>);
fn store(client: &mut Client, dir: &Path) -> Result<Stored, String> {
    let mut given = vec![];
    let mut failed = Ok(());
    let files = folder(dir).map_err(say)?;
    #[cfg(test)]
    tests::meanwhile("listed");
    // not those still being written
    for file in files.into_iter().filter(|p| p.extension().is_none()) {
        let kept = match Kept::open(&file, client.device_key()) {
            // stored by the pass before this one, which took it out since the folder was read
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            kept => kept.map_err(say),
        };
        let one = kept.and_then(|k| {
            let path = k.path.clone();
            // in storage already, where the app ended before it left the folder
            let there = match client.resolve(&path) {
                Ok(_) => true,
                Err(commonty_storage::Error::NotFound(_)) => false,
                Err(e) => return Err(e.to_string()),
            };
            if !there { client.put_reader(&path, k).map_err(say)?; }
            Ok(path)
        });
        match one { Ok(path) => given.push((file, path)), Err(e) => failed = Err(e) }
    }
    if !given.is_empty() { client.save().map_err(say)?; }
    Ok((given, failed))
}

// Out of the folder goes only what a read that begins now finds in storage
fn leave(d: &Device, (given, failed): Stored) -> Result<(), String> {
    let c = d.read_copy()?;
    for (file, _) in given.into_iter().filter(|(_, path)| c.resolve(path).is_ok()) { gone(file)?; }
    failed
}

// two passes can both have stored one: the second finds it gone already
fn gone(file: PathBuf) -> Result<(), String> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(say(e)),
        _ => Ok(()),
    }
}

/// The same for a client that is no device's: nothing reads meanwhile
#[cfg(test)]
pub(crate) fn give(client: &mut Client, dir: &Path) -> Result<(), String> {
    let (given, failed) = store(client, dir)?;
    for (file, _) in given { gone(file)?; }
    failed
}

fn dir_of(d: &Device) -> PathBuf { d.dir.join("pages") }

/// The files kept here go to storage. The client is taken only where one waits
pub(crate) fn give_now(d: &Device) {
    if folder(&dir_of(d)).is_ok_and(|f| f.is_empty()) { return; }
    // reads see what was stored once the client is back, so not before that
    if let Some(Err(e)) = d.with_client_away(|c| store(c, &dir_of(d))).map(|r| r.and_then(|s| leave(d, s))) {
        eprintln!("pages: a file is kept here, stored at the next sync: {e}");
    }
}

fn give_soon(device: &Device) { device.behind("pages", |s: &Sitting| give_now(s.device())); }

/// A page's files, for the window and the app's own dialogs
pub trait PageFilesExt {
    /// `from` as a file of this page, on this device when it returns: the name
    /// its block is to hold, and its size
    fn page_file_add(&self, page: &str, name: &str, from: &mut dyn Read) -> Result<Value, String>;
    /// A page's file, whole
    fn page_file(&self, path: &str) -> Result<Vec<u8>, String>;
    /// The same into `to`, never whole in memory
    fn page_file_to(&self, path: &str, to: &mut dyn Write) -> Result<(), String>;
    /// Files dropped on the window, until the page takes them
    fn page_files_dropped(&self, paths: Vec<PathBuf>);
    fn page_files_take_dropped(&self) -> Vec<PathBuf>;
}

impl PageFilesExt for Device {
    fn page_file_add(&self, page: &str, name: &str, from: &mut dyn Read) -> Result<Value, String> {
        // opens Pages where nothing has yet
        self.pages(&json!({ "do": "behind" }))?;
        let s = self.this_sitting().ok_or("locked")?;
        let (dir, seal) = s.memory(|d: &mut Docs| {
            let o = d.0.as_mut().ok_or("locked")?;
            o.pages.takes_files(page)?;
            Ok::<_, String>((o.dir.clone(), o.seal))
        }).ok_or("locked")??;
        let path = file_path(page, &safe_file_name(name))?;
        let size = keep(&dir, &seal, &path, from)?;
        give_soon(self);
        Ok(json!({ "name": path, "size": size }))
    }

    fn page_file(&self, path: &str) -> Result<Vec<u8>, String> {
        let mut out = vec![];
        if let Some(f) = kept_at(&dir_of(self), path) {
            match Kept::open(&f, self.read_copy()?.device_key()) {
                Ok(mut k) => return k.read_to_end(&mut out).map(|_| out).map_err(say),
                // stored meanwhile, and gone from here: read from storage
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                // storage may have it whole; where it has not, why it is not read here
                Err(e) => return self.get_file(path).map_err(|_| say(e)),
            }
        }
        file_parts(path).ok_or("not a page's file")?;
        self.get_file(path)
    }

    fn page_file_to(&self, path: &str, to: &mut dyn Write) -> Result<(), String> {
        file_parts(path).ok_or("not a page's file")?;
        if let Some(f) = kept_at(&dir_of(self), path) {
            match Kept::open(&f, self.read_copy()?.device_key()) {
                Ok(mut k) => return std::io::copy(&mut k, to).map(|_| ()).map_err(say),
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => { let c = self.read_copy()?; let mut r = c.reader(path).map_err(|_| say(e))?; return std::io::copy(&mut r, to).map(|_| ()).map_err(say); }
            }
        }
        // taken after the folder was looked in: what has left it is in this one
        let c = self.read_copy()?;
        let mut r = c.reader(path).map_err(say)?;
        std::io::copy(&mut r, to).map(|_| ()).map_err(say)
    }

    fn page_files_dropped(&self, paths: Vec<PathBuf>) {
        if let Some(s) = self.this_sitting() { s.memory(|d: &mut Dropped| d.0 = Some((paths, std::time::Instant::now()))); }
    }

    fn page_files_take_dropped(&self) -> Vec<PathBuf> {
        let last = self.this_sitting().and_then(|s| s.memory(|d: &mut Dropped| d.0.take())).flatten();
        last.filter(|(_, at)| at.elapsed().as_secs() < 60).map(|(p, _)| p).unwrap_or_default()
    }
}

#[derive(Default)]
struct Dropped(Option<(Vec<PathBuf>, std::time::Instant)>);
impl commonty_app_device::sitting::OfSitting for Dropped {
    const APP: &'static str = "pages";
}

/// What the page itself shows of a file: its type, and the most it may hold.
/// None for every other kind, which is only opened or saved
fn shown(path: &str) -> Option<(&'static str, u64)> {
    let end = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let plays = |mime| Some((mime, DROP_MOST as u64));
    match end.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" => Some((mime_for(path), SHOW_MOST)),
        "mp4" | "m4v" | "mov" => plays("video/mp4"),
        "webm" => plays("video/webm"),
        "mp3" => plays("audio/mpeg"),
        "m4a" => plays("audio/mp4"),
        "ogg" | "oga" | "opus" => plays("audio/ogg"),
        "wav" => plays("audio/wav"),
        "flac" => plays("audio/flac"),
        _ => None,
    }
}

/// The endings a choice of files is for, by what the "/" menu asks (`only`)
pub fn endings(only: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match only {
        "image" => ("Pictures", &["png", "jpg", "jpeg", "gif", "webp", "avif", "heic", "bmp", "tif", "tiff", "svg"]),
        "video" => ("Videos", &["mp4", "m4v", "mov", "webm", "mkv", "avi"]),
        "audio" => ("Sounds", &["mp3", "m4a", "ogg", "oga", "opus", "wav", "flac", "aac"]),
        "pdf" => ("PDF", &["pdf"]),
        _ => return None,
    })
}

/// The window's actions on a page's files; None for every other action
pub(crate) fn action(d: &Device, a: &Value) -> Option<Result<Value, String>> {
    let s = |k: &str| a[k].as_str().ok_or_else(|| format!("no {k}"));
    Some(match a["do"].as_str() {
        Some("file_put") => (|| {
            let text = s("base64")?;
            if text.len() / 4 * 3 > DROP_MOST { return Err("more than 100 MB: add it with /file".into()); }
            let bytes = base64::engine::general_purpose::STANDARD.decode(text).map_err(say)?;
            d.page_file_add(s("page")?, s("name")?, &mut bytes.as_slice())
        })(),
        // one of the person's own emoji for this page: a copy of its picture, so that the
        // page has it wherever it goes, and when it is taken out of the person's list
        Some("emoji_use") => (|| {
            let id = s("id")?;
            let (name, bytes) = d.emoji_picture(id)?;
            Ok(json!({ "name": name, "file": d.page_file_add(s("page")?, &format!("{id}.png"), &mut bytes.as_slice())?["name"] }))
        })(),
        // what a web link leads to, asked for because the person said so: its picture is
        // the page's own from here on
        Some("web_preview") => (|| {
            let page = s("page")?;
            let p = crate::preview::read(&commonty_web::Web::within(crate::preview::WAIT), s("url")?)?;
            let mut out = json!({ "title": p.title, "about": p.about });
            if let Some(b) = p.picture { out["name"] = d.page_file_add(page, "preview.jpg", &mut b.as_slice())?["name"].clone(); }
            Ok(out)
        })(),
        Some("files") => s("page").map(String::from).and_then(|page| files(d, &page)),
        // a picture, a film or a sound for the page itself, by its name alone
        Some("file_show") => (|| {
            let path = s("name")?;
            let (mime, most) = shown(path).ok_or("not shown in a page")?;
            if !kept_at(&dir_of(d), path).is_some_and(|f| f.metadata().is_ok_and(|m| m.len() <= most)) && d.read_copy()?.resolve(path).map_err(say)?.size > most {
                return Err("too large to show here: save it to open it".into());
            }
            Ok(json!({ "mime": mime, "base64": base64::engine::general_purpose::STANDARD.encode(d.page_file(path)?) }))
        })(),
        _ => return None,
    })
}

// Where each file of a page is: `here`, `boxes` (read when it is opened), or
// `coming` (its device has not sent it yet)
fn files(d: &Device, page: &str) -> Result<Value, String> {
    let s = d.this_sitting().ok_or("locked")?;
    d.pages(&json!({ "do": "behind" }))?;
    let of = s.memory(|o: &mut Docs| o.0.as_mut().ok_or("locked".to_string())?.pages.files_of(page)).ok_or("locked")??;
    let of: Vec<(String, bool)> = of.into_iter().map(|name| { let kept = kept_at(&dir_of(d), &name).is_some(); (name, kept) }).collect();
    // taken after the folder was looked in: what has left it is in this one
    let c = d.read_copy()?;
    let out: Vec<Value> = of.into_iter().map(|(name, kept)| {
        let state = if kept || c.is_here(&name) { "here" }
            else if c.resolve(&name).is_ok() { "boxes" } else { "coming" };
        json!({ "name": name, "state": state })
    }).collect();
    Ok(json!({ "files": out }))
}

/// The name a file is saved under
pub fn save_name(path: &str) -> String { safe_file_name(file_name(path)) }

/// Whether a name is one of a page's files: read by `page_file`, not Files' own way
pub fn is_page_file(name: &str) -> bool { name.starts_with(ROOT) && file_parts(name).is_some() }

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    type Step = Box<dyn FnOnce()>;
    thread_local! { static MEANWHILE: RefCell<Option<(&'static str, Step)>> = const { RefCell::new(None) }; }
    // what another thread does just before, or just after, a reader looks in the folder
    pub(super) fn meanwhile(when: &str) {
        let step = MEANWHILE.with(|m| m.borrow_mut().take_if(|(w, _)| *w == when));
        if let Some((_, f)) = step { f(); }
    }

    // a page with a file kept here, not stored yet
    // the device stand-in is Unix-only (commonty_app_device::testing)
    #[cfg(unix)]
    mod with_a_device {
        use super::{super::*, *};
        use commonty_app_device::testing::{alone, PIN};

        fn waiting(dir: &Path) -> (Device, String, String) {
            let d = alone(dir);
            d.unlock(Some(PIN)).unwrap();
            let page = d.pages(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
            let path = file_path(&page, "a.png").unwrap();
            keep(&dir_of(&d), &d.read_copy().unwrap().device_key().seal_public(), &path, &mut &b"x"[..]).unwrap();
            d.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "add_block", "after": null, "new": "n", "type": "file" }, { "do": "set_prop", "block": "n", "key": "name", "value": path }] })).unwrap();
            (d, page, path)
        }
        // every way to read it
        fn reads(d: &Device, page: &str, path: &str) {
            let mut to = vec![];
            d.page_file_to(path, &mut to).unwrap();
            assert_eq!(to, b"x");
            assert_eq!(d.page_file(path).unwrap(), b"x");
            assert!(action(d, &json!({ "do": "file_show", "name": path })).unwrap().is_ok());
            assert_eq!(files(d, page).unwrap()["files"][0]["state"], "here");
        }

        // stored, and the client not back yet: reads do not see it in storage
        #[test]
        fn a_file_just_stored_can_be_read_while_the_client_is_out() {
            let tmp = tempfile::tempdir().unwrap();
            let (d, page, path) = waiting(tmp.path());
            let stored = d.with_client_away(|c| { let s = store(c, &dir_of(&d)).unwrap(); reads(&d, &page, &path); s }).unwrap();
            assert_eq!(stored.0.len(), 1);
            leave(&d, stored).unwrap();
            reads(&d, &page, &path);
            assert!(kept_at(&dir_of(&d), &path).is_none(), "it left the folder");
        }

        // the same in the pass a sync makes, which has the client out for longer
        #[test]
        fn a_file_a_sync_stores_can_be_read_while_the_sync_goes_on() {
            let tmp = tempfile::tempdir().unwrap();
            let (d, page, path) = waiting(tmp.path());
            let s = d.this_sitting().unwrap();
            d.with_client_away(|c| { crate::sync_pages(&s, c); reads(&d, &page, &path); }).unwrap();
            commonty_app_device::hooks::Service::after_sync(&crate::PagesService, &d);
            assert!(kept_at(&dir_of(&d), &path).is_none(), "it left the folder");
            reads(&d, &page, &path);
        }

        // two passes meet: the one before is back, and takes the file out after this one has
    // listed it, or after this one has stored it too
    #[test]
    fn a_file_another_pass_took_out_is_no_error() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, page, path) = waiting(tmp.path());
        let pass = |d: &Device| d.with_client_away(|c| store(c, &dir_of(d)).unwrap()).unwrap();
        let (first, second) = (pass(&d), pass(&d));
        let other = d.clone();
        MEANWHILE.with(|m| *m.borrow_mut() = Some(("listed", Box::new(move || leave(&other, first).unwrap()))));
        let third = pass(&d);
        assert!(MEANWHILE.with(|m| m.borrow().is_none()), "it was listed");
        assert!(third.0.is_empty());
        leave(&d, third).unwrap();
        leave(&d, second).unwrap();
        reads(&d, &page, &path);
    }

    // it is stored and leaves the folder in the middle of a read
        #[test]
        fn a_file_that_is_stored_in_the_middle_of_a_read_is_read() {
            for when in ["before", "after"] {
                for read in [
                    |d: &Device, _: &str, path: &str| assert_eq!(d.page_file(path).unwrap(), b"x"),
                    |d: &Device, _: &str, path: &str| { let mut to = vec![]; d.page_file_to(path, &mut to).unwrap(); assert_eq!(to, b"x"); },
                    |d: &Device, _: &str, path: &str| assert!(action(d, &json!({ "do": "file_show", "name": path })).unwrap().is_ok()),
                    |d: &Device, page: &str, _: &str| assert_eq!(files(d, page).unwrap()["files"][0]["state"], "here"),
                ] {
                    let tmp = tempfile::tempdir().unwrap();
                    let (d, page, path) = waiting(tmp.path());
                    let other = d.clone();
                    MEANWHILE.with(|m| *m.borrow_mut() = Some((when, Box::new(move || { give_now(&other); assert!(folder(&dir_of(&other)).unwrap().is_empty()); }))));
                    read(&d, &page, &path);
                    assert!(MEANWHILE.with(|m| m.borrow().is_none()), "it was looked for");
                }
            }
        }
    }
}
