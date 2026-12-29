//! The texts a search reads, on this device alone (docs/design/search.md):
//! one index for every app that searches what it holds, a file of it for each.
//! It is added to at its end: parts of about a megabyte, compressed and
//! sealed to a key of this device's. Never synced; what is lost or damaged is
//! read from the things themselves again.
use crate::device::Device;
use crate::sitting::OfSitting;
use commonty_storage::crypto;
use commonty_storage::keys::{key_in, Key};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::Arc;
use zeroize::Zeroizing;

/// text of one part, before it is compressed
const PART: usize = 1 << 20;
/// parts there may be beyond what the texts fill, one for each time something
/// came in, before they are put together
const LOOSE: usize = 64;

/// An app that keeps texts for its search
pub trait Shelved: Send + 'static {
    /// The app, by the name it is registered under
    const APP: &'static str;
    /// Its file's folder is `<FOLDER>-<account>`
    const FOLDER: &'static str;
    /// What its parts are sealed as
    const SEALED: &'static str;
}

/// A text to keep: whose it is, and whether it is all of it
pub struct Kept {
    pub id: Arc<str>,
    pub text: String,
    pub whole: bool,
}

/// A piece of the file, by its place in `Shelf::parts`
pub struct Part {
    // where its sealed texts are
    at: u64,
    len: u32,
    of: Vec<(Arc<str>, u32)>,
}

/// The file as this sitting knows it: cheap to copy, so that a search holds
/// nothing up
#[derive(Clone)]
pub struct Shelf {
    file: PathBuf,
    sealed: &'static str,
    key: Arc<Zeroizing<Key>>,
    parts: Arc<Vec<Arc<Part>>>,
    // the part of each text, and whether it is all there
    ids: Arc<HashMap<Arc<str>, (u32, bool)>>,
    end: u64,
    // another file each time it is written anew
    turn: u64,
}

struct Opened<A>(Option<Option<Shelf>>, PhantomData<A>);

impl<A> Default for Opened<A> {
    fn default() -> Opened<A> {
        Opened(None, PhantomData)
    }
}

impl<A: Shelved> OfSitting for Opened<A> {
    const APP: &'static str = A::APP;
}

fn with<A: Shelved, R>(d: &Device, f: impl FnOnce(&mut Shelf) -> R) -> Option<R> {
    let account = d.account_key().ok()?;
    let key = d.with_client(|c| Ok(c.device_key())).ok()?;
    d.this_sitting()?.memory(|o: &mut Opened<A>| {
        o.0.get_or_insert_with(|| {
            let dir = d.dir.join(format!("{}-{}", A::FOLDER, hex::encode(account)));
            let key = || {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                key_in(&dir, key.as_ref()).map_err(|e| e.to_string())
            };
            // signed in again, this device has another key and never opens
            // what is under the one before
            key()
                .or_else(|_| std::fs::remove_dir_all(&dir).map_err(|e| e.to_string()).and_then(|()| key()))
                .and_then(|k| Shelf::open(dir.join("texts"), A::SEALED, k).map_err(|e| e.to_string()))
                .inspect_err(|e| eprintln!("{}: no texts for the search: {e}", A::APP))
                .ok()
        }).as_mut().map(f)
    })?
}

/// This device is no longer the account's: an app's texts go, and their key
pub fn remove<A: Shelved>(d: &Device) {
    let all = || -> std::io::Result<()> {
        for e in std::fs::read_dir(&d.dir)? {
            let e = e?;
            if e.file_name().to_string_lossy().starts_with(&format!("{}-", A::FOLDER)) {
                std::fs::remove_dir_all(e.path())?;
            }
        }
        Ok(())
    };
    if let Err(e) = all() {
        eprintln!("{}: the search's texts not removed: {e}", A::APP);
    }
}

/// An app's texts as they are now; None while locked, or where they can't be kept
pub fn of<A: Shelved>(d: &Device) -> Option<Shelf> {
    with::<A, _>(d, |s| s.clone())
}

impl Shelf {
    pub fn has(&self, id: &str) -> bool {
        self.ids.contains_key(id)
    }

    /// The part a text is in, and whether all of the text is there
    pub fn place(&self, id: &str) -> Option<(usize, bool)> {
        self.ids.get(id).map(|(n, whole)| (*n as usize, *whole))
    }

