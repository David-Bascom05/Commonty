//! Renaming a shared space's files and folders, and moving them within one
//! shared folder, with a connection or without (shared-content.md, Renaming).
//! Asked for, it shows at once and stands sealed on this device until the
//! space has it. What was saved here before it goes first, under the old name.
use super::*;
use crate::files::free;
use crate::given::Binned;
use commonty_accounts_keys::content::{trash_name, trashed};
use crate::sitting::OfSitting;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const NAMES: &str = "shared/names";
const NAMES_MOST: usize = 4 * 1024 * 1024;
const TRIES: usize = 3;

/// One file, or a folder with its slash, and the name it gets
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Rename {
    /// the shared item it is of; none: a file saved here that has none yet
    pub thing: Option<String>,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Named {
    account: Key,
    pub(super) record: String,
    thing: Option<String>,
    from: String,
    to: String,
    /// the kept files it is about too: they were saved before it
    saves: Vec<String>,
    /// it comes back from Trash: a folder into the one that is there, if any
    #[serde(default)]
    into: bool,
}

impl Named {
    pub(super) fn of(account: Key, record: &str, thing: &str, name: &str) -> Self {
        Self { account, record: record.into(), thing: Some(thing.into()), from: name.into(), to: name.into(), saves: Vec::new(), into: false }
    }
    pub(super) fn is_of(&self, record: &str, thing: &str) -> bool {
        self.record == record && self.thing.as_deref() == Some(thing)
    }
}

/// What this sitting knows: the renames not sent yet, in their order; those it
/// sent; and those the space refused, until the page has said so
#[derive(Default)]
struct Known {
    read: bool,
    left: Vec<(String, Named)>,
    sent: Vec<(String, String, String)>,
    refused: Vec<String>,
}
impl OfSitting for Known {
    const APP: &'static str = "files";
}

// one writer of the list at a time: a rename may be asked while one goes out
static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn writes() -> std::sync::MutexGuard<'static, ()> {
    WRITES.lock().unwrap_or_else(|e| e.into_inner())
}

// and one sender: two would each say what the space refused
static SENDS: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn covers(from: &str, name: &str) -> bool {
    name == from || (from.ends_with('/') && name.starts_with(from))
}

pub(super) fn top(name: &str) -> &str {
    name.split('/').next().unwrap_or_default()
}

// whether it is itself at the top of the space: a file, or a folder
fn at_top(name: &str) -> bool {
    !name.trim_end_matches('/').contains('/')
}

/// What a file of the space, or one that is kept (`kept`), is shown as with
/// the renames of its space, and by which of them
pub(super) fn shown_as(names: &[(String, Named)], thing: Option<&str>, kept: Option<&str>, name: &str) -> (String, Vec<String>) {
    let (mut now, mut by) = (name.to_string(), Vec::new());
    for (id, m) in names {
        let of = match kept {
            Some(k) => m.saves.iter().any(|s| s == k),
            None => thing.is_some() && m.thing.as_deref() == thing,
        };
        if of && covers(&m.from, &now) {
            now = format!("{}{}", m.to, &now[m.from.len()..]);
            by.push(id.clone());
        }
    }
    (now, by)
}

// every name, and the folders it stands in
pub(super) fn taken<'a>(names: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for n in names {
        out.insert(n.to_string());
        out.extend(n.match_indices('/').map(|(i, _)| n[..=i].to_string()));
    }
    out
}

impl Device {
    /// The renames of a space that are not sent yet
    pub(super) fn space_names(&self, record: &str) -> Result<Vec<(String, Named)>, String> {
        Ok(self.all_names()?.into_iter().filter(|(_, m)| m.record == record).collect())
    }

