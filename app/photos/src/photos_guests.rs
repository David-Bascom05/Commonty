//! What others added through a link to an album (links.md, Photos): it waits in
//! the folder the link's files come to, in Files, until the person adds it to
//! the album or deletes it. Nothing a stranger sent is in the library, in the
//! album or behind the link before that, and a picture of it is made here: the
//! window is never given a stranger's bytes.
use crate::photos::{library_of, Bring, PhotosExt};
use commonty_app_device::device::{now, Device};
use commonty_photos_store::library::{ReadSeek, Upload, BIG};
use commonty_photos_store::Added;
use commonty_storage::client::{Client, Listed};
use commonty_storage::reader::FileReader;
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

/// Shown at once; the rest once these are seen to.
const MOST: usize = 500;
/// Of a film, so much is read at once.
const STRETCH: u64 = 8 << 20;

/// One that waits: what the album's link is to, and its file.
struct Guest {
    from: String,
    file: Listed,
}

fn kind(name: &str) -> Option<String> {
    let end = name.rsplit_once('.')?.1.to_ascii_lowercase();
    crate::photos_backup::KINDS.contains(&end.as_str()).then_some(end)
}

fn guests(d: &Device, c: &Client) -> Result<Vec<Guest>, String> {
    let links = d.links_brought("photos")?;
    if links.is_empty() {
        return Ok(Vec::new());
    }
    let all = c.list().into_iter().filter(|l| kind(&l.path).is_some());
    Ok(all.filter_map(|file| {
        let (from, _) = links.iter().find(|(from, folder)| matches!(&from[..], [one] if !one.starts_with("photo/")) && file.path.starts_with(folder))?;
        Some(Guest { from: from[0].clone(), file })
    }).collect())
}

/// Of the files asked for, those that wait for this album. Only these are ever
/// read, added or deleted here, whatever else the window names.
fn asked(d: &Device, c: &Client, action: &Value) -> Result<(String, Vec<Listed>), String> {
    let from = action["from"].as_str().ok_or("say which album")?.to_string();
    let names: Vec<&str> = action["files"].as_array().ok_or("say which photos")?.iter().filter_map(Value::as_str).collect();
    let found: Vec<Listed> = guests(d, c)?.into_iter().filter(|g| g.from == from && names.contains(&g.file.name.as_str())).map(|g| g.file).collect();
    if found.is_empty() { Err("nothing here waits for an answer any more".into()) } else { Ok((from, found)) }
}

/// A stored file, read from any place, for as long as it is needed.
struct Stored {
    c: Arc<Client>,
    path: String,
    size: u64,
    at: u64,
    has: (u64, Vec<u8>),
}