    /// Another number each time the file is written anew: what was found by
    /// part before is no longer so
    pub fn turn(&self) -> u64 {
        self.turn
    }

    /// The bytes it takes
    pub fn size(&self) -> u64 {
        self.end
    }

    pub fn parts(&self) -> usize {
        self.parts.len()
    }

    /// Whose texts are in a part
    pub fn ids_in(&self, part: usize) -> impl Iterator<Item = &Arc<str>> {
        self.parts.get(part).into_iter().flat_map(|p| p.of.iter().map(|(id, _)| id))
    }

    /// Each text of a part, or None: damaged, or written anew since
    pub fn each(&self, part: usize, f: &mut dyn FnMut(&Arc<str>, &str)) -> Option<()> {
        let part = self.parts.get(part)?;
        let texts = self.read(&mut File::open(&self.file).ok()?, part)?;
        each(part, &texts).for_each(|(id, text)| f(id, text));
        Some(())
    }

    fn label(&self, of: &str) -> Vec<u8> {
        format!("{}: {of}", self.sealed).into_bytes()
    }

    // what is not whole at its end, cut off while it was written, goes
    fn open(file: PathBuf, sealed: &'static str, key: Zeroizing<Key>) -> std::io::Result<Shelf> {
        let mut f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&file)?;
        let len = f.metadata()?.len();
        let mut s = Shelf { file, sealed, key: Arc::new(key), parts: Default::default(), ids: Default::default(), end: 0, turn: 0 };
        while s.next(&mut f, len).is_some() {}
        if s.end < len {
            f.set_len(s.end)?;
        }
        Ok(s)
    }

    fn next(&mut self, f: &mut File, len: u64) -> Option<()> {
        let mut head = [0; 8];
        f.seek(SeekFrom::Start(self.end)).ok()?;
        f.read_exact(&mut head).ok()?;
        let [ids, texts] = [0, 4].map(|i| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]));
        let at = self.end + 8 + ids as u64;
        if at + texts as u64 > len {
            return None;
        }
        let mut sealed = vec![0; ids as usize];
        f.read_exact(&mut sealed).ok()?;
        let of: Vec<(Arc<str>, u32, bool)> = serde_json::from_slice::<Vec<(String, u32, bool)>>(&crypto::open(&self.key, &self.label("ids"), &sealed).ok()?).ok()?
            .into_iter().map(|(id, n, whole)| (id.into(), n, whole)).collect();
        self.placed(of, at, texts);
        Some(())
    }

    fn placed(&mut self, of: Vec<(Arc<str>, u32, bool)>, at: u64, len: u32) {
        let n = self.parts.len() as u32;
        let ids = Arc::make_mut(&mut self.ids);
        ids.extend(of.iter().map(|(id, _, whole)| (id.clone(), (n, *whole))));
        let part = Arc::new(Part { at, len, of: of.into_iter().map(|(id, n, _)| (id, n)).collect() });
        match Arc::get_mut(&mut self.parts) {
            Some(p) => p.push(part),
            // a search holds the ones there were
            None => self.parts = Arc::new(self.parts.iter().cloned().chain([part]).collect()),
        }
        self.end = at + len as u64;
    }

    fn put(&mut self, f: &mut File, of: Vec<(Arc<str>, u32, bool)>, texts: &str) -> Result<(), String> {
        let ids = crypto::seal(&self.key, &self.label("ids"), &serde_json::to_vec(&of.iter().map(|(id, n, w)| (id.as_ref(), n, w)).collect::<Vec<_>>()).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let small = zstd::bulk::compress(texts.as_bytes(), 1).map_err(|e| e.to_string())?;
        let texts = crypto::seal(&self.key, &self.label("texts"), &small).map_err(|e| e.to_string())?;
        let whole = [&(ids.len() as u32).to_le_bytes()[..], &(texts.len() as u32).to_le_bytes(), &ids, &texts].concat();
        let at = self.end;
        let write = f.seek(SeekFrom::Start(at)).and_then(|_| f.write_all(&whole));
        if let Err(e) = write {
            // a full disk: nothing half written stays
            let _ = f.set_len(at);
            return Err(e.to_string());
        }
        self.placed(of, at + 8 + ids.len() as u64, texts.len() as u32);
        Ok(())
    }

    fn add<'a>(&mut self, f: &mut File, new: impl Iterator<Item = (Arc<str>, &'a str, bool)>) -> Result<(), String> {
        let (mut of, mut texts) = (Vec::new(), String::new());
        for (id, text, whole) in new {
            texts.push_str(text);
            of.push((id, text.len() as u32, whole));
            if texts.len() >= PART {
                self.put(f, std::mem::take(&mut of), &std::mem::take(&mut texts))?;
            }
        }
        if of.is_empty() { Ok(()) } else { self.put(f, of, &texts) }
    }

    fn read(&self, f: &mut File, part: &Part) -> Option<String> {
        let mut sealed = vec![0; part.len as usize];
        f.seek(SeekFrom::Start(part.at)).ok()?;
        f.read_exact(&mut sealed).ok()?;
        let small = crypto::open(&self.key, &self.label("texts"), &sealed).ok()?;
        let long = part.of.iter().map(|(_, n)| *n as usize).sum();
        let texts = String::from_utf8(zstd::bulk::decompress(&small, long).ok()?).ok()?;
        (texts.len() == long).then_some(texts)
    }
}

