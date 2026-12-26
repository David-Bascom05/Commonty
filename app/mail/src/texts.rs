//! The messages' texts as a search reads them, on this device alone
//! (docs/design/email.md, A large mailbox): a message's own file leaves the
//! device once the boxes have it, and a search would fetch every one again.
//! One file, added to at its end: parts of about a megabyte, compressed and
//! sealed to a key of this device's. Never synced, and no message is fetched
//! for it; what is lost or damaged is read from the messages again.
use crate::asked::Asked;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_storage::crypto;
use commonty_storage::keys::{key_in, Key};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Arc;
use zeroize::Zeroizing;

/// text of one part, before it is compressed
const PART: usize = 1 << 20;
/// kept of one message: what a longer one says after that is looked for in
/// the message itself
const LONGEST: usize = 64 << 10;
/// parts there may be beyond what the texts fill, one for each time mail
/// came in, before they are put together
const LOOSE: usize = 64;

/// in the app's folder, with the account after it
const FOLDER: &str = "mail-search-";

const IDS: &[u8] = b"commonty mail search 1: ids";
const TEXTS: &[u8] = b"commonty mail search 1: texts";

struct Part {
    // where its sealed texts are
    at: u64,
    len: u32,
    of: Vec<(Arc<str>, u32)>,
}

/// The file as this sitting knows it: cheap to copy, so that a search holds
/// nothing up
#[derive(Clone)]
struct Shelf {
    file: PathBuf,
    key: Arc<Zeroizing<Key>>,
    parts: Arc<Vec<Part>>,
    // the part of each message, and whether all of its text is there
    ids: Arc<HashMap<Arc<str>, (u32, bool)>>,
    end: u64,
    // another file each time it is written anew
    turn: u64,
}

#[derive(Default)]
struct Opened(Option<Option<Shelf>>);

impl OfSitting for Opened {
    const APP: &'static str = "mail";
}

fn with<R>(d: &Device, f: impl FnOnce(&mut Shelf) -> R) -> Option<R> {
    let account = d.account_key().ok()?;
    let key = d.with_client(|c| Ok(c.device_key())).ok()?;
    d.this_sitting()?.memory(|o: &mut Opened| {
        o.0.get_or_insert_with(|| {
            let dir = d.dir.join(format!("{FOLDER}{}", hex::encode(account)));
            let key = || {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                key_in(&dir, key.as_ref()).map_err(|e| e.to_string())
            };
            // signed in again, this device has another key and never opens
            // what is under the one before
            key().or_else(|_| std::fs::remove_dir_all(&dir).map_err(|e| e.to_string()).and_then(|()| key()))
                .and_then(|k| Shelf::open(dir.join("texts"), k).map_err(|e| e.to_string()))
                .inspect_err(|e| eprintln!("mail: a search reads the messages themselves: {e}"))
                .ok()
        }).as_mut().map(f)
    })?
}

/// This device is no longer the account's: the texts go, and their key
pub(crate) fn remove(d: &Device) {
    let all = || -> std::io::Result<()> {
        for e in std::fs::read_dir(&d.dir)? {
            let e = e?;
            if e.file_name().to_string_lossy().starts_with(FOLDER) {
                std::fs::remove_dir_all(e.path())?;
            }
        }
        Ok(())
    };
    if let Err(e) = all() {
        eprintln!("mail: the search's texts not removed: {e}");
    }
}

