//! Files put into a page from this device (docs/design/pages.md, Files of a
//! page). One is on this device's disk, whole and sealed to its key, when the
//! call returns, so it waits for no sync and no box; it goes to storage behind
//! that, as `.commonty/pages/<page>/f/<random>/<name>`. Only then does the
//! window write the block that names it
use crate::pages::{file_name, file_parts, file_path, ROOT};
use crate::{shared, Docs, PagesExt};
use base64::Engine as _;
use commonty_app_core::message::{mime_for, safe_file_name};
use commonty_app_device::device::Device;
use commonty_app_device::kept::KeptFiles;
use commonty_app_device::sitting::Sitting;
#[cfg(all(test, unix))]
use commonty_storage::keys::Key;
#[cfg(test)]
use commonty_storage::Client;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// What one drop or paste may hold: it goes through the window's memory
pub const DROP_MOST: usize = 100_000_000;
/// The largest picture shown in the page itself; a film or a sound goes through
/// the window's memory as a drop does
pub(crate) const SHOW_MOST: u64 = 20_000_000;

fn say(e: impl std::fmt::Display) -> String { e.to_string() }

pub(crate) fn kept(dir: &Path) -> KeptFiles { KeptFiles { app: "pages", dir: dir.to_path_buf(), id: |path| file_parts(path).map(|p| p.1.to_string()) } }
fn kept_at(dir: &Path, path: &str) -> Option<PathBuf> { kept(dir).at(path) }

/// The app ended while one was written, a day ago or more: no block names it
pub(crate) fn tidy(dir: &Path) { kept(dir).tidy(); }

#[cfg(test)]
pub(crate) fn give(client: &mut Client, dir: &Path) -> Result<(), String> { kept(dir).give(client) }
#[cfg(all(test, unix))]
pub(crate) fn keep(dir: &Path, seal: &Key, path: &str, from: &mut dyn Read) -> Result<u64, String> { kept(dir).keep(seal, path, from) }

fn dir_of(d: &Device) -> PathBuf { d.dir.join("pages") }

/// The files kept here go to storage. The client is taken only where one waits
pub(crate) fn give_now(d: &Device) { kept(&dir_of(d)).give_now(d); }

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
    /// What stands in one's own page and in those inside it, and is not theirs: photos of
    /// Photos and files of Files, each `{ page, block, photo | file }`. Nothing of a page
    /// that is shared already, where others may have written names too
    fn page_loose(&self, page: &str) -> Result<Vec<Value>, String>;
}

impl PageFilesExt for Device {
    fn page_file_add(&self, page: &str, name: &str, from: &mut dyn Read) -> Result<Value, String> {
        // opens Pages where nothing has yet
        self.pages(&json!({ "do": "behind" }))?;
        if let Some(shared) = shared::takes(self, page) {
            let (dir, seal) = shared?;
            let path = file_path(page, &safe_file_name(name))?;
            // it goes out behind the words that name it
            return Ok(json!({ "size": kept(&dir).keep(&seal, &path, from)?, "name": path }));
        }
        let s = self.this_sitting().ok_or("locked")?;
        let (dir, seal) = s.memory(|d: &mut Docs| {
            let o = d.0.as_mut().ok_or("locked")?;
            o.pages.takes_files(page)?;
            Ok::<_, String>((o.dir.clone(), o.seal))
        }).ok_or("locked")??;
        let path = file_path(page, &safe_file_name(name))?;
        let size = kept(&dir).keep(&seal, &path, from)?;
        give_soon(self);
        Ok(json!({ "name": path, "size": size }))
    }

    fn page_file(&self, path: &str) -> Result<Vec<u8>, String> {
        shared::file(self, path, u64::MAX).unwrap_or_else(|| kept(&dir_of(self)).read(self, path))
    }

