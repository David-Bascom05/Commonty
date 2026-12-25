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
    file_parts(path).map(|(_, id)| dir.join(FOLDER).join(id)).filter(|p| p.is_file())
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

/// What is kept here goes to storage, then leaves the folder. One that does not go
/// now stays, and is read from here meanwhile
pub(crate) fn give(client: &mut Client, dir: &Path) -> Result<(), String> {
    let mut given = vec![];
    let mut failed = Ok(());
    // not those still being written
    for file in folder(dir).map_err(say)?.into_iter().filter(|p| p.extension().is_none()) {
        let one = Kept::open(&file, client.device_key()).map_err(say).and_then(|k| {
            let path = k.path.clone();
            // in storage already, where the app ended before it left the folder
            let there = match client.resolve(&path) {
                Ok(_) => true,
                Err(commonty_storage::Error::NotFound(_)) => false,
                Err(e) => return Err(e.to_string()),
            };
            if there { Ok(()) } else { client.put_reader(&path, k).map(|_| ()).map_err(say) }
        });
        match one { Ok(()) => given.push(file), Err(e) => failed = Err(e) }
    }
    if !given.is_empty() {
        client.save().map_err(say)?;
        for f in given { std::fs::remove_file(f).map_err(say)?; }
    }
    failed
}

fn dir_of(d: &Device) -> PathBuf { d.dir.join("pages") }

fn give_soon(device: &Device) {
    device.behind("pages", |s: &Sitting| {
        let d = s.device();
        if let Some(Err(e)) = d.with_client_away(|c| give(c, &dir_of(d))) { eprintln!("pages: a file is kept here, stored at the next sync: {e}"); }
    });
}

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
        let c = self.read_copy()?;
        if let Some(f) = kept_at(&dir_of(self), path) {
            match Kept::open(&f, c.device_key()) {
                Ok(mut k) => return std::io::copy(&mut k, to).map(|_| ()).map_err(say),
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => { let mut r = c.reader(path).map_err(|_| say(e))?; return std::io::copy(&mut r, to).map(|_| ()).map_err(say); }
            }
        }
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
    let c = d.read_copy()?;
    let out: Vec<Value> = of.into_iter().map(|name| {
        let state = if kept_at(&dir_of(d), &name).is_some() || c.is_here(&name) { "here" }
            else if c.resolve(&name).is_ok() { "boxes" } else { "coming" };
        json!({ "name": name, "state": state })
    }).collect();
    Ok(json!({ "files": out }))
}

/// The name a file is saved under
pub fn save_name(path: &str) -> String { safe_file_name(file_name(path)) }

/// Whether a name is one of a page's files: read by `page_file`, not Files' own way
pub fn is_page_file(name: &str) -> bool { name.starts_with(ROOT) && file_parts(name).is_some() }
