//! The messages a person opened, kept on this device so that they open again
//! with no box in reach (docs/design/email.md, Opened mail on the device). A
//! cache and nothing else: every message in it is in storage too, or still
//! with the mail service, and nothing here is synced or fetched for it. It is
//! written behind the window, and one that cannot be written or read is as
//! one that was never here.
use crate::lists;
use crate::mail::last_list;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_mail::index::Entry;
use commonty_storage::boxes::{atomic_write, disk_space};
use commonty_storage::crypto;
use commonty_storage::keys::{key_in, Key};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;
use zeroize::Zeroizing;

/// at most this much on a device, and a tenth of what its disk has free
const MOST: u64 = 500 << 20;
/// a larger message is not kept
const ONE: usize = 50 << 20;

/// in the app's folder, with the account after it
const FOLDER: &str = "mail-opened-";
const KEY: &str = "key.sealed";
const SEALED: &[u8] = b"commonty mail opened 1: ";

#[derive(Clone)]
struct Shelf {
    dir: PathBuf,
    key: Arc<Zeroizing<Key>>,
}

#[derive(Default)]
struct Opened {
    shelf: Option<Option<Shelf>>,
    // how often it was cleared: what was being written then goes too
    cleared: u64,
}

impl OfSitting for Opened {
    const APP: &'static str = "mail";
}

/// Where they are
pub(crate) fn folder(d: &Device, account: &Key) -> PathBuf {
    d.dir.join(format!("{FOLDER}{}", hex::encode(account)))
}

fn shelf(d: &Device) -> Option<Shelf> {
    let account = d.account_key().ok()?;
    let c = d.read_copy().ok()?;
    // a removed device's key opens nothing, and nothing is kept there again
    if c.is_revoked() {
        return None;
    }
    let key = c.device_key();
    d.this_sitting()?.memory(|o: &mut Opened| {
        o.shelf.get_or_insert_with(|| {
            let dir = folder(d, &account);
            let key = || {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                key_in(&dir, key.as_ref()).map_err(|e| e.to_string())
            };
            // signed in again, this device has another key and never opens
            // what is under the one before
            key().or_else(|_| std::fs::remove_dir_all(&dir).map_err(|e| e.to_string()).and_then(|()| key()))
                .inspect_err(|e| eprintln!("mail: opened messages are not kept here: {e}"))
                .ok()
                // what an app that ended was writing
                .inspect(|_| drop(std::fs::remove_dir_all(dir.join("tmp"))))
                .map(|k| Shelf { dir, key: Arc::new(k) })
        }).clone()
    })?
}

fn cleared(s: &Sitting) -> Option<u64> {
    s.memory(|o: &mut Opened| o.cleared)
}

impl Shelf {
    // says nothing of the message to whoever has no key
    fn name(&self, e: &Entry) -> String {
        blake3::keyed_hash(&self.key, format!("{}.{}", e.id, e.hash).as_bytes()).to_hex().to_string()
    }

    fn bound(e: &Entry) -> Vec<u8> {
        [SEALED, e.id.as_bytes()].concat()
    }

