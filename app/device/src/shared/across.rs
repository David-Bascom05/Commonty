//! Moving files from one shared space to another, or from one shared folder to
//! another of the same space (shared-content.md, From one space to another).
//! The two have different readers and keys, so it is a copy into the other, and
//! then, once that is there, the original to its Trash. Asked for, it shows at once in both and stands sealed on this device
//! until it is done: cut off anywhere, the file is in one of the two, or both.
use super::names::{covers, taken, top, Named};
use super::*;
use crate::files::free;
use crate::given::Binned;
use crate::sitting::OfSitting;
use commonty_accounts_keys::content::{trash_name, trashed, FileEdit, SharedFile};
use commonty_app_core::commands::{Thing, View};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const ACROSS: &str = "shared/across";
const MOST: usize = 64 * 1024;
const PART: u64 = 4 << 20;

/// How far one is
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Step {
    Asked,
    /// its copy waits in the queue
    Queued,
    /// the copy is in the other space: its item there, and its name
    Sent(String, String),
}
impl Step {
    fn far(&self) -> u8 {
        match self { Step::Asked => 0, Step::Queued => 1, Step::Sent(..) => 2 }
    }
}

/// What a step that is noted finds
#[derive(PartialEq, Eq)]
enum Noted {
    Now,
    /// it is further by now: the queue sent its copy meanwhile
    Further,
    /// taken back meanwhile
    Gone,
}

/// One file on its way. Its id is that of its copy in the queue
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Across {
    account: Key,
    from: String,
    thing: String,
    /// as it was shown when it was asked for, then as the boxes have it
    name: String,
    mark: Option<Key>,
    to: String,
    named: String,
    size: u64,
    time: u64,
    step: Step,
}

/// Where one that is done went, for Undo
#[derive(Clone)]
struct Done {
    of: Across,
    binned: String,
}

#[derive(Default)]
struct Known {
    all: Option<BTreeMap<String, Across>>,
    done: BTreeMap<String, Done>,
    // taken back while the copy went out
    undone: BTreeSet<String>,
    said: Vec<String>,
}
impl OfSitting for Known {
    const APP: &'static str = "files";
}

// one change of what is kept at a time, and one sender
static KEPT: std::sync::Mutex<()> = std::sync::Mutex::new(());
static SENDS: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn one(of: &'static std::sync::Mutex<()>) -> std::sync::MutexGuard<'static, ()> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

struct Parts {
    file: SharedFile,
    size: u64,
    at: u64,
    part: Zeroizing<Vec<u8>>,
    of: usize,
}
impl std::io::Read for Parts {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.of == self.part.len() {
            if self.at == self.size { return Ok(0); }
            self.part = Zeroizing::new(self.file.read_range(self.at, PART.min(self.size - self.at)).map_err(std::io::Error::other)?);
            if self.part.is_empty() { return Err(std::io::Error::other("a shared file ends too soon")); }
            (self.at, self.of) = (self.at + self.part.len() as u64, 0);
        }
        let n = out.len().min(self.part.len() - self.of);
        out[..n].copy_from_slice(&self.part[self.of..self.of + n]);
        self.of += n;
        Ok(n)
    }
}

// the name that file has in Trash, if it was deleted since
fn deleted(c: &Content<'_>, was: &str, mark: &Key) -> Result<Option<String>, String> {
    for e in c.every_entry().into_iter().filter(|e| trashed(&e.name).is_some_and(|(_, n)| n == was)) {
        if c.mark(&e.name)?.as_ref() == Some(mark) { return Ok(Some(e.name)); }
    }
    Ok(None)
}

// the name that file has now, in Trash too
fn since(c: &Content<'_>, was: &str, mark: &Key) -> Result<Option<String>, String> {
    c.marked(mark)?.map_or_else(|| deleted(c, was, mark), |name| Ok(Some(name)))
}