    fn page_file_to(&self, path: &str, to: &mut dyn Write) -> Result<(), String> {
        shared::file_to(self, path, to).unwrap_or_else(|| kept(&dir_of(self)).read_to(self, path, to))
    }

    fn page_loose(&self, page: &str) -> Result<Vec<Value>, String> {
        if shared::takes(self, page).is_some() { return Ok(vec![]); }
        self.pages(&json!({ "do": "read", "page": page }))?; // opens Pages where nothing has yet
        self.this_sitting().and_then(|s| s.memory(|d: &mut Docs| d.0.as_mut().map(|o| o.pages.loose(page)))).flatten().ok_or("locked")?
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

/// Whether a page shows this file as a picture
pub(crate) fn is_picture(path: &str) -> bool { shown(path).is_some_and(|(mime, _)| mime.starts_with("image/")) }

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
        // a picture by its web address, asked for in the same way: the page's own from here on
        Some("web_picture") => (|| {
            let page = s("page")?;
            let (name, b) = crate::preview::picture(&commonty_web::Web::within(crate::preview::WAIT), s("url")?)?;
            Ok(json!({ "files": [d.page_file_add(page, &name, &mut b.as_slice())?] }))
        })(),
        Some("files") => s("page").map(String::from).and_then(|page| files(d, &page)),
        // a picture, a film or a sound for the page itself, by its name alone
        Some("file_show") => (|| {
            let path = s("name")?;
            let (mime, most) = shown(path).ok_or("not shown in a page")?;
            let show = |bytes: Vec<u8>| json!({ "mime": mime, "base64": base64::engine::general_purpose::STANDARD.encode(bytes) });
            if let Some(there) = shared::file(d, path, most) { return there.map(show); }
            if !kept_at(&dir_of(d), path).is_some_and(|f| f.metadata().is_ok_and(|m| m.len() <= most)) && d.read_copy()?.resolve(path).map_err(say)?.size > most {
                return Err("too large to show here: save it to open it".into());
            }
            Ok(show(d.page_file(path)?))
        })(),
        _ => return None,
    })
}

// What the page says of a file that could not be stored: the account or the boxes have no
// room, or something else. Nothing where the boxes are away: it goes once they are back
fn unstored(why: &str) -> Option<&'static str> {
    if why.ends_with(commonty_storage::client::ALLOWANCE_FULL) { return Some("account"); }
    if ["shared manifest is full", "too many files"].iter().any(|w| why.contains(w)) { return Some("space"); }
    if why.contains("no room on the boxes") { return Some("boxes"); }
    let away = ["boxes known yet", "boxes answered", "boxes refused"].iter().any(|w| why.contains(w));
    (!away).then_some("other")
}

// Where each file of a page is: `here`, `boxes` (read when it is opened), or
// `coming` (its device has not sent it yet)
fn files(d: &Device, page: &str) -> Result<Value, String> {
    let s = d.this_sitting().ok_or("locked")?;
    d.pages(&json!({ "do": "behind" }))?;
    let of = match shared::states(d, page) {
        Some(there) => there?,
        None => s.memory(|o: &mut Docs| o.0.as_mut().ok_or("locked".to_string())?.pages.files_of(page)).ok_or("locked")??.into_iter().map(|name| (name, None, false)).collect(),
    };
    let of: shared::States = of.into_iter().map(|(name, there, waits)| { let kept = there.or(kept_at(&dir_of(d), &name).map(|_| true)); (name, kept, waits) }).collect();
    // taken after the folder was looked in: what has left it is in this one
    let c = d.read_copy()?;
    let kept_here = kept(&dir_of(d));
    let out: Vec<Value> = of.into_iter().map(|(name, kept, waits)| {
        let state = if kept == Some(true) || c.is_here(&name) { "here" }
            else if kept.is_some() || c.resolve(&name).is_ok() { "boxes" } else { "coming" };
        let mut one = json!({ "name": name, "state": state });
        // the others do not have it yet
        if waits { one["waits"] = json!(true); }
        // (looked at again while one is still to go)
        if kept_here.at(&name).is_some() { one["goes"] = json!(true); }
        // (of a shared page's, anything else is said above the page: "still to be sent")
        let why = if waits { shared::why(d, &name) } else { kept_here.why(&name) };
        if let Some(why) = why.as_deref().and_then(unstored).filter(|w| !waits || *w != "other") { one["why"] = json!(why); }
        one
    }).collect();
    Ok(json!({ "files": out, "loose": shared::loose(d, page) }))
}

