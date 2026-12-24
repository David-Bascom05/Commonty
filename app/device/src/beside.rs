//! A change to a file, made whatever the client is doing. With the client at
//! home it goes into it, as ever. With the client away (a sync, an upload, a
//! call that borrowed it) nothing is waited for: the file is read from what
//! this device holds, the change is kept here, sealed (storage's inbox.rs),
//! every read shows it at once, and the client takes it in when it is back.
use crate::device::{now, Device};
use commonty_storage::client::Client;
use commonty_storage::inbox::{self, Change};
use commonty_storage::merged::{self, Join};
use commonty_storage::VersionId;
use std::sync::Arc;

// what a change was made from: the path's version and the conflict copies
// it takes in (storage's `Change`)
type From = (Option<VersionId>, Vec<VersionId>);

/// A file as it waits to be taken in
#[derive(Clone)]
pub struct Pending {
    /// none: deleted
    pub data: Option<Arc<Vec<u8>>>,
    // none: saved whole, with no version named
    from: Option<From>,
    // its inbox item, which tells one state of the file from another
    item: String,
}

impl Pending {
    /// A file saved whole into the inbox (`Device::save_file`)
    pub fn saved(data: Vec<u8>, item: String) -> Pending {
        Pending { data: Some(Arc::new(data)), from: None, item }
    }

    /// Stands for the version in a list of files, until there is one
    pub fn stamp(&self) -> String {
        format!("here.{}", self.item)
    }
}

// a change worked out from the read copy and on what waits
type Away<'a> = dyn FnMut(&Client, Option<&Pending>) -> Result<Made, String> + 'a;

// what a change makes of a file
enum Made {
    Nothing,
    Bytes(Vec<u8>, Option<From>),
    Gone,
}

fn missing(name: &str) -> String {
    commonty_storage::Error::NotFound(name.to_string()).to_string()
}

impl Device {
    /// `bytes` as the file `name`, without waiting for the client
    pub(crate) fn put_beside(&self, by: Option<&'static str>, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.change_beside(by, name, &mut |c| c.put(name, bytes).map(drop).map_err(|e| e.to_string()), &mut |_, _| Ok(Made::Bytes(bytes.to_vec(), None)))
    }

    /// The file `name` deleted, without waiting for the client
    pub(crate) fn delete_beside(&self, by: Option<&'static str>, name: &str) -> Result<(), String> {
        self.change_beside(by, name, &mut |c| c.delete(name).map_err(|e| e.to_string()), &mut |view, seen| {
            let there = match seen {
                Some(p) => p.data.is_some(),
                None => !view.heads_of(name).is_empty(),
            };
            if there { Ok(Made::Gone) } else { Err(missing(name)) }
        })
    }

    /// One record every device writes, read, changed and written (storage's
    /// merged.rs) without waiting for the client: the record as it then is
    pub(crate) fn update_beside(&self, by: Option<&'static str>, name: &str, join: Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        let change = std::cell::RefCell::new(change);
        let out = std::cell::RefCell::new(None);
        self.change_beside(
            by,
            name,
            &mut |c| {
                *out.borrow_mut() = merged::update(c, name, join, &mut **change.borrow_mut())?;
                // on the disk before the call returns
                c.save().map_err(|e| e.to_string())
            },
            &mut |view, seen| {
                let mut change = change.borrow_mut();
                let (value, made) = match seen {
                    Some(p) => {
                        let now = p.data.as_ref().map(|d| d.as_slice());
                        let new = change(now)?.filter(|new| now != Some(new.as_slice()));
                        let made = new.clone().map_or(Made::Nothing, |n| Made::Bytes(n, None));
                        (new.or_else(|| now.map(<[u8]>::to_vec)), made)
                    }
                    None => {
                        let p = merged::propose(view, name, join, &mut **change)?;
                        let made = match (p.write, &p.value) {
                            (true, Some(v)) => Made::Bytes(v.clone(), Some((p.base, p.over))),
                            _ => Made::Nothing,
                        };
                        (p.value, made)
                    }
                };
                *out.borrow_mut() = value;
                Ok(made)
            },
        )?;
        Ok(out.into_inner())
    }

    // `home`: with the client. `away`: on the read copy and on what waits
    fn change_beside(
        &self,
        by: Option<&'static str>,
        name: &str,
        home: &mut dyn FnMut(&mut Client) -> Result<(), String>,
        away: &mut Away,
    ) -> Result<(), String> {
        loop {
            {
                let mut inner = self.unlocked_inner()?;
                let epoch = inner.lock.epoch();
                if let Some(c) = inner.client.as_mut() {
                    let done = home(c);
                    self.views.changed(c, epoch);
                    c.changed_in.clear();
                    drop(inner);
                    self.changed_here(by, [name].iter());
                    return done;
                }
                if !inner.is_away() {
                    return Err("locked".into());
                }
                if !self.may_change() {
                    return Err("this device may read your files but not change them now".into());
                }
            }
            // no state held from here: a read may ask a box
            let view = self.read_copy()?;
            let seen = self.views.pending(name);
            let (data, from) = match away(&view, seen.as_ref())? {
                Made::Nothing => return Ok(()),
                Made::Bytes(b, from) => (Some(b), from),
                Made::Gone => (None, None),
            };
            // made from what the change it takes the place of was made from,
            // else from the file as this device holds it
            let (base, over) = from
                .or_else(|| seen.as_ref().and_then(|p| p.from.clone()))
                .unwrap_or_else(|| (view.heads_of(name).first().map(|v| v.id), vec![]));
            let change = Change { path: name.to_string(), data, base, over };
            if self.keep_beside(&change, seen.as_ref())? {
                self.changed_here(by, [name].iter());
                return Ok(());
            }
            // the client came home, or the file changed, meanwhile: again
        }
    }

    // Kept, with the state held so the client cannot come home past it: false
    // if it has, or if what waits under the name is not what was built on
    fn keep_beside(&self, change: &Change, seen: Option<&Pending>) -> Result<bool, String> {
        let inner = self.unlocked_inner()?;
        if inner.client.is_some() || self.views.pending(&change.path).map(|p| p.item) != seen.map(|p| p.item.clone()) {
            return Ok(false);
        }
        let dir = self.storage_dir();
        let saved = inbox::save_change(&dir, change, now()).map_err(|e| e.to_string());
        self.note_unread();
        let item = saved?;
        if let Some(p) = seen {
            inbox::remove(&dir, &p.item).map_err(|e| e.to_string())?;
        }
        let data = change.data.clone().map(Arc::new);
        self.views.keep(&change.path, Pending { data, from: Some((change.base, change.over.clone())), item });
        Ok(true)
    }

    /// The files under `prefix` with the stamp of each, what waits to be taken
    /// in among them
    pub(crate) fn files_under(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        let waiting = self.views.pending_under(prefix);
        let mut files: std::collections::BTreeMap<String, String> = self.with_client(|c| {
            Ok(c.list().into_iter().filter(|l| l.name.starts_with(prefix)).map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect())
        })?;
        for (name, p) in waiting {
            match p.data {
                Some(_) => files.insert(name, p.stamp()),
                None => files.remove(&name),
            };
        }
        Ok(files.into_iter().collect())
    }
}
