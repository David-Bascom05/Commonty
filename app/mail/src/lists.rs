//! Mail's two files every device writes, the inbox list and the spam filter:
//! read with every version merged, written over what was read, and the list's
//! one-time repair (docs/design/email.md, Reading). What the person changes
//! goes through core's one way to save (`change`): kept at once, a sync under
//! way or not. Mail taken in is written with the client that took it.
use crate::arrived::{self, Seen};
use crate::asked::Asked;
use crate::mail::{message_file, spam_text, FILTER, INDEX};
use crate::texts::Search;
use commonty_app_core::message;
use commonty_app_core::spam;
use commonty_mail::index::{Entry, Filter, Index, ARCHIVED, TRASHED};
use commonty_mail::summary::Checks;
use commonty_app_device::device::Device;
use commonty_app_device::find::Until;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_storage::client::Client;
use commonty_storage::kept;
use commonty_storage::keys::seal_to;
use serde::{Deserialize, Serialize};
use commonty_storage::merged::{self, Mergeable, Merged};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;

/// how many of the list's older versions the repair looks through before it
/// rebuilds what is left from the messages themselves
const HISTORY: usize = 200;

#[derive(Clone, Default)]
pub(crate) struct List(pub(crate) Index);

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
pub(crate) const BEHIND: &str = "Your mail cannot be read now.";

fn as_it_is(path: &str, e: commonty_storage::Error) -> String {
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

// whether it was kept
fn save_last(c: &Client, file: &Path, last: &Last) -> bool {
    let sealed = serde_json::to_vec(last)
        .map_err(|e| e.to_string())
        .and_then(|b| seal_to(&c.device_key().seal_public(), &b).map_err(|e| e.to_string()));
    // whole or not at all: a half-written copy would be none
    let part = file.with_extension("part");
    sealed
        .and_then(|b| std::fs::write(&part, b).and_then(|()| std::fs::rename(&part, file)).map_err(|e| e.to_string()))
        .inspect_err(|e| eprintln!("mail: this device's copy of the list not kept: {e}"))
        .is_ok()
}

/// The list to show: every version merged, else (not readable here yet) the
/// last one this device had. True when it is that older one. Deleted messages
/// are still in it (`gone`)
pub(crate) fn shown(c: &Client, file: &Path) -> (Index, bool) {
    let (list, behind, _) = show(c, file, read_index(c).map(|r| Arc::new(List(r.0))));
    (Arc::unwrap_or_clone(list).0, behind)
}

/// This device's sealed copy, as it was last seen in this sitting: opened at
/// a look only if the list cannot be read or something is held in it, and
/// written behind the window
#[derive(Default)]
struct Copied {
    // the versions of the list it holds, known only while nothing is held in it
    at: Option<String>,
    writing: bool,
}

impl OfSitting for Copied {
    const APP: &'static str = "mail";
}

/// One at a time reads and writes the sealed copy
#[derive(Default)]
struct Writing;

impl OfSitting for Writing {
    const APP: &'static str = "mail";
}

/// The same with what this device saved and storage does not have yet, and
/// with mail that came in and is still being saved
pub(crate) fn here(d: &Device, file: &Path) -> Result<(Seen, bool), String> {
    let (list, behind) = here_saved(d, file)?;
    Ok((arrived::with_list(d, list), behind))
}

fn here_saved(d: &Device, file: &Path) -> Result<(Arc<List>, bool), String> {
    let read = crate::drafts::saves(d).record::<List>(INDEX).map(Option::unwrap_or_default);
    let sitting = d.this_sitting().ok_or("locked")?;
    let copied = sitting.memory(|s: &mut Copied| s.at.clone()).ok_or("locked")?;
    d.with_client(|c| match (read, copied) {
        (Ok(list), Some(at)) => {
            if at != heads(c) {
                copy_behind(d, file);
            }
            Ok((list, false))
        }
        (read, _) => sitting.memory(|_: &mut Writing| {
            let (list, behind, at) = show(c, file, read);
            sitting.memory(|s: &mut Copied| s.at = at);
            (list, behind)
        }).ok_or_else(|| "locked".into()),
    })
}

// the sealed copy made the list as it is now, unless that is being done: of
// many changes one after another the last is what counts
fn copy_behind(d: &Device, file: &Path) {
    let first = |s: &Sitting| s.memory(|s: &mut Copied| !std::mem::replace(&mut s.writing, true)) == Some(true);
    if !d.this_sitting().is_some_and(|s| first(&s)) {
        return;
    }
    let file = file.to_path_buf();
    let begun = d.behind("mail", move |s| {
        // marks come one after another: written once they rest
        std::thread::sleep(REST);
        s.memory(|s: &mut Copied| s.writing = false);
        let copy = s.device().with_client(|c| Ok(s.memory(|_: &mut Writing| {
            let Ok((index, _)) = read_index(c) else { return };
            let mut last = load_last(c, &file);
            last.at = heads(c);
            last.index = index;
            save_last(c, &file, &last);
            let at = last.pending.is_empty().then_some(last.at);
            s.memory(|s: &mut Copied| s.at = at);
        })));
        if let Err(e) = copy {
            eprintln!("mail: this device's copy of the list not kept: {e}");
        }
    });
    if !begun {
        d.this_sitting().and_then(|s| s.memory(|s: &mut Copied| s.writing = false));
    }
}
const REST: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 0 } else { 2 });