impl Device {
    fn across_all(&self) -> Result<BTreeMap<String, Across>, String> {
        // none ever, locked too
        if !self.dir.join(ACROSS).exists() { return Ok(BTreeMap::new()); }
        let s = self.this_sitting().ok_or("locked")?;
        if let Some(all) = s.memory(|k: &mut Known| k.all.clone()).flatten() { return Ok(all); }
        let _one = one(&KEPT);
        let mut all = BTreeMap::new();
        for e in std::fs::read_dir(self.dir.join(ACROSS)).map_err(|e| format!("what is on its way to another space cannot be read: {e}"))? {
            let e = e.map_err(|e| e.to_string())?;
            let Some(id) = e.file_name().to_str().and_then(|n| n.strip_suffix(".sealed")).map(str::to_string) else { continue };
            let sealed = read_limited(&e.path(), MOST).map_err(|e| e.to_string())?;
            let plain = self.read_copy()?.device_key().unseal(&sealed).map_err(|e| e.to_string()).map(Zeroizing::new);
            match plain.and_then(|p| serde_json::from_slice::<Across>(&p).map_err(|e| e.to_string())) {
                Ok(m) if m.account == self.account_key()? => { all.insert(id, m); }
                Ok(_) => {}
                // the file stays where it was
                Err(e) => eprintln!("shared: a move kept here cannot be read: {e}"),
            }
        }
        s.memory(|k: &mut Known| k.all.get_or_insert(all).clone()).ok_or_else(|| "locked".into())
    }

