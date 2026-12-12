// The device's copies of repositories (`Local::bare`) under its recently
// viewed budget (Settings, cacheMb), least recently used taken away first.
// A copy never holds what storage lacks: its refs are only ever set to the
// tips storage lists, signed (`fill`), and a push's pack is taken in and
// answered only once storage has it (serve.rs, `push`), the pushing clone
// keeping it otherwise. A copy taken away is mirrored again when next read.
// What this device kept beside it (records, tips seen, its card) stays.
use std::path::{Path, PathBuf};
use std::sync::{RwLock, RwLockReadGuard};

// held while anything reads or writes a copy; a trim runs only when nothing does
static USE: RwLock<()> = RwLock::new(());

/// Held by every reader and writer of a copy: no copy is taken away meanwhile.
pub fn using() -> RwLockReadGuard<'static, ()> {
    USE.read().unwrap_or_else(|e| e.into_inner())
}

/// A copy just read or written, for the least recently used order.
pub fn used(kept: &Path) {
    let _ = std::fs::create_dir_all(kept);
    let _ = std::fs::File::create(kept.join("used"));
}

fn size(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if !m.is_dir() {
        return m.len();
    }
    std::fs::read_dir(p).map_or(0, |d| d.filter_map(|e| e.ok()).map(|e| size(&e.path())).sum())
}

// each copy under these git folders: (its folder, its kept folder, when last used)
fn copies(dirs: &[PathBuf]) -> Vec<(PathBuf, PathBuf, std::time::SystemTime)> {
    let mut out = Vec::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d.join("repos")) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            let bare = e.path();
            let Some(key) = bare.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".git")).map(str::to_string) else { continue };
            let kept = d.join("kept").join(&key);
            let when = std::fs::metadata(kept.join("used"))
                .or_else(|_| std::fs::metadata(&bare))
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            out.push((bare, kept, when));
        }
    }
    out
}

/// What the copies under these git folders hold, in bytes.
pub fn held(dirs: &[PathBuf]) -> u64 {
    copies(dirs).iter().map(|(b, _, _)| size(b)).sum()
}

/// The copies under these git folders brought within `cap` bytes, least
/// recently used first, never the most recent one. Nothing while any copy
/// is in use (it is tried again after the next read). What it took away.
pub fn trim(dirs: &[PathBuf], cap: u64) -> u64 {
    trim_under(&USE, dirs, cap)
}

fn trim_under(lock: &RwLock<()>, dirs: &[PathBuf], cap: u64) -> u64 {
    let Ok(_alone) = lock.try_write() else { return 0 };
    let mut all: Vec<(PathBuf, PathBuf, std::time::SystemTime, u64)> =
        copies(dirs).into_iter().map(|(b, k, w)| { let s = size(&b); (b, k, w, s) }).collect();
    all.sort_by_key(|c| c.2);
    let mut total: u64 = all.iter().map(|c| c.3).sum();
    let mut freed = 0;
    let newest = all.len().saturating_sub(1);
    for (bare, kept, _, s) in all.into_iter().take(newest) {
        if total <= cap {
            break;
        }
        // the packs list first: a copy half taken away is mirrored whole again
        let _ = std::fs::remove_file(kept.join("packs"));
        if std::fs::remove_dir_all(&bare).is_ok() {
            total -= s;
            freed += s;
        }
    }
    freed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(dir: &Path, key: &str, bytes: usize, age: u64) {
        let bare = dir.join("repos").join(format!("{key}.git"));
        std::fs::create_dir_all(bare.join("objects/pack")).unwrap();
        std::fs::write(bare.join("HEAD"), b"ref: refs/heads/main\n").unwrap();
        std::fs::write(bare.join("objects/pack/p.pack"), vec![0u8; bytes]).unwrap();
        let kept = dir.join("kept").join(key);
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join("packs"), b"p\n").unwrap();
        std::fs::write(kept.join("seen"), b"marks").unwrap();
        used(&kept);
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
        std::fs::File::options().write(true).open(kept.join("used")).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn the_least_recently_used_copies_go_first_and_keep_what_was_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let (own, shared) = (tmp.path().join("git"), tmp.path().join("git-shared/r/t"));
        copy(&own, "old", 3000, 300);
        copy(&shared, "mid", 3000, 200);
        copy(&own, "new", 3000, 100);
        let dirs = vec![own.clone(), shared.clone()];
        let lock = RwLock::new(());
        let trim = |d: &[PathBuf], cap| trim_under(&lock, d, cap);
        let all = held(&dirs);
        assert!(all >= 9000);
        // within budget: nothing goes
        assert_eq!(trim(&dirs, all), 0);
        // room for two: the oldest goes, its packs list with it, its records stay
        assert!(trim(&dirs, all - 1) >= 3000);
        assert!(!own.join("repos/old.git").exists());
        assert!(!own.join("kept/old/packs").exists() && own.join("kept/old/seen").exists());
        assert!(shared.join("repos/mid.git/HEAD").exists() && own.join("repos/new.git/HEAD").exists());
        // no room at all: every copy but the newest
        trim(&dirs, 0);
        assert!(!shared.join("repos/mid.git").exists());
        assert!(own.join("repos/new.git/HEAD").exists(), "the copy just used stays");
    }

    #[test]
    fn a_copy_in_use_is_never_taken_away() {
        let tmp = tempfile::tempdir().unwrap();
        let own = tmp.path().join("git");
        copy(&own, "a", 1000, 200);
        copy(&own, "b", 1000, 100);
        let dirs = vec![own.clone()];
        let lock = RwLock::new(());
        let trim = |d: &[PathBuf], cap| trim_under(&lock, d, cap);
        {
            let _reading = lock.read().unwrap();
            assert_eq!(trim(&dirs, 0), 0);
            assert!(own.join("repos/a.git/HEAD").exists());
        }
        assert!(trim(&dirs, 0) > 0);
        assert!(!own.join("repos/a.git").exists());
    }
}
