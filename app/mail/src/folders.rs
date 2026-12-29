//! The person's own folders (docs/design/email.md, Folders). A message in one
//! is archived and has the folder's whole name as a label, so an older app
//! shows it in its Archive under that label. Which labels are folders is in a
//! synced file of its own beside the list.
use crate::lists;
use crate::records;
use commonty_app_core::commands::{MailFolder, MailMove};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_mail::index::{Entry, Index, ARCHIVED};
use commonty_storage::merged::Mergeable;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub const FOLDERS: &str = commonty_app_device::reads::MAIL_FOLDERS;

/// characters of a folder's own name, and folders within one another
const LONGEST: usize = 40;
const DEEPEST: usize = 3;
const MOST: usize = 500;
/// names the window has a place for already
const TAKEN: &[&str] = &["inbox", "drafts", "sent", "archive", "spam", "trash", "filtered"];

/// By whole name, what became of it: the same name while it is there, its new
/// one once renamed, nothing once deleted. The last two stay, for mail another
/// device filed there meanwhile
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Folders {
    folders: BTreeMap<String, String>,
}

impl Mergeable for Folders {
    fn decode(b: &[u8]) -> Option<Folders> {
        serde_json::from_slice(b).ok()
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    // what one side changed is taken; of two changes one that keeps the folder
    fn merge(base: Option<&Folders>, a: &Folders, b: &Folders) -> Folders {
        let mut folders = BTreeMap::new();
        for name in a.folders.keys().chain(b.folders.keys()) {
            let (x, y) = (a.folders.get(name), b.folders.get(name));
            let was = base.map(|f| f.folders.get(name));
            let kept = |v: &Option<&String>| (*v == Some(name), v.is_some_and(|n| !n.is_empty()), v.is_some());
            let now = match was {
                Some(was) if x == was => y,
                Some(was) if y == was => x,
                _ => std::cmp::max_by_key(x, y, |v| (kept(v), *v)),
            };
            if let Some(now) = now {
                folders.insert(name.clone(), now.clone());
            }
        }
        Folders { folders }
    }
}

// within `of`, or `of` itself
fn inside(name: &str, of: &str) -> bool {
    name.strip_prefix(of).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn above(name: &str) -> Option<&str> {
    name.rsplit_once('/').map(|(above, _)| above)
}

impl Folders {
    /// The folders there are, each with those it is in
    pub(crate) fn names(&self) -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        for (name, now) in &self.folders {
            let mut at = (name == now).then_some(name.as_str());
            while let Some(name) = at {
                all.insert(name.to_string());
                at = above(name);
            }
        }
        all
    }

    /// The name a folder has now; None once it is deleted
    pub(crate) fn now(&self, name: &str) -> Option<String> {
        let there = self.names();
        there.get(name).cloned().or_else(|| self.became(name, &there))
    }

    // what a folder that is no longer there became: another's name, or none
    fn became(&self, name: &str, there: &BTreeSet<String>) -> Option<String> {
        let mut at = self.folders.get(name)?;
        // (a circle of names is no answer)
        for _ in 0..self.folders.len() {
            if at.is_empty() || there.contains(at) {
                break;
            }
            at = self.folders.get(at)?;
        }
        there.get(at).cloned()
    }

    /// The mail filed under a name that is no longer a folder's put where it
    /// belongs now: the same on every device. False when there was none
    fn settle(&self, index: &mut Index) -> bool {
        let there = self.names();
        let old = |l: &String| self.folders.contains_key(l) && !there.contains(l);
        let mut any = false;
        for e in index.entries.iter_mut().filter(|e| e.archived() && e.labels.iter().any(old)) {
            any = true;
            let to: Vec<String> = e.labels.iter().filter(|l| old(l)).filter_map(|l| self.became(l, &there)).collect();
            e.labels.retain(|l| !old(l));
            e.labels.extend(to);
            if e.folder(&there).is_none() {
                e.labels.retain(|l| l != ARCHIVED);
            }
            e.labels.sort();
            e.labels.dedup();
        }
        any
    }
}

#[derive(Default)]
struct Last(Option<Arc<Folders>>);

impl OfSitting for Last {
    const APP: &'static str = "mail";
}

/// The folders for a screen, which waits on no box for them: a file that is
/// not on this device yet comes behind it (`settle`)
pub(crate) fn here(d: &Device) -> Arc<Folders> {
    let on_device = d.with_client(|c| Ok(records::heads(c, FOLDERS).is_empty() || (c.heads_of(FOLDERS).len() < 2 && c.is_here(FOLDERS))));
    if on_device == Ok(true) {
        match read(d) {
            Ok(f) => return f,
            Err(e) => eprintln!("mail: the folders cannot be read: {e}"),
        }
    }
    d.this_sitting().and_then(|s| s.memory(|l: &mut Last| l.0.clone())).flatten().unwrap_or_default()
}

fn read(d: &Device) -> Result<Arc<Folders>, String> {
    let f = records::record::<Folders>(d, FOLDERS)?.unwrap_or_default();
    if let Some(s) = d.this_sitting() {
        s.memory(|l: &mut Last| l.0 = Some(f.clone()));
    }
    Ok(f)
}

/// The folders fetched if they are not here, or as they were last known
pub(crate) fn settled(d: &Device) -> Arc<Folders> {
    read(d).unwrap_or_else(|_| here(d))
}

/// The folders fetched, and mail put right that another device filed in one
/// renamed or deleted since. Whether anything is other than it was shown
pub(crate) fn settle(d: &Device) -> Result<bool, String> {
    let was = here(d);
    let now = read(d)?;
    if now.names().len() == now.folders.len() {
        return Ok(was != now);
    }
    let (index, _) = lists::here(d, &crate::mail::last_list(d, &d.account_key()?))?;
    let there = now.names();
    let old = |l: &String| now.folders.contains_key(l) && !there.contains(l);
    let due = index.all().iter().any(|e| e.archived() && e.labels.iter().any(old));
    Ok(if due { change_index(d, &now)? } else { false } || was != now)
}

fn change_index(d: &Device, folders: &Folders) -> Result<bool, String> {
    lists::change(d, |index| Ok(folders.settle(index)))
}

/// Each with its unread messages, by name
pub(crate) fn shown(names: &BTreeSet<String>, list: &[&Entry]) -> Vec<MailFolder> {
    let mut unread: BTreeMap<&str, usize> = names.iter().map(|n| (n.as_str(), 0)).collect();
    for e in list.iter().filter(|e| !e.read && e.spam != Some(true) && !e.trashed()) {
        if let Some(n) = e.folder(names).and_then(|f| unread.get_mut(f)) {
            *n += 1;
        }
    }
    unread.into_iter().map(|(name, unread)| MailFolder { name: name.into(), unread }).collect()
}

// the whole name of one called `name` in `within`; `but`: itself, renamed
fn free(d: &Device, there: &BTreeSet<String>, name: &str, within: Option<&str>, but: Option<&str>) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > LONGEST || name.contains('/') || name.chars().any(char::is_control) {
        return Err(format!("a folder's name is 1 to {LONGEST} characters, without /"));
    }
    if within.is_none() && TAKEN.contains(&name.to_lowercase().as_str()) {
        return Err(format!("{name} is there already"));
    }
    let whole = within.map_or(name.to_string(), |w| format!("{w}/{name}"));
    let same = |n: &String| n.to_lowercase() == whole.to_lowercase() && Some(n.as_str()) != but;
    if there.iter().any(same) {
        return Err(format!("there is a folder {name} already"));
    }
    let (index, _) = lists::here(d, &crate::mail::last_list(d, &d.account_key()?))?;
    let all = index.all();
    if d.with_client(|c| Ok(lists::labels(c, &all)))?.iter().any(|l| !there.contains(l) && l.to_lowercase() == whole.to_lowercase()) {
        return Err(format!("there is a label {name} already"));
    }
    Ok(whole)
}