    // with KEPT held
    fn across_keep(&self, id: &str, m: &Across) -> Result<(), String> {
        let sealed = seal_to(&self.read_copy()?.device_key().seal_public(), &serde_json::to_vec(m).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        atomic_write(&self.dir.join(ACROSS), &format!("{id}.sealed"), &sealed, None).map_err(|e| e.to_string())?;
        if let Some(s) = self.this_sitting() { s.memory(|k: &mut Known| if let Some(all) = &mut k.all { all.insert(id.into(), m.clone()); }); }
        Ok(())
    }

    // with KEPT held
    fn across_done(&self, id: &str) -> Result<(), String> {
        match std::fs::remove_file(self.dir.join(ACROSS).join(format!("{id}.sealed"))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
        if let Some(s) = self.this_sitting() { s.memory(|k: &mut Known| if let Some(all) = &mut k.all { all.remove(id); }); }
        Ok(())
    }

    // never back to an earlier step: the queue notes what it sent whenever it
    // did, and lets its copy go only after that
    fn across_step(&self, id: &str, m: &Across) -> Result<Noted, String> {
        self.across_all()?;
        let _one = one(&KEPT);
        let now = self.this_sitting().and_then(|s| s.memory(|k: &mut Known| k.all.clone())).flatten().ok_or("locked")?;
        match now.get(id) {
            None => Ok(Noted::Gone),
            Some(there) if there.step.far() > m.step.far() => Ok(Noted::Further),
            Some(_) => self.across_keep(id, m).map(|_| Noted::Now),
        }
    }

    fn across_copy_at(&self, id: &str) -> std::path::PathBuf {
        self.dir.join("shared/outbox").join(format!("{id}.stream"))
    }

    // each file of `items`, and the name it gets there. What is picked stands
    // at the other space's top under a name nothing has: who reads it there is
    // who was asked about, not who reads a folder of that name. Within one
    // space the person says into which folder, and is told who reads that one
    fn across_plan(&self, space: &str, items: &[Binned], to: &str, into: Option<&str>) -> Result<Vec<(Thing, String)>, String> {
        self.space_shown(space)?;
        if (space == to) != into.is_some() { return Err("It is in that space".into()); }
        let list = self.space_things(space)?;
        let every = self.space_every(to)?;
        let mut there = taken(every.iter().map(|t| t.name.as_str()));
        let at = match into.unwrap_or_default() {
            "" => String::new(),
            f => {
                let at = format!("{f}/");
                if !there.contains(&at) || top(f) == ".commonty" { return Err("That folder is no longer there".into()); }
                let of: BTreeSet<_> = every.iter().filter(|t| t.name.starts_with(&format!("{}/", top(f)))).filter_map(|t| t.namespace.as_deref()).collect();
                if of.len() > 1 { return Err("Two folders there have this name".into()); }
                at
            }
        };
        let mut tops: BTreeMap<&str, String> = BTreeMap::new();
        let mut going: Vec<(Thing, String)> = Vec::new();
        for i in items {
            if top(&i.name) == ".commonty" { return Err("The apps keep their own things in a folder called .commonty".into()); }
            // within a shared folder it is a rename (names.rs)
            if into.is_some() && (top(&i.name) == top(&at) || at.is_empty() && !i.name.trim_end_matches('/').contains('/')) { return Err("It is in that shared folder".into()); }
            let of: Vec<_> = list.iter().filter(|t| t.namespace == i.thing && t.namespace.is_some() && covers(&i.name, &t.name)).collect();
            if of.is_empty() { return Err("It is no longer there".into()); }
            for t in of {
                let named = if i.name.ends_with('/') {
                    let cut = i.name.trim_end_matches('/').rfind('/').map_or(0, |at| at + 1);
                    let folder = tops.entry(&i.name).or_insert_with(|| free(&format!("{at}{}", &i.name[cut..]), &there)).clone();
                    free(&format!("{folder}{}", &t.name[i.name.len()..]), &going.iter().map(|g| g.1.clone()).collect())
                } else {
                    // a second version goes by what it is shown as
                    let shown = t.label.as_deref().unwrap_or(&t.name);
                    free(&format!("{at}{}", shown.rsplit('/').next().unwrap_or(shown)), &there)
                };
                FileEdit::new(Namespace { record: to.into(), service: "files".into(), thing: hex::encode([1; 32]) }, &named, &[], now())?;
                if !i.name.ends_with('/') { there.insert(named.clone()); }
                going.push((t.clone(), named));
            }
            if let Some(folder) = tops.get(i.name.as_str()) { there.insert(folder.clone()); }
        }
        Ok(going)
    }

    /// Who could read each of them in the other space: asked before they go.
    /// With no connection that is not known, and said
    pub fn across_readers(&self, space: &str, items: &[Binned], to: &str, into: Option<&str>) -> Result<Value, String> {
        let tops: BTreeSet<String> = self.across_plan(space, items, to, into)?.iter().map(|(_, n)| top(n).to_string()).collect();
        match self.shared_readers(to, &tops.into_iter().collect::<Vec<_>>()) {
            Ok(all) => Ok(crate::uploads::readers_said(all)),
            Err(e) if Users::unreachable(&e) => Ok(json!({ "to": [], "unknown": true })),
            Err(e) => Err(e),
        }
    }

    /// Files and folders of the space the page shows go to another one, or into
    /// another shared folder of it. Shown and kept at once, sent behind it
    pub fn space_across(&self, space: &str, items: &[Binned], to: &str, into: Option<&str>) -> Result<Value, String> {
        let going = self.across_plan(space, items, to, into)?;
        let marks: BTreeMap<_, _> = self.space_marked(space)?.into_iter().map(|(t, n, _, m)| ((t, n), m)).collect();
        self.across_all()?;
        let mut ids = Vec::new();
        let _one = one(&KEPT);
        for (t, named) in going {
            let thing = t.namespace.ok_or("It is no longer there")?;
            let id = hex::encode(FileEdit::new(Namespace { record: to.into(), service: "files".into(), thing: thing.clone() }, &named, &[], now())?.id);
            let mark = marks.get(&(thing.clone(), t.name.clone())).copied();
            let m = Across { account: self.account_key()?, from: space.into(), thing, name: t.name, mark, to: to.into(), named, size: t.size, time: t.time, step: Step::Asked };
            self.across_keep(&id, &m)?;
            ids.push(id);
        }
        drop(_one);
        self.shared_send();
        Ok(json!({ "undo": { "do": "acrossBack", "ids": ids } }))
    }

    /// Undo: one that has not gone stays; one that has comes back out of
    /// Trash, and its copy goes to the other space's
    pub fn space_across_back(&self, ids: &[String]) -> Result<Value, String> {
        self.may_write_space()?;
        for id in ids {
            commonty_accounts::users::hex32(id)?;
            let left = self.across_all()?.remove(id);
            let done = match left {
                Some(m) => {
                    {
                        let _one = one(&KEPT);
                        if let Some(s) = self.this_sitting() { s.memory(|k: &mut Known| k.undone.insert(id.clone())); }
                        self.across_done(id)?;
                    }
                    self.shared_drop(&format!("{id}.stream"))?;
                    if let Step::Sent(thing, name) = &m.step { self.across_binned(&m.to, thing, name)?; }
                    continue;
                }
                None => self.this_sitting().and_then(|s| s.memory(|k: &mut Known| k.done.remove(id))).flatten().ok_or("It can no longer be undone")?,
            };
            let Step::Sent(thing, name) = &done.of.step else { continue };
            let there = taken(self.space_every(&done.of.from)?.iter().map(|t| t.name.as_str()).filter(|n| trashed(n).is_none()));
            let was = trashed(&done.binned).map_or(done.of.name.as_str(), |(_, n)| n);
            self.names_ask(&done.of.from, &[(Some(done.of.thing.clone()), done.binned.clone(), free(was, &there))], true)?;
            self.across_binned(&done.of.to, thing, name)?;
        }
        Ok(json!({}))
    }

    // to its space's Trash; the name it has there
    fn across_binned(&self, record: &str, thing: &str, name: &str) -> Result<String, String> {
        let list = self.space_every(record)?;
        let mut at = now();
        while list.iter().any(|t| t.name == trash_name(name, at)) { at += 1; }
        let to = trash_name(name, at);
        self.names_ask(record, &[(Some(thing.into()), name.into(), to.clone())], false)?;
        Ok(to)
    }

    /// The space's list with what is on its way: gone from here, and in the
    /// other space not sent yet. One that is refused there is still here
    pub(super) fn across_over(&self, record: &str, mut things: Vec<Thing>) -> Result<Vec<Thing>, String> {
        let all = self.across_all()?;
        let leaves = |t: &Thing| all.iter().any(|(id, m)| m.from == record && t.namespace.as_deref() == Some(m.thing.as_str()) && t.name == m.name && !self.is_refused(&self.across_copy_at(id)));
        things.retain(|t| !leaves(t));
        things.extend(all.iter().filter(|(id, m)| m.to == record && m.step == Step::Asked && !self.across_copy_at(id).exists())
            .map(|(_, m)| Thing { namespace: None, name: m.named.clone(), size: m.size, time: m.time, unsent: true, label: None }));
        Ok(things)
    }

    /// One that is not copied yet opens from the space it comes from
    pub(super) fn across_view(&self, record: &str, name: &str) -> Result<Option<View>, String> {
        let Some(m) = self.across_all()?.into_values().find(|m| m.to == record && m.named == name && m.step == Step::Asked) else { return Ok(None) };
        Ok(Some(View { name: name.into(), ..self.space_sent_view(&m.from, &m.name, Some(&m.thing))? }))
    }

    /// The queue has sent `kept`, before it lets it go
    pub(super) fn across_sent(&self, kept: &str, thing: &str, name: &str) -> Result<(), String> {
        let Some(id) = kept.strip_suffix(".stream") else { return Ok(()) };
        if let Some(mut m) = self.across_all()?.remove(id) {
            m.step = Step::Sent(thing.into(), name.into());
            if self.across_step(id, &m)? != Noted::Gone { return Ok(()); }
        }
        // taken back while it went
        if self.this_sitting().and_then(|s| s.memory(|k: &mut Known| k.undone.remove(id))) == Some(true) {
            let record = self.space_kept(kept)?.record;
            self.across_binned(&record, thing, name)?;
        }
        Ok(())
    }

    /// What did not go, and why, said once
    pub(crate) fn across_said(&self) -> Vec<String> {
        self.this_sitting().and_then(|s| s.memory(|k: &mut Known| std::mem::take(&mut k.said))).unwrap_or_default()
    }

    // those that something can be done for now: not one whose copy waits, nor
    // one that was saved or renamed here and is not sent
    fn across_ready(&self) -> Result<Vec<(String, Across)>, String> {
        let all = self.across_all()?;
        if all.is_empty() { return Ok(Vec::new()); }
        let (waiting, names) = (self.space_all()?, self.names_all()?);
        let behind = |m: &Across| waiting.iter().any(|w| w.record == m.from && w.namespace.as_deref() == Some(m.thing.as_str()) && w.name == m.name)
            || names.iter().any(|(_, n)| n.is_of(&m.from, &m.thing));
        Ok(all.into_iter().filter(|(id, m)| match m.step {
            Step::Asked => !behind(m),
            Step::Queued => !self.across_copy_at(id).exists(),
            Step::Sent(..) => true,
        }).collect())
    }
    pub(super) fn across_waits(&self) -> Result<bool, String> {
        Ok(!self.across_ready()?.is_empty())
    }

    /// Each goes one step on. One that cannot now is kept
    pub(super) fn across_left(&self) -> Result<(), String> {
        if !self.across_waits()? { return Ok(()); }
        let _one = one(&SENDS);
        let mut failed = None;
        for (id, m) in self.across_ready()? {
            let went = match &m.step {
                Step::Asked => self.across_copy(&id, m.clone()),
                // the person gave its copy up: it stays where it was
                Step::Queued => self.across_given_up(&id),
                Step::Sent(..) => self.across_bin(&id, &m),
            };
            if let Err(e) = went { failed = Some(e); }
        }
        failed.map_or(Ok(()), Err)
    }

    // unless its copy was sent since that was read
    fn across_given_up(&self, id: &str) -> Result<(), String> {
        let _one = one(&KEPT);
        let step = self.this_sitting().and_then(|s| s.memory(|k: &mut Known| Some(k.all.as_ref()?.get(id)?.step.clone()))).flatten();
        if step != Some(Step::Queued) { return Ok(()); }
        self.across_done(id)
    }

    fn across_stays(&self, id: &str, m: &Across, why: &str) -> Result<(), String> {
        { let _one = one(&KEPT); self.across_done(id)?; }
        let said = format!("{} {why}", m.name.rsplit('/').next().unwrap_or(&m.name));
        if let Some(s) = self.this_sitting() { s.memory(|k: &mut Known| k.said.push(said)); }
        self.tell_page("files");
        Ok(())
    }

    fn across_copy(&self, id: &str, mut m: Across) -> Result<(), String> {
        if self.across_queue(id, &mut m)? { self.across_queued(id, m)?; }
        Ok(())
    }

    // its copy into the queue. False: it goes no further from here
    fn across_queue(&self, id: &str, m: &mut Across) -> Result<bool, String> {
        if !self.across_copy_at(id).exists() {
            let of = Namespace { record: m.from.clone(), service: "files".into(), thing: m.thing.clone() };
            // copied only by who may take it out: or it would be in both
            if self.may_not_change(&Named::of(m.account, &m.from, &m.thing, &m.name)) {
                return self.across_stays(id, m, "stays where it is: you may not move it").map(|_| false);
            }
            // by its mark if somebody renamed it since. Deleted, it stays so,
            // whatever has its name by now
            let mut gone = None;
            let found = self.with_shared(of, false, |c| {
                let there = c.mark(&m.name)?;
                if let Some(mark) = m.mark.filter(|mark| there != Some(*mark)) {
                    if let Some(name) = deleted(c, &m.name, &mark)? {
                        gone = Some(c.named_by(&name)?);
                        return Ok(None);
                    }
                }
                let name = match (there, &m.mark) {
                    (Some(_), _) => Some(m.name.clone()),
                    (None, Some(mark)) => c.marked(mark)?,
                    (None, None) => None,
                };
                let Some(name) = name else { return Ok(None) };
                let size = c.every_entry().into_iter().find(|e| e.name == name).ok_or("no such shared file")?.size;
                Ok(Some((c.mark(&name)?, c.range_file(&name)?, size, name)))
            })?;
            if let Some(by) = gone {
                let by = by.and_then(|k| self.fresh_state().ok()?.username(&k));
                let why = by.map_or("was deleted meanwhile".into(), |by| format!("was deleted by {by}"));
                return self.across_stays(id, m, &why).map(|_| false);
            }
            let Some((mark, file, size, name)) = found else {
                return self.across_stays(id, m, "was not moved: it is no longer there").map(|_| false);
            };
            // what its original is, before there is a copy
            (m.mark, m.name, m.size) = (mark, name, size);
            if self.across_step(id, m)? != Noted::Now { return Ok(false); }
            self.queue_shared_as(Some(commonty_accounts::users::hex32(id)?), &m.to, &m.named, &mut Parts { file, size, at: 0, part: Zeroizing::new(Vec::new()), of: 0 }, None, None)?;
        }
        Ok(true)
    }

    fn across_queued(&self, id: &str, mut m: Across) -> Result<(), String> {
        m.step = Step::Queued;
        if self.across_step(id, &m)? == Noted::Gone { self.shared_drop(&format!("{id}.stream"))?; }
        Ok(())
    }

    // the copy is there: the original goes to its Trash, unless somebody
    // changed it since it was copied
    fn across_bin(&self, id: &str, m: &Across) -> Result<(), String> {
        let shown = names::shown_as(&self.space_names(&m.from)?, Some(&m.thing), None, &m.name).0;
        let mut now = Some(shown);
        if now.as_deref().and_then(trashed).is_none() {
            let of = Namespace { record: m.from.clone(), service: "files".into(), thing: m.thing.clone() };
            let mark = m.mark.ok_or("a move with no original")?;
            let (there, same) = self.with_shared(of, false, |c| Ok((c.mark(&m.name)?, since(c, &m.name, &mark)?)))?;
            if there.is_some() && there != Some(mark) && same.is_none() {
                return self.across_stays(id, m, "was changed meanwhile: it is in both places");
            }
            now = if there == Some(mark) { Some(m.name.clone()) } else { same };
        }
        let binned = match now {
            Some(n) if trashed(&n).is_none() => Some(self.across_binned(&m.from, &m.thing, &n)?),
            other => other,
        };
        let _one = one(&KEPT);
        if let (Some(binned), Some(s)) = (binned, self.this_sitting()) { s.memory(|k: &mut Known| k.done.insert(id.into(), Done { of: m.clone(), binned })); }
        self.across_done(id)
    }
}

#[cfg(any(test, feature = "testing"))]
impl Device {
    /// One of the open space goes to `to`; `first` before anything is copied
    pub fn space_across_after(&self, to: &str, thing: &str, name: &str, first: &dyn Fn()) {
        let _one = one(&SENDS);
        self.across_asked(to, thing, name);
        first();
    }

    fn across_asked(&self, to: &str, thing: &str, name: &str) -> (String, Across) {
        let space = self.settings().space.unwrap();
        let undo = self.space_across(&space, &[Binned { thing: Some(thing.into()), name: name.into() }], to, None).unwrap();
        let id = undo["undo"]["ids"][0].as_str().unwrap().to_string();
        let m = self.across_all().unwrap()[&id].clone();
        (id, m)
    }

    fn across_until_sent(&self, id: &str) {
        while !matches!(self.across_all().unwrap()[id].step, Step::Sent(..)) { self.shared_outbox().unwrap(); }
    }

    /// The same, its copy sent at each of the worst moments: while it is being
    /// noted, and after what is still to do was read. How often it was begun
    /// again; the original is still where it was
    pub fn space_across_late(&self, to: &str, thing: &str, name: &str) -> usize {
        let _one = one(&SENDS);
        let (id, asked) = self.across_asked(to, thing, name);
        let mut m = asked.clone();
        assert!(self.across_queue(&id, &mut m).unwrap());
        self.across_until_sent(&id);
        self.across_queued(&id, m).unwrap();
        // what goes wrong here is seen in how it ends
        let _ = self.across_copy(&id, asked);
        let again = self.across_copy_at(&id).exists() as usize;
        self.across_given_up(&id).unwrap();
        again
    }

    /// One of the open space goes to `to`; `then` once its copy is there, and
    /// the original still where it was
    pub fn space_across_between(&self, to: &str, thing: &str, name: &str, then: &dyn Fn()) {
        let _one = one(&SENDS);
        let (id, m) = self.across_asked(to, thing, name);
        self.across_copy(&id, m).unwrap();
        self.across_until_sent(&id);
        then();
    }
}
