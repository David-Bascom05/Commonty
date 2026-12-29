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

/// Where an app's save goes, as it is about to be sent: its base, over what it
/// was made from, or none, beside whatever has its name by now
pub(super) fn base_of(content: &Content<'_>, own: &Own, edit: &FileEdit) -> Result<Option<Key>, String> {
    let there = content.mark(&edit.name)?;
    if there.is_none() || (edit.base.is_some() && edit.base == there) { return Ok(there); }
    if edit.base.is_some() || own.over.is_empty() { return Ok(None); }
    let sum: Key = Sha256::digest(content.get(&edit.name)?).into();
    Ok(own.over.contains(&sum).then_some(there).flatten())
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
    /// what somebody else made of it since stays, and this goes beside it. What
    /// waits here of the item goes first. When it was saved, later than any
    /// other of the item's
    pub fn space_item_again(&self, app: &'static str, record: &str, thing: &str, name: &str, over: Key, bytes: &[u8]) -> Result<u64, String> {
        self.may_write_space()?;
        let mut edit = FileEdit::new(Namespace { record: record.into(), service: "files".into(), thing: thing.into() }, name, &[], now())?;
        let waiting: Vec<_> = self.space_all()?.into_iter().filter(|w| w.record == record && w.namespace.as_deref() == Some(thing)).collect();
        // later than all that is known of it: its time tells it from them
        let known = self.space_item(record, thing)?.files.into_iter().map(|f| f.2).chain(waiting.iter().map(|w| w.time)).max();
        edit.time = edit.time.max(known.map_or(0, |t| t + 1));
        // one the space refused never goes: this one takes its place
        let (refused, waiting): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|w| self.refused_why(&w.kept).is_some());
        let mut over = vec![over];
        for w in &refused { over.extend(self.beside(&w.kept).own.into_iter().flat_map(|o| o.over)); }
        let after = waiting.last().map(|w| (w.kept.clone(), w.name.clone()));
        if let Some((_, name)) = &after { edit.name = name.clone(); }
        let (_, at) = self.space_item_queue(app, edit, over, bytes, after.map(|a| a.0))?;
        for w in refused { self.upload_let_go(&w.kept)?; }
        Ok(at)
    }

    fn space_item_queue(&self, app: &str, edit: FileEdit, over: Vec<Key>, bytes: &[u8], after: Option<String>) -> Result<(String, u64), String> {
        let (record, name) = (edit.namespace.record.clone(), edit.name.clone());
        let out = (edit.namespace.thing.clone(), edit.time);
        self.queue_shared_own(Some(Own { app: app.into(), over }), None, &record, &name, &mut std::io::Cursor::new(bytes), Some(edit), after)?;
        self.shared_send();
        Ok(out)
    }

    /// What the space refused of an item is let go, with its row in Files
    pub fn space_item_drop(&self, record: &str, thing: &str) -> Result<(), String> {
        let refused = self.space_all()?.into_iter().filter(|w| w.record == record && w.namespace.as_deref() == Some(thing) && self.refused_why(&w.kept).is_some());
        for w in refused { self.upload_let_go(&w.kept)?; }
        Ok(())
    }

    /// What is known here of an item, asking nobody
    pub fn space_item(&self, record: &str, thing: &str) -> Result<Item, String> {
        let waiting: Vec<_> = self.space_all()?.into_iter().filter(|w| w.record == record && w.namespace.as_deref() == Some(thing)).collect();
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
        let mine = Some(&edit.namespace.thing);
        let mut had: BTreeSet<String> = self.shared_things(&intent.record)?.into_iter().filter(|t| t.namespace.as_ref() != mine).map(|t| t.name).collect();
        had.extend(self.space_all()?.into_iter().filter(|w| w.record == intent.record && w.namespace.as_ref() != mine).map(|w| w.name));
        had.extend(had.iter().filter_map(|n| n.split_once('/')).map(|(top, _)| top.to_string()).collect::<Vec<_>>());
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
