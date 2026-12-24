//! Mail's two files every device writes, the inbox list and the spam filter:
//! read with every version merged, written over what was read, and the list's
//! one-time repair (docs/design/email.md, Reading). What the person changes
//! goes through core's one way to save (`change`): kept at once, a sync under
//! way or not. Mail taken in is written with the client that took it.
use crate::mail::{message_file, spam_text, FILTER, INDEX};
use commonty_app_core::message;
use commonty_app_device::sitting::OfSitting;
use commonty_app_core::spam;
use commonty_mail::index::{Entry, Filter, Index};
use commonty_mail::summary::Checks;
use commonty_app_device::device::Device;
use commonty_storage::client::Client;
use commonty_storage::keys::seal_to;
use serde::{Deserialize, Serialize};
use commonty_storage::merged::{self, Mergeable, Merged};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

/// how many of the list's older versions the repair looks through before it
/// rebuilds what is left from the messages themselves
const HISTORY: usize = 200;

#[derive(Clone)]
pub(crate) struct List(Index);

impl Mergeable for List {
    fn decode(b: &[u8]) -> Option<List> {
        Index::decode(b).map(List)
    }
    fn encode(&self) -> Vec<u8> {
        self.0.encode()
    }
    fn merge(base: Option<&List>, a: &List, b: &List) -> List {
        List(Index::merge3(base.map(|x| &x.0), &a.0, &b.0))
    }
}

#[derive(Clone)]
pub(crate) struct Training(spam::Filter);

impl Mergeable for Training {
    fn decode(b: &[u8]) -> Option<Training> {
        spam::Filter::read(b).map(Training)
    }
    fn encode(&self) -> Vec<u8> {
        self.0.encode()
    }
    fn merge(base: Option<&Training>, a: &Training, b: &Training) -> Training {
        Training(spam::Filter::merge3(base.map(|x| &x.0), &a.0, &b.0))
    }
}

/// What a person is told when the list or a message is not readable here yet:
/// no file name or hash, which go to the log
pub(crate) const BEHIND: &str = "Your mail is still catching up with your other devices. Try again in a moment.";

fn kept(path: &str, e: commonty_storage::Error) -> String {
    eprintln!("mail: {path} cannot be read and is left as it is: {e}");
    BEHIND.into()
}

/// This device's last good copy of the list, sealed to its key, and the
/// entries it took in while the list could not be read
#[derive(Default, Serialize, Deserialize)]
struct Last {
    // the versions `index` was read from
    at: String,
    index: Index,
    pending: Vec<Entry>,
}

