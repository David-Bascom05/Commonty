//! The passwords made last (docs/design/passwords.md, Passwords made): one
//! used in a form that is then never saved is still there. The last twenty,
//! none older than thirty days, sealed as one value under a key made for them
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

const FILE: &str = "passwords-made";
/// so many at most
pub const MOST: usize = 20;
const KEEP_MS: i64 = 30 * 86_400_000;
/// longer than any the generator makes
const LONGEST: usize = 256;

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

fn young(all: &[Value], now: i64) -> Vec<Value> {
    all.iter().filter(|m| m["at"].as_i64().is_some_and(|at| now - at < KEEP_MS)).take(MOST).cloned().collect()
}

/// Keeps a password that was made and used, on top; one that is there already moves up
pub fn keep(dir: &Path, user: &SymKey, password: &str) -> Result<(), String> {
    if password.is_empty() || password.len() > LONGEST {
        return Err("not a password that was made here".into());
    }
    let now = now_ms();
    let mut all = vec![json!({ "password": password, "at": now })];
    all.extend(held(dir, user)?.into_iter().filter(|m| m["password"] != password));
    write_sealed(&file(dir), &key(user), &Value::from(young(&all, now)).to_string())
}

/// Those kept, newest first; what is too old goes from the disk too
pub fn read(dir: &Path, user: &SymKey) -> Result<Vec<Value>, String> {
    let all = held(dir, user)?;
    let left = young(&all, now_ms());
    if left.is_empty() && !all.is_empty() {
        drop_all(dir);
    } else if left.len() < all.len() {
        // not written now: read again, it is left out again
        let _ = write_sealed(&file(dir), &key(user), &Value::from(left.clone()).to_string());
    }
    Ok(left)
}

/// Gone, all of them
pub fn drop_all(dir: &Path) {
    let _ = std::fs::remove_file(file(dir));
    let _ = std::fs::remove_file(file(dir).with_extension("tmp"));
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let day = 86_400_000;
        let write = |ages: &[i64]| {
            let all: Vec<Value> = ages.iter().map(|a| json!({ "password": format!("{a} days"), "at": now_ms() - a * day })).collect();
            write_sealed(&file(&d), &key(&user(1)), &Value::from(all).to_string()).unwrap();
        };
        write(&[1, 29, 31]);
        assert_eq!(words(&read(&d, &user(1)).unwrap()), ["1 days", "29 days"]);
        assert_eq!(words(&held(&d, &user(1)).unwrap()), ["1 days", "29 days"], "on the disk");
        write(&[31]);
        assert!(read(&d, &user(1)).unwrap().is_empty());
        assert!(!file(&d).exists());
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