    pub(super) fn names_all(&self) -> Result<Vec<(String, Named)>, String> { self.all_names() }
    fn all_names(&self) -> Result<Vec<(String, Named)>, String> {
        // none ever, locked too
        if !self.dir.join(NAMES).exists() { return Ok(Vec::new()); }
        let s = self.this_sitting().ok_or("locked")?;
        if let Some(all) = s.memory(|k: &mut Known| k.read.then(|| k.left.clone())).flatten() {
            return Ok(all);
        }
        let dir = match std::fs::read_dir(self.dir.join(NAMES)) {
            Ok(d) => d.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("what is renamed here cannot be read: {e}")),
        };
        let mut left = Vec::new();
        for e in dir {
            let Some(id) = e.file_name().to_str().filter(|n| n.ends_with(".sealed")).map(str::to_string) else { continue };
            let sealed = read_limited(&e.path(), NAMES_MOST).map_err(|e| e.to_string())?;
            let plain = self.read_copy()?.device_key().unseal(&sealed).map_err(|e| e.to_string()).map(Zeroizing::new);
            match plain.and_then(|p| serde_json::from_slice::<Named>(&p).map_err(|e| e.to_string())) {
                Ok(m) if m.account == self.account_key()? => left.push((id, m)),
                Ok(_) => {}
                // it stays on the disk; the files keep the names they have
                Err(e) => eprintln!("shared: a rename kept here cannot be read: {e}"),
            }
        }
        left.sort_by(|a, b| a.0.cmp(&b.0));
        s.memory(|k: &mut Known| {
            if !k.read { (k.read, k.left) = (true, left); }
            k.left.clone()
        }).ok_or_else(|| "locked".into())
    }

    // with `writes` held
    fn keep_name(&self, id: &str, m: &Named) -> Result<(), String> {
        let sealed = seal_to(&self.read_copy()?.device_key().seal_public(), &serde_json::to_vec(m).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        atomic_write(&self.dir.join(NAMES), id, &sealed, None).map_err(|e| e.to_string())?;
        if let Some(s) = self.this_sitting() {
            s.memory(|k: &mut Known| match k.left.iter_mut().find(|n| n.0 == id) {
                Some(n) => n.1 = m.clone(),
                None => k.left.push((id.into(), m.clone())),
            });
        }
        Ok(())
    }

    // with `writes` held: the space has it, or it is let go
    fn name_done(&self, id: &str) -> Result<(), String> {
        match std::fs::remove_file(self.dir.join(NAMES).join(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
        if let Some(s) = self.this_sitting() { s.memory(|k: &mut Known| k.left.retain(|n| n.0 != id)); }
        Ok(())
    }

    /// Renames, or moves within one shared folder, in the space the page
    /// shows. Shown and kept at once, sent behind it. A taken name gets a
    /// number, as in one's own files
    pub fn space_rename(&self, space: &str, names: &[Rename]) -> Result<Value, String> {
        self.space_shown(space)?;
        let list = self.space_things(space)?;
        let mut there = taken(list.iter().map(|t| t.name.as_str()).filter(|n| !names.iter().any(|r| covers(&r.from, n))));
        let mut to_of: Vec<(&str, &str, String)> = Vec::new();
        let mut made = Vec::new();
        for r in names {
            let folder = r.from.ends_with('/');
            let to = if folder { format!("{}/", r.to.trim_end_matches('/')) } else { r.to.clone() };
            let checked = Namespace { record: space.into(), service: "files".into(), thing: hex::encode([1; 32]) };
            commonty_accounts_keys::content::FileEdit::new(checked, to.trim_end_matches('/'), &[], now())?;
            // as an upload is refused there (uploads.rs)
            if [&r.from, &to].iter().any(|n| top(n) == ".commonty") { return Err("The apps keep their own things in a folder called .commonty".into()); }
            if to.starts_with(&r.from) && folder && to != r.from { return Err("A folder does not go into itself".into()); }
            if !(top(&r.from) == top(&to) && !at_top(&r.from) || at_top(&r.from) && at_top(&to)) {
                return Err("Not from one shared folder to another yet".into());
            }
            if !list.iter().any(|t| t.namespace == r.thing && covers(&r.from, &t.name)) { return Err("It is no longer there".into()); }
            // one folder may be of several items: it gets one name
            let to = match to_of.iter().find(|(f, t, _)| *f == r.from && *t == r.to) {
                Some((_, _, made)) => made.clone(),
                None => {
                    let made = if to == r.from { to } else { free(&to, &there) };
                    there.extend(taken(std::iter::once(made.as_str())));
                    to_of.push((&r.from, &r.to, made.clone()));
                    made
                }
            };
            made.push((r, to));
        }
        let going: Vec<_> = made.iter().filter(|(r, to)| r.from != *to).map(|(r, to)| (r.thing.clone(), r.from.clone(), to.clone())).collect();
        self.names_ask(space, &going, false)?;
        Ok(json!({ "names": made.into_iter().map(|(_, to)| to).collect::<Vec<_>>() }))
    }

    /// Files or folders of the space the page shows go to its Trash, where
    /// whoever may write there finds them. Nothing is deleted for good
    pub fn space_bin(&self, space: &str, items: &[Binned]) -> Result<Value, String> {
        self.space_shown(space)?;
        let list = self.space_every(space)?;
        let mut at = now();
        // twice in one second, under one name
        while list.iter().any(|t| items.iter().any(|i| covers(&trash_name(&i.name, at), &t.name))) { at += 1; }
        let mut going = Vec::new();
        for i in items {
            if top(&i.name) == ".commonty" || !list.iter().any(|t| t.namespace == i.thing && covers(&i.name, &t.name)) { return Err("It is no longer there".into()); }
            let to = trash_name(&i.name, at);
            if to.len() > 4096 { return Err("Its name is too long for Trash".into()); }
            going.push((i.thing.clone(), i.name.clone(), to));
        }
        self.names_ask(space, &going, false)?;
        // what brings it all back: Undo hands it in again as it is
        let back: Vec<_> = going.into_iter().map(|(thing, _, name)| Binned { thing, name }).collect();
        Ok(json!({ "undo": { "do": "unbin", "space": space, "items": back } }))
    }

    /// What is in the space's Trash, the last deleted first
    pub fn space_binned(&self, space: &str) -> Result<Value, String> {
        let mut all: Vec<_> = self.space_every(space)?.into_iter().filter_map(|t| {
            let (at, name) = trashed(&t.name).map(|(at, name)| (at, name.to_string()))?;
            Some((std::cmp::Reverse(at), name, t))
        }).collect();
        all.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        Ok(json!(all.into_iter().map(|(at, name, t)| json!({ "name": name, "size": t.size, "time": at.0, "unsent": t.unsent, "thing": t.namespace,
            "bin": t.name, "version": format!("{}/{}", t.namespace.as_deref().unwrap_or_default(), t.name) })).collect::<Vec<_>>()))
    }

    /// Back to where they were. A name that is taken by now gets a number
    pub fn space_unbin(&self, space: &str, items: &[Binned]) -> Result<Value, String> {
        self.space_shown(space)?;
        let list = self.space_every(space)?;
        let mut there = taken(list.iter().map(|t| t.name.as_str()).filter(|n| trashed(n).is_none()));
        let (mut going, mut names) = (Vec::new(), Vec::new());
        for i in items {
            let was = trashed(&i.name).map(|(_, name)| name).filter(|n| !n.is_empty() && list.iter().any(|t| t.namespace == i.thing && covers(&i.name, &t.name))).ok_or("It is no longer in Trash")?;
            let to = if was.ends_with('/') { was.to_string() } else { free(was, &there) };
            there.extend(taken(std::iter::once(to.as_str())));
            names.push(to.clone());
            going.push((i.thing.clone(), i.name.clone(), to));
        }
        self.names_ask(space, &going, true)?;
        Ok(json!({ "names": names }))
    }

    pub(super) fn space_shown(&self, space: &str) -> Result<(), String> {
        self.may_write_space()?;
        if self.settings().space.as_deref() == Some(space) { Ok(()) } else { Err("Another space was opened: nothing was changed".into()) }
    }

    // each kept, shown from here on, and sent behind it: the item, from, to
    pub(super) fn names_ask(&self, space: &str, going: &[(Option<String>, String, String)], into: bool) -> Result<(), String> {
        let _one = writes();
        let left = self.space_names(space)?;
        let waiting = self.space_all()?;
        for (thing, from, to) in going {
            let folder = from.ends_with('/');
            // what waits of it, but for one whose file is gone: that is asked
            let saves = waiting.iter().filter(|w| w.record == space && self.beside(&w.kept).lost.is_none())
                .filter(|w| w.namespace == *thing || (folder && w.namespace.is_none()))
                .filter(|w| covers(from, &shown_as(&left, w.namespace.as_deref(), Some(&w.kept), &w.name).0))
                .map(|w| w.kept.clone()).collect();
            let named = Named { account: self.account_key()?, record: space.into(), thing: thing.clone(), from: from.clone(), to: to.clone(), saves, into };
            self.keep_name(&self.name_id()?, &named)?;
        }
        drop(_one);
        self.shared_send();
        Ok(())
    }

    // later than every one that is kept, whatever the clock says
    fn name_id(&self) -> Result<String, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        let last = self.all_names()?.last().and_then(|(id, _)| u64::from_str_radix(id.strip_suffix(".sealed")?, 16).ok()).unwrap_or(0);
        Ok(format!("{:016x}.sealed", now.max(last.saturating_add(1))))
    }

    /// The name on the boxes, or in the queue, of what is shown as `name`,
    /// and the renames between the two. None: what had the name was renamed
    /// away, so a save of it is a new file
    pub(super) fn space_was(&self, record: &str, name: &str) -> Result<Option<(String, Vec<String>)>, String> {
        let left = self.space_names(record)?;
        if left.is_empty() { return Ok(Some((name.into(), Vec::new()))); }
        for w in self.space_all()?.iter().rev().filter(|w| w.record == record) {
            let (now, by) = shown_as(&left, w.namespace.as_deref(), Some(&w.kept), &w.name);
            if now == name { return Ok(Some((w.name.clone(), by))); }
        }
        for (thing, was) in self.space_listed(record)? {
            let (now, by) = shown_as(&left, Some(&thing), None, &was);
            if now == name { return Ok(Some((was, by))); }
        }
        Ok((!left.iter().any(|(_, m)| covers(&m.from, name))).then(|| (name.into(), Vec::new())))
    }

    /// The saves of a new file whose name a rename is still to free: they go
    /// after it, or they would land on the file that had the name
    pub(super) fn names_before(&self) -> Result<BTreeSet<String>, String> {
        let left = self.all_names()?;
        if left.is_empty() { return Ok(BTreeSet::new()); }
        Ok(self.space_all()?.into_iter().filter(|w| left.iter().any(|(_, m)| m.record == w.record && covers(&m.from, &w.name)
            && (w.namespace.is_none() || w.namespace == m.thing) && !m.saves.contains(&w.kept))).map(|w| w.kept).collect())
    }

    /// `kept` was saved over what those renames are about: it goes before them
    pub(super) fn names_after(&self, ids: &[String], kept: &str) -> Result<(), String> {
        if ids.is_empty() { return Ok(()); }
        let _one = writes();
        for (id, mut m) in self.all_names()?.into_iter().filter(|(id, _)| ids.contains(id)) {
            m.saves.push(kept.into());
            self.keep_name(&id, &m)?;
        }
        Ok(())
    }

    /// `kept` is in the space, of the item `thing`, as `name`, not `was` if a
    /// file of somebody else has that
    pub(super) fn names_follow(&self, kept: &str, thing: &str, was: &str, name: &str) -> Result<(), String> {
        let _one = writes();
        for (id, mut m) in self.all_names()?.into_iter().filter(|(_, m)| m.saves.iter().any(|k| k == kept)) {
            let before = (m.thing.clone(), m.from.clone());
            if m.thing.is_none() { m.thing = Some(thing.into()); }
            if m.from == was { m.from = name.into(); }
            if before != (m.thing.clone(), m.from.clone()) { self.keep_name(&id, &m)?; }
        }
        Ok(())
    }

    /// Whether this device renamed it so: then a save of it goes along
    pub(super) fn named_here(&self, thing: &str, from: &str, to: &str) -> bool {
        self.this_sitting().and_then(|s| s.memory(|k: &mut Known| k.sent.iter().any(|(t, f, n)| t == thing && f == from && n == to))).unwrap_or(false)
    }

    /// The renames the space refused, said once
    pub(crate) fn names_refused(&self) -> Vec<String> {
        self.this_sitting().and_then(|s| s.memory(|k: &mut Known| std::mem::take(&mut k.refused))).unwrap_or_default()
    }

    // those whose turn it is: none before it is about the same item, and what
    // was saved before it is sent, or waits for the person
    fn names_ready(&self) -> Result<Vec<(String, Named)>, String> {
        let (mut ready, mut held) = (Vec::new(), BTreeSet::new());
        for (id, m) in self.all_names()? {
            let waits = m.saves.iter().map(|k| (k, self.dir.join("shared/outbox").join(k))).any(|(k, p)| p.exists() && self.beside(k).lost.is_none() && !self.is_refused(&p));
            if held.insert((m.record.clone(), m.thing.clone())) && !waits { ready.push((id, m)); }
        }
        Ok(ready)
    }
    pub(super) fn names_wait(&self) -> Result<bool, String> {
        Ok(!self.names_ready()?.is_empty())
    }

    /// Sends the renames whose turn it is. One that cannot go now is kept
    pub(crate) fn names_left(&self) -> Result<(), String> {
        if !self.names_wait()? { return Ok(()); }
        let _one = SENDS.lock().unwrap_or_else(|e| e.into_inner());
        let mut failed = None;
        loop {
            let ready = self.names_ready()?;
            if ready.is_empty() { return Ok(()); }
            for (id, m) in ready {
                let Err(why) = self.name_one(&id, &m) else { continue };
                if self.may_not_change(&m) {
                    let _one = writes();
                    self.name_done(&id)?;
                    if let Some(s) = self.this_sitting() { s.memory(|k: &mut Known| k.refused.push(m.from.trim_end_matches('/').into())); }
                    self.tell_page("files");
                } else {
                    failed = Some(why);
                }
            }
            if let Some(why) = failed { return Err(why); }
        }
    }

    // the users service's own word that this person may not, now
    pub(super) fn may_not_change(&self, m: &Named) -> bool {
        use commonty_accounts_core::access::{allows, Rung, Where};
        let ask = || -> Result<bool, String> {
            let of = Namespace { record: m.record.clone(), service: "files".into(), thing: m.thing.clone().ok_or("no item")? };
            let ((record, service, thing), account) = (of.parsed().map_err(|e| e.message())?, self.account_key()?);
            let device = self.with_client(|c| Ok(c.device_key()))?;
            match self.users()?.access_read(&record, &account, &Way(device)) {
                Ok(c) => Ok(!allows(&c.access, &account, &Where::Thing(service, thing), Rung::Write)),
                Err(e) => Ok(not_theirs(&e)),
            }
        };
        ask().unwrap_or(false)
    }

    fn name_one(&self, id: &str, m: &Named) -> Result<(), String> {
        // the only file it was about was let go before it was ever sent
        let Some(thing) = &m.thing else { let _one = writes(); return self.name_done(id); };
        let of = Namespace { record: m.record.clone(), service: "files".into(), thing: thing.clone() };
        // the names of the space's other items count at its top
        let others: Vec<String> = if at_top(&m.to) || m.into { self.space_listed(&m.record)?.into_iter().filter(|(t, _)| t != thing).map(|(_, n)| n).collect() } else { Vec::new() };
        let mut went = Err(String::new());
        for _ in 0..TRIES {
            went = self.with_shared(of.clone(), true, |c| {
                let all: Vec<String> = c.every_entry().into_iter().map(|e| e.name).collect();
                let (going, stay): (Vec<_>, Vec<_>) = all.iter().partition(|n| covers(&m.from, n));
                // gone or renamed by somebody else: theirs stands
                if going.is_empty() { return Ok(None); }
                // one folder of several items goes in parts: the others are no
                // reason for another name
                let others = others.iter().filter(|n| m.into || !(m.from.ends_with('/') && covers(&m.to, n)) || !self.name_is_shared(m));
                let mut there = taken(stay.into_iter().chain(others).map(String::as_str));
                let to = if m.into && m.to.ends_with('/') { m.to.clone() } else { free(&m.to, &there) };
                let pairs: Vec<(String, String)> = going.into_iter().map(|n| {
                    let name = format!("{to}{}", &n[m.from.len()..]);
                    let name = if m.into && m.to.ends_with('/') { free(&name, &there) } else { name };
                    there.insert(name.clone());
                    (n.clone(), name)
                }).collect();
                for (from, to) in &pairs { c.rename(from, to)?; }
                c.commit()?;
                Ok(Some((to, pairs)))
            });
            if went.is_ok() { break; }
        }
        let went = went?;
        let _one = writes();
        if let Some((to, pairs)) = went {
            if to != m.to {
                for (later, mut n) in self.all_names()?.into_iter().filter(|(i, n)| i.as_str() > id && n.record == m.record && n.thing == m.thing) {
                    if !n.from.starts_with(&m.to) { continue; }
                    n.from = format!("{to}{}", &n.from[m.to.len()..]);
                    self.keep_name(&later, &n)?;
                }
            }
            if let Some(s) = self.this_sitting() {
                s.memory(|k: &mut Known| k.sent.extend(pairs.iter().map(|(f, t)| (thing.clone(), f.clone(), t.clone()))));
            }
            // the list kept here has them before the rename is let go: the old
            // names do not come back for a moment
            self.space_listed_as(&m.record, thing, &pairs)?;
        }
        self.name_done(id)
    }

    // whether the same rename was asked of another item too, here
    fn name_is_shared(&self, m: &Named) -> bool {
        let same = |t: &str, f: &str, n: &str| Some(t) != m.thing.as_deref() && f.starts_with(&m.from) && n.starts_with(&m.to);
        self.all_names().is_ok_and(|all| all.iter().any(|(_, n)| n.record == m.record && n.from == m.from && n.to == m.to && n.thing != m.thing))
            || self.this_sitting().and_then(|s| s.memory(|k: &mut Known| k.sent.iter().any(|(t, f, n)| same(t, f, n)))).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(thing: Option<&str>, from: &str, to: &str, saves: &[&str]) -> (String, Named) {
        (format!("{from}>{to}"), Named { account: [0; 32], record: "r".into(), thing: thing.map(Into::into), from: from.into(), to: to.into(), saves: saves.iter().map(|s| s.to_string()).collect(), into: false })
    }

    #[test]
    fn a_rename_is_shown_on_its_own_item_and_on_what_was_saved_before_it() {
        let l = [named(Some("x"), "trip/", "tour/", &["k1"]), named(Some("x"), "tour/plan.txt", "tour/route.txt", &["k1"])];
        let now = |thing, kept, name| shown_as(&l, thing, kept, name).0;
        assert_eq!(now(Some("x"), None, "trip/plan.txt"), "tour/route.txt");
        assert_eq!(now(Some("x"), None, "trip/other.txt"), "tour/other.txt");
        assert_eq!(now(Some("x"), None, "tripod.txt"), "tripod.txt");
        // another item's of the same name
        assert_eq!(now(Some("y"), None, "trip/plan.txt"), "trip/plan.txt");
        assert_eq!(now(Some("x"), Some("k1"), "trip/plan.txt"), "tour/route.txt");
        // saved after it, under the old name again
        assert_eq!(now(Some("x"), Some("k2"), "trip/plan.txt"), "trip/plan.txt");
    }
}