fn load_last(c: &Client, file: &Path) -> Last {
    std::fs::read(file)
        .ok()
        .and_then(|b| c.device_key().unseal(&b).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

// the same without the list, which only a device that cannot read its own needs
#[derive(Default, Deserialize)]
#[serde(default)]
struct Noted {
    at: String,
    pending: Vec<Entry>,
}

fn load_noted(c: &Client, file: &Path) -> Noted {
    std::fs::read(file)
        .ok()
        .and_then(|b| c.device_key().unseal(&b).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_last(c: &Client, file: &Path, last: &Last) {
    let sealed = serde_json::to_vec(last)
        .map_err(|e| e.to_string())
        .and_then(|b| seal_to(&c.device_key().seal_public(), &b).map_err(|e| e.to_string()));
    // whole or not at all: a half-written copy would be none
    let part = file.with_extension("part");
    if let Err(e) = sealed.and_then(|b| std::fs::write(&part, b).and_then(|()| std::fs::rename(&part, file)).map_err(|e| e.to_string())) {
        eprintln!("mail: this device's copy of the list not kept: {e}");
    }
}

/// The list changed by the person: kept on this device when it returns
pub(crate) fn change<R>(d: &Device, f: impl FnOnce(&mut Index) -> Result<R, String>) -> Result<R, String> {
    changed(d, INDEX, |l: Option<&List>| {
        let mut index = l.map(|l| l.0.clone()).unwrap_or_default();
        let r = f(&mut index)?;
        Ok((List(index), r))
    })
}

/// The same for the spam filter
pub(crate) fn train(d: &Device, f: impl FnOnce(&mut spam::Filter)) -> Result<(), String> {
    changed(d, FILTER, |t: Option<&Training>| {
        let mut filter = t.map(|t| t.0.clone()).unwrap_or_default();
        f(&mut filter);
        Ok((Training(filter), ()))
    })
}

fn changed<T: Mergeable, R>(d: &Device, name: &str, f: impl FnOnce(Option<&T>) -> Result<(T, R), String>) -> Result<R, String> {
    let mut out = None;
    let saved = crate::drafts::saves(d).update(name, |now| {
        let (new, r) = f(now).inspect_err(|e| out = Some(Err(e.clone())))?;
        out = Some(Ok(r));
        Ok(Some(new))
    });
    match (saved, out) {
        (_, Some(Err(e))) | (Err(e), Some(Ok(_))) => Err(e),
        (Ok(_), Some(Ok(r))) => Ok(r),
        // never asked for the change: the record could not be read
        (e, None) => {
            eprintln!("mail: {name} cannot be read and is left as it is: {:?}", e.err());
            Err(BEHIND.into())
        }
    }
}

/// The list as last read in this sitting, so that nothing is decrypted or
/// parsed again while it has not changed
#[derive(Default)]
pub(crate) struct Cache {
    at: String,
    index: Arc<Index>,
    /// the list a look for new mail last saw through (settled, caught up,
    /// repaired): none of that is due while it stands
    pub settled: Option<String>,
    /// how many times the list was read (counted by the tests)
    pub reads: u32,
}

impl OfSitting for Cache {
    const APP: &'static str = "mail";
}

/// The versions of the list there are now
pub(crate) fn heads(c: &Client) -> String {
    c.heads_of(INDEX).iter().map(|v| format!("{}.{} ", v.id.device, v.id.seq)).collect()
}

/// Which list this is: what storage has, and the change that waits to go there
pub(crate) fn stamp(d: &Device) -> Result<String, String> {
    let waits = crate::drafts::saves(d).waits_since(INDEX);
    d.with_client(|c| Ok(format!("{}{waits:?}", heads(c))))
}

impl Cache {
    pub(crate) fn get(&self, at: &str) -> Option<Arc<Index>> {
        (!at.is_empty() && self.at == at).then(|| self.index.clone())
    }

    /// `at`: the stamp from before the read, so that a change made meanwhile
    /// is read at the next look
    pub(crate) fn put(&mut self, at: String, read: &Read) {
        self.reads += 1;
        if read.whole {
            (self.at, self.index) = (at, read.index.clone());
        }
    }
}

pub(crate) struct Read {
    pub index: Arc<Index>,
    /// it is the older list this device had
    pub behind: bool,
    /// it is all of the list, and may be shown again while it stands
    whole: bool,
}

/// The list in storage to show: every version merged, else (not readable here
/// yet) the last one this device had. Deleted messages are still in it (`gone`)
#[cfg(test)]
pub(crate) fn shown(c: &Client, file: &Path) -> Read {
    show(c, file, read_index(c).map(|(index, from)| (index, from.unread == 0)))
}

/// The same with what this device saved and storage does not have yet
pub(crate) fn here(d: &Device, file: &Path) -> Result<Read, String> {
    let read = crate::drafts::saves(d).record::<List>(INDEX).map(|l| l.map(|l| l.0).unwrap_or_default());
    // several versions are joined by `record`, which does not say whether all
    // could be read: only one is kept
    d.with_client(|c| Ok(show(c, file, read.map(|index| (index, c.heads_of(INDEX).len() <= 1)))))
}

fn show(c: &Client, file: &Path, read: Result<(Index, bool), String>) -> Read {
    let noted = load_noted(c, file);
    let at = heads(c);
    let (mut index, behind, whole, pending) = match read {
        Ok((index, whole)) => {
            if noted.at != at {
                save_last(c, file, &Last { at, index: index.clone(), pending: noted.pending.clone() });
            }
            (index, false, whole, noted.pending)
        }
        Err(_) => {
            let last = load_last(c, file);
            (last.index, true, false, last.pending)
        }
    };
    let whole = whole && pending.is_empty();
    for e in pending {
        index.add(e);
    }
    Read { index: Arc::new(index), behind, whole }
}

/// Whether a message's file was deleted: asked of the messages on the way to
/// the screen, never of every file
pub(crate) fn gone(c: &Client, e: &Entry) -> bool {
    let file = message_file(e);
    c.heads_of(&file).is_empty() && c.versions_of(&file).iter().any(|v| v.deleted)
}

/// The most message texts one page of a search reads
pub(crate) const BODIES: usize = 300;

pub(crate) struct Page<'a> {
    pub entries: Vec<&'a Entry>,
    /// where the next page goes on from; none when every message was looked at
    pub next: Option<String>,
    /// message texts read, each one a decryption
    pub bodies: usize,
}

// where an entry stands in the list, newest first: what a page goes on from,
// so that mail coming in meanwhile neither repeats nor skips one
fn place(e: &Entry) -> String {
    format!("{}.{}", e.received, e.id)
}

fn placed(at: &str) -> Option<(u64, &str)> {
    let (received, id) = at.split_once('.')?;
    Some((received.parse().ok()?, id))
}

/// The entries `filter` shows. With a `limit`, at most that many, from
/// `after` on, and a search gives up reading texts at `BODIES`: what a screen
/// asks for costs the same however large the mailbox is. Without one, all
pub(crate) fn page<'a>(c: &Client, index: &'a Index, filter: &Filter, text: Option<&str>, after: Option<&str>, limit: Option<usize>) -> Page<'a> {
    let text = text.map(str::to_lowercase).filter(|t| !t.is_empty());
    let limit = limit.map(|l| l.max(1));
    let mut out = Page { entries: Vec::new(), next: None, bodies: 0 };
    let mut last: Option<&Entry> = None;
    let after = after.and_then(placed);
    let rest = index.list(filter).into_iter().filter(|e| after.is_none_or(|a| (e.received, e.id.as_str()) < a));
    for e in rest {
        if limit.is_some_and(|l| out.entries.len() >= l) {
            out.next = last.map(place);
            break;
        }
        if gone(c, e) {
            continue;
        }
        let found = match &text {
            None => true,
            Some(t) => {
                message::decode_header(&e.subject).to_lowercase().contains(t)
                    || e.from.to_lowercase().contains(t)
                    || e.from_address.to_lowercase().contains(t)
                    || {
                        if limit.is_some() && out.bodies >= BODIES {
                            out.next = last.map(place);
                            break;
                        }
                        out.bodies += 1;
                        c.get(&message_file(e)).map(|raw| message::text_of(&raw).to_lowercase().contains(t)).unwrap_or(false)
                    }
            }
        };
        if found {
            out.entries.push(e);
        }
        last = Some(e);
    }
    out
}

/// Every label in use, on whatever page its message is
pub(crate) fn labels(c: &Client, index: &Index) -> Vec<String> {
    let mut all: BTreeSet<&str> = BTreeSet::new();
    for e in &index.entries {
        for l in &e.labels {
            if l != "filtered" && !all.contains(l.as_str()) && !gone(c, e) {
                all.insert(l);
            }
        }
    }
    all.into_iter().map(String::from).collect()
}

/// Unread messages that are not spam
pub(crate) fn unread(c: &Client, index: &Index) -> usize {
    index.entries.iter().filter(|e| !e.read && e.spam != Some(true) && !gone(c, e)).count()
}

/// Kept on this device until the list can be written: `keep` adds them then
pub(crate) fn hold(c: &Client, file: &Path, entries: impl IntoIterator<Item = Entry>) {
    let mut last = load_last(c, file);
    for e in entries {
        if last.pending.iter().all(|p| p.id != e.id) {
            last.pending.push(e);
        }
    }
    save_last(c, file, &last);
}

/// Whether entries wait on this device for the list to be writable
pub(crate) fn pending(c: &Client, file: &Path) -> bool {
    !load_noted(c, file).pending.is_empty()
}

/// The list to write on, with what was taken in while it could not be read
pub(crate) fn caught_up(c: &mut Client, file: &Path) -> Result<(Index, Merged<List>), String> {
    let (mut index, from) = read_index(c)?;
    if load_noted(c, file).pending.is_empty() {
        return Ok((index, from));
    }
    let mut last = load_last(c, file);
    let mut added = false;
    for e in last.pending.drain(..) {
        added |= index.add(e);
    }
    if !added {
        save_last(c, file, &last);
        return Ok((index, from));
    }
    write_index(c, &from, &index)?;
    save_last(c, file, &last);
    read_index(c)
}

/// The list and what it was read from, to write over
pub(crate) fn read_index(c: &Client) -> Result<(Index, Merged<List>), String> {
    let r: Merged<List> = merged::read(c, INDEX).map_err(|e| kept(INDEX, e))?;
    if r.unread > 0 {
        eprintln!("mail: {} other copies of the list cannot be read yet", r.unread);
    }
    Ok((r.value.clone().map(|l| l.0).unwrap_or_default(), r))
}

pub(crate) fn write_index(c: &mut Client, from: &Merged<List>, index: &Index) -> Result<(), String> {
    merged::write(c, INDEX, from, &List(index.clone())).map(drop).map_err(|e| e.to_string())
}

pub(crate) fn filter_of(c: &Client) -> Result<spam::Filter, String> {
    let r: Merged<Training> = merged::read(c, FILTER).map_err(|e| kept(FILTER, e))?;
    Ok(r.value.map(|f| f.0).unwrap_or_default())
}

/// Both files' conflict copies folded in. One that cannot be read is left
/// for a later time; only the list's failing stops the caller
pub(crate) fn settle(c: &mut Client) -> Result<(), String> {
    if let Err(e) = merged::settle::<Training>(c, FILTER) {
        eprintln!("mail: the spam filter is left as it is: {e}");
    }
    merged::settle::<List>(c, INDEX).map(drop).map_err(|e| kept(INDEX, e))
}

/// The repair, once after the update, and again whenever the list holds
/// fewer messages than it did (an older release wrote over one it could not
/// read). `marker` keeps how many it held. Not on every look: a message's
/// file can arrive before the list naming it does, and that one is new mail.
/// `listed`: how many the list holds now. Whether it wrote the list
pub(crate) fn repair_when_due(c: &mut Client, marker: &Path, me: &str, listed: usize) -> bool {
    let held: Option<usize> = std::fs::read_to_string(marker).ok().and_then(|s| s.trim().parse().ok());
    let (mut now, mut wrote) = (listed, false);
    if held.is_none_or(|held| now < held) {
        match repair(c, me) {
            Ok(done) => {
                wrote = done.restored > 0;
                if wrote {
                    eprintln!("mail: {} messages put back in the list", done.restored);
                }
                if !done.complete {
                    return wrote;
                }
                now += done.restored;
            }
            Err(e) => {
                eprintln!("mail: the list's repair waits: {e}");
                return false;
            }
        }
    }
    if held != Some(now) {
        if let Err(e) = std::fs::write(marker, now.to_string()) {
            eprintln!("mail: the list's repair not noted: {e}");
        }
    }
    wrote
}

pub(crate) struct Repair {
    pub restored: usize,
    /// every stored message is in the list now
    pub complete: bool,
}

/// Entries for stored messages no list holds (an earlier release lost them
/// when two devices' lists met): as an older version of the list had them,
/// else from the message. All of them as read: old mail is not new mail.
/// Deleted messages are not stored, so they stay deleted. Devices doing
/// this at once make the same entries, which merge into one
pub(crate) fn repair(c: &mut Client, me: &str) -> Result<Repair, String> {
    let (mut index, from) = read_index(c)?;
    let listed: BTreeSet<&str> = index.entries.iter().map(|e| e.id.as_str()).collect();
    // stored messages not listed, by id: (hash, path)
    let mut lost: BTreeMap<String, (String, String)> = BTreeMap::new();
    for f in c.list() {
        let Some((id, hash)) = f.path.strip_prefix("mail/").and_then(|n| n.strip_suffix(".eml")).and_then(|n| n.split_once('.')) else {
            continue;
        };
        if !f.conflict && !listed.contains(id) {
            lost.insert(id.to_string(), (hash.to_string(), f.path.clone()));
        }
    }
    if lost.is_empty() {
        return Ok(Repair { restored: 0, complete: from.unread == 0 });
    }
    let mut found: Vec<Entry> = Vec::new();
    let mut older = c.versions_of(INDEX);
    older.retain(|v| !v.deleted);
    older.sort_by_key(|v| std::cmp::Reverse((v.time, v.id)));
    for v in older.iter().take(HISTORY) {
        if lost.is_empty() {
            break;
        }
        let Some(then) = c.read_version(v).ok().and_then(|b| Index::decode(&b)) else { continue };
        for e in then.entries {
            if lost.get(&e.id).is_some_and(|(hash, _)| *hash == e.hash) {
                lost.remove(&e.id);
                found.push(e);
            }
        }
    }
    let filter = filter_of(c).unwrap_or_default();
    let mut complete = from.unread == 0;
    for (id, (hash, path)) in lost {
        let raw = match c.get(&path) {
            Ok(raw) if blake3::hash(&raw).to_hex().as_str() == hash => raw,
            // changed since it was taken in: never shown as that message
            Ok(_) => continue,
            Err(_) => {
                complete = false;
                continue;
            }
        };
        // when it was stored, the same on every device
        let received = c.versions_of(&path).iter().map(|v| v.time).min().unwrap_or_default();
        found.push(rebuilt(id, hash, received, &raw, me, &filter));
    }
    let restored = found.len();
    for mut e in found {
        e.read = true;
        index.add(e);
    }
    if restored > 0 {
        write_index(c, &from, &index)?;
    }
    Ok(Repair { restored, complete })
}

// An entry from the message alone: nothing vouches for its sender any more,
// so it shows as unverified
fn rebuilt(id: String, hash: String, received: u64, raw: &[u8], me: &str, filter: &spam::Filter) -> Entry {
    let h = message::headers(raw);
    let sent = h.from_address == me && h.to != me;
    let mut e = Entry {
        id,
        received,
        from: h.from,
        from_address: h.from_address,
        to: h.to.split('@').next().unwrap_or_default().to_string(),
        subject: h.subject,
        date: h.date,
        size: raw.len() as u64,
        checks: Checks::default(),
        member: false,
        unverified: true,
        read: true,
        spam: None,
        labels: vec![],
        hash,
        sent,
        attachments: message::count_attachments(raw),
    };
    if !sent && filter.is_spam(&spam_text(&e, raw)) {
        e.spam = Some(true);
        e.labels.push("filtered".into());
    }
    e
}

#[cfg(test)]
mod tests;