impl Shelf {
    // what is not whole at its end, cut off while it was written, goes
    fn open(file: PathBuf, key: Zeroizing<Key>) -> std::io::Result<Shelf> {
        let mut f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&file)?;
        let len = f.metadata()?.len();
        let mut s = Shelf { file, key: Arc::new(key), parts: Default::default(), ids: Default::default(), end: 0, turn: 0 };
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
        let of: Vec<(Arc<str>, u32, bool)> = serde_json::from_slice::<Vec<(String, u32, bool)>>(&crypto::open(&self.key, IDS, &sealed).ok()?).ok()?
            .into_iter().map(|(id, n, whole)| (id.into(), n, whole)).collect();
        self.has(of, at, texts);
        Some(())
    }

    fn has(&mut self, of: Vec<(Arc<str>, u32, bool)>, at: u64, len: u32) {
        let n = self.parts.len() as u32;
        let ids = Arc::make_mut(&mut self.ids);
        ids.extend(of.iter().map(|(id, _, whole)| (id.clone(), (n, *whole))));
        let part = Part { at, len, of: of.into_iter().map(|(id, n, _)| (id, n)).collect() };
        match Arc::get_mut(&mut self.parts) {
            Some(p) => p.push(part),
            // a search holds the ones there were
            None => self.parts = Arc::new(self.parts.iter().map(|p| Part { at: p.at, len: p.len, of: p.of.clone() }).chain([part]).collect()),
        }
        self.end = at + len as u64;
    }

    fn put(&mut self, f: &mut File, of: Vec<(Arc<str>, u32, bool)>, texts: &str) -> Result<(), String> {
        let ids = crypto::seal(&self.key, IDS, &serde_json::to_vec(&of.iter().map(|(id, n, w)| (id.as_ref(), n, w)).collect::<Vec<_>>()).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let small = zstd::bulk::compress(texts.as_bytes(), 1).map_err(|e| e.to_string())?;
        let texts = crypto::seal(&self.key, TEXTS, &small).map_err(|e| e.to_string())?;
        let whole = [&(ids.len() as u32).to_le_bytes()[..], &(texts.len() as u32).to_le_bytes(), &ids, &texts].concat();
        let at = self.end;
        let write = f.seek(SeekFrom::Start(at)).and_then(|_| f.write_all(&whole));
        if let Err(e) = write {
            // a full disk: nothing half written stays
            let _ = f.set_len(at);
            return Err(e.to_string());
        }
        self.has(of, at + 8 + ids.len() as u64, texts.len() as u32);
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
        let small = crypto::open(&self.key, TEXTS, &sealed).ok()?;
        let long = part.of.iter().map(|(_, n)| *n as usize).sum();
        let texts = String::from_utf8(zstd::bulk::decompress(&small, long).ok()?).ok()?;
        (texts.len() == long).then_some(texts)
    }
}

// each message's own of a part's texts
fn each<'a>(part: &'a Part, texts: &'a str) -> impl Iterator<Item = (&'a Arc<str>, &'a str)> {
    let mut from = 0;
    part.of.iter().map(move |(id, n)| {
        let text = texts.get(from..from + *n as usize).unwrap_or_default();
        from += *n as usize;
        (id, text)
    })
}

/// Those of `ids` it has not
pub(crate) fn unknown<'a>(d: &Device, ids: impl Iterator<Item = &'a str>) -> HashSet<&'a str> {
    with(d, |s| ids.filter(|id| !s.ids.contains_key(*id)).collect()).unwrap_or_default()
}

/// Texts read, by message: here from now on
pub(crate) fn add(d: &Device, read: &BTreeMap<String, String>) {
    let done = with(d, |s| {
        let new: Vec<(Arc<str>, String, bool)> = read.iter().filter(|(id, _)| !s.ids.contains_key(id.as_str())).map(|(id, text)| {
            let mut cut = text.len().min(LONGEST);
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            (id.as_str().into(), text[..cut].to_lowercase(), cut == text.len())
        }).collect();
        if new.is_empty() {
            return Ok(());
        }
        let mut f = OpenOptions::new().write(true).open(&s.file).map_err(|e| e.to_string())?;
        s.add(&mut f, new.iter().map(|(id, text, whole)| (id.clone(), text.as_str(), *whole)))
    });
    if let Some(Err(e)) = done {
        eprintln!("mail: texts not kept for the search: {e}");
    }
}

