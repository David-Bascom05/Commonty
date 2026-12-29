//! Setting the device up again (Forgot PIN, `sign_in_again` in account.rs) on
//! the disk. The new storage is made in `again/commonty` beside the old one.
//! Once signed in it takes the old one's place, and what was saved while
//! locked, and the apps' saves still waiting, are carried from the old one
//! into it: they are sealed to the account, not to the key that is gone.
//! The app can stop at any point of this and the next start goes on:
//!
//! - `again/taking` is there from the sign-in until the new storage is in
//!   place and the new key is this device's. It says under which name that
//!   key is: a new try meanwhile makes its key under the other one;
//! - `again/old`, `again/old-2`... are storages replaced. One goes only when
//!   nothing in it is still to be carried.
use crate::device::{AGAIN, STORAGE};
use crate::devkey::{DEVICE_KEY_AGAIN, DEVICE_KEY_AGAIN_2};
use crate::saves;
use commonty_storage::client::Client;
use commonty_storage::inbox::{INBOX, INBOX_HELD};
use commonty_storage::{folder, kept};
use std::io;
use std::path::{Path, PathBuf};

const TAKING: &str = "taking";
const OLD: &str = "old";
// the folders whose files may exist nowhere else
const CARRIED: [&str; 4] = [INBOX, INBOX_HELD, saves::FOLDER, saves::HERE];

#[cfg(test)]
thread_local! {
    // stops this thread at the step so many from now, as an app that ends does
    pub(crate) static STOP: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    // a move to a name with this in it fails
    pub(crate) static FAILS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn step() {
    #[cfg(test)]
    if let Some(n) = STOP.get() {
        STOP.set(n.checked_sub(1));
        if n == 0 {
            panic!("the app ends here, on purpose");
        }
    }
}

// before a file is written at `to`: the tests' failing disk
pub(crate) fn writes(to: &Path) -> io::Result<()> {
    #[cfg(test)]
    if FAILS.with_borrow(|f| f.as_ref().is_some_and(|f| to.to_string_lossy().contains(f.as_str()))) {
        return Err(io::Error::other("fails on purpose"));
    }
    let _ = to;
    Ok(())
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    step();
    writes(to)?;
    std::fs::rename(from, to)
}

// what was renamed in a folder is on the disk, where the system can say so
fn settled(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

fn names(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        other => other?,
    };
    let mut names = Vec::new();
    for e in entries {
        // one with a name that is no text is none of ours
        names.extend(e?.file_name().into_string().ok());
    }
    names.sort();
    Ok(names)
}

/// The storages replaced and not yet emptied, the oldest first
fn olds(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let again = dir.join(AGAIN);
    let number = |n: &str| match n.strip_prefix(OLD)? {
        "" => Some(1),
        rest => rest.strip_prefix('-')?.parse::<u32>().ok(),
    };
    let mut found: Vec<(u32, PathBuf)> = names(&again)?.into_iter().filter_map(|n| Some((number(&n)?, again.join(&n)))).collect();
    found.sort();
    Ok(found.into_iter().map(|f| f.1).collect())
}

/// While the sign-in went through and the rest did not: the name its key is
/// kept under
pub(crate) fn taking_key(dir: &Path) -> io::Result<Option<&'static str>> {
    let Some(b) = kept::read(&dir.join(AGAIN).join(TAKING))? else { return Ok(None) };
    let name = [DEVICE_KEY_AGAIN, DEVICE_KEY_AGAIN_2].into_iter().find(|k| k.as_bytes() == b.trim_ascii());
    name.map(Some).ok_or_else(|| io::Error::other("what setting this device up again left does not read"))
}

/// The name a new try makes its key under: never that of a key which is the
/// only one to the storage in place
pub(crate) fn key_name(dir: &Path) -> io::Result<&'static str> {
    Ok(match taking_key(dir)? {
        Some(DEVICE_KEY_AGAIN) => DEVICE_KEY_AGAIN_2,
        _ => DEVICE_KEY_AGAIN,
    })
}

/// The sign-in went through, with its key under `name`: from here on the new
/// storage is this device's, whenever the app ends. Gives back what stood
/// there, for `not_taken`
pub(crate) fn taking(dir: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
    let path = dir.join(AGAIN).join(TAKING);
    let before = kept::read(&path)?;
    kept::write(&path, name.as_bytes())?;
    step();
    Ok(before)
}

