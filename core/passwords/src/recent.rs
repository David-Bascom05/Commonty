//! The passwords made last (docs/design/passwords.md, Passwords made): one
//! used in a form that is then never saved is still there. The last twenty,
//! each for thirty days, sealed as one value under a key made for them
//! from the entries' own user key and padded to a multiple of 1 KiB, in one
//! file of this device's own data folder, mode 0600: never in the vault's
//! storage, so it is not synced and no Bitwarden app sees it. Read only while
//! Passwords is open; gone when the device leaves the account and when
//! Passwords is turned off. A version without this ignores the file

use crate::crypto::SymKey;
use crate::draft::write_sealed;
use crate::vault::now_ms;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

const FILE: &str = "passwords-made";
/// so many at most
pub const MOST: usize = 20;
const KEEP_MS: i64 = 30 * 86_400_000;
/// longer than any the generator makes
const LONGEST: usize = 256;

// one at a time reads the file and writes it back, or removes it: a look behind
// the window would write back what a device leaving the account just removed
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn file(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

fn key(user: &SymKey) -> SymKey {
    user.derive(b"made\0seal")
}

// what the file holds, newest first, as `[{ password, at }]`: nothing when it
// is not there, cut short, or sealed under another key. One the disk does not
// give now is an error, so that nothing is written over it
fn held(dir: &Path, user: &SymKey) -> Result<Vec<Value>, String> {
    let sealed = match std::fs::read(file(dir)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("the passwords made before cannot be read: {e}")),
    };
    let text = String::from_utf8_lossy(&sealed);
    let Ok(opened) = key(user).decrypt_text(text.trim()) else { return Ok(Vec::new()) };
    Ok(serde_json::from_str(opened.trim()).unwrap_or_default())
}

/// Whether any are kept, readable or not
pub fn any(dir: &Path) -> bool {
    file(dir).exists()
}

/// Keeps a password that was made and used, on top; one that is there already moves up
pub fn keep(dir: &Path, user: &SymKey, password: &str) -> Result<(), String> {
    if password.is_empty() || password.len() > LONGEST {
        return Err("not a password that was made here".into());
    }
    let mut all = vec![json!({ "password": password, "at": now_ms() })];
    let _turn = turn();
    all.extend(held(dir, user)?.into_iter().filter(|m| m["password"] != password));
    all.truncate(MOST);
    #[cfg(test)]
    tests::between();
    write_sealed(&file(dir), &key(user), &Value::from(all).to_string())
}

/// Those kept, newest first
pub fn read(dir: &Path, user: &SymKey) -> Result<Vec<Value>, String> {
    held(dir, user)
}

/// Their thirty days, at `now`, a confirmed time and never only this device's
/// clock, which could take today's away: they begin when one is first seen by
/// it (`seen`; one from later than `now` is none), and what is through them goes
pub fn age(dir: &Path, user: &SymKey, now: i64) -> Result<(), String> {
    let _turn = turn();
    let all = held(dir, user)?;
    #[cfg(test)]
    tests::between();
    let mut left = all.clone();
    for m in &mut left {
        // five minutes: two clocks are never quite one
        if m["seen"].as_i64().is_none_or(|t| t > now.saturating_add(5 * 60 * 1000)) {
            m["seen"] = now.into();
        }
    }
    left.retain(|m| m["seen"].as_i64().is_some_and(|t| now.saturating_sub(t) < KEEP_MS));
    if left.is_empty() && !all.is_empty() {
        gone(dir);
    } else if left != all {
        write_sealed(&file(dir), &key(user), &Value::from(left).to_string())?;
    }
    Ok(())
}

/// Gone, all of them
pub fn drop_all(dir: &Path) {
    let _turn = turn();
    gone(dir);
}