/// The list a look for new mail last saw through (settled, caught up,
/// repaired): none of that is due again while it stands
#[derive(Default)]
pub(crate) struct SeenThrough(Option<String>);

impl OfSitting for SeenThrough {
    const APP: &'static str = "mail";
}

impl SeenThrough {
    pub(crate) fn is(&self, c: &Client) -> bool {
        self.0.as_ref() == Some(&heads(c)) && c.heads_of(FILTER).len() < 2
    }

    /// `listed`: how many messages the list holds. A repair still waiting for
    /// a file, a copy of the list still unread and mail held here are tried
    /// again at the next look
    pub(crate) fn note(&mut self, c: &Client, file: &Path, marker: &Path, listed: usize) {
        // (one that cannot be read now is not known to be repaired)
        let repaired = kept::read(marker).is_ok_and(|held| held.is_some_and(|held| held.trim_ascii() == listed.to_string().as_bytes()));
        let whole = repaired && c.heads_of(INDEX).len() < 2 && load_last(c, file).pending.is_empty();
        self.0 = whole.then(|| heads(c));
    }
}

fn heads(c: &Client) -> String {
    c.heads_of(INDEX).iter().map(|v| format!("{}.{} ", v.id.device, v.id.seq)).collect()
}

/// The list changed by the person: kept on this device when it returns
pub(crate) fn change<R>(d: &Device, f: impl FnOnce(&mut Index) -> Result<R, String>) -> Result<R, String> {
    let mut unchecked = Vec::new();
    let r = changed(d, INDEX, |l: Option<&List>| {
        let mut index = l.map(|l| l.0.clone()).unwrap_or_default();
        let lent = arrived::lend(d, &mut index);
        let r = f(&mut index)?;
        unchecked = arrived::out_of(&mut index, &lent);
        Ok((List(index), r))
    })?;
    arrived::back(d, unchecked);
    Ok(r)
}

/// Those of these messages that are in the list, each once: one pass, as all
/// of a folder can be picked
pub(crate) fn those<'a>(index: &'a mut Index, ids: &[String]) -> impl Iterator<Item = &'a mut Entry> {
    let ids: std::collections::HashSet<String> = ids.iter().cloned().collect();
    index.entries.iter_mut().filter(move |e| ids.contains(&e.id))
}

/// The same for the spam filter
pub(crate) fn train(d: &Device, f: impl FnOnce(&mut spam::Filter)) -> Result<(), String> {
    changed(d, FILTER, |t: Option<&Training>| {
        let mut filter = t.map(|t| t.0.clone()).unwrap_or_default();
        f(&mut filter);
        Ok((Training(filter), ()))
    })
}