/// It was not, after all: the new key could not be kept
pub(crate) fn not_taken(dir: &Path, before: Option<Vec<u8>>) -> io::Result<()> {
    let path = dir.join(AGAIN).join(TAKING);
    match before {
        Some(b) => kept::write(&path, &b),
        None => std::fs::remove_file(&path),
    }
}

pub(crate) fn is_taking(dir: &Path) -> bool {
    dir.join(AGAIN).join(TAKING).exists()
}

/// The new storage is in place under the new key
pub(crate) fn taken(dir: &Path) -> io::Result<()> {
    if !is_taking(dir) {
        return Ok(());
    }
    step();
    std::fs::remove_file(dir.join(AGAIN).join(TAKING))
}

/// The new storage in the old one's place, if a sign-in went through and it
/// is not there yet. Needs no key
pub(crate) fn place(dir: &Path) -> io::Result<()> {
    let (live, again) = (dir.join(STORAGE), dir.join(AGAIN));
    let new = again.join(STORAGE);
    let olds = olds(dir)?;
    // the old storage is out of its place and the new one not in it: only that is left to do
    let halfway = !live.exists() && !olds.is_empty();
    if !new.exists() || !(is_taking(dir) || halfway) {
        return Ok(());
    }
    if live.exists() {
        // a sync still at work on the old storage writes nothing into the new
        drop(folder::hold(&live).map_err(io::Error::other)?);
        let mut old = again.join(OLD);
        let mut n = 1;
        while olds.contains(&old) {
            n += 1;
            old = again.join(format!("{OLD}-{n}"));
        }
        rename(&live, &old)?;
        settled(dir)?;
        settled(&again)?;
    }
    rename(&new, &live)?;
    settled(dir)
}

/// What only a replaced storage has, moved into the one in place, as often as
/// it takes; needs no key. A name both have stays where it is until an unlock
/// (`give`). The first error, after trying all
pub(crate) fn carry(dir: &Path) -> io::Result<()> {
    let live = dir.join(STORAGE);
    // one still to take its place would be moved away with what it was given
    if !live.exists() || dir.join(AGAIN).join(STORAGE).exists() && is_taking(dir) {
        return Ok(());
    }
    let mut done = Ok(());
    for old in olds(dir)? {
        let mut moved = saves::wait_again(&old);
        let wait = moved.is_ok();
        // one storage had taken in stays where it is until it waits again
        for f in CARRIED.into_iter().filter(|f| wait || *f != saves::FOLDER) {
            moved = moved.and(move_all(&old.join(f), &live.join(f)));
        }
        done = done.and(moved.and_then(|()| emptied(&old)));
    }
    saves::folder(&live).look_again();
    done
}

fn move_all(from: &Path, to: &Path) -> io::Result<()> {
    let all = names(from)?;
    if all.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(to)?;
    let mut done = Ok(());
    for n in all {
        let (a, b) = (from.join(&n), to.join(&n));
        let one = || -> io::Result<()> {
            // `kept::write`'s own folder: what never got its name was never kept
            if n == "tmp" && a.is_dir() {
                step();
                std::fs::remove_dir_all(&a)?;
            } else if !b.exists() {
                rename(&a, &b)?;
            } else if from.ends_with(saves::HERE) {
                // the later one stays; one that does not read is set aside
                let (at, there) = (saves::kept_at(&a)?, saves::kept_at(&b)?);
                let later = at > there;
                let (goes, reads) = if later { (&b, there) } else { (&a, at) };
                if let (None, Some(bytes)) = (reads, kept::read(goes)?) {
                    kept::set_aside(&b, &bytes)?;
                }
                if later { rename(&a, &b)? } else { std::fs::remove_file(&a)? }
            } else if kept::read(&a)?.is_some_and(|x| kept::read(&b).is_ok_and(|y| y.as_ref() == Some(&x))) {
                std::fs::remove_file(&a)?;
            }
            Ok(())
        };
        done = done.and(one());
    }
    settled(to)?;
    done
}

// a replaced storage with nothing left to carry goes; the rest of it is
// sealed to a key that is gone
fn emptied(old: &Path) -> io::Result<()> {
    for f in CARRIED {
        if !names(&old.join(f))?.is_empty() {
            return Ok(());
        }
    }
    step();
    std::fs::remove_dir_all(old)
}