    // the messages in it: name, size, when it was last opened
    fn all(&self) -> std::io::Result<Vec<(String, u64, SystemTime)>> {
        let dir = match std::fs::read_dir(&self.dir) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
            dir => dir?,
        };
        let mut all = vec![];
        for e in dir {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            if name.len() != 64 {
                continue;
            }
            match e.metadata() {
                Ok(m) => all.push((name, m.len(), m.modified()?)),
                // let go meanwhile
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(all)
    }

    fn drop(&self, name: &str) {
        match std::fs::remove_file(self.dir.join(name)) {
            Err(e) if e.kind() != ErrorKind::NotFound => eprintln!("mail: an opened message still kept: {e}"),
            _ => {}
        }
    }

    fn get(&self, e: &Entry) -> Option<Vec<u8>> {
        let name = self.name(e);
        // asked once: a box has it too, and nobody waits for this disk
        let sealed = match std::fs::read(self.dir.join(&name)) {
            Ok(sealed) => sealed,
            Err(e) => {
                if e.kind() != ErrorKind::NotFound {
                    eprintln!("mail: an opened message kept here cannot be read: {e}");
                }
                return None;
            }
        };
        let raw = crypto::open(&self.key, &Self::bound(e), &sealed).ok().filter(|raw| blake3::hash(raw).to_hex().as_str() == e.hash);
        if raw.is_none() {
            eprintln!("mail: an opened message kept here is damaged, and let go");
            self.drop(&name);
        }
        raw
    }

    // `most` bytes in all, the one opened longest ago goes first
    fn put(&self, e: &Entry, raw: &[u8], most: u64) -> Result<(), String> {
        let name = self.name(e);
        let at = self.dir.join(&name);
        // here already: opened now
        if let Ok(f) = OpenOptions::new().write(true).open(&at) {
            f.set_modified(SystemTime::now()).map_err(|e| e.to_string())?;
            return self.trim(most, 0);
        }
        let need = (raw.len() + crypto::OVERHEAD) as u64;
        if raw.len() > ONE || need > most {
            return Ok(());
        }
        self.trim(most, need)?;
        // this device was removed: nothing brings its folder back
        if !self.dir.join(KEY).exists() {
            return Ok(());
        }
        let sealed = crypto::seal(&self.key, &Self::bound(e), raw).map_err(|e| e.to_string())?;
        atomic_write(&self.dir, &name, &sealed, None).map_err(|e| e.to_string())?;
        // (two at once each made room for one)
        self.trim(most, 0)
    }

    fn trim(&self, most: u64, need: u64) -> Result<(), String> {
        let mut all = self.all().map_err(|e| e.to_string())?;
        let mut has: u64 = all.iter().map(|a| a.1).sum();
        all.sort_by_key(|a| a.2);
        for (name, size, _) in all {
            if has + need <= most {
                break;
            }
            self.drop(&name);
            has -= size;
        }
        Ok(())
    }

    fn most(&self) -> u64 {
        // a disk that does not say has room for none
        disk_space(&self.dir).map_or(0, |(free, _)| (free / 10).min(MOST))
    }

    fn clear(&self) -> Result<(), String> {
        for (name, ..) in self.all().map_err(|e| e.to_string())? {
            match std::fs::remove_file(self.dir.join(name)) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            }
        }
        Ok(())
    }
}

/// A message opened before, whole as it was taken in
pub(crate) fn get(d: &Device, e: &Entry) -> Option<Vec<u8>> {
    if e.spam == Some(true) {
        return None;
    }
    shelf(d)?.get(e)
}

/// The person opened it: here from now on, behind the window
pub(crate) fn keep(d: &Device, e: &Entry, raw: Vec<u8>) {
    if e.spam == Some(true) || raw.len() > ONE {
        return;
    }
    let e = e.clone();
    d.behind("mail", move |s| {
        let d = s.device();
        let (Some(shelf), Some(before)) = (shelf(d), cleared(s)) else { return };
        if let Err(e) = shelf.put(&e, &raw, shelf.most()) {
            eprintln!("mail: an opened message is not kept here: {e}");
        }
        // cleared, or no longer this account's device, while it was written
        if !shelf.dir.join(KEY).exists() {
            let _ = std::fs::remove_dir_all(&shelf.dir);
        } else if cleared(s).is_some_and(|now| now != before) {
            shelf.drop(&shelf.name(&e));
        }
        // or marked as spam, or deleted
        if let Err(e) = tidy(d, &shelf) {
            eprintln!("mail: opened messages are looked through later: {e}");
        }
    });
}

/// Behind the window: the copies of messages that are spam now, are deleted
/// or are in no list go
pub(crate) fn look(d: &Device) {
    d.behind("mail", |s| {
        let d = s.device();
        if let Some(Err(e)) = shelf(d).map(|shelf| tidy(d, &shelf)) {
            eprintln!("mail: opened messages are looked through later: {e}");
        }
    });
}

/// Marked as spam: not kept any longer
pub(crate) fn marked(d: &Device, spam: Option<bool>) {
    if spam == Some(true) {
        look(d);
    }
}

fn tidy(d: &Device, shelf: &Shelf) -> Result<(), String> {
    let kept = shelf.all().map_err(|e| e.to_string())?;
    if kept.is_empty() {
        return Ok(());
    }
    let (index, behind) = lists::here(d, &last_list(d, &d.account_key()?))?;
    // a part of the list is not here yet: what it lacks may be there
    if behind {
        return Ok(());
    }
    let c = d.read_copy()?;
    let of: BTreeMap<String, &Entry> = index.all().into_iter().map(|e| (shelf.name(e), e)).collect();
    for (name, ..) in kept {
        if of.get(&name).is_none_or(|e| e.spam == Some(true) || lists::gone(&c, e)) {
            shelf.drop(&name);
        }
    }
    Ok(())
}

