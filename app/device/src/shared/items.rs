//! One app's file in a shared space, as an item of its own: put there, and
//! written again only while it is still what was put there, through the queue
//! Files' own saves go by (shared-content.md, With no connection). Each call
//! returns when this device's disk has it, whatever the network, a sync or a
//! lock right after does; nothing here waits for a box.
use super::waiting::{space_file, LISTS, LIST_MOST};
use super::*;
use commonty_accounts_keys::content::{trashed, FileEdit};
use commonty_accounts_core::access::{allows, Access, Rung, Service, Where};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// What is kept of such a save beside it in the queue
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Own {
    /// told when it is sent or refused
    app: String,
    /// the sums of the bytes it may go over; none: it is new
    over: Vec<Key>,
}

/// One item as it is known here
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// its files as last read here: the name, the size, when it was saved
    pub files: Vec<(String, u64, u64)>,
    /// something of it is not sent yet
    pub waits: bool,
    /// the space said no, and why: tried no more
    pub refused: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct People {
    account: Key,
    record: String,
    /// who can open what is new there, and whether they can change it; the
    /// person's own name first
    all: Vec<(String, bool)>,
    /// the items for which that is not so
    items: BTreeMap<String, Vec<(String, bool)>>,
}

// a file larger than this is not looked into for an app's own words
const LOOK_MOST: u64 = 16 * 1024 * 1024;

/// Where an app's save goes, as it is about to be sent: the name, and its base:
/// over what it was made from, under the name that has by now, or none, beside
/// whatever has its name
pub(super) fn base_of(content: &Content<'_>, own: &Own, edit: &FileEdit) -> Result<(String, Option<Key>), String> {
    let there = content.mark(&edit.name)?;
    if edit.base.is_some() && edit.base == there { return Ok((edit.name.clone(), there)); }
    // its own is known by its bytes, whoever renamed it
    let mut files: Vec<_> = content.entries().into_iter().filter(|e| e.size <= LOOK_MOST).map(|e| e.name).collect();
    files.sort_by_key(|n| *n != edit.name);
    for name in files.into_iter().filter(|_| !own.over.is_empty()) {
        let sum: Key = Sha256::digest(content.get(&name)?).into();
        if own.over.contains(&sum) { return Ok((name.clone(), content.mark(&name)?)); }
    }
    Ok((edit.name.clone(), None))
}

impl Device {
    /// A new file at the top of a space, in an item of its own: the item's id,
    /// and when it was saved, which its file has there too. Never over another:
    /// one of its name by then stays, and this one gets a number
    pub fn space_item_new(&self, app: &'static str, record: &str, name: &str, bytes: &[u8]) -> Result<(String, u64), String> {
        self.may_write_space()?;
        if name.contains('/') { return Err("a name at the top of the space, in no folder".into()); }
        let namespace = self.create_shared_namespace(record, "files")?;
        let edit = FileEdit::new(namespace, name, &[], now())?;
        self.space_item_queue(app, edit, vec![], bytes, None)
    }