impl Read for Stored {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.size {
            return Ok(0);
        }
        if self.at < self.has.0 || self.at >= self.has.0 + self.has.1.len() as u64 {
            let other = |e: commonty_storage::Error| std::io::Error::other(e.to_string());
            let mut file = FileReader::new(&self.c, self.c.resolve(&self.path).map_err(other)?).map_err(other)?;
            file.seek(SeekFrom::Start(self.at))?;
            let mut out = vec![0; STRETCH.min(self.size - self.at) as usize];
            file.read_exact(&mut out)?;
            self.has = (self.at, out);
        }
        let here = &self.has.1[(self.at - self.has.0) as usize..];
        let n = here.len().min(buf.len());
        buf[..n].copy_from_slice(&here[..n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Stored {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let to = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        self.at = to.ok_or_else(|| std::io::Error::other("before its start"))?;
        Ok(self.at)
    }
}

fn to_bring(d: &Device, c: &Arc<Client>, l: &Listed) -> Result<Bring, String> {
    let name = l.path.rsplit('/').next().unwrap_or(&l.path).to_string();
    // what does not say when it was taken is of the day it came
    let time = i64::try_from(if l.time > 0 { l.time } else { now() }).unwrap_or(0);
    let mut up = Upload { name, bytes: vec![], from: Some("Added by link".into()), modified: time, given: Default::default() };
    if l.size < BIG {
        up.bytes = d.get_file(&l.name)?;
        return Ok(Bring::Whole(up));
    }
    let (c, path, size) = (c.clone(), l.name.clone(), l.size);
    let open = move || Ok(Box::new(Stored { c: c.clone(), path: path.clone(), size, at: 0, has: (0, Vec::new()) }) as Box<dyn ReadSeek>);
    Ok(Bring::Parts(Box::new(open), up))
}

fn into_album(d: &Device, from: &str, id: &str) -> Result<(), String> {
    if let Some(album) = from.strip_prefix("shared/") {
        return d.photos(&json!({ "do": "sharedAdd", "album": album, "ids": [id], "whole": true })).map(|_| ());
    }
    let album = from.strip_prefix("album/").ok_or("say which album")?;
    d.photos(&json!({ "do": "albumAdd", "album": album, "ids": [id] })).map(|_| ())
}

fn take(d: &Device, c: &Arc<Client>, from: &str, l: &Listed) -> Result<(), String> {
    // one whose bytes are in the library already is that one: a try that broke
    // off half way, or the person's own photo sent back to them
    let added = d.photos_bring_with(vec![to_bring(d, c, l)?], true, true)?.0.pop().ok_or("nothing was added")?.0;
    let id = match added {
        Added::Entry { id, .. } => id,
        Added::Failed(e) => return Err(e),
    };
    let trashed = library_of(d)?.read().library().get(&id).is_some_and(|i| i.trashed.is_some());
    let id = hex::encode(id);
    if trashed {
        d.photos(&json!({ "do": "restore", "id": id }))?;
    }
    into_album(d, from, &id)?;
    // in the album now: the file it came as goes to Trash in Files
    drop_file(d, l)
}

fn drop_file(d: &Device, l: &Listed) -> Result<(), String> {
    d.links_brought_drop("photos", &l.name)
}

/// `guests`: how many wait for each album, and with `from` which; `guestPicture`:
/// a small picture of one; `guestTake` and `guestDrop`: the person's answer.
pub(crate) fn act(d: &Device, what: &str, action: &Value) -> Result<Value, String> {
    let c = d.read_copy()?;
    match what {
        "guests" => {
            let all = guests(d, &c)?;
            let Some(from) = action["from"].as_str() else {
                let mut count = std::collections::BTreeMap::<String, usize>::new();
                all.into_iter().for_each(|g| *count.entry(g.from).or_default() += 1);
                return Ok(json!(count));
            };
            let mine: Vec<Listed> = all.into_iter().filter(|g| g.from == from).map(|g| g.file).collect();
            let said = |l: &Listed| json!({ "file": l.name, "name": l.path.rsplit('/').next(), "size": l.size, "video": kind(&l.path).is_some_and(|k| ["mp4", "mov", "m4v", "3gp", "avi", "mkv", "webm"].contains(&k.as_str())) });
            Ok(json!({ "count": mine.len(), "files": mine.iter().take(MOST).map(said).collect::<Vec<_>>() }))
        }
        "guestPicture" => {
            let (_, found) = asked(d, &c, action)?;
            let one = found.first().filter(|l| l.size < BIG).ok_or("too large for a picture")?;
            let made = commonty_photos_render::make(&d.get_file(&one.name)?)?;
            use base64::Engine;
            Ok(json!({ "picture": format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(made.grid2x)) }))
        }
        "guestTake" | "guestDrop" => {
            let (from, found) = asked(d, &c, action)?;
            let (mut done, mut failed) = (0, Vec::new());
            for l in &found {
                match if what == "guestTake" { take(d, &c, &from, l) } else { drop_file(d, l) } {
                    Ok(()) => done += 1,
                    Err(e) => failed.push(json!({ "name": l.path.rsplit('/').next(), "error": e })),
                }
            }
            Ok(json!({ "done": done, "failed": failed }))
        }
        _ => Err("not a Photos request".into()),
    }
}
