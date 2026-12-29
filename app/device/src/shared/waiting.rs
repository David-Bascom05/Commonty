//! A shared space's files as this device shows them with no connection: the
//! space's list as it was last read, and over it what was saved here and is
//! not sent yet, which opens from its sealed queue (shared-content.md, With no
//! connection)
use super::*;
use crate::sitting::OfSitting;
use commonty_accounts_keys::content::trashed;
use commonty_app_core::commands::{Thing, View, VIEW_LIMIT};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::SystemTime;

pub(super) const LISTS: &str = "shared/lists";
const SPACES: &str = "spaces.sealed";
pub(super) const LIST_MOST: usize = 64 * 1024 * 1024;
const INTENT_MOST: usize = 16 * 1024 * 1024 + 4096;

/// One file that is saved here and not sent yet
#[derive(Clone)]
pub(super) struct Waiting {
    /// its file in the queue
    pub(super) kept: String,
    pub(super) record: String,
    pub(super) namespace: Option<String>,
    pub(super) name: String,
    /// the mark of what it was saved over
    pub(super) base: Option<Key>,
    pub(super) time: u64,
    size: u64,
    // none: queued by an older version, its bytes beside its name
    pub(super) source: Option<commonty_storage::outbox::Source>,
}

/// What this sitting read of the queue, by the file and when it was written:
/// unsealing asks the device's key, which is slow on some
#[derive(Default)]
pub(super) struct Seen {
    waiting: BTreeMap<PathBuf, (SystemTime, Waiting)>,
    // what the screen was last given, to tell it of another
    given: BTreeSet<PathBuf>,
    pub(super) reading: BTreeSet<String>,
    // how often a space's kept list was changed by what this device sent
    turns: BTreeMap<String, u64>,
}
impl OfSitting for Seen {
    const APP: &'static str = "files";
}

// one writer of the kept lists at a time
static LISTING: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn listing() -> std::sync::MutexGuard<'static, ()> {
    LISTING.lock().unwrap_or_else(|e| e.into_inner())
}
// a space that this device sends to all the while is read again this often
const READS: usize = 3;

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Last {
    account: Key,
    record: String,
    // the namespace, the name, its size and time
    pub(super) files: Vec<(String, String, u64, u64)>,
    // each one's mark, which tells a save made here what it was made from
    #[serde(default)]
    marks: Vec<Option<Key>>,
    // and what it is shown as, where that is not its name
    #[serde(default)]
    labels: Vec<Option<String>>,
}

fn shown(l: Last) -> Vec<Thing> {
    let mut labels = l.labels.into_iter();
    l.files.into_iter().map(|(ns, name, size, time)| Thing { namespace: Some(ns), name, size, time, unsent: false, label: labels.next().flatten() }).collect()
}

// the space's list with what waits over it: a file saved again here is shown
// once, as it was saved here. It is known by its item's id; what was queued
// with a name alone may be another file, and stands beside one of that name
fn over(mut things: Vec<Thing>, waiting: Vec<Waiting>) -> Vec<Thing> {
    let newest: BTreeMap<_, Waiting> = waiting.into_iter().map(|w| ((w.namespace.clone(), w.name.clone()), w)).collect();
    things.retain(|t| !newest.contains_key(&(t.namespace.clone(), t.name.clone())));
    things.extend(newest.into_values().map(|w| Thing { namespace: w.namespace, name: w.name, size: w.size, time: w.time, unsent: true, label: None }));
    things
}

impl Device {
    /// A shared space's files, at once and with no connection: as last read
    /// here, with what is not sent yet; read again behind the window
    pub fn space_things(&self, record: &str) -> Result<Vec<Thing>, String> {
        Ok(self.space_every(record)?.into_iter().filter(|t| trashed(&t.name).is_none()).collect())
    }