    /// Its file `name` anew. `over`: the SHA-256 of what was put there last;
    /// what somebody else made of it since stays, and this goes beside it: also
    /// what the person made of it in Files and waits here. The app's own that
    /// waits goes first. When it was saved, later than any other of the item's
    pub fn space_item_again(&self, app: &'static str, record: &str, thing: &str, name: &str, over: Key, bytes: &[u8]) -> Result<u64, String> {
        self.may_write_space()?;
        let mut edit = FileEdit::new(Namespace { record: record.into(), service: "files".into(), thing: thing.into() }, name, &[], now())?;
        let waiting = self.space_item_waits(record, thing)?;
        // later than all that is known of it: its time tells it from them
        let known = self.space_item(record, thing)?.files.into_iter().map(|f| f.2).chain(waiting.iter().map(|w| w.0.time)).max();
        edit.time = edit.time.max(known.map_or(0, |t| t + 1));
        // only what this app put into the queue is its own to follow or replace
        let (own, others): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|(_, o)| o.as_ref().is_some_and(|o| o.app == app));
        // one the space refused never goes: this one takes its place
        let (refused, own): (Vec<_>, Vec<_>) = own.into_iter().partition(|(w, _)| self.refused_why(&w.kept).is_some());
        let mut over = vec![over];
        over.extend(refused.iter().filter_map(|(_, o)| o.as_ref()).flat_map(|o| o.over.iter().copied()));
        let mut after = own.last().map(|(w, _)| w.kept.clone());
        if let Some((w, _)) = own.last().or(refused.last()) { edit.name = w.name.clone(); }
        if others.iter().any(|(w, _)| w.name == edit.name) {
            edit.name = crate::files::free(&edit.name, &self.space_item_names(record, None)?);
            (over, after) = (vec![], None);
        }
        let (_, at) = self.space_item_queue(app, edit, over, bytes, after)?;
        for (w, _) in refused { self.upload_let_go(&w.kept)?; }
        Ok(at)
    }

    // what waits of an item, the oldest first, with what an app said of its own
    fn space_item_waits(&self, record: &str, thing: &str) -> Result<Vec<(super::waiting::Waiting, Option<Own>)>, String> {
        Ok(self.space_all()?.into_iter().filter(|w| w.record == record && w.namespace.as_deref() == Some(thing)).map(|w| { let own = self.beside(&w.kept).own; (w, own) }).collect())
    }

    // the names at the top of a space as known here, sent or not, without those
    // of the item `but`
    fn space_item_names(&self, record: &str, but: Option<&str>) -> Result<BTreeSet<String>, String> {
        let mut had: BTreeSet<String> = self.space_listed(record)?.into_iter().filter(|(t, _)| but != Some(t)).map(|(_, n)| n).collect();
        had.extend(self.space_all()?.into_iter().filter(|w| w.record == record && (but.is_none() || w.namespace.as_deref() != but)).map(|w| w.name));
        had.extend(had.iter().filter_map(|n| n.split_once('/')).map(|(top, _)| top.to_string()).collect::<Vec<_>>());
        Ok(had)
    }

    fn space_item_queue(&self, app: &str, edit: FileEdit, over: Vec<Key>, bytes: &[u8], after: Option<String>) -> Result<(String, u64), String> {
        let (record, name) = (edit.namespace.record.clone(), edit.name.clone());
        let out = (edit.namespace.thing.clone(), edit.time);
        self.queue_shared_own(Some(Own { app: app.into(), over }), None, &record, &name, &mut std::io::Cursor::new(bytes), Some(edit), after)?;
        self.shared_send();
        Ok(out)
    }

    /// What an app put into an item and the space refused is let go, with its
    /// row in Files; what the person saved there stays
    pub fn space_item_drop(&self, app: &str, record: &str, thing: &str) -> Result<(), String> {
        for (w, own) in self.space_item_waits(record, thing)? {
            if own.is_some_and(|o| o.app == app) && self.refused_why(&w.kept).is_some() { self.upload_let_go(&w.kept)?; }
        }
        Ok(())
    }

    /// What is known here of an item, asking nobody; of what waits, only what
    /// apps put there: the person's own saves are told in Files
    pub fn space_item(&self, record: &str, thing: &str) -> Result<Item, String> {
        let waiting: Vec<_> = self.space_item_waits(record, thing)?.into_iter().filter(|(_, o)| o.is_some()).map(|(w, _)| w).collect();
        let refused = waiting.iter().find_map(|w| self.refused_why(&w.kept));
        let files = self.space_last(record)?.map(|l| l.files).unwrap_or_default().into_iter().filter(|f| f.0 == thing && trashed(&f.1).is_none()).map(|f| (f.1, f.2, f.3)).collect();
        Ok(Item { files, waits: refused.is_none() && !waiting.is_empty(), refused })
    }

    /// Who can open what is put into a space, as last known here, and whether
    /// they can change it; `thing`: one item that is there. It is read again
    /// behind, and `app`'s page told of a change. Only a space never read here
    /// is asked for now
    pub fn space_people(&self, app: &'static str, record: &str, thing: Option<&str>) -> Result<Vec<(String, bool)>, String> {
        let known = match self.people_last(record) {
            Some(p) => {
                self.people_behind(app, record);
                p
            }
            None => self.people_read(record)?,
        };
        let all = thing.and_then(|t| known.items.get(t)).unwrap_or(&known.all);
        let me = self.username()?;
        if !all.iter().any(|(name, writes)| *name == me && *writes) { return Err(MAY_NOT.into()); }
        Ok(all.clone())
    }

    fn people_file(record: &str) -> Result<String, String> { Ok(format!("people-{}", space_file(record)?)) }

    fn people_last(&self, record: &str) -> Option<People> {
        let sealed = read_limited(&self.dir.join(LISTS).join(Self::people_file(record).ok()?), LIST_MOST).ok()?;
        let plain = Zeroizing::new(self.read_copy().ok()?.device_key().unseal(&sealed).ok()?);
        let p: People = serde_json::from_slice(&plain).ok()?;
        (p.account == self.account_key().ok()? && p.record == record).then_some(p)
    }

    /// Who a space's record lets in, kept for when nobody can be asked
    pub(super) fn people_keep(&self, record: &str, a: &Access, st: &commonty_accounts_worker::service::State) -> Result<People, String> {
        let account = self.account_key()?;
        let me = st.username(&account);
        let people = crate::given::people(a);
        let who = |at: Where| {
            let mut l: Vec<(String, bool)> = people.iter().filter(|k| allows(a, k, &at, Rung::Read))
                .map(|k| (st.username(k).unwrap_or_else(|| hex::encode(&k[..4])), allows(a, k, &at, Rung::Write))).collect();
            l.sort_by_key(|n| (Some(&n.0) != me.as_ref(), n.0.clone()));
            l
        };
        let all = who(Where::Service(Service::Files));
        let items = a.grants.iter().filter_map(|g| match g.at { Where::Thing(Service::Files, t) => Some(t), _ => None }).collect::<BTreeSet<_>>()
            .into_iter().map(|t| (hex::encode(t), who(Where::Thing(Service::Files, t)))).filter(|(_, l)| *l != all).collect();
        let p = People { account, record: record.into(), all, items };
        if self.people_last(record).as_ref() != Some(&p) {
            let plain = Zeroizing::new(serde_json::to_vec(&p).map_err(|e| e.to_string())?);
            let sealed = seal_to(&self.read_copy()?.device_key().seal_public(), &plain).map_err(|e| e.to_string())?;
            // it is told whether or not this disk keeps it
            if let Err(e) = atomic_write(&self.dir.join(LISTS), &Self::people_file(record)?, &sealed, None) { eprintln!("shared: who can read a space is not kept: {e}"); }
        }
        Ok(p)
    }

    fn people_read(&self, record: &str) -> Result<People, String> {
        let (users, account, st) = (self.users()?, self.account_key()?, self.fresh_state()?);
        let key = self.read_copy()?.device_key();
        match users.access_read(&commonty_accounts::users::hex32(record)?, &account, &Way(key)) {
            Ok(c) => self.people_keep(record, &c.access, &st),
            Err(e) => {
                // taken off: what is known here of its people is not theirs any more
                if not_theirs(&e) {
                    if let Err(e) = std::fs::remove_file(self.dir.join(LISTS).join(Self::people_file(record)?)) {
                        if e.kind() != std::io::ErrorKind::NotFound { eprintln!("shared: who can read a space is not removed: {e}"); }
                    }
                    return Err(MAY_NOT.into());
                }
                Err(e)
            }
        }
    }

    fn people_behind(&self, app: &'static str, record: &str) {
        let Some(s) = self.this_sitting() else { return };
        let of = format!("people {record}");
        if s.memory(|n: &mut super::waiting::Seen| n.reading.insert(of.clone())) != Some(true) { return; }
        let (d, record) = (self.clone(), record.to_string());
        std::thread::spawn(move || {
            let before = d.people_last(&record);
            if let Err(e) = d.people_read(&record) { eprintln!("shared: who can read a space, as last known: {e}"); }
            s.memory(|n: &mut super::waiting::Seen| n.reading.remove(&of));
            if d.people_last(&record) != before { d.tell_page(app); }
        });
    }

    // one that is at the top of the space already keeps its name, in whichever
    // item; the new one gets a number
    pub(super) fn space_item_named(&self, kept: &str, intent: &mut StreamIntent) -> Result<(), String> {
        let new = self.beside(kept).own.is_some_and(|o| o.over.is_empty());
        let Some(edit) = intent.edit.as_mut().filter(|e| new && intent.progress.is_none() && e.base.is_none()) else { return Ok(()) };
        // asked of the boxes, now that they answer; what waits here too
        let mine = edit.namespace.thing.clone();
        let mut had: BTreeSet<String> = self.shared_things(&intent.record)?.into_iter().filter(|t| t.namespace.as_ref() != Some(&mine)).map(|t| t.name).collect();
        had.extend(had.iter().filter_map(|n| n.split_once('/')).map(|(top, _)| top.to_string()).collect::<Vec<_>>());
        had.extend(self.space_item_names(&intent.record, Some(&mine))?);
        let free = crate::files::free(&edit.name, &had);
        if free != edit.name {
            (edit.name, intent.name) = (free.clone(), free);
            self.save_stream_intent(kept, intent)?;
        }
        Ok(())
    }

    /// Its app looks again: it is sent, or will not be
    pub(super) fn space_item_told(&self, own: Option<Own>) {
        // a page is told by the name it has in the program
        if let Some(app) = own.and_then(|o| commonty_app_core::apps::APPS.iter().find(|a| **a == o.app)) { self.tell_page(app); }
    }
}
