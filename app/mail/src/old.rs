//! Old mail brought in from files the person picks: an mbox file, or the zip
//! Google Takeout makes with one in it (docs/design/email.md, Old mail); or
//! straight from another mailbox (server.rs). Read here behind the window,
//! message by message; of a file nothing is asked of anyone. A
//! message's id is made from its bytes, so that the same one is taken once,
//! and an import that was cut off goes on when the file is picked again.
use crate::{folders, lists};
use crate::server::{self, Mailbox, Stopped};
use crate::mail::{last_list, message_file};
use crate::words;
use commonty_app_core::mbox::{self, Mbox, Old};
use commonty_app_core::message;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_mail::index::{Entry, ARCHIVED};
use commonty_mail::summary::Checks;
use commonty_storage::boxes::disk_space;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// saved in one go: the device's storage is held no longer than that takes
const AT_ONCE: usize = 8 << 20;
/// The list is written whole, so not for every few messages: when what is new
/// is this part of it, and at the least and the most so many
const PART: usize = 4;
const LEAST: usize = 200;
const MOST: usize = 5000;
/// the texts held until then
const TEXTS: usize = 32 << 20;
/// The disk keeps this much free: what the boxes have makes room again
const SPARE: u64 = 1 << 30;

/// What the screen shows of it
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    pub running: bool,
    /// the mailbox it comes from; none: files
    pub from: Option<String>,
    /// it has not let this in yet
    pub connecting: bool,
    /// the disk is nearly full: it goes on when there is room
    pub no_room: bool,
    /// hundredths of it read
    pub percent: u64,
    /// in the list now
    pub new: usize,
    /// was here already
    pub had: usize,
    /// spam, Trash and drafts
    pub left_out: usize,
    /// too large, or no message
    pub not_read: usize,
    /// it was asked to stop
    pub stopped: bool,
    pub error: Option<String>,
}

#[derive(Default)]
struct Bringing {
    now: State,
    stop: bool,
}

impl OfSitting for Bringing {
    const APP: &'static str = "mail";
}

fn tell(s: &Sitting, f: impl FnOnce(&mut State)) -> Result<(), String> {
    s.memory(|b: &mut Bringing| f(&mut b.now)).ok_or_else(|| "locked".into())
}

pub(crate) fn state(d: &Device) -> State {
    d.this_sitting().and_then(|s| s.memory(|b: &mut Bringing| b.now.clone())).unwrap_or_default()
}

pub(crate) fn stop(d: &Device) {
    if let Some(s) = d.this_sitting() {
        s.memory(|b: &mut Bringing| b.stop = true);
    }
}

/// Begins with the files picked; what becomes of it is in `state`
pub(crate) fn start(d: &Device, files: Vec<PathBuf>) -> Result<State, String> {
    if files.is_empty() {
        return Ok(state(d));
    }
    begin(d, State::default(), move |s, new| from_files(s, new, &files))
}

/// Begins with another mailbox
pub(crate) fn start_from(d: &Device, at: Mailbox) -> Result<State, String> {
    begin(d, State { from: Some(at.address.clone()), connecting: true, ..State::default() }, move |_, new| server::bring(new, &at))
}

fn begin(d: &Device, now: State, work: impl FnOnce(&Sitting, &mut New) -> Result<(), End> + Send + 'static) -> Result<State, String> {
    let s = d.this_sitting().ok_or("locked")?;
    s.memory(|b: &mut Bringing| {
        if b.now.running {
            return Err("Old email is being brought in already".to_string());
        }
        *b = Bringing { now: State { running: true, ..now }, stop: false };
        Ok(())
    })
    .ok_or("locked")??;
    let begun = d.behind("mail", move |s| {
        let done = bring(s, work);
        // (locked meanwhile: nothing is left to tell it to)
        let _ = tell(s, |now| {
            (now.running, now.no_room, now.connecting) = (false, false, false);
            match done {
                Ok(()) => now.percent = 100,
                Err(e) => now.error = Some(e),
            }
        });
        s.device().tell_page("mail");
    });
    if !begun {
        return Err("locked".into());
    }
    Ok(state(d))
}