/// Both, as one: false, and nothing done, when they can only be changed one
/// after the other now
pub(crate) fn change_and_train(d: &Device, f: impl FnOnce(&mut Index, &mut spam::Filter) -> Result<(), String>) -> Result<bool, String> {
    let mut unchecked = Vec::new();
    let done = crate::drafts::saves(d).update_two([INDEX, FILTER], |l: Option<&List>, t: Option<&Training>| {
        let mut index = l.map(|l| l.0.clone()).unwrap_or_default();
        let mut filter = t.map(|t| t.0.clone()).unwrap_or_default();
        let lent = arrived::lend(d, &mut index);
        f(&mut index, &mut filter)?;
        unchecked = arrived::out_of(&mut index, &lent);
        Ok((List(index), Training(filter)))
    })?;
    if done {
        arrived::back(d, unchecked);
    }
    Ok(done)
}

fn changed<T: Mergeable + Send + Sync + 'static, R>(d: &Device, name: &str, f: impl FnOnce(Option<&T>) -> Result<(T, R), String>) -> Result<R, String> {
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

// the versions the sealed copy holds too, unless something is held in it
fn show(c: &Client, file: &Path, read: Result<Arc<List>, String>) -> (Arc<List>, bool, Option<String>) {
    let mut last = load_last(c, file);
    let mut whole = last.pending.is_empty();
    let (mut list, behind) = match read {
        Ok(list) => {
            let at = heads(c);
            if last.at != at {
                (last.at, last.index) = (at, list.0.clone());
                whole &= save_last(c, file, &last);
            }
            (list, false)
        }
        Err(_) => (Arc::new(List(std::mem::take(&mut last.index))), true),
    };
    let at = (whole && !behind).then_some(last.at);
    if !last.pending.is_empty() {
        let index = &mut Arc::make_mut(&mut list).0;
        for e in last.pending {
            index.add(e);
        }
    }
    (list, behind, at)
}

/// Kept on this device until the list can be written: `keep` adds them then.
/// False when that failed too: they are in no list
#[must_use]
fn hold(c: &Client, file: &Path, entries: impl IntoIterator<Item = Entry>) -> bool {
    let mut last = load_last(c, file);
    for e in entries {
        if last.pending.iter().all(|p| p.id != e.id) {
            last.pending.push(e);
        }
    }
    save_last(c, file, &last)
}

/// `hold`, and the next look at the list finds them
#[must_use]
pub(crate) fn hold_here(d: &Device, c: &Client, file: &Path, entries: impl IntoIterator<Item = Entry>) -> bool {
    let Some(s) = d.this_sitting() else { return hold(c, file, entries) };
    s.memory(|_: &mut Writing| {
        let kept = hold(c, file, entries);
        s.memory(|s: &mut Copied| s.at = None);
        kept
    }) == Some(true)
}

/// The list to write on, with what was taken in while it could not be read
pub(crate) fn caught_up(c: &mut Client, file: &Path) -> Result<(Index, Merged<List>), String> {
    let (mut index, from) = read_index(c)?;
    let mut last = load_last(c, file);
    if last.pending.is_empty() {
        return Ok((index, from));
    }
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
    let r: Merged<List> = merged::read(c, INDEX).map_err(|e| as_it_is(INDEX, e))?;
    if r.unread > 0 {
        eprintln!("mail: {} other copies of the list cannot be read yet", r.unread);
    }
    Ok((r.value.clone().map(|l| l.0).unwrap_or_default(), r))
}

pub(crate) fn write_index(c: &mut Client, from: &Merged<List>, index: &Index) -> Result<(), String> {
    merged::write(c, INDEX, from, &List(index.clone())).map(drop).map_err(|e| e.to_string())
}

pub(crate) fn filter_of(c: &Client) -> Result<spam::Filter, String> {
    let r: Merged<Training> = merged::read(c, FILTER).map_err(|e| as_it_is(FILTER, e))?;
    Ok(r.value.map(|f| f.0).unwrap_or_default())
}

