//! Setting the device up again (Forgot PIN, `sign_in_again` in account.rs) on
//! the disk. The new storage is made in `again/commonty` beside the old one.
//! Once signed in it takes the old one's place, and what was saved while
//! locked, and the apps' saves still waiting, are carried from the old one
//! into it: they are sealed to the account, not to the key that is gone.
//! The app can stop at any point of this and the next start goes on:
//!
//! - `again/taking` is there from the sign-in until the new storage is in
//!   place and the new key is this device's;
//! - `again/old`, `again/old-2`... are storages replaced. One goes only when
//!   nothing in it is still to be carried.
use crate::device::{AGAIN, STORAGE};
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

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    step();
    #[cfg(test)]
    if FAILS.with_borrow(|f| f.as_ref().is_some_and(|f| to.to_string_lossy().contains(f.as_str()))) {
        return Err(io::Error::other("fails on purpose"));
    }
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

/// The sign-in went through: from here on the new storage is this device's,
/// whenever the app ends
pub(crate) fn taking(dir: &Path) -> io::Result<()> {
    kept::write(&dir.join(AGAIN).join(TAKING), b"1")?;
    step();
    Ok(())
}

pub(crate) fn is_taking(dir: &Path) -> bool {
    dir.join(AGAIN).join(TAKING).exists()
}

/// The new storage is in place under the new key; also when it never was
pub(crate) fn taken(dir: &Path) -> io::Result<()> {
    step();
    match std::fs::remove_file(dir.join(AGAIN).join(TAKING)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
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
        let mut moved = Ok(());
        for f in CARRIED {
            moved = moved.and(move_all(&old.join(f), &live.join(f)));
        }
        done = done.and(moved.and_then(|()| emptied(&old)));
    }
    saves::folder(&live).replaced();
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
            if !b.exists() || from.ends_with(saves::HERE) && saves::written_later(&a, &b)? {
                rename(&a, &b)?;
            } else if from.ends_with(saves::HERE) || kept::read(&a)?.is_some_and(|x| kept::read(&b).is_ok_and(|y| y.as_ref() == Some(&x))) {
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
    for old in olds(dir).map_err(text)? {
        for f in [INBOX, INBOX_HELD, saves::HERE] {
            done = done.and(move_all(&old.join(f), &dir.join(STORAGE).join(f)).map_err(text));
        }
        done = done.and(saves::give_left(&old, c)).and_then(|()| emptied(&old).map_err(text));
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
    use crate::devkey::{DEVICE_KEY, DEVICE_KEY_AGAIN};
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
        store.put(DEVICE_KEY_AGAIN, &key, Some(pin)).unwrap();
        d.again.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn take(d: &Arc<Device>, pin: &str) -> Result<Step, String> {
        d.again_taken(&Some(Zeroizing::new(pin.into())), Step { done: true, ..Default::default() })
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
        d.saves("notes").save_now(DRAFT, b"typed while locked", None).unwrap();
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

    // a draft typed in the new storage before the old one's was carried: both
    #[test]
    fn a_name_both_storages_have_is_kept_twice() {
        for cut in [false, true] {
            let (Kept(tmp, fresh), d) = with_saves();
            let dir = tmp.path().join("app");
            signed_in_beside(&d, &dir, NEW_PIN, OLD_PIN, &fresh);
            FAILS.set(Some(format!("{STORAGE}/{}/", saves::FOLDER)));
            take(&d, NEW_PIN).unwrap();
            FAILS.set(None);
            d.lock(Why::Asked);
            d.saves("notes").save_now(DRAFT, b"typed since", None).unwrap();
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