/// The rest, unlocked, before the inbox is taken in: a save whose name the
/// storage in place has too goes into it as the version it was, beside the
/// other. What fails waits for the next unlock
pub(crate) fn give(dir: &Path, c: &mut Client) -> Result<(), String> {
    let text = |e: io::Error| e.to_string();
    let mut done = Ok(());
    let olds = olds(dir).map_err(text)?;
    let live = saves::folder(&dir.join(STORAGE));
    if !olds.is_empty() {
        // what waits here first: what this device then makes of the same
        // version would be taken for its own
        live.give(c, true);
    }
    for old in olds {
        done = done.and(saves::wait_again(&old).map_err(text));
        for f in [INBOX, INBOX_HELD, saves::HERE] {
            done = done.and(move_all(&old.join(f), &dir.join(STORAGE).join(f)).map_err(text));
        }
        done = done.and(saves::give_left(&old, &live, c)).and_then(|()| emptied(&old).map_err(text));
    }
    done
}

/// A new try at signing in: what an earlier one that did not go through left
/// is not used. What still waits to be carried stays
pub(crate) fn begin(dir: &Path) -> io::Result<()> {
    place(dir)?;
    if let Err(e) = carry(dir) {
        eprintln!("saves made while locked wait in {}: {e}", dir.join(AGAIN).display());
    }
    match std::fs::remove_dir_all(dir.join(AGAIN).join(STORAGE)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::device::tests::old_device;
    use crate::device::Device;
    use crate::devkey::DEVICE_KEY;
    use commonty_app_core::commands::{SignIn, Step};
    use commonty_app_core::lock::Why;
    use commonty_app_keystore::{FileStore, KeyStore};
    use std::sync::Arc;
    use zeroize::Zeroizing;

    const OLD_PIN: &str = "654321";
    const NEW_PIN: &str = "135790";
    const DRAFT: &str = "notes/draft";

    // no service is asked
    fn device(dir: &Path) -> Arc<Device> {
        let mut cfg = crate::signin::Config::from_fleet();
        (cfg.storage_url, cfg.storage_key, cfg.users_url, cfg.mail_url) = (None, None, None, None);
        Arc::new(Device::with_parts(dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), cfg, None, None))
    }

    fn unlocked_device(dir: &Path) -> Arc<Device> {
        old_device(dir);
        let d = device(dir);
        d.unlock_now(Some(OLD_PIN), &|_| Ok(())).unwrap();
        d
    }

    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for n in names(from).unwrap() {
            let (a, b) = (from.join(&n), to.join(&n));
            if a.is_dir() {
                copy(&a, &b);
            } else {
                std::fs::copy(a, b).unwrap();
            }
        }
    }

    fn unlock(d: &Device, pin: &str) -> Result<(), String> {
        d.unlock_now(Some(pin), &|_| Ok(()))?;
        d.after_unlock();
        Ok(())
    }

    // The storage a sign-in with `pin` made, beside the one in use: here the
    // same account's as it was before anything was saved locked
    fn signed_in_beside(d: &Device, dir: &Path, pin: &str, was: &str, from: &Path) {
        begin(dir).unwrap();
        copy(from, &dir.join(AGAIN).join(STORAGE));
        let store = FileStore::with_cost(dir.join("keys"), 8 * 1024, 1);
        let key = store.get(DEVICE_KEY, Some(was)).unwrap().unwrap();
        store.put(key_name(dir).unwrap(), &key, Some(pin)).unwrap();
        d.again.store(true, std::sync::atomic::Ordering::SeqCst);
        d.inner().again = crate::device::Again::Tried;
    }

    fn take(d: &Arc<Device>, pin: &str) -> Result<Step, String> {
        d.again_taken(&Some(Zeroizing::new(pin.into())), Step { done: true, ..Default::default() }, None)
    }

    // the person unlocks as before while a sign-in runs, and goes on working
    #[test]
    fn what_is_saved_during_a_sign_in_again_is_kept() {
        let put = |d: &Device, n: &str, b: &[u8]| d.with_client_mut(|c| {
            c.put(n, b).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        }).unwrap();
        // while one call of the sign-in runs, and between two of them
        for runs in [true, false] {
            let (Kept(tmp, fresh), d) = with_saves();
            let dir = tmp.path().join("app");
            unlock(&d, OLD_PIN).unwrap();
            put(&d, "before.txt", b"as it was");
            d.lock(Why::Asked);
            let up = runs.then(|| d.setting_up.lock().unwrap());
            signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
            assert!(unlock(&d, "000000").is_err());
            assert_eq!(d.signin_dir(), dir.join(AGAIN).join(STORAGE), "a wrong PIN changes nothing for it");
            unlock(&d, OLD_PIN).unwrap();
            put(&d, "later.txt", b"new");
            put(&d, "before.txt", b"changed");
            if runs {
                let e = d.again_taken(&Some(Zeroizing::new(NEW_PIN.into())), Step { done: true, ..Default::default() }, up).unwrap_err();
                assert!(e.contains("stays as it was"), "{e}");
            } else {
                drop(up);
                assert!(!d.again.load(std::sync::atomic::Ordering::SeqCst));
                d.lock(Why::Asked);
                assert!(d.sign_in(&SignIn::Poll { pin: Some(Zeroizing::new(NEW_PIN.into())) }).is_err());
                unlock(&d, OLD_PIN).unwrap();
            }
            let there = |d: &Device| {
                assert_eq!(d.get_file("later.txt").unwrap(), b"new");
                assert_eq!(d.get_file("before.txt").unwrap(), b"changed");
                assert_eq!(d.get_file("one.txt").unwrap(), b"one");
            };
            there(&d);
            assert!(!is_taking(&dir) && olds(&dir).unwrap().is_empty());
            // and at the next start
            drop(d);
            let d = device(&dir);
            unlock(&d, OLD_PIN).unwrap();
            there(&d);
            // a new try goes through, and from its take-over on no unlock does
            d.lock(Why::Asked);
            d.inner().again = crate::device::Again::TakesOver;
            assert!(unlock(&d, OLD_PIN).unwrap_err().contains("being set up again"));
            assert!(!d.inner().lock.is_unlocked());
            // nor one that began before it was done and would end after
            let done = |_| { d.inner().again = crate::device::Again::No; Ok(()) };
            assert!(d.unlock_now(Some(OLD_PIN), &done).unwrap_err().contains("being set up again"));
            d.inner().again = crate::device::Again::No;
        }
    }

    // its key is there until it is the device's, and goes with a try given up
    #[test]
    fn an_unlock_during_the_sign_in_leaves_its_key() {
        let (Kept(tmp, fresh), d) = with_saves();
        let dir = tmp.path().join("app");
        let store = FileStore::with_cost(dir.join("keys"), 8 * 1024, 1);
        let up = d.setting_up.lock().unwrap();
        signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
        unlock(&d, OLD_PIN).unwrap();
        assert!(store.get(DEVICE_KEY_AGAIN, Some(NEW_PIN)).unwrap().is_some());
        assert!(d.change_pin(OLD_PIN, "246810").unwrap_err().contains("being set up again"));
        drop(up);
        d.lock(Why::Asked);
        unlock(&d, OLD_PIN).unwrap();
        assert!(store.get(DEVICE_KEY_AGAIN, Some(NEW_PIN)).unwrap().is_none());
        // a sign-in that finds its key gone makes no other in its place
        d.lock(Why::Asked);
        assert!(take(&d, NEW_PIN).is_err());
        assert!(!is_taking(&dir) && store.get(DEVICE_KEY_AGAIN, Some(NEW_PIN)).unwrap().is_none());
        unlock(&d, OLD_PIN).unwrap();
        // and one that goes through leaves none
        d.lock(Why::Asked);
        signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
        take(&d, NEW_PIN).unwrap();
        assert!(store.get(DEVICE_KEY_AGAIN, Some(NEW_PIN)).unwrap().is_none());
        assert!(unlock(&d, OLD_PIN).is_err());
    }

    struct Kept(tempfile::TempDir, PathBuf);

    // a device with two files and a draft saved while locked
    fn with_saves() -> (Kept, Arc<Device>) {
        crate::example_app::registered();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("app");
        std::fs::create_dir_all(&dir).unwrap();
        let d = unlocked_device(&dir);
        d.lock(Why::Asked);
        let fresh = tmp.path().join("fresh");
        copy(&d.storage_dir(), &fresh);
        d.save_locked("one.txt", b"one").unwrap();
        d.save_locked("two.txt", b"two").unwrap();
        d.saves("notes").save(DRAFT, b"typed while locked", None).unwrap();
        (Kept(tmp, fresh), d)
    }

    fn reads(d: &Device, files: &[(&str, &str)], drafts: &[&str], when: &str) {
        for (n, text) in files {
            assert_eq!(d.get_file(n).as_deref(), Ok(text.as_bytes()), "{n} {when}");
        }
        d.with_client_mut(|c| Ok(saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        let mut there: Vec<String> = d.with_client(|c| Ok(c.heads_of(DRAFT).iter().map(|v| String::from_utf8(c.read_version(v).unwrap()).unwrap()).collect())).unwrap();
        there.sort();
        assert_eq!(there, drafts, "{when}");
    }

    const FILES: &[(&str, &str)] = &[("notes.txt", "kept"), ("one.txt", "one"), ("two.txt", "two")];

    #[test]
    fn stopped_at_any_step_the_next_start_goes_on_with_it() {
        let mut steps = 0;
        loop {
            let (Kept(tmp, fresh), d) = with_saves();
            let dir = tmp.path().join("app");
            signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
            STOP.set(Some(steps));
            let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| take(&d, NEW_PIN)));
            let whole = STOP.replace(None).is_some();
            drop(d);
            let when = format!("stopped at step {steps}: {}", went.is_err());
            assert_eq!(went.is_ok(), whole, "{when}");
            // the next start is cut short too, then one is not
            for again in 0..2 {
                STOP.set(Some(again));
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(unlock(&device(&dir), NEW_PIN))));
                STOP.set(None);
            }
            let d = device(&dir);
            unlock(&d, NEW_PIN).unwrap_or_else(|e| panic!("{when}: {e}"));
            reads(&d, FILES, &["typed while locked"], &when);
            assert!(olds(&dir).unwrap().is_empty() && !is_taking(&dir), "{when}: {:?}", names(&dir.join(AGAIN)));
            if whole { break; }
            steps += 1;
        }
        assert!(steps >= 8, "only {steps} steps");
    }

    // found with no `taking`: the renames done and the moves not, or only the
    // first of the two renames
    #[test]
    fn with_no_note_of_it_what_is_left_to_carry_comes_along() {
        for halfway in [false, true] {
            let (Kept(tmp, fresh), d) = with_saves();
            let dir = tmp.path().join("app");
            drop(d);
            std::fs::create_dir_all(dir.join(AGAIN)).unwrap();
            std::fs::rename(dir.join(STORAGE), dir.join(AGAIN).join(OLD)).unwrap();
            copy(&fresh, &if halfway { dir.join(AGAIN).join(STORAGE) } else { dir.join(STORAGE) });
            let d = device(&dir);
            unlock(&d, OLD_PIN).unwrap();
            reads(&d, FILES, &["typed while locked"], &format!("halfway {halfway}"));
            assert!(olds(&dir).unwrap().is_empty());
        }
    }

    #[test]
    fn a_move_that_fails_is_tried_again_and_a_second_time_carries_it_along() {
        for second in [false, true] {
            let (Kept(tmp, fresh), d) = with_saves();
            let dir = tmp.path().join("app");
            let mut pin = NEW_PIN;
            signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
            FAILS.set(Some(format!("{STORAGE}/{INBOX}/")));
            let step = take(&d, NEW_PIN).unwrap();
            assert!(step.pending.unwrap().contains("not in your storage yet"));
            assert_eq!(names(&olds(&dir).unwrap()[0].join(INBOX)).unwrap().len(), 2, "nothing let go");
            d.save_locked("three.txt", b"three").unwrap();
            d.lock(Why::Asked);
            if second {
                // a try that does not go through, then one that does
                let way = SignIn::Password { name: "phone".into(), password: Zeroizing::new("not-it-at-all".into()), pin: Some(Zeroizing::new("246802".into())) };
                assert!(d.sign_in(&way).is_err());
                begin(&dir).unwrap();
                assert_eq!(names(&olds(&dir).unwrap()[0].join(INBOX)).unwrap().len(), 2, "nothing let go");
                pin = "246802";
                d.save_locked("four.txt", b"four").unwrap();
                signed_in_beside(&d, &dir, pin, NEW_PIN, &fresh);
                take(&d, pin).unwrap();
                assert_eq!(olds(&dir).unwrap().len(), 2);
                d.lock(Why::Asked);
            }
            FAILS.set(None);
            drop(d);
            let d = device(&dir);
            unlock(&d, pin).unwrap();
            reads(&d, FILES, &["typed while locked"], &format!("second {second}"));
            // saved in the storage that was in place in between, and unlocked
            // there: on this device alone, as the page says
            if !second { reads(&d, &[("three.txt", "three")], &["typed while locked"], ""); }
            else { reads(&d, &[("four.txt", "four")], &["typed while locked"], ""); }
            assert!(olds(&dir).unwrap().is_empty());
        }
    }

    // stopped anywhere, a new try that does not go through leaves the first
    // sign-in's PIN good; one that does brings everything along
    #[test]
    fn a_try_that_fails_after_a_stop_leaves_the_first_ones_key() {
        for stop in 0..6 {
            for then in [false, true] {
                let (Kept(tmp, fresh), d) = with_saves();
                let dir = tmp.path().join("app");
                signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
                STOP.set(Some(stop));
                assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| take(&d, NEW_PIN))).is_err());
                STOP.set(None);
                drop(d);
                // of an account, for the try to get as far as its key
                std::fs::write(dir.join("account.json"), format!(r#"{{"username":"phone","account":"{}"}}"#, "0".repeat(64))).unwrap();
                let d = device(&dir);
                assert!(d.bound().is_some());
                std::fs::remove_file(dir.join("account.json")).unwrap();
                let when = format!("stopped at {stop}, then {then}");
                let way = SignIn::Password { name: "phone".into(), password: Zeroizing::new("not-it-at-all".into()), pin: Some(Zeroizing::new("246802".into())) };
                for _ in 0..2 { assert_ne!(d.sign_in(&way).unwrap_err(), "this device is already signed in"); }
                let mut pin = NEW_PIN;
                if then {
                    // the key in this test is the same one throughout
                    let store = FileStore::with_cost(dir.join("keys"), 8 * 1024, 1);
                    let was = if store.get(DEVICE_KEY, Some(NEW_PIN)).is_ok_and(|k| k.is_some()) { NEW_PIN } else { OLD_PIN };
                    pin = "246802";
                    signed_in_beside(&d, &dir, pin, was, &fresh);
                    take(&d, pin).unwrap();
                }
                drop(d);
                let d = device(&dir);
                unlock(&d, pin).unwrap_or_else(|e| panic!("{when}: {e}"));
                reads(&d, FILES, &["typed while locked"], &when);
                assert!(olds(&dir).unwrap().is_empty() && !is_taking(&dir), "{when}");
            }
        }
    }

    // storage took it in and no box has it: its text comes along, and is not
    // counted among what stays behind
    #[test]
    fn an_apps_save_comes_along_until_the_boxes_have_it() {
        for newer in [false, true] {
            let (Kept(tmp, fresh), d) = with_saves();
            let dir = tmp.path().join("app");
            unlock(&d, OLD_PIN).unwrap();
            let give = |d: &Device| d.with_client_mut(|c| Ok(saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            give(&d);
            let was = d.saves("notes").read(DRAFT).unwrap().unwrap().stamp;
            d.saves("notes").save(DRAFT, b"typed unlocked", Some(was)).unwrap();
            give(&d);
            d.lock(Why::Asked);
            assert_eq!((d.status().files_alone, d.status().apps_alone), (Some(2), Some(0)), "the two files saved while locked");
            signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
            take(&d, NEW_PIN).unwrap();
            let mut there = vec!["typed unlocked"];
            if newer {
                // another device's of that name, there first
                crate::testing::typed_elsewhere(&d, DRAFT, b"typed elsewhere");
                there.insert(0, "typed elsewhere");
            }
            reads(&d, &[], &there, &format!("newer {newer}"));
        }
    }

    // Changed twice before any box had it: the storage that takes the old one's
    // place never had what the second change was made from, which is no removal
    #[test]
    fn a_record_changed_again_before_the_boxes_had_it_comes_along() {
        const RECORD: &str = "notes/record";
        for given in [false, true] {
            let (Kept(tmp, fresh), d) = with_saves();
            let dir = tmp.path().join("app");
            unlock(&d, OLD_PIN).unwrap();
            let add = |more: &str| {
                // a sync has the storage: it waits in its file
                let sync = crate::testing::hold_client(&d);
                d.saves("notes").update_joined(RECORD, |_, a, b| Some(if a.len() > b.len() { a } else { b }.to_vec()), &mut |was| Ok(Some([was.unwrap_or_default(), more.as_bytes()].concat()))).unwrap();
                drop(sync);
            };
            let give = || d.with_client_mut(|c| Ok(saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            add("one");
            give();
            add(" two");
            if given {
                give();
            }
            d.lock(Why::Asked);
            signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
            take(&d, NEW_PIN).unwrap();
            give();
            let there = d.with_client(|c| c.get(RECORD).map_err(|e| e.to_string()));
            assert_eq!(there.as_deref(), Ok(&b"one two"[..]), "taken in {given}");
        }
    }

    // the name of the key that went through stands until its storage is in place
    #[test]
    fn a_stop_leaves_the_name_of_the_key_that_went_through() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::create_dir_all(dir.join(AGAIN)).unwrap();
        assert_eq!(key_name(dir).unwrap(), DEVICE_KEY_AGAIN);
        assert!(taking(dir, DEVICE_KEY_AGAIN).unwrap().is_none());
        assert_eq!((key_name(dir).unwrap(), taking_key(dir).unwrap()), (DEVICE_KEY_AGAIN_2, Some(DEVICE_KEY_AGAIN)));
        // a second one that goes through, but for its key: as before it
        let before = taking(dir, DEVICE_KEY_AGAIN_2).unwrap();
        not_taken(dir, before).unwrap();
        assert_eq!(taking_key(dir).unwrap(), Some(DEVICE_KEY_AGAIN));
        taking(dir, DEVICE_KEY_AGAIN_2).unwrap();
        taken(dir).unwrap();
        assert!(!is_taking(dir));
    }

    // a draft typed in the new storage before the old one's was carried: both
    #[test]
    fn a_name_both_storages_have_is_kept_twice() {
        for cut in [false, true] {
            let (Kept(tmp, fresh), d) = with_saves();
            let dir = tmp.path().join("app");
            signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
            FAILS.set(Some(format!("/{}/", saves::FOLDER)));
            take(&d, NEW_PIN).unwrap();
            FAILS.set(None);
            assert!(!olds(&dir).unwrap().is_empty(), "the one carried waits");
            d.lock(Why::Asked);
            d.saves("notes").save(DRAFT, b"typed since", None).unwrap();
            drop(d);
            if cut {
                let _ = std::panic::catch_unwind(|| {
                    let d = device(&dir);
                    STOP.set(Some(0));
                    let _ = unlock(&d, NEW_PIN);
                });
                STOP.set(None);
            }
            let d = device(&dir);
            unlock(&d, NEW_PIN).unwrap();
            reads(&d, FILES, &["typed since", "typed while locked"], &format!("cut {cut}"));
            assert!(olds(&dir).unwrap().is_empty());
            // typed on after another start: the one carried stays beside it
            drop(d);
            let d = device(&dir);
            d.saves("notes").save(DRAFT, b"typed on", None).unwrap();
            unlock(&d, NEW_PIN).unwrap();
            d.with_client_mut(|c| Ok(saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            let left = d.with_client(|c| Ok(c.heads_of(DRAFT).into_iter().map(|v| String::from_utf8(c.read_version(&v).unwrap()).unwrap()).collect::<Vec<_>>())).unwrap();
            assert!(left.iter().any(|t| t == "typed while locked") && left.iter().any(|t| t == "typed on"), "cut {cut}: {left:?}");
        }
    }

    // the disk refuses while a save storage had taken in is made to wait
    // again: it stays where it is, and comes along at a later start
    #[test]
    fn an_apps_save_that_cannot_be_made_to_wait_again_stays() {
        let (Kept(tmp, fresh), d) = with_saves();
        let dir = tmp.path().join("app");
        unlock(&d, OLD_PIN).unwrap();
        d.with_client_mut(|c| Ok(saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        d.lock(Why::Asked);
        signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
        FAILS.set(Some(format!("{OLD}/{}/", saves::FOLDER)));
        take(&d, NEW_PIN).unwrap();
        d.lock(Why::Asked);
        let _ = unlock(&d, NEW_PIN);
        FAILS.set(None);
        drop(d);
        let d = device(&dir);
        unlock(&d, NEW_PIN).unwrap();
        reads(&d, &[], &["typed while locked"], "after a disk that refused");
        assert!(olds(&dir).unwrap().is_empty());
    }

    // a file added while a sync had the storage (held.rs), and Forgot PIN before
    // it was free: nothing of it is sealed to the key that goes
    #[test]
    fn a_file_kept_beside_the_storage_comes_along() {
        crate::example_app::register_mail();
        let (Kept(tmp, fresh), d) = with_saves();
        let dir = tmp.path().join("app");
        unlock(&d, OLD_PIN).unwrap();
        crate::held::keep(&d, "mail", "mail/files/1", &mut &b"file"[..]).unwrap();
        let k = crate::held::of(&d, "mail");
        assert!(k.open("mail/files/1", d.read_copy().unwrap().device_key()).is_err());
        d.lock(Why::Asked);
        signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
        take(&d, NEW_PIN).unwrap();
        d.lock(Why::Asked);
        unlock(&d, NEW_PIN).unwrap();
        let began = std::time::Instant::now();
        while crate::held::waits(&d) {
            assert!(began.elapsed().as_secs() < 20, "it is left behind");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(d.get_file("mail/files/1").unwrap(), b"file");
    }

    // the same once storage had taken it in, and no box yet: the new storage
    // gets it, and nothing a person deleted since
    #[test]
    fn a_file_only_the_storage_set_aside_has_comes_along() {
        crate::example_app::register_mail();
        let (Kept(tmp, fresh), d) = with_saves();
        let dir = tmp.path().join("app");
        unlock(&d, OLD_PIN).unwrap();
        let stored = |d: &Device| {
            crate::held::give_all(d);
            let began = std::time::Instant::now();
            while crate::held::waits(d) {
                assert!(began.elapsed().as_secs() < 20, "it is left behind");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        for n in ["mail/files/1", "mail/files/2"] {
            crate::held::keep(&d, "mail", n, &mut &b"file"[..]).unwrap();
        }
        stored(&d);
        d.saves("mail").delete("mail/files/2").unwrap();
        d.lock(Why::Asked);
        // the new storage is a copy here; a real one has a number of its own
        let k = crate::held::of(&d, "mail");
        for (file, storage) in k.all_stored().unwrap() {
            assert!(k.stored_in(&file, storage + 1).unwrap());
        }
        signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
        take(&d, NEW_PIN).unwrap();
        d.lock(Why::Asked);
        unlock(&d, NEW_PIN).unwrap();
        stored(&d);
        assert_eq!(d.get_file("mail/files/1").unwrap(), b"file");
        assert!(d.get_file("mail/files/2").is_err(), "a deleted one came back");
    }

    // what does not read is set aside, whichever of the two it is
    #[test]
    fn what_an_app_keeps_here_and_does_not_read_is_set_aside() {
        for old_is_damaged in [false, true] {
            let (Kept(tmp, _), d) = with_saves();
            let dir = tmp.path().join("app");
            d.saves("notes").keep_here("notes/open", b"kept here").unwrap();
            let live = dir.join(STORAGE).join(saves::HERE);
            let old = dir.join(AGAIN).join(OLD).join(saves::HERE);
            copy(&live, &old);
            let name = names(&live).unwrap().remove(0);
            let damaged = if old_is_damaged { &old } else { &live };
            std::fs::write(damaged.join(&name), b"not a save").unwrap();
            carry(&dir).unwrap();
            assert!(olds(&dir).unwrap().is_empty());
            assert_eq!(std::fs::read(live.join(format!("{name}.unreadable-1"))).unwrap(), b"not a save", "old {old_is_damaged}");
            d.unlock_now(Some(OLD_PIN), &|_| Ok(())).unwrap();
            assert_eq!(d.saves("notes").read_here("notes/open").unwrap().as_deref(), Some(&b"kept here"[..]));
            d.lock(Why::Asked);
        }
    }

    // asked while locked, before the person decides
    #[test]
    fn the_locked_device_says_how_many_files_are_on_it_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        d.with_client_mut(|c| {
            for n in ["a.txt", "b.txt", "c.txt"] { c.put(n, b"x").map_err(|e| e.to_string())?; }
            c.delete("c.txt").map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        }).unwrap();
        assert_eq!(d.status().files_alone, Some(0), "unlocked, nothing is asked");
        d.lock(Why::Asked);
        assert!(d.status().files_alone >= Some(2));
        // a note without a number says nothing
        std::fs::write(d.storage_dir().join("unsent"), b"1").unwrap();
        assert_eq!(d.status().files_alone, None);
        std::fs::remove_file(d.storage_dir().join("unsent")).unwrap();
        assert_eq!(d.status().files_alone, Some(0));
    }
}