/// The filter as this sitting read it
pub(crate) fn filter_here(d: &Device) -> spam::Filter {
    crate::drafts::saves(d).record::<Training>(FILTER).ok().flatten().map(|t| t.0.clone()).unwrap_or_default()
}

/// The same, or none where it cannot be read: mail that came in then was not looked at by any
pub(crate) fn filter_read(d: &Device) -> Option<spam::Filter> {
    crate::records::record::<Training>(d, FILTER).ok().map(|t| t.map(|t| t.0.clone()).unwrap_or_default())
}

/// Whether a message's file was deleted: asked of the messages on the way to
/// the screen, never of every file
pub(crate) fn gone(c: &Client, e: &Entry) -> bool {
    let file = message_file(e);
    c.heads_of(&file).is_empty() && c.versions_of(&file).iter().any(|v| v.deleted)
}

/// The conversations of the list: mail to and from one member under one
/// subject. Worked out from the list at each look and kept nowhere. A subject
/// without its "Re:" begins another, so two that are only named alike stay
/// apart. Mail from outside is in one only with a mail the person sent to that
/// address: what a shop sends each week under one name is no conversation. An
/// answer from there has to be proved to come from that address. Spam is in none
pub(crate) struct Threads<'a> {
    of: HashMap<&'a str, usize>,
    all: Vec<Vec<&'a Entry>>,
}

impl<'a> Threads<'a> {
    /// Of what is in the Trash, or of all that is not: what is thrown away
    /// stands in no conversation that goes on
    pub(crate) fn new(list: &[&'a Entry], trashed: bool) -> Self {
        let mut mail: Vec<&Entry> = list.iter().copied().filter(|e| e.trashed() == trashed && (e.member || !e.from_address.is_empty()) && (e.sent || e.spam != Some(true))).collect();
        mail.sort_by_cached_key(|e| (e.received, answered(&e.subject).0, &e.id));
        let (mut of, mut all, mut now) = (HashMap::new(), Vec::<Vec<&Entry>>::new(), HashMap::new());
        // the last from each outside address, which an answer sent there begins with
        let mut alone: HashMap<(&str, String), &Entry> = HashMap::new();
        for e in mail {
            let (answer, subject) = answered(&e.subject);
            if subject.is_empty() {
                continue;
            }
            // sent to several, it goes on with each of them in one
            let with: Vec<&str> = if e.sent { crate::send::names(&e.to).collect() } else { vec![if e.member { e.from.as_str() } else { e.from_address.as_str() }] };
            let mut at = with.iter().filter_map(|w| now.get(&(*w, subject.clone()))).copied().max().unwrap_or(usize::MAX);
            // the two sides' clocks differ: an answer can seem a little older
            // than what it answers
            let early = |t: &Vec<&Entry>| t.iter().all(|m| answered(&m.subject).0 && e.received - m.received < 600);
            if !e.member && (at == usize::MAX || !answer || e.unverified || e.checks.dmarc != "pass") {
                alone.insert((e.from_address.as_str(), subject), e);
                continue;
            }
            if at == usize::MAX || (!answer && !early(&all[at])) {
                at = all.len();
                all.push(Vec::new());
                if let Some(first) = with.iter().filter(|_| answer).find_map(|w| alone.remove(&(*w, subject.clone()))) {
                    all[at].push(first);
                    of.insert(first.id.as_str(), at);
                }
            }
            now.extend(with.into_iter().map(|w| ((w, subject.clone()), at)));
            all[at].push(e);
            of.insert(e.id.as_str(), at);
        }
        Threads { of, all }
    }

    /// The whole conversation of a message, oldest first; none of one alone
    pub(crate) fn with(&self, e: &Entry) -> &[&'a Entry] {
        self.of.get(e.id.as_str()).map(|at| self.all[*at].as_slice()).filter(|t| t.len() > 1).unwrap_or_default()
    }
}

// whether a subject is of an answer, and it without its "Re:"s
fn answered(subject: &str) -> (bool, String) {
    let mut s = subject.trim();
    let whole = s.len();
    while let Some(rest) = ["re:", "fw:", "fwd:"].iter().find_map(|p| s.get(..p.len()).filter(|h| h.eq_ignore_ascii_case(p)).map(|_| s[p.len()..].trim_start())) {
        s = rest;
    }
    (s.len() < whole, s.to_lowercase())
}

/// The most messages one page of a search reads for their texts
pub(crate) const BODIES: usize = 300;
/// and of those at once
const TOGETHER: usize = 8;

pub(crate) struct Page<'a> {
    pub entries: Vec<&'a Entry>,
    /// where the next page goes on from; none when every message was looked at
    pub next: Option<String>,
    /// messages read for their texts
    pub bodies: usize,
    /// met on the way: messages whose file was deleted
    pub deleted: Vec<String>,
    /// the texts read, by id
    pub texts: BTreeMap<String, String>,
}

