//! Old mail brought in from files the person picks: an mbox file, or the zip
//! Google Takeout makes with one in it (docs/design/email.md, Old mail); or
//! straight from another mailbox (server.rs). Read here behind the window,
//! message by message; of a file nothing is asked of anyone. A
//! message's id is made from its bytes, so that the same one is taken once.
//! Cut off, it goes on by itself after the next unlock (old_files.rs).
use crate::old_files::{self, Picked, Place, Run};
use crate::{folders, lists};
use crate::server::{self, Mailbox, Stopped};
use crate::mail::{last_list, message_file};
use crate::{texts, words};
use commonty_app_core::mbox::{self, Mbox, Old};
use commonty_app_core::message;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::given_back;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_mail::index::{Entry, ARCHIVED};
use commonty_mail::summary::Checks;
use commonty_storage::boxes::disk_space;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// saved in one go: the device's storage is held no longer than that takes
const AT_ONCE: usize = 8 << 20;
/// The list is written whole, so not for every few messages: when what is new
/// is this part of it, and at the least and the most so many
const PART: usize = 4;
const LEAST: usize = 200;
const MOST: usize = 25_000;
/// the texts held until then
const TEXTS: usize = 16 << 20;
/// so much read and nothing new: how far is kept
const FAR: u64 = 1 << 30;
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
    // what was cut off before this unlock was looked for
    looked: bool,
}

impl OfSitting for Bringing {
    const APP: &'static str = "mail";
}

// the screen told, and whether the person asked it to stop
fn heard(s: &Sitting, f: impl FnOnce(&mut State)) -> Result<(), End> {
    let stop = s.memory(|b: &mut Bringing| {
        f(&mut b.now);
        b.stop
    });
    if stop.ok_or("locked".to_string())? { Err(End::Stopped) } else { Ok(()) }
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
    let mut files = files.into_iter().map(|f| Picked::of(f.clone()).map_err(|e| format!("{} cannot be read: {e}", old_files::file_name(&f)))).collect::<Result<Vec<_>, _>>()?;
    old_files::in_order(&mut files);
    begin(d, State::default(), move |new| from_files(new, Place { files, ..Place::default() }))
}

/// What a lock or the app's end cut off goes on, once a sitting
pub(crate) fn go_on(d: &Device) {
    let first = |s: Sitting| s.memory(|b: &mut Bringing| !std::mem::replace(&mut b.looked, true) && !b.now.running);
    if d.this_sitting().and_then(first) != Some(true) {
        return;
    }
    let place = match Place::read(d) {
        Ok(Some(place)) => place,
        Ok(None) => return,
        Err(e) => return eprintln!("mail: how far old mail was read cannot be read: {e}"),
    };
    let c = place.count.clone();
    let now = State { new: c.new, had: c.had, left_out: c.left_out, not_read: c.not_read, ..State::default() };
    let begun = begin(d, now, move |new| {
        new.count = c;
        new.place = Some(place.clone());
        place.there()?;
        from_files(new, place)
    });
    if let Err(e) = begun {
        eprintln!("mail: old mail does not go on now: {e}");
    }
}

/// Begins with another mailbox
pub(crate) fn start_from(d: &Device, at: Mailbox) -> Result<State, String> {
    begin(d, State { from: Some(at.address.clone()), connecting: true, ..State::default() }, move |new| server::bring(new, &at))
}

fn begin(d: &Device, now: State, work: impl FnOnce(&mut New) -> Result<(), End> + Send + 'static) -> Result<State, String> {
    let s = d.this_sitting().ok_or("locked")?;
    s.memory(|b: &mut Bringing| {
        if b.now.running {
            return Err("Old email is being brought in already".to_string());
        }
        (b.now, b.stop) = (State { running: true, ..now }, false);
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
        given_back();
        s.device().tell_page("mail");
    });
    if !begun {
        return Err("locked".into());
    }
    Ok(state(d))
}

fn bring(s: &Sitting, work: impl FnOnce(&mut New) -> Result<(), End>) -> Result<(), String> {
    let mut new = match New::begin(s) {
        // the list is not here yet: looked at again after the next sync
        Err(e) if e == lists::BEHIND => {
            s.memory(|b: &mut Bringing| b.looked = false);
            return Err(e);
        }
        new => new?,
    };
    let done = work(&mut new);
    // what was saved is listed, however it ended
    let listed = new.list();
    // a lock or a full disk: the rest comes after the next unlock
    let over = match &done {
        Ok(()) => listed.is_ok(),
        Err(End::Failed(_)) => false,
        Err(End::Stopped | End::File(_)) => true,
    };
    if over && new.place.is_some() {
        Place::done(s.device());
    }
    match done {
        Err(End::Stopped) => {
            listed?;
            tell(s, |now| now.stopped = true)
        }
        Err(End::Failed(e) | End::File(e)) => Err(e),
        Ok(()) => listed,
    }
}

fn from_files(new: &mut New, from: Place) -> Result<(), End> {
    let runs = old_files::runs(&from.files)?;
    let whole = runs.iter().map(Run::size).sum::<u64>().max(1);
    let mut before = 0;
    for (n, run) in runs.iter().enumerate() {
        let (at, gmail) = if n == from.run { (from.at, from.gmail) } else { (0, false) };
        if n >= from.run {
            new.place = Some(Place { files: from.files.clone(), run: n, at, gmail, ..Place::default() });
            let percent = |at: u64| ((before + at) * 100 / whole).min(99);
            messages(new, run, &run.folder(&runs), &percent)?;
        }
        before += run.size();
    }
    Ok(())
}

pub(crate) enum End {
    Stopped,
    Failed(String),
    /// it is the file: beginning again would end the same way
    File(String),
}