// what was read of the files as they lie on the disk
struct Counted<R>(R, Arc<AtomicU64>);

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(to)?;
        self.1.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// a folder's name out of its file's: `Takeout/Mail/Inbox.mbox`
fn folder(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    name.get(..name.len().saturating_sub(5)).filter(|_| name.to_lowercase().ends_with(".mbox")).unwrap_or(name).to_string()
}

fn bring(s: &Sitting, work: impl FnOnce(&Sitting, &mut New) -> Result<(), End>) -> Result<(), String> {
    let mut new = New::begin(s)?;
    let done = work(s, &mut new);
    // what was saved is listed, however it ended
    let listed = new.list();
    match done {
        Err(End::Stopped) => {
            listed?;
            tell(s, |now| now.stopped = true)
        }
        Err(End::Failed(e)) => Err(e),
        Ok(()) => listed,
    }
}

fn from_files(_: &Sitting, new: &mut New, files: &[PathBuf]) -> Result<(), End> {
    let sizes = files.iter().map(|f| std::fs::metadata(f).map(|m| m.len()).map_err(|e| format!("{} cannot be read: {e}", file_name(f)))).collect::<Result<Vec<_>, _>>()?;
    let whole = sizes.iter().sum::<u64>().max(1);
    let read = Arc::new(AtomicU64::new(0));
    files.iter().try_for_each(|f| one_file(new, f, &read, whole))
}

pub(crate) enum End {
    Stopped,
    Failed(String),
}

impl From<String> for End {
    fn from(e: String) -> End {
        End::Failed(e)
    }
}

fn one_file(new: &mut New, at: &Path, read: &Arc<AtomicU64>, whole: u64) -> Result<(), End> {
    let name = file_name(at);
    let bad = |e: &dyn std::fmt::Display| End::Failed(format!("{name} cannot be read: {e}"));
    let mut file = BufReader::with_capacity(1 << 20, Counted(File::open(at).map_err(|e| bad(&e))?, read.clone()));
    let start = file.fill_buf().map_err(|e| bad(&e))?;
    if start.starts_with(&[0x1f, 0x8b]) {
        return Err(End::Failed(format!("{name} is packed as .tgz: unpack it and choose the .mbox file in it, or ask Google Takeout for a .zip")));
    }
    if !start.starts_with(b"PK") {
        if !start.is_empty() && !mbox::is_mbox(start) {
            return Err(End::Failed(format!("{name} is not an mbox file")));
        }
        return messages(new, file, &name, &folder(&name), &|| read.load(Ordering::Relaxed) * 100 / whole);
    }
    drop(file);
    let before = read.load(Ordering::Relaxed);
    let mut zip = zip::ZipArchive::new(BufReader::new(File::open(at).map_err(|e| bad(&e))?)).map_err(|e| bad(&e))?;
    let inside: Vec<String> = zip.file_names().flatten().filter(|n| n.to_lowercase().ends_with(".mbox")).map(|n| n.into_owned()).collect();
    if inside.is_empty() {
        return Err(End::Failed(format!("{name} holds no .mbox file")));
    }
    // of a zip, what lies packed in it is counted
    let size = std::fs::metadata(at).map(|m| m.len()).map_err(|e| bad(&e))?;
    let mut past = 0;
    for one in inside {
        let entry = zip.by_name(&one).map_err(|e| bad(&e))?;
        let (packed, unpacked) = (entry.compressed_size(), entry.size().max(1));
        let here = Arc::new(AtomicU64::new(0));
        let from = BufReader::with_capacity(1 << 20, Counted(entry, here.clone()));
        messages(new, from, &name, &folder(&one), &|| {
            let of_this = (packed as f64 * here.load(Ordering::Relaxed) as f64 / unpacked as f64) as u64;
            (before + (past + of_this).min(size)) * 100 / whole
        })?;
        past += packed;
    }
    read.store(before + size, Ordering::Relaxed);
    Ok(())
}