// where an entry stands in the list, newest first: what a page goes on from,
// so that mail coming in meanwhile neither repeats nor skips one
fn place(e: &Entry, at: u64) -> String {
    format!("{at}.{}", e.id)
}

fn placed(at: &str) -> Option<(u64, &str)> {
    let (received, id) = at.split_once('.')?;
    Some((received.parse().ok()?, id))
}

/// The entries `filter` shows. With a `limit`, at most that many, from
/// `after` on, and a search gives up reading texts at `BODIES`: what a screen
/// asks for costs the same however large the mailbox is. Without one, all.
/// With `threads`, a conversation is its newest message here and no other.
/// `at`: what `list` is in the order of, the greatest first
/// `search` knows the texts this device keeps; other messages are read
#[allow(clippy::too_many_arguments)]
pub(crate) fn page<'a>(c: &Client, list: &[&'a Entry], at: &dyn Fn(&Entry) -> u64, threads: Option<&Threads>, filter: &Filter, asked: Option<&Asked>, search: &mut Search, after: Option<&str>, limit: Option<usize>) -> Page<'a> {
    let limit = limit.map(|l| l.max(1));
    let mut out = Page { entries: Vec::new(), next: None, bodies: 0, deleted: Vec::new(), texts: Default::default() };
    let mut last: Option<&Entry> = None;
    let after = after.and_then(placed);
    // looked at from the newest on every page: what a page before showed the
    // newest of is not shown again
    let mut said = HashSet::new();
    let mut deleted = Vec::new();
    let mut rest = list.iter().copied().filter(|e| e.matches(filter))
        .filter(|e| threads.and_then(|t| t.of.get(e.id.as_str())).is_none_or(|t| {
            let gone = gone(c, e);
            if gone {
                deleted.push(e.id.clone());
            }
            !gone && said.insert(*t)
        }))
        .filter(|e| after.is_none_or(|a| (at(e), e.id.as_str()) < a));
    // taken from `rest` and not looked at yet, and the messages read
    let mut ahead: VecDeque<&Entry> = VecDeque::new();
    let mut read = HashSet::new();
    while let Some(e) = ahead.pop_front().or_else(|| rest.next()) {
        if search.until.as_ref().is_some_and(Until::ended) {
            break;
        }
        if limit.is_some_and(|l| out.entries.len() >= l) {
            out.next = last.map(|e| place(e, at(e)));
            break;
        }
        if gone(c, e) {
            out.deleted.push(e.id.clone());
            continue;
        }
        let found = match asked.map(|a| (a, a.left(e))) {
            None | Some((_, Some(0))) => true,
            Some((_, None)) => false,
            Some((a, Some(left))) => {
                match search.says(&e.id, left) {
                    Some(says) => says,
                    None if search.until.is_some() && !c.is_here(&message_file(e)) => false,
                    None => {
                        if !read.contains(&e.id) {
                            let left = if limit.is_some() { BODIES - out.bodies } else { TOGETHER };
                            if left == 0 {
                                out.next = last.map(|e| place(e, at(e)));
                                break;
                            }
                            // with the next ones that have to be read too: each
                            // may come from a box
                            let mut now = vec![e];
                            for e in ahead.iter().copied() {
                                if now.len() < left.min(TOGETHER) && !read.contains(&e.id) && untold(a, e, search) && !gone(c, e) {
                                    now.push(e);
                                }
                            }
                            while now.len() < left.min(TOGETHER) && ahead.len() < BODIES {
                                let Some(e) = rest.next() else { break };
                                ahead.push_back(e);
                                if untold(a, e, search) && !gone(c, e) {
                                    now.push(e);
                                }
                            }
                            out.bodies += now.len();
                            read.extend(now.iter().map(|e| e.id.clone()));
                            out.texts.extend(texts_of(c, &now));
                        }
                        out.texts.get(&e.id).is_some_and(|text| { let text = text.to_lowercase(); left & a.bits(|w| text.contains(w)) == left })
                    }
                }
            }
        };
        if found {
            out.entries.push(e);
        }
        last = Some(e);
    }
    out.deleted.append(&mut deleted);
    out
}