fn update(d: &Device, f: impl FnOnce(&mut Folders)) -> Result<Folders, String> {
    let mut out = Folders::default();
    records::update(d, FOLDERS, |now: Option<&Folders>| {
        out = now.cloned().unwrap_or_default();
        f(&mut out);
        Ok((Some(&out) != now).then(|| out.clone()))
    })?;
    Ok(out)
}

pub(crate) fn make(d: &Device, name: &str, within: Option<&str>) -> Result<String, String> {
    let there = read(d)?.names();
    if let Some(w) = within {
        if !there.contains(w) {
            return Err("no such folder".into());
        }
        if w.split('/').count() >= DEEPEST {
            return Err(format!("folders go {DEEPEST} deep"));
        }
    }
    if there.len() >= MOST {
        return Err(format!("at most {MOST} folders"));
    }
    let whole = free(d, &there, name, within, None)?;
    // what is still filed under this name from before goes its way first
    let before = read(d)?;
    if before.folders.contains_key(&whole) {
        change_index(d, &before)?;
    }
    update(d, |f| {
        f.folders.insert(whole.clone(), whole.clone());
    })?;
    Ok(whole)
}

pub(crate) fn rename(d: &Device, folder: &str, name: &str) -> Result<String, String> {
    let there = read(d)?.names();
    if !there.contains(folder) {
        return Err("no such folder".into());
    }
    let whole = free(d, &there, name, above(folder), Some(folder))?;
    if whole == folder {
        return Ok(whole);
    }
    let now = update(d, |f| {
        for old in there.iter().filter(|n| inside(n, folder)) {
            let new = format!("{whole}{}", &old[folder.len()..]);
            f.folders.insert(old.clone(), new.clone());
            f.folders.insert(new.clone(), new);
        }
    })?;
    // (cut off here, the next look puts the mail right)
    change_index(d, &now)?;
    Ok(whole)
}

