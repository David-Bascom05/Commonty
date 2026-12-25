// Restoring single files and folders (device-backups.md, Restoring single
// files): to where they were (only on the device they came from), or into a
// folder the member picks. Names from a backup are checked one at a time and
// joined only below the target (paths::safe_join), so a hostile name can
// never write outside it. A file is written beside its place under a
// temporary name and moved over it once whole, so a failed restore leaves
// what was there.

use commonty_backup::paths::{check_name, safe_join};
use commonty_backup::store::BackupStore;
use commonty_backup::tree::{read_file, read_tree, Content, Entry, Kind};
use commonty_backup::{Error, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Restored {
    pub files: u64,
    pub bytes: u64,
    pub skipped: Vec<(String, String)>,
}

fn temp_beside(p: &Path) -> PathBuf {
    let mut n = p.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    n.push(".commonty-restoring");
    p.with_file_name(n)
}

fn write_file(store: &dyn BackupStore, e: &Entry, dest: &Path) -> Result<u64> {
    let tmp = temp_beside(dest);
    let done = (|| -> Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        read_file(store, e, &mut f)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = done {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    // never through a link that stands where the file goes
    if std::fs::symlink_metadata(dest).is_ok_and(|m| m.file_type().is_symlink()) {
        let _ = std::fs::remove_file(&tmp);
        return Err(Error::Refused(format!("{} is a link", dest.display())));
    }
    std::fs::rename(&tmp, dest)?;
    let mtime = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(e.mtime_ns.max(0) as u64);
    if let Ok(f) = std::fs::File::options().write(true).open(dest) {
        let _ = f.set_modified(mtime);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dest, std::fs::Permissions::from_mode(e.mode & 0o7777));
    }
    Ok(e.size)
}

// `e` (a file or a whole folder) written as `dir`/`name`
pub fn restore_entry(store: &dyn BackupStore, e: &Entry, dir: &Path, name: &[u8], out: &mut Restored) -> Result<()> {
    check_name(name)?;
    let dest = safe_join(dir, &[name.to_vec()])?;
    match (&e.kind, &e.content) {
        (Kind::File, Content::Chunks(_)) => match write_file(store, e, &dest) {
            Ok(n) => {
                out.files += 1;
                out.bytes += n;
            }
            Err(err) => out.skipped.push((dest.display().to_string(), err.to_string())),
        },
        (Kind::File, Content::None) if e.size == 0 => {
            std::fs::File::create(&dest)?;
            out.files += 1;
        }
        (Kind::Dir, Content::Tree(refs)) => {
            match std::fs::symlink_metadata(&dest) {
                Ok(m) if m.is_dir() => {}
                Ok(_) => {
                    out.skipped.push((dest.display().to_string(), "something else is there".into()));
                    return Ok(());
                }
                Err(_) => std::fs::create_dir(&dest)?,
            }
            for c in read_tree(store, refs)? {
                if let Err(err) = check_name(&c.name) {
                    out.skipped.push((String::from_utf8_lossy(&c.name).into_owned(), err.to_string()));
                    continue;
                }
                let name = c.name.clone();
                restore_entry(store, &c, &dest, &name, out)?;
            }
        }
        _ => out.skipped.push((dest.display().to_string(), "not a file or folder".into())),
    }
    Ok(())
}

// into a picked folder: a name already there gets " (restored)", then a number
pub fn free_name(dir: &Path, name: &[u8]) -> Vec<u8> {
    let s = String::from_utf8_lossy(name).into_owned();
    if !dir.join(&s).exists() {
        return name.to_vec();
    }
    let (stem, ext) = match s.rfind('.') {
        Some(i) if i > 0 => (&s[..i], &s[i..]),
        _ => (s.as_str(), ""),
    };
    for n in 1.. {
        let cand = if n == 1 { format!("{stem} (restored){ext}") } else { format!("{stem} (restored {n}){ext}") };
        if !dir.join(&cand).exists() {
            return cand.into_bytes();
        }
    }
    unreachable!()
}

// where an entry was: its root folder and its names below it
pub fn origin(root: &[u8], names: &[Vec<u8>]) -> Result<(PathBuf, Vec<u8>)> {
    let root = PathBuf::from(String::from_utf8_lossy(root).into_owned());
    if !root.is_absolute() {
        return Err(Error::Refused("the backup's folder is not a full path".into()));
    }
    let Some((last, dirs)) = names.split_last() else { return Err(Error::Refused("pick a file or folder".into())) };
    let dir = safe_join(&root, dirs)?;
    std::fs::create_dir_all(&dir)?;
    Ok((dir, last.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::{back_up, find, scan, Plan};
    use crate::progress::Progress;
    use crate::store::MemSink;

    #[test]
    fn restores_a_folder_into_a_picked_one_and_a_file_where_it_was() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("src/docs/deep")).unwrap();
        std::fs::write(d.path().join("src/docs/a.txt"), b"one").unwrap();
        std::fs::write(d.path().join("src/docs/deep/b.txt"), b"two").unwrap();
        let plan = Plan { folders: vec![d.path().join("src")], ..Plan::default() };
        let mut store = MemSink::new();
        let p = Progress::default();
        let out = back_up(&mut store, "a1", 1, &scan(&plan, &p), None, true, &p).unwrap();
        let root = &out.snapshot.roots[0];
        let docs = find(&store, root, &[b"docs".to_vec()]).unwrap().unwrap();
        let to = d.path().join("to");
        std::fs::create_dir(&to).unwrap();
        let mut r = Restored::default();
        restore_entry(&store, &docs, &to, &free_name(&to, b"docs"), &mut r).unwrap();
        assert_eq!((r.files, r.bytes), (2, 6));
        assert_eq!(std::fs::read(to.join("docs/deep/b.txt")).unwrap(), b"two");
        assert_eq!(free_name(&to, b"docs"), b"docs (restored)");

        std::fs::write(d.path().join("src/docs/a.txt"), b"changed").unwrap();
        let a = find(&store, root, &[b"docs".to_vec(), b"a.txt".to_vec()]).unwrap().unwrap();
        let (dir, name) = origin(&root.path, &[b"docs".to_vec(), b"a.txt".to_vec()]).unwrap();
        restore_entry(&store, &a, &dir, &name, &mut Restored::default()).unwrap();
        assert_eq!(std::fs::read(d.path().join("src/docs/a.txt")).unwrap(), b"one");
        assert!(!d.path().join("src/docs/a.txt.commonty-restoring").exists());
    }

    #[test]
    fn restore_never_escapes_target() {
        let d = tempfile::tempdir().unwrap();
        let e = Entry::new(b"x", Kind::File);
        for bad in [&b".."[..], b"../x", b"/etc/passwd", b"a/b", b"", b"."] {
            assert!(restore_entry(&MemSink::new(), &e, d.path(), bad, &mut Restored::default()).is_err(), "{bad:?}");
            assert!(origin(b"/home/x", &[bad.to_vec(), b"f".to_vec()]).is_err(), "{bad:?}");
        }
        assert!(origin(b"relative", &[b"f".to_vec()]).is_err());
    }
}