fn messages(new: &mut New, from: impl BufRead, file: &str, folder: &str, percent: &dyn Fn() -> u64) -> Result<(), End> {
    // a file that has Gmail's labels has them on every message that has any
    let mut gmail = false;
    for old in Mbox::new(from) {
        let old = old.map_err(|e| End::Failed(format!("{file} cannot be read to its end: {e}")))?;
        gmail |= old.marks.labels.is_some();
        new.take(old, (!gmail).then_some(folder), percent)?;
    }
    Ok(())
}

// What was read and is not in the list yet
pub(crate) struct New<'a> {
    s: &'a Sitting,
    known: HashSet<String>,
    // to be saved: the messages' files
    files: Vec<(String, Vec<u8>)>,
    size: usize,
    // to be listed, once their files are saved
    entries: Vec<Entry>,
    texts: BTreeMap<String, String>,
    text: usize,
    pub(crate) count: State,
}

impl<'a> New<'a> {
    fn begin(s: &'a Sitting) -> Result<Self, String> {
        let d = s.device();
        let (list, behind) = lists::here(d, &last_list(d, &d.account_key()?))?;
        if behind {
            return Err(lists::BEHIND.into());
        }
        let known = list.all().iter().map(|e| e.id.clone()).collect();
        Ok(New { s, known, files: vec![], size: 0, entries: vec![], texts: BTreeMap::new(), text: 0, count: State::default() })
    }

    /// What is in the list now
    pub(crate) fn there(&self) -> Result<Vec<Entry>, String> {
        let d = self.s.device();
        Ok(lists::here(d, &last_list(d, &d.account_key()?))?.0.all().into_iter().cloned().collect())
    }

    /// Whether the person asked it to stop, or the app was locked
    pub(crate) fn stopped(&self) -> Stopped {
        let s = self.s.clone();
        Arc::new(move || s.memory(|b: &mut Bringing| b.stop).unwrap_or(true))
    }

    /// The mailbox let this in
    pub(crate) fn entered(&self) -> Result<(), String> {
        tell(self.s, |now| now.connecting = false)
    }

    /// Every message that is here or was taken
    pub(crate) fn taken(&self) -> usize {
        self.known.len()
    }

    pub(crate) fn take(&mut self, old: Old, folder: Option<&str>, percent: &dyn Fn() -> u64) -> Result<(), End> {
        let place = mbox::place(&old.marks, folder);
        match old.raw {
            _ if place.left_out => self.count.left_out += 1,
            Some(raw) if !raw.trim_ascii().is_empty() => {
                let id = id_of(&raw);
                if !self.known.insert(id.clone()) {
                    self.count.had += 1;
                } else {
                    let e = entry(id, &raw, old.received, place);
                    let text = message::searched(&raw);
                    self.text += text.len();
                    self.texts.insert(e.id.clone(), text);
                    self.size += raw.len();
                    self.files.push((message_file(&e), raw));
                    self.entries.push(e);
                }
            }
            _ => self.count.not_read += 1,
        }
        if self.size >= AT_ONCE {
            self.save()?;
        }
        if self.entries.len() >= (self.known.len() / PART).clamp(LEAST, MOST) || self.text >= TEXTS {
            self.list()?;
        }
        self.look(percent().min(99))
    }

    // the screen told, and what the person asks for heard
    pub(crate) fn look(&self, percent: u64) -> Result<(), End> {
        let c = &self.count;
        let stop = self.s.memory(|b: &mut Bringing| {
            (b.now.percent, b.now.had, b.now.left_out, b.now.not_read) = (percent, c.had, c.left_out, c.not_read);
            b.stop
        });
        match stop.ok_or("locked".to_string())? {
            true => Err(End::Stopped),
            false => Ok(()),
        }
    }