/// The folders deleted, and where the mail in them was
pub(crate) fn remove(d: &Device, folder: &str) -> Result<(Vec<String>, Vec<MailMove>), String> {
    let there = read(d)?.names();
    let gone: Vec<String> = there.iter().filter(|n| inside(n, folder)).cloned().collect();
    if gone.is_empty() {
        return Err("no such folder".into());
    }
    let now = update(d, |f| f.folders.extend(gone.iter().map(|n| (n.clone(), String::new()))))?;
    let was = lists::change(d, |index| {
        let mut was = Vec::new();
        for e in &index.entries {
            if let Some(f) = e.folder(&there).filter(|f| inside(f, folder)) {
                note(&mut was, f, &e.id);
            }
        }
        now.settle(index);
        Ok(was)
    })?;
    Ok((gone, was))
}

fn note(was: &mut Vec<MailMove>, to: &str, id: &str) {
    match was.iter_mut().find(|m| m.to == to) {
        Some(m) => m.ids.push(id.into()),
        None => was.push(MailMove { ids: vec![id.into()], to: to.into() }),
    }
}

/// Messages put in one place each: where those moved were before
pub(crate) fn put(d: &Device, moves: &[MailMove]) -> Result<Vec<MailMove>, String> {
    let there = read(d)?.names();
    if moves.iter().any(|m| !m.to.is_empty() && m.to != ARCHIVED && !there.contains(&m.to)) {
        return Err("no such folder".into());
    }
    for m in moves {
        crate::arrived::settled(d, &m.ids);
    }
    lists::change(d, |index| {
        let mut was = Vec::new();
        for m in moves {
            let ids: BTreeSet<&str> = m.ids.iter().map(String::as_str).collect();
            for e in index.entries.iter_mut().filter(|e| ids.contains(e.id.as_str())) {
                if e.sent || e.trashed() || e.spam == Some(true) {
                    continue;
                }
                let at = e.folder(&there).unwrap_or(if e.archived() { ARCHIVED } else { "" }).to_string();
                if at == m.to {
                    continue;
                }
                note(&mut was, &at, &e.id);
                e.labels.retain(|l| l != ARCHIVED && !there.contains(l));
                if !m.to.is_empty() {
                    e.labels.push(ARCHIVED.into());
                }
                if there.contains(&m.to) {
                    e.labels.push(m.to.clone());
                }
            }
        }
        Ok(was)
    })
}