/// What the opened messages take on this device, in bytes
pub(crate) fn size(d: &Device) -> Result<u64, String> {
    let Some(shelf) = shelf(d) else { return Ok(0) };
    Ok(shelf.all().map_err(|e| e.to_string())?.iter().map(|a| a.1).sum())
}

/// The person cleared them
pub(crate) fn clear(d: &Device) -> Result<(), String> {
    let (Some(s), Some(shelf)) = (d.this_sitting(), shelf(d)) else { return Ok(()) };
    s.memory(|o: &mut Opened| o.cleared += 1);
    shelf.clear()
}

/// This device is no longer the account's: they go, and their key first
pub(crate) fn remove(d: &Device) {
    let all = || -> std::io::Result<()> {
        for e in std::fs::read_dir(&d.dir)? {
            let e = e?;
            if e.file_name().to_string_lossy().starts_with(FOLDER) {
                let _ = std::fs::remove_file(e.path().join(KEY));
                std::fs::remove_dir_all(e.path())?;
            }
        }
        Ok(())
    };
    if let Err(e) = all() {
        eprintln!("mail: the opened messages not removed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::tests::{devices, raw, take};
    use std::time::Duration;

    // `n` messages of one size on a shelf, the first opened longest ago
    fn filled(n: u32) -> (tempfile::TempDir, tempfile::TempDir, Shelf, Vec<Entry>, u64) {
        let (dir, mut c) = devices(1);
        let at = tempfile::tempdir().unwrap();
        let key = key_in(at.path(), c[0].device_key().as_ref()).unwrap();
        let shelf = Shelf { dir: at.path().into(), key: Arc::new(key) };
        let all: Vec<Entry> = (1..=n).map(|n| take(&mut c[0], n)).collect();
        for (i, e) in all.iter().enumerate() {
            shelf.put(e, &raw(i as u32 + 1), MOST).unwrap();
            let f = OpenOptions::new().write(true).open(shelf.dir.join(shelf.name(e))).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_secs(1000 - i as u64)).unwrap();
        }
        let one = raw(1).len() as u64 + crypto::OVERHEAD as u64;
        (dir, at, shelf, all, one)
    }

    #[test]
    fn full_the_one_opened_longest_ago_goes_first() {
        let (_c, _at, shelf, all, one) = filled(4);
        let here = || all.iter().map(|e| shelf.get(e).is_some()).collect::<Vec<_>>();
        assert_eq!(here(), [true; 4]);
        // the first is opened again, then a new one comes: there is room for four
        shelf.put(&all[0], &raw(1), 4 * one).unwrap();
        let new = Entry { id: "f".repeat(32), ..all[0].clone() };
        shelf.put(&new, &raw(1), 4 * one).unwrap();
        assert_eq!((here(), shelf.get(&new).is_some()), (vec![true, false, true, true], true));
        // less room than one takes: nothing goes for it
        shelf.put(&Entry { id: "e".repeat(32), ..new.clone() }, &raw(1), one - 1).unwrap();
        assert_eq!(here(), [true, false, true, true]);
        // a larger one than is kept
        let big = vec![7; ONE + 1];
        let e = Entry { hash: blake3::hash(&big).to_hex().to_string(), ..new };
        shelf.put(&e, &big, MOST).unwrap();
        assert!(shelf.get(&e).is_none());
        // the disk has little left now
        shelf.trim(one, 0).unwrap();
        assert_eq!(shelf.all().unwrap().len(), 1);
    }

    #[test]
    fn a_damaged_one_or_another_messages_is_let_go() {
        let (_c, _at, shelf, all, _) = filled(4);
        let at = |i: usize| shelf.dir.join(shelf.name(&all[i]));
        let sealed = std::fs::read(at(0)).unwrap();
        assert!(!sealed.windows(4).any(|w| w == b"body"));
        std::fs::write(at(0), &sealed[..sealed.len() - 1]).unwrap();
        std::fs::write(at(1), b"").unwrap();
        // one put in the place of another
        std::fs::copy(at(3), at(2)).unwrap();
        for (i, e) in all[..3].iter().enumerate() {
            assert!(shelf.get(e).is_none(), "{i}");
            assert!(!at(i).exists(), "{i}");
        }
        assert_eq!(shelf.get(&all[3]), Some(raw(4)));
    }
}