    fn save(&mut self) -> Result<(), End> {
        let d = self.s.device();
        // what the boxes have leaves this device by itself
        while disk_space(&d.storage_dir()).is_ok_and(|(free, _)| free < SPARE + self.size as u64) {
            let stop = self.s.memory(|b: &mut Bringing| {
                b.now.no_room = true;
                b.stop
            });
            if stop.ok_or("locked".to_string())? {
                self.forget();
                return Err(End::Stopped);
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        tell(self.s, |now| now.no_room = false)?;
        let files = std::mem::take(&mut self.files);
        self.size = 0;
        let kept = d.by("mail").with_client_mut_bg(|c| {
            // one saved before it could be listed is there already
            let new: Vec<(&str, Option<&[u8]>)> = files.iter().filter(|(at, _)| c.heads_of(at).is_empty()).map(|(at, raw)| (at.as_str(), Some(raw.as_slice()))).collect();
            c.put_all(&new).map_err(|e| e.to_string())
        });
        if let Err(e) = kept {
            self.files = files;
            self.forget();
            return Err(End::Failed(format!("The rest could not be saved: {e}")));
        }
        Ok(())
    }

    // those whose files are not saved are not listed
    fn forget(&mut self) {
        let not: HashSet<String> = std::mem::take(&mut self.files).into_iter().map(|(at, _)| at).collect();
        self.size = 0;
        self.entries.retain(|e| !not.contains(&message_file(e)));
    }

    fn list(&mut self) -> Result<(), String> {
        if !self.files.is_empty() {
            match self.save() {
                Err(End::Failed(e)) => return self.listed().and(Err(e)),
                Err(End::Stopped) | Ok(()) => {}
            }
        }
        self.listed()
    }

    fn listed(&mut self) -> Result<(), String> {
        let mut new = std::mem::take(&mut self.entries);
        let mut read = std::mem::take(&mut self.texts);
        self.text = 0;
        if new.is_empty() {
            return Ok(());
        }
        let count = new.len();
        let ids: HashSet<String> = new.iter().map(|e| e.id.clone()).collect();
        read.retain(|id, _| ids.contains(id));
        let d = self.s.device();
        // its labels are the person's folders
        let own = |l: &String| l != ARCHIVED && l != mbox::STAR;
        let called = folders::brought(d, &new.iter().flat_map(|e| &e.labels).filter(|l| own(l)).cloned().collect())?;
        for l in new.iter_mut().flat_map(|e| &mut e.labels) {
            if let Some(now) = called.get(l) {
                l.clone_from(now);
            }
        }
        // all at once: adding one by one walks the list for each
        lists::change(d, |index| {
            let there: HashSet<String> = index.entries.iter().map(|e| e.id.clone()).collect();
            index.entries.extend(new.into_iter().filter(|e| !there.contains(&e.id)));
            index.entries.sort_by(|x, y| (y.received, &y.id).cmp(&(x.received, &x.id)));
            Ok(())
        })?;
        tell(self.s, |now| now.new += count)?;
        d.tell_page("mail");
        words::seen(d, read);
        Ok(())
    }
}

fn id_of(raw: &[u8]) -> String {
    hex::encode(&blake3::derive_key("commonty mail 2026 old message id", raw)[..16])
}

// Nobody vouches for a message out of a file: unverified, whatever it says of
// itself, and never a member's
fn entry(id: String, raw: &[u8], received: Option<u64>, place: mbox::Place) -> Entry {
    let h = message::headers(raw);
    let to = if place.sent {
        let p = message::people(raw);
        [p.to, p.cc, p.bcc].concat().join(", ")
    } else {
        h.to
    };
    let mut labels = place.labels;
    if !place.inbox && !place.sent {
        labels.push(ARCHIVED.into());
    }
    Entry {
        id,
        received: received.or_else(|| mbox::written(raw)).unwrap_or_default(),
        from: h.from,
        from_address: h.from_address,
        to,
        subject: h.subject,
        date: h.date,
        size: raw.len() as u64,
        checks: Checks::default(),
        member: false,
        unverified: true,
        read: place.sent || !place.unread,
        spam: None,
        labels,
        hash: blake3::hash(raw).to_hex().to_string(),
        sent: place.sent,
        attachments: message::count_attachments(raw),
    }
}