    /// With what is in its Trash, under the names it has there
    pub(super) fn space_every(&self, record: &str) -> Result<Vec<Thing>, String> {
        let waiting = self.space_waiting(record)?;
        let things = match self.space_last(record)? {
            Some(l) => {
                self.space_read_behind(record);
                shown(l)
            }
            None => match self.space_read(record) {
                Ok(things) => things,
                // what the person saved is theirs to see whatever else is not
                Err(e) if waiting.is_empty() => return Err(e),
                Err(_) => Vec::new(),
            },
        };
        let left = self.space_names(record)?;
        let as_shown = |t: Thing| {
            let name = names::shown_as(&left, t.namespace.as_deref(), None, &t.name).0;
            if name == t.name { t } else { Thing { name, label: None, unsent: true, ..t } }
        };
        let waiting = waiting.into_iter().map(|w| Waiting { name: names::shown_as(&left, w.namespace.as_deref(), Some(&w.kept), &w.name).0, ..w });
        // what Pages and Projects keep among them is theirs to show
        Ok(self.across_over(record, over(things.into_iter().map(as_shown).collect(), waiting.collect()))?.into_iter().filter(|t| !crate::given::an_apps(&t.name)).collect())
    }

    /// One file of it, by its item's id: what waits here opens from here. No
    /// id is one that was queued with a name alone
    pub fn space_view(&self, name: &str, thing: Option<&str>) -> Result<View, String> {
        let record = self.settings().space.ok_or("choose a shared space first")?;
        let left = self.space_names(&record)?;
        let mine = self.space_waiting(&record)?.into_iter().rfind(|w| w.namespace.as_deref() == thing && names::shown_as(&left, thing, Some(&w.kept), &w.name).0 == name);
        if let Some(w) = mine {
            if w.size > VIEW_LIMIT as u64 || w.source.is_none() {
                return Ok(View { name: name.into(), size: w.size, text: None });
            }
            // sent while it was asked for: it is the space's now
            if let Ok(bytes) = self.space_waiting_bytes(&w) {
                return Ok(commonty_app_core::commands::view(name, &bytes));
            }
        }
        if thing.is_none() {
            if let Some(v) = self.across_view(&record, name)? { return Ok(v); }
        }
        // renamed here: there under the name it had, until it is sent
        if !left.is_empty() && thing.is_some() {
            let was = self.space_listed(&record)?.into_iter().find(|(t, n)| Some(t.as_str()) == thing && n != name && names::shown_as(&left, thing, None, n).0 == name);
            if let Some(v) = was.and_then(|(_, n)| self.space_sent_view(&record, &n, thing).ok()) {
                return Ok(commonty_app_core::commands::View { name: name.into(), ..v });
            }
        }
        self.space_sent_view(&record, name, thing)
    }