/// What became of the messages read
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Count {
    pub new: usize,
    pub had: usize,
    pub left_out: usize,
    pub not_read: usize,
}

impl From<String> for End {
    fn from(e: String) -> End {
        End::Failed(e)
    }
}

fn messages(new: &mut New, run: &Run, folder: &str, percent: &dyn Fn(u64) -> u64) -> Result<(), End> {
    let Some((at, mut gmail)) = new.place.as_ref().map(|p| (p.at, p.gmail)) else { return Ok(()) };
    let broken = |e: std::io::Error| End::File(format!("{} cannot be read to its end: {e}", run.name()));
    let s = new.s;
    run.read(at, &|at| heard(s, |now| now.percent = percent(at)), |from| {
        // it was the beginning of a message
        if at > 0 && !mbox::is_mbox(from.fill_buf().map_err(broken)?) {
            return Err(End::File(format!("{} has changed: choose it again to bring in the rest", run.name())));
        }
        let mut mbox = Mbox::new(from);
        while let Some(old) = mbox.next() {
            let old = old.map_err(broken)?;
            if mbox.cut() && run.in_parts() {
                return Err(End::File(format!("{} ends in the middle of a message: choose all parts together", run.name())));
            }
            // a file that has Gmail's labels has them on every message that has any
            gmail |= old.marks.labels.is_some();
            let now = at + mbox.at();
            if let Some(p) = &mut new.place {
                (p.at, p.gmail) = (now, gmail);
            }
            new.take(old, (!gmail).then_some(folder), &|| percent(now))?;
        }
        Ok(())
    })
}

// What was read and is not in the list yet
pub(crate) struct New<'a> {
    s: &'a Sitting,
    // every message's id that is one of ours: 16 bytes each, not its text
    known: HashSet<[u8; 16]>,
    all: usize,
    // to be saved: the messages' files
    files: Vec<(String, Vec<u8>)>,
    size: usize,
    // to be listed, once their files are saved
    entries: Vec<Entry>,
    texts: BTreeMap<String, String>,
    text: usize,
    starts: BTreeMap<String, String>,
    pub(crate) count: Count,
    // how far the files are read; none: another mailbox
    place: Option<Place>,
    kept_at: u64,
}

impl<'a> New<'a> {
    fn begin(s: &'a Sitting) -> Result<Self, String> {
        let d = s.device();
        let (list, behind) = lists::here(d, &last_list(d, &d.account_key()?))?;
        if behind {
            return Err(lists::BEHIND.into());
        }
        let all = list.all();
        let known: HashSet<_> = all.iter().filter_map(|e| bytes(&e.id)).collect();
        Ok(New { s, known, all: all.len(), files: vec![], size: 0, entries: vec![], texts: BTreeMap::new(), text: 0, starts: BTreeMap::new(), count: Count::default(), place: None, kept_at: 0 })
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
        self.all
    }

    pub(crate) fn take(&mut self, old: Old, folder: Option<&str>, percent: &dyn Fn() -> u64) -> Result<(), End> {
        let place = mbox::place(&old.marks, folder);
        match old.raw {
            _ if place.left_out => self.count.left_out += 1,
            Some(raw) if !raw.trim_ascii().is_empty() => {
                let id = id_of(&raw);
                if !bytes(&id).is_some_and(|id| self.known.insert(id)) {
                    self.count.had += 1;
                } else {
                    self.all += 1;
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
        if self.text >= TEXTS {
            self.words();
        }
        if self.entries.len() >= (self.all / PART).clamp(LEAST, MOST) {
            self.list()?;
        }
        // nothing new for long: that far is that far
        if self.entries.is_empty() && self.place.as_ref().is_some_and(|p| p.at > self.kept_at + FAR) {
            self.keep_place();
        }
        self.look(percent().min(99))
    }

    // the texts are kept for the search; of them only the first words wait
    fn words(&mut self) {
        let read = std::mem::take(&mut self.texts);
        texts::add(self.s.device(), &read);
        self.starts.extend(words::in_short(read.iter()));
        self.text = 0;
    }

    fn keep_place(&mut self) {
        let count = self.count.clone();
        if let Some(p) = &mut self.place {
            (p.count, self.kept_at) = (count, p.at);
            p.keep(self.s.device());
        }
    }

    // the screen told, and what the person asks for heard
    pub(crate) fn look(&self, percent: u64) -> Result<(), End> {
        let c = &self.count;
        heard(self.s, |now| (now.percent, now.had, now.left_out, now.not_read) = (percent, c.had, c.left_out, c.not_read))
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
                Err(End::Failed(e) | End::File(e)) => return self.listed().and(Err(e)),
                Err(End::Stopped) | Ok(()) => {}
            }
        }
        self.listed()
    }

    fn listed(&mut self) -> Result<(), String> {
        if self.entries.is_empty() {
            return Ok(());
        }
        self.words();
        let mut new = std::mem::take(&mut self.entries);
        let mut read = std::mem::take(&mut self.starts);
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
            // (as many as there are, not twice as many)
            index.entries.reserve_exact(new.len());
            index.entries.extend(new.into_iter().filter(|e| !there.contains(&e.id)));
            index.entries.sort_by(|x, y| (y.received, &y.id).cmp(&(x.received, &x.id)));
            Ok(())
        })?;
        self.count.new += count;
        self.keep_place();
        tell(self.s, |now| now.new += count)?;
        d.tell_page("mail");
        words::begun(d, read);
        // the list and what storage knows were copied for it
        given_back();
        Ok(())
    }
}

// the ids made here
fn bytes(id: &str) -> Option<[u8; 16]> {
    hex::decode(id).ok()?.try_into().ok()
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
