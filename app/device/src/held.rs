//! Files a person adds while a sync, or another change, has the storage
//! (docs/design/layers-saving.md, Files): on this device's disk, whole (kept.rs)
//! and sealed to the account as saves are, so it outlives this device's key
//! (Forgot PIN), when `Saves::add_file` returns; listed and read from there like
//! any other, and in storage as soon as it is free. What storage is free for
//! goes into it at once and is never written twice
use crate::device::Device;
use crate::kept::{KeptFiles, Opens};
use crate::saves::Saves;
use crate::sitting::Sitting;
use commonty_storage::keys::Ring;
use commonty_storage::Error;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

const FOLDER: &str = "held";
// of the disk, left free when a file is kept here: it is there twice while it
// goes into storage
const LEAVE: u64 = 1 << 30;

fn id(name: &str) -> Option<String> {
    Some(hex::encode(&blake3::hash(name.as_bytes()).as_bytes()[..16]))
}

/// What became of a file added
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Storage,
    /// kept on this device, and on its way into storage
    Here,
}

// what of this sitting has left the folder for storage: a list of storage's
// made before that has none of it. And whether they are on their way now
#[derive(Default)]
struct Left {
    names: BTreeSet<String>,
    going: bool,
    // one was added since the last look at the folder
    more: bool,
    // files that wait for storage, with no room to keep them here meanwhile
    no_room: usize,
}

// what was sealed to the account, by whichever of its keys was the newest then
struct Account(Ring);

impl Opens for Account {
    fn opens(&self, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        let none = Err(Error::Tampered("not sealed to this account"));
        self.0.gens.values().rev().map(|g| g.inbox_open(sealed)).find(Result::is_ok).unwrap_or(none)
    }
}

fn account(d: &Device) -> Result<Account, String> {
    Ok(Account(d.read_copy()?.ring().clone()))
}

pub(crate) fn of(d: &Device, app: &'static str) -> KeptFiles {
    KeptFiles { app, dir: d.dir.join(FOLDER).join(app), id }
}

// the whole ones there are
fn whole(k: &KeptFiles) -> Result<Vec<PathBuf>, String> {
    Ok(k.list().map_err(|e| format!("the files kept here cannot be listed: {e}"))?.into_iter().filter(|f| f.extension().is_none()).collect())
}

/// Those of an app go into storage behind the window, one after the other, each
/// in short steps, so that nothing waits for them (`Device::take_file`)
pub(crate) fn give_soon(d: &Device, app: &'static str) {
    if whole(&of(d, app)).is_ok_and(|f| f.is_empty()) {
        return;
    }
    let first = |l: &mut Left| {
        l.more = true;
        !std::mem::replace(&mut l.going, true)
    };
    let Some(s) = d.this_sitting() else { return };
    if s.memory_of(app, first) == Some(true) && !d.behind(app, move |s: &Sitting| give(s, app)) {
        s.memory_of(app, |l: &mut Left| l.going = false);
    }
}

/// What an app that ended left goes on, once the device is unlocked, and what
/// could not go is tried again after each sync
pub(crate) fn give_all(d: &Device) {
    let Ok(apps) = std::fs::read_dir(d.dir.join(FOLDER)) else { return };
    for app in apps.flatten() {
        if let Some(app) = app.file_name().to_str().and_then(crate::hooks::registered) {
            of(d, app).tidy();
            give_soon(d, app);
        }
    }
}

/// Whether any app's still is on its way into storage
pub(crate) fn waits(d: &Device) -> bool {
    let apps = std::fs::read_dir(d.dir.join(FOLDER)).into_iter().flatten().flatten();
    let mut apps = apps.filter_map(|a| crate::hooks::registered(a.file_name().to_str()?));
    // one that does not open (another account's) never goes, so is not waited for
    apps.any(|app| {
        let k = of(d, app);
        whole(&k).is_ok_and(|f| f.iter().filter_map(|f| f.file_name()?.to_str()).any(|f| account(d).and_then(|a| k.name_of(f, a)).is_ok()))
    })
}

fn give(s: &Sitting, app: &'static str) {
    while s.now() && s.memory_of(app, |l: &mut Left| std::mem::take(&mut l.more)) == Some(true) {
        if let Err(e) = give_once(s, app) {
            eprintln!("{app}: a file is kept here, tried again after the next sync: {e}");
        }
    }
    let again = s.memory_of(app, |l: &mut Left| {
        l.going = false;
        l.more
    });
    // one added just as this ended
    if again == Some(true) {
        give_soon(s.device(), app);
    }
}