    /// The files of the space's list as it is kept here: the item, the name
    pub(super) fn space_listed(&self, record: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.space_last(record)?.map(|l| l.files.into_iter().map(|f| (f.0, f.1)).collect()).unwrap_or_default())
    }

    /// The same with each one's size and mark, without the Trash and what other
    /// apps keep among them
    pub(super) fn space_marked(&self, record: &str) -> Result<Vec<(String, String, u64, Key)>, String> {
        let Some(l) = self.space_last(record)? else { return Ok(Vec::new()) };
        Ok(l.files.into_iter().zip(l.marks).filter(|(f, _)| trashed(&f.1).is_none() && !crate::given::an_apps(&f.1)).filter_map(|(f, m)| Some((f.0, f.1, f.2, m?))).collect())
    }

    /// Whether the kept list has this very version of the file
    pub(super) fn space_has(&self, record: &str, thing: &str, name: &str, mark: &Key) -> Result<bool, String> {
        Ok(self.space_last(record)?.is_some_and(|l| l.files.iter().zip(&l.marks).any(|(f, m)| f.0 == thing && f.1 == name && m.as_ref() == Some(mark))))
    }

    /// Files of one item have other names on the boxes now
    pub(super) fn space_listed_as(&self, record: &str, thing: &str, pairs: &[(String, String)]) -> Result<(), String> {
        self.space_changed(record, |l| for (f, label) in l.files.iter_mut().zip(l.labels.iter_mut()).filter(|(f, _)| f.0 == thing) {
            if let Some((_, to)) = pairs.iter().find(|(from, _)| *from == f.1) { (f.1, *label) = (to.clone(), None); }
        })
    }

    /// A file saved here is on the boxes: the kept list has it before it
    /// leaves the queue, so that it is never gone from the screen between
    pub(super) fn space_listed_with(&self, record: &str, thing: &str, name: &str, of: (u64, u64), mark: Option<Key>) -> Result<(), String> {
        self.space_changed(record, |l| {
            let file = (thing.to_string(), name.to_string(), of.0, of.1);
            match l.files.iter().position(|f| f.0 == thing && f.1 == name) {
                Some(i) => (l.files[i], l.marks[i]) = (file, mark),
                None => { l.files.push(file); l.marks.push(mark); l.labels.push(None); }
            }
        })
    }

    // what this device did to the space, in the list it keeps; a reading that
    // began before it is not kept over it
    fn space_changed(&self, record: &str, change: impl FnOnce(&mut Last)) -> Result<(), String> {
        let _one = listing();
        if let Some(s) = self.this_sitting() { s.memory(|n: &mut Seen| *n.turns.entry(record.into()).or_default() += 1); }
        let Some(mut l) = self.space_last(record)? else { return Ok(()) };
        l.marks.resize(l.files.len(), None);
        l.labels.resize(l.files.len(), None);
        change(&mut l);
        let kept = self.space_keep(&l);
        // what is kept of it follows: the next reading finds no change
        self.here_soon();
        kept
    }

    fn space_turn(&self, record: &str) -> u64 {
        self.this_sitting().and_then(|s| s.memory(|n: &mut Seen| n.turns.get(record).copied())).flatten().unwrap_or(0)
    }

    fn space_keep(&self, last: &Last) -> Result<(), String> {
        let plain = Zeroizing::new(serde_json::to_vec(last).map_err(|e| e.to_string())?);
        let sealed = seal_to(&self.read_copy()?.device_key().seal_public(), &plain).map_err(|e| e.to_string())?;
        // the list is shown whether or not this disk keeps it
        if let Err(e) = atomic_write(&self.dir.join(LISTS), &space_file(&last.record)?, &sealed, None) {
            eprintln!("shared: a space's list is not kept: {e}");
        }
        Ok(())
    }

    fn space_waiting_bytes(&self, w: &Waiting) -> Result<Zeroizing<Vec<u8>>, String> {
        let source = w.source.as_ref().ok_or("queued by an older version")?;
        let (key, mut chain) = (self.read_copy()?.device_key(), [0; 32]);
        let mut all = Zeroizing::new(Vec::with_capacity(source.bytes as usize));
        for at in 0..source.chunks {
            let plain = commonty_storage::outbox::read_chunk(&self.dir.join("shared/outbox-data"), source, at, key.as_ref()).map_err(|e| e.to_string())?;
            chain = commonty_storage::outbox::extend_chain(&chain, &plain);
            all.extend_from_slice(&plain);
        }
        if chain != source.chain {
            return Err("queued source commitment mismatch".into());
        }
        Ok(all)
    }

    // what is not sent yet of this space, the oldest first, for its list
    fn space_waiting(&self, record: &str) -> Result<Vec<Waiting>, String> {
        let all = self.space_all()?;
        if let Some(s) = self.this_sitting() {
            s.memory(|n: &mut Seen| n.given = n.waiting.keys().cloned().collect());
        }
        Ok(all.into_iter().filter(|w| w.record == record).collect())
    }

    /// The item's file of this name as the space was last read here, with its
    /// mark; None if two items have one
    pub(super) fn space_one(&self, record: &str, name: &str) -> Result<Option<(String, Option<Key>)>, String> {
        let Some(l) = self.space_last(record)? else { return Ok(None) };
        let mut of = l.files.iter().enumerate().filter(|(_, f)| f.1 == name);
        Ok(match (of.next(), of.next()) {
            (Some((i, f)), None) => Some((f.0.clone(), l.marks.get(i).copied().flatten())),
            _ => None,
        })
    }

    /// What is not sent yet, of every space, the oldest first
    pub(super) fn space_all(&self) -> Result<Vec<Waiting>, String> {
        let files = self.space_queue()?;
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let s = self.this_sitting().ok_or("locked")?;
        let known = s.memory(|n: &mut Seen| n.waiting.clone()).ok_or("locked")?;
        let (account, copy) = (self.account_key()?, self.read_copy()?);
        let key = copy.device_key();
        let mut now = BTreeMap::new();
        for (path, at) in files {
            let w = match known.get(&path).filter(|(t, _)| *t == at) {
                Some((_, w)) => w.clone(),
                None => match self.space_intent(&path, account, key.as_ref()) {
                    Ok(Some(w)) => w,
                    // sent just now
                    Ok(None) => continue,
                    // it stays in the queue, and the rest is shown
                    Err(e) => {
                        eprintln!("shared: a file that waits cannot be read: {e}");
                        continue;
                    }
                },
            };
            now.insert(path, (at, w));
        }
        s.memory(|n: &mut Seen| n.waiting = now.clone());
        let mut all: Vec<_> = now.into_values().map(|(_, w)| w).collect();
        // two of one second: one saved over the other is the later
        all.sort_by_key(|w| (w.time, self.space_depth(&w.kept)));
        Ok(all)
    }

    fn space_queue(&self) -> Result<BTreeMap<PathBuf, SystemTime>, String> {
        let dir = match std::fs::read_dir(self.dir.join("shared/outbox")) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(format!("what waits to be sent cannot be read: {e}")),
        };
        let mut all = BTreeMap::new();
        for e in dir {
            let e = e.map_err(|e| e.to_string())?;
            // gone between the two: sent
            let Ok(m) = e.metadata() else { continue };
            if m.is_file() {
                all.insert(e.path(), m.modified().map_err(|e| e.to_string())?);
            }
        }
        Ok(all)
    }

    fn space_intent(&self, path: &std::path::Path, account: Key, key: &dyn DeviceKey) -> Result<Option<Waiting>, String> {
        let sealed = match read_limited(path, INTENT_MOST) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let plain = Zeroizing::new(key.unseal(&sealed).map_err(|e| e.to_string())?);
        let kept = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        let (of, w) = if path.extension().is_some_and(|e| e == "stream") {
            let i: StreamIntent = serde_json::from_slice(&plain).map_err(|e| e.to_string())?;
            let namespace = i.edit.as_ref().map(|e| e.namespace.thing.clone());
            let base = i.edit.as_ref().and_then(|e| e.base);
            (i.account, Waiting { kept, base, record: i.record, namespace, name: i.name, time: i.time, size: i.source.bytes, source: Some(i.source) })
        } else {
            match &serde_json::from_slice::<PendingFile>(&plain).map_err(|e| e.to_string())? {
                PendingFile::Unresolved { account, record, name, bytes, time } => (*account, Waiting { kept, base: None, record: record.clone(), namespace: None, name: name.clone(), time: *time, size: bytes.len() as u64, source: None }),
                PendingFile::Ready { account, edit } => (*account, Waiting { kept, base: edit.base, record: edit.namespace.record.clone(), namespace: Some(edit.namespace.thing.clone()), name: edit.name.clone(), time: edit.time, size: edit.bytes.len() as u64, source: None }),
            }
        };
        if of != account {
            return Err("it belongs to another account".into());
        }
        Ok(Some(w))
    }

    /// After the queue was sent: the screen reads again when less waits, or
    /// something else, than it was given
    pub(crate) fn space_sent(&self) {
        let Some(s) = self.this_sitting() else { return };
        let now: BTreeSet<PathBuf> = match self.space_queue() {
            Ok(q) => q.into_keys().collect(),
            Err(e) => return eprintln!("shared: {e}"),
        };
        if s.memory(|n: &mut Seen| n.given != now) == Some(true) {
            if let Some(record) = self.settings().space {
                self.space_read_behind(&record);
            }
            self.tell_page("files");
        }
    }

    // from the users service and the boxes. A folder whose boxes do not answer
    // stays as it was last read here; one that is no longer the member's goes
    fn space_read(&self, record: &str) -> Result<Vec<Thing>, String> {
        for _ in 0..READS {
            let turn = self.space_turn(record);
            let last = self.space_read_once(record)?;
            let _one = listing();
            if turn != self.space_turn(record) { continue; }
            // what was opened here and is not there, or not as it was, goes
            let there = last.files.iter().zip(&last.marks).filter_map(|(f, m)| Some((f.0.as_str(), f.1.as_str(), (*m)?))).collect();
            self.opened_only(record, &there);
            if self.space_last(record)?.is_none_or(|b| (&b.files, &b.marks, &b.labels) != (&last.files, &last.marks, &last.labels)) {
                self.space_keep(&last)?;
            }
            return Ok(shown(last));
        }
        // the kept one has what was sent; the next look reads again
        self.space_last(record)?.map(shown).ok_or_else(|| "the space is being changed".into())
    }

    fn space_read_once(&self, record: &str) -> Result<Last, String> {
        let before = self.space_last(record)?;
        let (mut files, mut marks, mut labels) = (Vec::new(), Vec::new(), Vec::new());
        for ns in self.shared_namespaces(record, commonty_accounts_core::access::Service::Files)? {
            let id = ns.thing.clone();
            match self.with_shared(ns, false, |c| {
                let mut things: Vec<Thing> = c.every_entry().into_iter().map(|e| Thing { namespace: Some(id.clone()), name: e.name, size: e.size, time: e.time, unsent: false, label: None }).collect();
                self.seconds_shown(c, &mut things);
                things.into_iter().map(|t| Ok((c.mark(&t.name)?, t))).collect::<Result<Vec<_>, String>>()
            }) {
                Ok(l) => for (mark, t) in l {
                    marks.push(mark);
                    labels.push(t.label);
                    files.push((id.clone(), t.name, t.size, t.time));
                },
                Err(e) => match &before {
                    Some(b) => for (i, f) in b.files.iter().enumerate().filter(|(_, f)| f.0 == id) {
                        marks.push(b.marks.get(i).copied().flatten());
                        labels.push(b.labels.get(i).cloned().flatten());
                        files.push(f.clone());
                    },
                    None => return Err(e),
                },
            }
        }
        Ok(Last { account: self.account_key()?, record: record.into(), files, marks, labels })
    }

    /// The person's spaces, as `answer` has them now, and as last read here
    /// where the users service cannot be reached: with them a space opens
    /// after a restart too
    pub fn spaces_or_last(&self, answer: Result<serde_json::Value, String>) -> Result<serde_json::Value, String> {
        let path = self.dir.join(LISTS).join(SPACES);
        match answer {
            Ok(now) => {
                let sealed = seal_to(&self.read_copy()?.device_key().seal_public(), &serde_json::to_vec(&(self.account_key()?, &now)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                if let Err(e) = atomic_write(&self.dir.join(LISTS), SPACES, &sealed, None) {
                    eprintln!("shared: the list of spaces is not kept: {e}");
                }
                if let Some(spaces) = now["spaces"].as_array() {
                    self.opened_drop(|c| !spaces.iter().any(|s| s["id"].as_str() == Some(c.record.as_str())));
                }
                Ok(now)
            }
            Err(e) if Users::unreachable(&e) => {
                let read = || {
                    let sealed = read_limited(&path, LIST_MOST).ok()?;
                    let plain = Zeroizing::new(self.read_copy().ok()?.device_key().unseal(&sealed).ok()?);
                    let (account, last): (Key, serde_json::Value) = serde_json::from_slice(&plain).ok()?;
                    (account == self.account_key().ok()?).then_some(last)
                };
                let mut last = read().ok_or(e)?;
                // picked since it was read
                last["current"] = serde_json::json!(self.settings().space);
                Ok(last)
            }
            Err(e) => Err(e),
        }
    }

    pub(super) fn space_last(&self, record: &str) -> Result<Option<Last>, String> {
        let sealed = match read_limited(&self.dir.join(LISTS).join(space_file(record)?), LIST_MOST) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                eprintln!("shared: a space's list cannot be read here: {e}");
                return Ok(None);
            }
        };
        let account = self.account_key()?;
        let copy = self.read_copy()?;
        // one that is damaged is read anew from the boxes
        let last = copy.device_key().unseal(&sealed).ok().map(Zeroizing::new).and_then(|p| serde_json::from_slice::<Last>(&p).ok());
        Ok(last.filter(|l| l.account == account && l.record == record))
    }

    // one reading of a space at a time, and the page told only of a change
    pub(super) fn space_read_behind(&self, record: &str) {
        let Some(s) = self.this_sitting() else { return };
        if s.memory(|n: &mut Seen| n.reading.insert(record.to_string())) != Some(true) {
            return;
        }
        let (d, record) = (self.clone(), record.to_string());
        std::thread::spawn(move || {
            let files = |d: &Device| d.space_last(&record).ok().flatten().map(|l| (l.files, l.labels));
            let before = files(&d);
            if d.space_read(&record).is_err() && d.space_left(&record) {
                d.opened_drop(|c| c.record == record);
                if let Err(e) = space_file(&record).and_then(|f| std::fs::remove_file(d.dir.join(LISTS).join(f)).map_err(|e| e.to_string())) {
                    eprintln!("shared: a space's list is not removed: {e}");
                }
            }
            s.memory(|n: &mut Seen| n.reading.remove(&record));
            if files(&d) != before {
                // what is kept of it follows
                d.here_soon();
                d.tell_page("files");
            }
        });
    }

    // whether the users service says, now, that this account is in no such
    // space. No answer is not that
    pub(super) fn space_left(&self, record: &str) -> bool {
        let mine = || {
            let key = self.with_client(|c| Ok(c.device_key()))?;
            self.users()?.access_mine(&self.account_key()?, &Way(key), now())
        };
        let Ok(record) = commonty_accounts::users::hex32(record) else { return false };
        mine().is_ok_and(|l| l.iter().all(|e| e.record != record))
    }

    /// This device left the account: no space's list stays
    pub(crate) fn space_lists_forget(&self) {
        match std::fs::remove_dir_all(self.dir.join(LISTS)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => eprintln!("shared: the spaces' lists are not removed: {e}"),
            _ => {}
        }
    }
}