// only the message itself can tell whether it is asked for
fn untold(a: &Asked, e: &Entry, search: &mut Search) -> bool {
    a.left(e).is_some_and(|left| left != 0 && search.says(&e.id, left).is_none())
}

fn texts_of(c: &Client, of: &[&Entry]) -> Vec<(String, String)> {
    let read = |e: &Entry| c.get(&message_file(e)).ok().map(|raw| (e.id.clone(), message::text_of(&raw)));
    std::thread::scope(|s| {
        let all: Vec<_> = of.iter().map(|e| s.spawn(|| read(e))).collect();
        all.into_iter().filter_map(|t| t.join().ok().flatten()).collect()
    })
}

/// Every label in use, on whatever page its message is
pub(crate) fn labels(c: &Client, list: &[&Entry]) -> Vec<String> {
    let mut all: BTreeSet<&str> = BTreeSet::new();
    for e in list.iter().filter(|e| !e.trashed()) {
        for l in &e.labels {
            if l != "filtered" && l != ARCHIVED && l != TRASHED && !all.contains(l.as_str()) && !gone(c, e) {
                all.insert(l);
            }
        }
    }
    all.into_iter().map(String::from).collect()
}

/// Whom mail came from or went to between members, the latest first, each once;
/// nobody by mail that was marked as spam
pub(crate) fn people(list: &[&Entry]) -> Vec<String> {
    // (sent mail out of a file went from another address)
    let mut mail: Vec<_> = list.iter().filter(|e| (e.sent && !e.unverified) || (e.member && e.spam != Some(true))).collect();
    mail.sort_by_key(|e| std::cmp::Reverse(e.received));
    let mut met = std::collections::HashSet::new();
    let whom = |e: &Entry| if e.sent { crate::send::names(&e.to).map(String::from).collect() } else { vec![e.from.clone()] };
    mail.into_iter().flat_map(|e| whom(e)).filter(|n| !n.is_empty() && met.insert(n.clone())).collect()
}

/// Unread messages that are not spam
pub(crate) fn unread(c: &Client, list: &[&Entry]) -> usize {
    list.iter().filter(|e| !e.read && e.spam != Some(true) && !e.archived() && !e.trashed() && !gone(c, e)).count()
}

/// Both files' conflict copies folded in. One that cannot be read is left
/// for a later time; only the list's failing stops the caller
pub(crate) fn settle(c: &mut Client) -> Result<(), String> {
    if let Err(e) = merged::settle::<Training>(c, FILTER) {
        eprintln!("mail: the spam filter is left as it is: {e}");
    }
    merged::settle::<List>(c, INDEX).map(drop).map_err(|e| as_it_is(INDEX, e))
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
    let whom = message::people(raw);
    let whom: Vec<&str> = [&whom.to, &whom.cc, &whom.bcc].into_iter().flatten().map(|a| a.split('@').next().unwrap_or_default()).collect();
    let sent = h.from_address == me && (whom.len() > 1 || h.to != me);
    let mut e = Entry {
        id,
        received,
        from: h.from,
        from_address: h.from_address,
        to: if sent { whom.join(", ") } else { h.to.split('@').next().unwrap_or_default().to_string() },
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
pub(crate) mod tests;