// cut to `most` characters, where a name may end
fn cut(name: &str, most: usize) -> String {
    name.chars().take(most).collect::<String>().trim().to_string()
}

/// Labels of old mail (old.rs) as folders, made where there is none of that
/// name: what each is called here. One that is a label of the person's stays
/// that, and one there is no room for is a label
pub(crate) fn brought(d: &Device, labels: &BTreeSet<String>) -> Result<BTreeMap<String, String>, String> {
    if labels.is_empty() {
        return Ok(BTreeMap::new());
    }
    let before = read(d)?;
    let mut there = before.names();
    let (index, _) = lists::here(d, &crate::mail::last_list(d, &d.account_key()?))?;
    let all = index.all();
    let had: BTreeMap<String, String> = d.with_client(|c| Ok(lists::labels(c, &all)))?.into_iter().filter(|l| !there.contains(l)).map(|l| (l.to_lowercase(), l)).collect();
    let (mut out, mut new) = (BTreeMap::new(), BTreeSet::new());
    for label in labels {
        let parts: Vec<&str> = label.split('/').map(str::trim).filter(|p| !p.is_empty()).collect();
        // deeper than folders go: the rest in one name
        let (upper, rest) = parts.split_at(parts.len().min(DEEPEST - 1));
        let mut names: Vec<String> = upper.iter().map(|p| cut(p, LONGEST)).collect();
        names.extend((!rest.is_empty()).then(|| cut(&rest.join(" - "), LONGEST)));
        if let Some(n) = names.first_mut().filter(|n| TAKEN.contains(&n.to_lowercase().as_str())) {
            *n = cut(&format!("{n} (old)"), LONGEST);
        }
        let mut whole = String::new();
        let mut made = Vec::new();
        let mut stays = names.is_empty().then(|| cut(label, LONGEST / 4));
        for name in names {
            let next = if whole.is_empty() { name } else { format!("{whole}/{name}") };
            let low = next.to_lowercase();
            if let Some(l) = had.get(&low) {
                stays = Some(l.clone());
                break;
            }
            whole = match there.iter().find(|n| n.to_lowercase() == low) {
                Some(n) => n.clone(),
                None => {
                    made.push(next.clone());
                    next
                }
            };
        }
        if stays.is_none() && there.len() + made.len() > MOST {
            // (a label is 40 bytes at most)
            stays = Some(cut(label, LONGEST / 4));
        }
        if let Some(l) = stays {
            out.insert(label.clone(), l);
            continue;
        }
        there.extend(made.iter().cloned());
        new.extend(made);
        out.insert(label.clone(), whole);
    }
    // what is still filed under such a name from before goes its way first
    if new.iter().any(|n| before.folders.contains_key(n)) {
        change_index(d, &before)?;
    }
    if !new.is_empty() {
        update(d, |f| f.folders.extend(new.into_iter().map(|n| (n.clone(), n))))?;
    }
    Ok(out)
}

/// A label put on a message: a folder's name is none, and one a folder had
/// once is a label like any other from now on
pub(crate) fn labelled(d: &Device, label: &str) -> Result<(), String> {
    let f = read(d)?;
    if f.names().contains(label) {
        return Err(format!("{label} is a folder: move the mail there"));
    }
    if f.folders.contains_key(label) {
        change_index(d, &f)?;
        update(d, |f| drop(f.folders.remove(label)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