/// The name a file is saved under
pub fn save_name(path: &str) -> String { safe_file_name(file_name(path)) }

/// Whether a name is one of a page's files: read by `page_file`, not Files' own way
pub fn is_page_file(name: &str) -> bool { name.starts_with(ROOT) && file_parts(name).is_some() }

#[cfg(test)]
mod tests {
    // a page with a file kept here, not stored yet
    // the device stand-in is Unix-only (commonty_app_device::testing)
    #[cfg(unix)]
    mod with_a_device {
        use super::super::*;
        use commonty_app_device::kept::meanwhile;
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
            let stored = d.with_client_away(|c| { let s = kept(&dir_of(&d)).store(c).unwrap(); reads(&d, &page, &path); s }).unwrap();
            assert_eq!(stored.0.len(), 1);
            kept(&dir_of(&d)).leave(&d, stored).unwrap();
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

        // the account is full: the page says so of the file, until there is room and it is stored
    #[test]
    fn a_file_that_is_refused_says_why() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, page, _) = waiting(tmp.path());
        let one = |d: &Device| files(d, &page).unwrap()["files"][0].clone();
        assert_eq!(one(&d)["why"], Value::Null);
        d.with_client_away(|c| c.limit = Some(0)).unwrap();
        give_now(&d);
        assert_eq!((&one(&d)["why"], &one(&d)["state"]), (&json!("account"), &json!("here")));
        d.with_client_away(|c| c.limit = None).unwrap();
        give_now(&d);
        assert_eq!((&one(&d)["why"], &one(&d)["state"]), (&Value::Null, &json!("here")));
        // a shared page's, which goes its own way
        let tmp = tempfile::tempdir().unwrap();
            let (d, _, path) = waiting(tmp.path());
        let k = kept(&dir_of(&d));
        k.sent(&path, &Err("too many files".into()));
        assert_eq!(k.why(&path).as_deref().and_then(unstored), Some("space"));
        k.sent(&path, &Ok(()));
        assert_eq!(k.why(&path), None);
        assert_eq!(["no room on the boxes for 3 pieces", "none of the 2 boxes answered: the upload waits for one", "this shared manifest is full", "disk on fire"].map(unstored), [Some("boxes"), None, Some("space"), Some("other")]);
    }

    // two passes meet: the one before is back, and takes the file out after this one has
    // listed it, or after this one has stored it too
    #[test]
    fn a_file_another_pass_took_out_is_no_error() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, page, path) = waiting(tmp.path());
        let pass = |d: &Device| d.with_client_away(|c| kept(&dir_of(d)).store(c).unwrap()).unwrap();
        let (first, second) = (pass(&d), pass(&d));
        let other = d.clone();
        meanwhile::set("listed", Box::new(move || kept(&dir_of(&other)).leave(&other, first).unwrap()));
        let third = pass(&d);
        assert!(meanwhile::done(), "it was listed");
        assert!(third.0.is_empty());
        kept(&dir_of(&d)).leave(&d, third).unwrap();
        kept(&dir_of(&d)).leave(&d, second).unwrap();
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
                    meanwhile::set(when, Box::new(move || { give_now(&other); assert!(kept(&dir_of(&other)).list().unwrap().is_empty()); }));
                    read(&d, &page, &path);
                    assert!(meanwhile::done(), "it was looked for");
                }
            }
        }
    }
}