// each of them; the first error, after trying all
fn give_once(s: &Sitting, app: &'static str) -> Result<(), String> {
    let (d, k) = (s.device(), of(s.device(), app));
    let mut done = Ok(());
    for file in whole(&k)? {
        if !s.now() {
            return Err("locked".into());
        }
        let one = || -> Result<(), String> {
            let Some(name) = file.file_name().and_then(|f| f.to_str()).map(|f| k.name_of(f, account(d)?)).transpose()? else { return Ok(()) };
            // in storage already, where the app ended before it left the folder
            if d.read_copy()?.resolve(&name).is_err() {
                let Some(mut from) = k.open(&name, account(d)?)? else { return Ok(()) };
                d.by(app).take_file(&name, &mut from)?;
            }
            // reads that begin now find it there
            d.read_copy()?.resolve(&name).map_err(|e| e.to_string())?;
            crate::plans::changed(&d.dir, &name);
            s.memory_of(app, |l: &mut Left| l.names.insert(name.clone()));
            // the person let it go while it went in; never taken for that: a lock,
            // or a folder set aside by a sign-in again
            if !taken_out(&file)? && s.now() {
                d.saves(app).delete(&name)?;
            }
            Ok(())
        };
        done = done.and(one());
    }
    done
}

// A kept file storage has now goes from here. No: a person let it go before. An
// error where that is not known, as its folder is gone or cannot be looked at
fn taken_out(file: &Path) -> Result<bool, String> {
    let error = |e: std::io::Error| format!("a file kept here, in storage now, did not go: {e}");
    match std::fs::remove_file(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let folder = file.parent().ok_or("a file in no folder")?;
            std::fs::read_dir(folder).map(|_| false).map_err(error)
        }
        done => done.map(|()| true).map_err(error),
    }
}

impl Device {
    /// Whether a file of `size` fits here twice, as it does while it goes from
    /// where it is kept into storage. Unknown: it is tried
    pub fn room_twice(&self, size: u64) -> bool {
        commonty_storage::boxes::disk_space(&self.dir).map_or(true, |(free, _)| size.saturating_mul(2).saturating_add(LEAVE) <= free)
    }
}

// kept, and not on its way yet: as an app that ended then leaves it
pub(crate) fn keep(d: &Device, app: &'static str, name: &str, from: &mut dyn Read) -> Result<u64, String> {
    of(d, app).keep(&d.read_copy()?.ring().current().1.inbox_public(), name, from)
}

impl Saves {
    /// A file of the app's under a new name, however large, added by a person:
    /// never waiting for a sync. `size`: as far as it is known. Where it is
    /// when this returns; either way it is listed (`overlay`) and read
    /// (`range`) from then on, also after the app ended
    pub fn add_file(&self, name: &str, size: Option<u64>, from: &mut dyn Read) -> Result<Where, String> {
        let (d, app) = (self.device(), self.app());
        self.owns(name)?;
        let Some(rest) = d.take_file_now(app, name, from)? else { return Ok(Where::Storage) };
        let c = d.read_copy()?;
        let mut from = rest.reader(&c).chain(from);
        // too full to hold it twice: it waits for storage, which says the same
        // when there is no room for it once either. Nor is a file kept here in
        // the place of one there is
        if c.resolve(name).is_ok() || size.is_some_and(|size| !d.room_twice(size)) {
            return self.without_room(|| d.by(app).take_file(name, &mut from)).map(|()| Where::Storage);
        }
        keep(d, app, name, &mut from)?;
        give_soon(d, app);
        Ok(Where::Here)
    }