fn gone(dir: &Path) {
    let _ = std::fs::remove_file(file(dir));
    let _ = std::fs::remove_file(file(dir).with_extension("tmp"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    thread_local! {
        static BETWEEN: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    // what a test has this thread do between reading the file and writing it back
    pub(super) fn between() {
        if let Some(f) = BETWEEN.take() {
            f();
        }
    }

    fn user(b: u8) -> SymKey {
        SymKey::from_bytes(&[b; 64]).unwrap()
    }

    fn words(all: &[Value]) -> Vec<&str> {
        all.iter().map(|m| m["password"].as_str().unwrap()).collect()
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("commonty-made-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_last_twenty_newest_first_and_each_once() {
        let d = dir("twenty");
        for n in 0..25 {
            keep(&d, &user(1), &format!("made-{n}")).unwrap();
        }
        keep(&d, &user(1), "made-20").unwrap();
        let all = read(&d, &user(1)).unwrap();
        assert_eq!(all.len(), MOST);
        assert_eq!(words(&all)[..3], ["made-20", "made-24", "made-23"]);
        assert_eq!(words(&all).iter().filter(|w| **w == "made-20").count(), 1);
        assert!(keep(&d, &user(1), "").is_err() && keep(&d, &user(1), &"x".repeat(300)).is_err());
    }

    #[test]
    fn after_thirty_days_one_is_gone_from_the_disk_too() {
        let d = dir("old");
        let (day, now) = (86_400_000, now_ms());
        let left = |at: i64| {
            age(&d, &user(1), at).unwrap();
            words(&read(&d, &user(1)).unwrap()).join(" ")
        };
        keep(&d, &user(1), "first").unwrap();
        assert_eq!(left(now), "first");
        keep(&d, &user(1), "second").unwrap();
        assert_eq!(left(now + 29 * day), "second first");
        assert_eq!(left(now + 31 * day), "second", "its own days begin when it was first seen");
        assert_eq!(left(now + 60 * day), "");
        assert!(!any(&d) && !file(&d).exists());
    }

    // Threat: a wrong clock takes today's away. One kept while the clock said
    // 2020, or 2090, and never seen at a confirmed time, has all its days; so
    // has one with a note from the future
    #[test]
    fn a_wrong_clock_takes_none_away() {
        let d = dir("clock");
        let (day, now) = (86_400_000, now_ms());
        let all = json!([{ "password": "2020", "at": now - 2500 * day }, { "password": "2090", "at": now + 23_000 * day }, { "password": "noted", "at": now, "seen": now + 40 * day }]);
        write_sealed(&file(&d), &key(&user(1)), &all.to_string()).unwrap();
        let left = |at: i64| {
            age(&d, &user(1), at).unwrap();
            read(&d, &user(1)).unwrap().len()
        };
        assert_eq!(read(&d, &user(1)).unwrap().len(), 3, "read at any time");
        keep(&d, &user(1), "next").unwrap();
        assert_eq!((left(now), left(now + 29 * day), left(now + 31 * day)), (4, 4, 0));
    }

    // Threat: the device leaves the account while a look, or a password just
    // used, has read the file and not written it back yet: it is not back after
    #[test]
    fn once_removed_nothing_writes_them_back() {
        type Writes = fn(&Path) -> Result<(), String>;
        let looks: [(&str, Writes); 2] = [("look", |d| age(d, &user(1), now_ms())), ("used", |d| keep(d, &user(1), "second"))];
        for (name, writes) in looks {
            let d = dir(name);
            keep(&d, &user(1), "first").unwrap();
            let ((read, has_read), (go, may_go), (removed, is_removed)) = (channel(), channel::<()>(), channel());
            std::thread::scope(|s| {
                s.spawn(|| {
                    BETWEEN.set(Some(Box::new(move || {
                        read.send(()).unwrap();
                        may_go.recv().unwrap();
                    })));
                    writes(&d).unwrap();
                });
                has_read.recv().unwrap();
                s.spawn(|| {
                    drop_all(&d);
                    removed.send(()).unwrap();
                });
                // removed in between, or still waiting for its turn
                let _ = is_removed.recv_timeout(Duration::from_millis(500));
                go.send(()).unwrap();
            });
            assert!(!any(&d), "{name}: written back after it was removed");
        }
    }

    #[test]
    fn nothing_of_them_is_readable_and_the_size_says_little() {
        let d = dir("sealed");
        keep(&d, &user(1), "correct-horse-battery").unwrap();
        let one = std::fs::read(file(&d)).unwrap();
        for word in ["correct", "horse", "password"] {
            assert!(!one.windows(word.len()).any(|w| w == word.as_bytes()), "{word} is readable");
        }
        keep(&d, &user(1), "another-one").unwrap();
        assert_eq!(std::fs::read(file(&d)).unwrap().len(), one.len(), "two are no larger than one");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(file(&d)).unwrap().permissions()) & 0o777, 0o600);
        assert!(read(&d, &user(2)).unwrap().is_empty(), "another key opens nothing");
        assert_eq!(read(&d, &user(1)).unwrap().len(), 2, "and takes nothing away");
        drop_all(&d);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
    }

    #[test]
    fn a_file_cut_short_shows_nothing_and_the_next_is_kept() {
        let d = dir("cut");
        std::fs::write(file(&d), b"2.abc|de").unwrap();
        assert!(read(&d, &user(1)).unwrap().is_empty());
        keep(&d, &user(1), "next").unwrap();
        assert_eq!(words(&read(&d, &user(1)).unwrap()), ["next"]);
    }

    // the disk does not give the file: it is said, and nothing is written over it
    #[test]
    fn one_that_cannot_be_read_now_is_not_written_over() {
        let d = dir("stuck");
        std::fs::create_dir(file(&d)).unwrap();
        assert!(read(&d, &user(1)).is_err());
        assert!(keep(&d, &user(1), "next").is_err());
        assert!(!file(&d).with_extension("tmp").exists());
    }
}