// each one's own of a part's texts
fn each<'a>(part: &'a Part, texts: &'a str) -> impl Iterator<Item = (&'a Arc<str>, &'a str)> {
    let mut from = 0;
    part.of.iter().map(move |(id, n)| {
        let text = texts.get(from..from + *n as usize).unwrap_or_default();
        from += *n as usize;
        (id, text)
    })
}

/// Texts read: here from now on. Those it has already stay as they are
pub fn add<A: Shelved>(d: &Device, new: Vec<Kept>) {
    let done = with::<A, _>(d, |s| {
        let new: Vec<Kept> = new.into_iter().filter(|k| !s.ids.contains_key(&k.id)).collect();
        if new.is_empty() {
            return Ok(());
        }
        let mut f = OpenOptions::new().write(true).open(&s.file).map_err(|e| e.to_string())?;
        s.add(&mut f, new.iter().map(|k| (k.id.clone(), k.text.as_str(), k.whole)))
    });
    if let Some(Err(e)) = done {
        eprintln!("{}: texts not kept for the search: {e}", A::APP);
    }
}

/// Behind the window: the texts of what is `gone` go, and the many small
/// parts that things coming in one by one leave are put together
pub fn tidy<A: Shelved>(d: &Device, gone: &dyn Fn(&str) -> bool) {
    // begun again if something was added meanwhile
    for _ in 0..5 {
        let Some(old) = with::<A, _>(d, |s| s.clone()) else { return };
        let full = old.end as usize / (PART / 4);
        if !old.ids.keys().any(|id| gone(id)) && old.parts.len() <= LOOSE + full {
            return;
        }
        match old.anew(gone) {
            Ok((new, part)) => {
                let placed = with::<A, _>(d, |s| {
                    if (s.end, s.turn) != (old.end, old.turn) {
                        return Ok(false);
                    }
                    std::fs::rename(&part, &s.file).map(|()| {
                        *s = new;
                        true
                    })
                });
                match placed {
                    Some(Ok(false)) => {}
                    Some(Err(e)) => return eprintln!("{}: the search's texts not put together: {e}", A::APP),
                    _ => return,
                }
            }
            Err(e) => return eprintln!("{}: the search's texts not put together: {e}", A::APP),
        }
    }
}

impl Shelf {
    fn anew(&self, without: &dyn Fn(&str) -> bool) -> Result<(Shelf, PathBuf), String> {
        let part = self.file.with_extension("part");
        let mut to = File::create(&part).map_err(|e| e.to_string())?;
        let mut from = File::open(&self.file).map_err(|e| e.to_string())?;
        let mut new = Shelf { parts: Default::default(), ids: Default::default(), end: 0, turn: self.turn + 1, ..self.clone() };
        let (mut of, mut held) = (Vec::new(), String::new());
        for p in self.parts.iter() {
            // (one damaged is let go: its things are read again)
            let Some(texts) = self.read(&mut from, p) else { continue };
            for (id, text) in each(p, &texts).filter(|(id, _)| !without(id)) {
                held.push_str(text);
                of.push((id.clone(), text.len() as u32, self.ids.get(id).is_some_and(|i| i.1)));
            }
            if held.len() >= PART {
                new.put(&mut to, std::mem::take(&mut of), &std::mem::take(&mut held))?;
            }
        }
        if !of.is_empty() {
            new.put(&mut to, of, &held)?;
        }
        Ok((new, part))
    }
}
