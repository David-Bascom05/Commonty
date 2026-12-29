//! A shared space's files that were opened here, to open again with no
//! connection (shared-content.md, With no connection). Each stands sealed to
//! this device's key, and only as the space's list has it now: one that is
//! changed, deleted or no longer the person's to read goes the first time the
//! device hears of it, and none opens once the users service was not heard
//! about its space for `UNHEARD`.
use super::*;
use commonty_accounts_keys::content::trashed;
use commonty_app_core::commands::{View, VIEW_LIMIT};
use std::collections::{BTreeMap, BTreeSet};

const DIR: &str = "shared/opened";
const INDEX: &str = "index.sealed";
const COPY: &str = ".copy";
const INDEX_MOST: usize = 16 * 1024 * 1024;
const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;
/// How long a file opens without a word from the users service
const UNHEARD: u64 = 30 * DAY;
/// Of what was opened, the latest up to here
const KEPT_MOST: u64 = 64 * 1024 * 1024;
/// A space that was heard about this lately is not asked about again
const ASKED: u64 = 10 * 60;

/// One file as it was when it was opened
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Copy {
    pub(super) record: String,
    thing: String,
    name: String,
    mark: Key,
    // its sealed file here, which says nothing of its name
    file: String,
    opened: u64,
    bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Index {
    account: Key,
    // when the users service last said this person may read there
    heard: BTreeMap<String, u64>,
    // the latest time this device saw: a clock set back buys nothing
    latest: u64,
    copies: Vec<Copy>,
}

impl Index {
    fn new(account: Key) -> Self {
        Self { account, heard: BTreeMap::new(), latest: 0, copies: Vec::new() }
    }
    // whether what is of this space may be opened, unheard, at `at`
    fn stands(&self, record: &str, at: u64) -> bool {
        self.heard.get(record).is_some_and(|heard| at + DAY >= self.latest && self.latest.max(at) < heard + UNHEARD)
    }
    fn is_heard(&mut self, record: &str, at: u64) {
        self.heard.insert(record.into(), at);
        // heard now: this is the time, whatever a wrong clock said before
        self.latest = at;
    }
    fn keep(&mut self, copy: Copy) {
        self.copies.retain(|c| (&c.record, &c.thing, &c.name) != (&copy.record, &copy.thing, &copy.name));
        self.copies.push(copy);
        self.copies.sort_by_key(|c| c.opened);
        while self.copies.iter().map(|c| c.bytes).sum::<u64>() > KEPT_MOST {
            self.copies.remove(0);
        }
    }
    // the copies this space no longer has as they are, by its list
    fn only(&mut self, record: &str, there: &BTreeSet<(&str, &str, Key)>) {
        self.copies.retain(|c| c.record != record || there.contains(&(c.thing.as_str(), c.name.as_str(), c.mark)));
    }
    fn expire(&mut self, at: u64) {
        let gone: Vec<_> = self.heard.keys().filter(|r| !self.stands(r, at)).cloned().collect();
        self.heard.retain(|r, _| !gone.contains(r));
        let left: BTreeSet<_> = self.heard.keys().cloned().collect();
        self.copies.retain(|c| left.contains(&c.record));
        if self.copies.is_empty() {
            self.heard.clear();
        } else if at >= self.latest + HOUR {
            self.latest = at;
        }
    }
}

// one change of what is kept at a time
static OPENED: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Device {
    /// One sent file of a space by its item's id: as the space has it, and
    /// with no connection as it was when it was opened here
    pub(super) fn space_sent_view(&self, record: &str, name: &str, thing: Option<&str>) -> Result<View, String> {
        let Some(thing) = thing else { return self.shared_view(name, None) };
        let copy = || self.opened(record, thing, name, now());
        // the users service does not answer, and that is known: no wait for it
        if self.online.down().contains(&crate::online::USERS) {
            if let Some(v) = copy() { return Ok(v); }
        }
        let namespace = Namespace { record: record.into(), service: "files".into(), thing: thing.into() };
        namespace.parsed().map_err(|e| e.message())?;
        let read = self.with_shared(namespace, false, |content| {
            // in Trash it is no file of the space's to open
            let Some(entry) = content.entries().into_iter().find(|e| e.name == name && trashed(&e.name).is_none()) else { return Ok(None) };
            if entry.size > VIEW_LIMIT as u64 {
                return Ok(Some((View { name: name.into(), size: entry.size, text: None }, None)));
            }
            Ok(Some((commonty_app_core::commands::view(name, &content.get(name)?), content.mark(name)?)))
        });
        match read {
            Ok(Some((view, mark))) => {
                if let (Some(text), Some(mark)) = (&view.text, mark) {
                    // it is shown whether or not this disk keeps it
                    if let Err(e) = self.opened_keep(record, thing, name, mark, text, now()) {
                        eprintln!("shared: an opened file is not kept: {e}");
                    }
                }
                Ok(view)
            }
            Ok(None) => {
                self.opened_drop(|c| c.record == record && c.thing == thing && c.name == name);
                Err("no such shared file".into())
            }
            Err(e) if Users::unreachable(&e) => copy().ok_or(e),
            // the boxes did not answer, or the person may not read it: the
            // users service says which
            Err(e) => match self.shared_namespaces(record, commonty_accounts_core::access::Service::Files) {
                Ok(l) if l.iter().any(|n| n.thing == thing) => copy().ok_or(e),
                Ok(_) => {
                    self.opened_drop(|c| c.record == record && c.thing == thing);
                    Err(e)
                }
                Err(no) if Users::unreachable(&no) => copy().ok_or(e),
                Err(_) => {
                    if self.space_left(record) { self.opened_drop(|c| c.record == record); }
                    Err(e)
                }
            },
        }
    }

    fn opened_index(&self) -> Result<Index, String> {
        let account = self.account_key()?;
        let sealed = match read_limited(&self.dir.join(DIR).join(INDEX), INDEX_MOST) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Index::new(account)),
            Err(e) => return Err(e.to_string()),
        };
        let copy = self.read_copy()?;
        // a damaged one, or another account's: nothing of it opens
        let index = copy.device_key().unseal(&sealed).ok().map(Zeroizing::new).and_then(|p| serde_json::from_slice::<Index>(&p).ok());
        Ok(index.filter(|x| x.account == account).unwrap_or_else(|| Index::new(account)))
    }

    // every change goes through here: a file the index no longer has is off
    // the disk before this returns, and an error says it is not
    fn opened_change(&self, change: impl FnOnce(&mut Index)) -> Result<(), String> {
        let _one = OPENED.lock().unwrap_or_else(|e| e.into_inner());
        self.opened_change_held(change)
    }

    fn opened_change_held(&self, change: impl FnOnce(&mut Index)) -> Result<(), String> {
        let dir = self.dir.join(DIR);
        let was = self.opened_index()?;
        let mut now = was.clone();
        change(&mut now);
        if now != was {
            let plain = Zeroizing::new(serde_json::to_vec(&now).map_err(|e| e.to_string())?);
            let sealed = seal_to(&self.read_copy()?.device_key().seal_public(), &plain).map_err(|e| e.to_string())?;
            atomic_write(&dir, INDEX, &sealed, None).map_err(|e| e.to_string())?;
        }
        let left: BTreeSet<&str> = now.copies.iter().map(|c| c.file.as_str()).collect();
        let there = match std::fs::read_dir(&dir) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.to_string()),
        };
        for e in there {
            let e = e.map_err(|e| e.to_string())?;
            // storage writes through a folder of its own in here
            if e.file_name().to_str().is_none_or(|n| !n.ends_with(COPY) || left.contains(n)) { continue; }
            match std::fs::remove_file(e.path()) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("an opened file is not removed: {e}")),
                _ => {}
            }
        }
        Ok(())
    }

    fn opened_keep(&self, record: &str, thing: &str, name: &str, mark: Key, text: &str, at: u64) -> Result<(), String> {
        let _one = OPENED.lock().unwrap_or_else(|e| e.into_inner());
        let is = |c: &&Copy| (c.record.as_str(), c.thing.as_str(), c.name.as_str(), c.mark) == (record, thing, name, mark);
        let had = self.opened_index()?.copies.iter().find(is).map(|c| c.file.clone());
        let file = match had {
            Some(f) if self.dir.join(DIR).join(&f).is_file() => f,
            _ => {
                let sealed = seal_to(&self.read_copy()?.device_key().seal_public(), text.as_bytes()).map_err(|e| e.to_string())?;
                let file = format!("{}{COPY}", blake3::hash(&sealed).to_hex());
                atomic_write(&self.dir.join(DIR), &file, &sealed, None).map_err(|e| e.to_string())?;
                file
            }
        };
        self.opened_change_held(|x| {
            x.is_heard(record, at);
            x.keep(Copy { record: record.into(), thing: thing.into(), name: name.into(), mark, file, opened: at, bytes: text.len() as u64 });
        })
    }

    // as it was opened here, if it may still be shown and the space's list, as
    // it was last read, has that very version
    fn opened(&self, record: &str, thing: &str, name: &str, at: u64) -> Option<View> {
        let open = || -> Result<Option<View>, String> {
            self.opened_change(|x| x.expire(at))?;
            let index = self.opened_index()?;
            let Some(c) = index.copies.iter().find(|c| (c.record.as_str(), c.thing.as_str(), c.name.as_str()) == (record, thing, name)) else { return Ok(None) };
            if !self.space_has(record, thing, name, &c.mark)? { return Ok(None); }
            let sealed = read_limited(&self.dir.join(DIR).join(&c.file), VIEW_LIMIT + 4096).map_err(|e| e.to_string())?;
            let plain = Zeroizing::new(self.read_copy()?.device_key().unseal(&sealed).map_err(|e| e.to_string())?);
            Ok(Some(commonty_app_core::commands::view(name, &plain)))
        };
        open().unwrap_or_else(|e| {
            eprintln!("shared: an opened file cannot be read here: {e}");
            None
        })
    }

    /// The space was read just now: this is what the person may read of it
    pub(super) fn opened_only(&self, record: &str, there: &BTreeSet<(&str, &str, Key)>) {
        let done = self.opened_change(|x| {
            if x.copies.iter().any(|c| c.record == record) {
                x.is_heard(record, now());
                x.only(record, there);
            }
        });
        if let Err(e) = done { eprintln!("shared: {e}"); }
    }

    /// What is no longer the person's to read, or not there: off the disk
    pub(super) fn opened_drop(&self, gone: impl Fn(&Copy) -> bool) {
        if let Err(e) = self.opened_change(|x| x.copies.retain(|c| !gone(c))) { eprintln!("shared: {e}"); }
    }

    /// Every space with a file opened here is asked about again, the one on
    /// the screen or not, and what is past its time goes
    pub(crate) fn opened_look(&self) {
        let at = now();
        let look = || -> Result<Vec<String>, String> {
            self.opened_change(|x| x.expire(at))?;
            let x = self.opened_index()?;
            Ok(x.heard.iter().filter(|(r, heard)| at >= *heard + ASKED && x.copies.iter().any(|c| c.record == **r)).map(|(r, _)| r.clone()).collect())
        };
        match look() {
            Ok(due) => due.iter().for_each(|r| self.space_read_behind(r)),
            Err(e) => eprintln!("shared: what was opened is not looked at: {e}"),
        }
    }

    /// This device left the account: nothing that was opened stays
    pub(crate) fn opened_forget(&self) {
        let _one = OPENED.lock().unwrap_or_else(|e| e.into_inner());
        match std::fs::remove_dir_all(self.dir.join(DIR)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => eprintln!("shared: opened files are not removed: {e}"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(record: &str, name: &str, mark: u8, opened: u64, bytes: u64) -> Copy {
        Copy { record: record.into(), thing: "t".into(), name: name.into(), mark: [mark; 32], file: format!("{name}{mark}"), opened, bytes }
    }
    fn names(x: &Index) -> Vec<&str> {
        x.copies.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn nothing_opens_after_thirty_days_unheard_nor_with_the_clock_set_back() {
        let t = 1_000 * DAY;
        let mut x = Index::new([1; 32]);
        assert!(!x.stands("r", t), "never heard");
        x.is_heard("r", t);
        x.is_heard("s", t);
        x.keep(copy("r", "a", 1, t, 1));
        assert!(x.stands("r", t + 30 * DAY - 1));
        assert!(!x.stands("r", t + 30 * DAY));
        // the twenty-ninth day was seen: the clock set back opens nothing,
        // and the days before it still count
        x.expire(t + 29 * DAY);
        assert_eq!(names(&x), ["a"]);
        assert!(!x.stands("r", t));
        assert!(x.stands("r", t + 29 * DAY));
        // heard again, it is another thirty
        x.is_heard("r", t + 29 * DAY);
        x.expire(t + 31 * DAY);
        assert_eq!((names(&x), x.heard.len()), (vec!["a"], 1), "the other space's time was over");
        x.expire(t + 59 * DAY);
        assert!(x.copies.is_empty() && x.heard.is_empty());
    }

    #[test]
    fn only_the_very_version_the_space_has_stays() {
        let mut x = Index::new([1; 32]);
        for c in [copy("r", "same", 1, 1, 1), copy("r", "changed", 1, 2, 1), copy("r", "deleted", 1, 3, 1), copy("s", "other", 1, 4, 1)] { x.keep(c); }
        x.only("r", &[("t", "same", [1; 32]), ("t", "changed", [2; 32])].into());
        assert_eq!(names(&x), ["same", "other"]);
        // the same name in another item is another file
        x.only("r", &[("u", "same", [1; 32])].into());
        assert_eq!(names(&x), ["other"]);
    }

    #[cfg(unix)]
    #[test]
    fn nothing_opened_stays_once_the_device_left_the_account() {
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::testing::alone(tmp.path());
        let dir = d.dir.join(DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.copy"), b"sealed").unwrap();
        d.left();
        assert!(!dir.exists());
        d.opened_forget();
    }

    #[test]
    fn what_was_opened_stays_within_its_limit() {
        let mut x = Index::new([1; 32]);
        for i in 0..5u8 { x.keep(copy("r", &format!("{i}"), i, i.into(), KEPT_MOST / 4)); }
        assert_eq!(names(&x), ["1", "2", "3", "4"]);
        // opened again it is the latest, once
        x.keep(copy("r", "1", 1, 9, KEPT_MOST / 4));
        assert_eq!(names(&x), ["2", "3", "4", "1"]);
    }
}