/// Behind the window: the deleted messages' texts go, and the many small
/// parts that mail coming in leaves are put together
pub(crate) fn tidy(d: &Device, deleted: &BTreeSet<String>) {
    // begun again if something was added meanwhile
    for _ in 0..5 {
        let Some(old) = with(d, |s| s.clone()) else { return };
        let full = old.end as usize / (PART / 4);
        if !deleted.iter().any(|id| old.ids.contains_key(id.as_str())) && old.parts.len() <= LOOSE + full {
            return;
        }
        match old.anew(deleted) {
            Ok((new, part)) => {
                let placed = with(d, |s| {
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
                    Some(Err(e)) => return eprintln!("mail: the search's texts not put together: {e}"),
                    _ => return,
                }
            }
            Err(e) => return eprintln!("mail: the search's texts not put together: {e}"),
        }
    }
}

impl Shelf {
    fn anew(&self, without: &BTreeSet<String>) -> Result<(Shelf, PathBuf), String> {
        let part = self.file.with_extension("part");
        let mut to = File::create(&part).map_err(|e| e.to_string())?;
        let mut from = File::open(&self.file).map_err(|e| e.to_string())?;
        let mut new = Shelf { parts: Default::default(), ids: Default::default(), end: 0, turn: self.turn + 1, ..self.clone() };
        let (mut of, mut held) = (Vec::new(), String::new());
        for p in self.parts.iter() {
            // (one damaged is let go: its messages are read again)
            let Some(texts) = self.read(&mut from, p) else { continue };
            for (id, text) in each(p, &texts).filter(|(id, _)| !without.contains(id.as_ref())) {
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

/// A search for some words, from the newest message on: a part is read when a
/// message in it is asked for, and what was found is kept for the next page
#[derive(Clone, Default)]
pub(crate) struct Search {
    asked: Asked,
    shelf: Option<Shelf>,
    // the words each message says, a bit each
    hits: HashMap<Arc<str>, u32>,
    // by part: looked through, and whether it could be read
    done: Vec<Option<bool>>,
}

#[derive(Default)]
struct Last(Search);

impl OfSitting for Last {
    const APP: &'static str = "mail";
}

impl Search {
    pub(crate) fn of(d: &Device, asked: &Asked) -> Search {
        let shelf = with(d, |s| s.clone());
        let last = d.this_sitting().and_then(|s| s.memory(|l: &mut Last| std::mem::take(&mut l.0))).unwrap_or_default();
        let turn = |s: &Option<Shelf>| s.as_ref().map(|s| s.turn);
        let mut now = if last.asked == *asked && turn(&last.shelf) == turn(&shelf) { last } else { Search { asked: asked.clone(), ..Default::default() } };
        now.done.resize(shelf.as_ref().map_or(0, |s| s.parts.len()), None);
        now.shelf = shelf;
        now
    }

    /// Whether the message says these words, a bit each; None when only the
    /// message can tell
    pub(crate) fn says(&mut self, id: &str, words: u32) -> Option<bool> {
        let shelf = self.shelf.as_ref()?;
        let (n, whole) = *shelf.ids.get(id)?;
        let done = self.done.get_mut(n as usize)?;
        if done.is_none() {
            let part = &shelf.parts[n as usize];
            let texts = File::open(&shelf.file).ok().and_then(|mut f| shelf.read(&mut f, part));
            *done = Some(texts.is_some());
            if let Some(texts) = texts {
                self.hits.extend(each(part, &texts).map(|(id, t)| (id.clone(), self.asked.bits(|w| t.contains(w)))).filter(|(_, said)| *said != 0));
            }
        }
        if self.hits.get(id).is_some_and(|said| said & words == words) { Some(true) } else { (*done == Some(true) && whole).then_some(false) }
    }

    pub(crate) fn keep(self, d: &Device) {
        if let Some(s) = d.this_sitting() {
            s.memory(|l: &mut Last| l.0 = self);
        }
    }
}