// a record is hex: never a path of its own
pub(super) fn space_file(record: &str) -> Result<String, String> {
    Ok(format!("{}.sealed", hex::encode(commonty_accounts::users::hex32(record)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waits(ns: Option<&str>, name: &str, size: u64) -> Waiting {
        Waiting { kept: String::new(), base: None, record: "r".into(), namespace: ns.map(Into::into), name: name.into(), time: size, size, source: None }
    }

    #[test]
    fn what_waits_is_over_its_own_item_only() {
        let list = |l: Vec<Thing>| {
            let mut l: Vec<_> = l.into_iter().map(|t| (t.name, t.namespace, t.size, t.unsent)).collect();
            l.sort();
            l
        };
        let there = |ns: &str| Thing { namespace: Some(ns.into()), name: "a".into(), size: 1, time: 1, unsent: false, label: None };
        let a = |ns: Option<&str>, size, unsent| ("a".to_string(), ns.map(str::to_string), size, unsent);
        // two items' files of one name: the one saved again, its newest
        let l = over(vec![there("x"), there("y")], vec![waits(Some("y"), "a", 2), waits(Some("y"), "a", 3)]);
        assert_eq!(list(l), [a(Some("x"), 1, false), a(Some("y"), 3, true)]);
        // a name alone takes the place of none
        assert_eq!(list(over(vec![there("x")], vec![waits(None, "a", 2)])), [a(None, 2, true), a(Some("x"), 1, false)]);
    }

    #[cfg(unix)]
    #[test]
    fn no_list_stays_once_the_device_left_the_account() {
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        let lists = d.dir.join(LISTS);
        std::fs::create_dir_all(&lists).unwrap();
        std::fs::write(lists.join(space_file(&"ab".repeat(32)).unwrap()), b"sealed").unwrap();
        d.space_lists_forget();
        assert!(!lists.exists());
        d.space_lists_forget();
    }

    #[test]
    fn a_record_is_never_a_path() {
        assert!(space_file("../../keyring").is_err());
        assert_eq!(space_file(&"ab".repeat(32)).unwrap(), format!("{}.sealed", "ab".repeat(32)));
    }
}