    /// These files on the boxes, for others to read (sharing): what was added
    /// just now goes there first. Waits for a sync and the boxes, `most` in
    /// all. One that is not there yet is no error of this; whoever reads it says so
    pub fn on_boxes(&self, names: &[String], most: std::time::Duration) -> Result<(), String> {
        let (d, end) = (self.device(), std::time::Instant::now() + most);
        let k = of(d, self.app());
        while names.iter().any(|n| k.at(n).is_some()) {
            if std::time::Instant::now() >= end || d.this_sitting().is_none() {
                return Err("still being saved on this device. Try again in a moment".into());
            }
            give_soon(d, self.app());
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let waits = d.with_client(|c| Ok(names.iter().any(|n| matches!(c.keyed_file(n), Err(commonty_storage::Error::NotUploaded(_))))))?;
        if !waits {
            return Ok(());
        }
        if d.uploading() {
            return d.send_now(end.saturating_duration_since(std::time::Instant::now()));
        }
        let writes = d.with_client(|c| Ok(c.writes()))?;
        d.send_round(&writes, &mut None).map(drop)
    }

    /// `f` adds a file that is not kept here, for want of room (`room_twice`)
    pub fn without_room<T>(&self, f: impl FnOnce() -> T) -> T {
        let count = |by: fn(usize) -> usize| self.device().this_sitting().and_then(|s| s.memory_of(self.app(), |l: &mut Left| l.no_room = by(l.no_room)));
        count(|n| n + 1);
        let done = f();
        count(|n| n.saturating_sub(1));
        done
    }

    /// Whether a file added waits for a sync or a box, as this device's disk is
    /// too full to keep it meanwhile: for the app to say
    pub fn waits_for_room(&self) -> bool {
        self.device().this_sitting().and_then(|s| s.memory_of(self.app(), |l: &mut Left| l.no_room > 0)) == Some(true)
    }

    /// `len` bytes from `offset` of a file kept here; None: it is not
    pub(crate) fn held_range(&self, name: &str, offset: u64, len: u64) -> Result<Option<Vec<u8>>, String> {
        let k = of(self.device(), self.app());
        if k.at(name).is_none() {
            return Ok(None);
        }
        k.range(name, account(self.device())?, offset, len)
    }

    /// Whether a file added is still kept here (`add_file`): `range` reads it
    /// and `delete` lets go of it, as of one in storage
    pub fn held(&self, name: &str) -> bool {
        of(self.device(), self.app()).at(name).is_some()
    }

    /// Whether it was kept here; let go then
    pub(crate) fn held_let_go(&self, name: &str) -> Result<bool, String> {
        of(self.device(), self.app()).let_go(name)
    }

    /// Those kept here under `prefix`, each with a mark, into a list of
    /// storage's; and what storage took since that list was made
    pub(crate) fn held_into(&self, prefix: &str, list: &mut Vec<(String, String)>) -> Result<(), String> {
        let (d, app) = (self.device(), self.app());
        let k = of(d, app);
        let here = whole(&k)?;
        let left = d.this_sitting().and_then(|s| s.memory_of(app, |l: &mut Left| l.names.range(prefix.to_string()..).take_while(|n| n.starts_with(prefix)).cloned().collect::<Vec<_>>())).unwrap_or_default();
        if here.is_empty() && left.is_empty() {
            return Ok(());
        }
        let listed: BTreeSet<String> = list.iter().map(|l| l.0.clone()).collect();
        for file in here {
            let Some(at) = file.file_name().and_then(|f| f.to_str()) else { continue };
            match account(d).and_then(|a| k.name_of(at, a)) {
                Ok(name) if name.starts_with(prefix) && !listed.contains(&name) => list.push((name, format!("kept here {at}"))),
                Ok(_) => {}
                // it went into storage just now, or is not this account's
                Err(_) => {}
            }
        }
        for name in left.into_iter().filter(|n| !listed.contains(n)) {
            if let Ok(v) = d.read_copy()?.resolve(&name) {
                let mark = format!("{}.{}", v.id.device, v.id.seq);
                list.retain(|l| l.0 != name);
                list.push((name, mark));
            }
        }
        list.sort();
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testing::{alone, again, hold_client, Held, PIN};
    use std::time::{Duration, Instant};

    const N: &str = "mail/files/1";

    fn device(dir: &std::path::Path) -> Device {
        crate::example_app::register_mail();
        let d = alone(dir);
        d.unlock(Some(PIN)).unwrap();
        d
    }

    fn bytes(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect()
    }

    fn there(d: &Device) -> usize {
        whole(&of(d, "mail")).unwrap().len()
    }

    fn until_stored(d: &Device) {
        let began = Instant::now();
        while there(d) > 0 {
            assert!(began.elapsed() < Duration::from_secs(60), "it did not go into storage");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn names(d: &Device) -> Vec<String> {
        let mut all = d.with_client(|c| Ok(c.list_under("mail/files/").into_iter().map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect())).unwrap();
        d.saves("mail").overlay("mail/files/", &mut all).unwrap();
        all.into_iter().map(|l| l.0).collect()
    }

    // a file of which a sync takes the storage after `at` bytes were read
    struct TakenAt {
        from: std::io::Cursor<Vec<u8>>,
        at: u64,
        d: Device,
        sync: Option<Held>,
    }
    impl Read for TakenAt {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.from.position() >= self.at && self.sync.is_none() {
                self.sync = Some(hold_client(&self.d));
            }
            self.from.read(out)
        }
    }

    // from its first byte, in its middle, in what storage had entered already
    #[test]
    fn a_file_is_added_wherever_in_it_a_sync_takes_the_storage() {
        let segment = commonty_storage::client::STEP * 16;
        for (size, at) in [(10, 0), (3 << 20, 0), (9 << 20, 1 << 20), (segment + (5 << 20), segment as u64 + 1)] {
            let tmp = tempfile::tempdir().unwrap();
            let d = device(tmp.path());
            let all = bytes(size);
            let mut from = TakenAt { from: std::io::Cursor::new(all.clone()), at, d: d.clone(), sync: None };
            let s = d.saves("mail");
            assert_eq!(s.add_file(N, Some(size as u64), &mut from), Ok(Where::Here), "{size} {at}");
            assert_eq!(names(&d), [N]);
            assert!(s.range(N, 0, u64::MAX).unwrap() == all, "{size} {at}: it reads otherwise");
            for (o, n) in [(0, 3), (size as u64 / 2, 1 << 20), (size as u64 - 1, 9), (size as u64, 9), ((1 << 20) - 1, 2), (u64::MAX, 1)] {
                let to = |x: u64| (x.min(size as u64)) as usize;
                assert_eq!(s.range(N, o, n).unwrap(), &all[to(o)..to(o.saturating_add(n))], "{size}: {n} from {o}");
            }
            drop(from);
            until_stored(&d);
            assert_eq!(names(&d), [N]);
            assert!(d.get_file(N).unwrap() == all, "{size} {at}: storage has it otherwise");
        }
    }

    #[test]
    fn with_the_storage_free_nothing_is_kept_beside_it() {
        let tmp = tempfile::tempdir().unwrap();
        let d = device(tmp.path());
        assert_eq!(d.saves("mail").add_file(N, None, &mut &b"file"[..]), Ok(Where::Storage));
        assert!(!d.dir.join(FOLDER).exists());
        assert_eq!(d.get_file(N).unwrap(), b"file");
    }

    // no room for it twice: it waits for the storage, and the app can say so
    #[test]
    fn with_no_room_here_it_waits_and_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        let d = device(tmp.path());
        let sync = hold_client(&d);
        let adds = { let d = d.clone(); std::thread::spawn(move || d.saves("mail").add_file(N, Some(u64::MAX / 4), &mut &b"file"[..])) };
        let began = Instant::now();
        while !d.saves("mail").waits_for_room() {
            assert!(began.elapsed() < Duration::from_secs(20), "it says nothing");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(there(&d), 0);
        drop(sync);
        assert_eq!(adds.join().unwrap(), Ok(Where::Storage));
        assert!(!d.saves("mail").waits_for_room());
        assert_eq!(d.get_file(N).unwrap(), b"file");
    }

    #[test]
    fn one_let_go_before_storage_had_it_is_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let d = device(tmp.path());
        let sync = hold_client(&d);
        d.saves("mail").add_file(N, None, &mut &b"file"[..]).unwrap();
        d.saves("mail").delete(N).unwrap();
        assert_eq!((names(&d), there(&d)), (vec![], 0));
        assert!(d.saves("mail").range(N, 0, 9).is_err());
        drop(sync);
        d.with_client_mut(|_| Ok(())).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(names(&d), Vec::<String>::new());
    }

    // the app ended while a sync had the storage
    // Only a file missing from its folder was let go: what cannot be looked at
    // was not, or storage's would be deleted for it
    #[test]
    fn a_kept_file_that_cannot_be_looked_at_was_not_let_go() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("files");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("a");
        assert_eq!(taken_out(&file), Ok(false));
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(taken_out(&file), Ok(true));
        std::fs::create_dir(&file).unwrap();
        assert!(taken_out(&file).is_err(), "something is there");
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(taken_out(&file).is_err(), "the folder was set aside");
    }

    #[test]
    fn what_an_app_that_ended_left_goes_into_storage_after() {
        let tmp = tempfile::tempdir().unwrap();
        let d = device(tmp.path());
        let sync = hold_client(&d);
        d.saves("mail").add_file(N, None, &mut &b"file"[..]).unwrap();
        // as the disk is now, in a folder no app has open; a file in the
        // making can go from under the copy
        let elsewhere = tempfile::tempdir().unwrap();
        let left = elsewhere.path().join("left");
        let _ = std::process::Command::new("cp").arg("-a").arg(&d.dir).arg(&left).output().unwrap();
        drop(sync);
        until_stored(&d);
        drop(d);
        let d = again(&left);
        assert_eq!(there(&d), 1);
        d.unlock(Some(PIN)).unwrap();
        assert_eq!(names(&d), [N]);
        until_stored(&d);
        assert_eq!(d.get_file(N).unwrap(), b"file");
    }
}
