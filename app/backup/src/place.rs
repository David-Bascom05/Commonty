// Where an entry of a backup was, to put it back there (`Put::Back`): only on
// the device it came from. The folders between are made again when they are
// gone; a link in the place of one is not followed.

use commonty_backup::paths::safe_join;
use commonty_backup::{Error, Result};
use std::path::{Path, PathBuf};

#[cfg(unix)]
fn root_path(b: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(std::ffi::OsStr::from_bytes(b))
}

#[cfg(not(unix))]
fn root_path(b: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(b).into_owned())
}

/// The folder an entry goes back into: `root` is the backup's folder, `names`
/// the entry's names below it, its own the last
pub fn origin(root: &[u8], names: &[Vec<u8>]) -> Result<PathBuf> {
    let root = root_path(root);
    if !root.is_absolute() {
        return Err(Error::Refused("the backup's folder is not a full path".into()));
    }
    let Some((_, dirs)) = names.split_last() else { return Err(Error::Refused("pick a file or folder".into())) };
    // every name looked at before anything is made
    safe_join(&root, dirs)?;
    std::fs::create_dir_all(&root)?;
    let mut at = root;
    for d in dirs {
        at = safe_join(&at, std::slice::from_ref(d))?;
        folder(&at)?;
    }
    Ok(at)
}

fn folder(p: &Path) -> Result<()> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(Error::Refused(format!("{} is no longer a folder", p.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(std::fs::create_dir(p)?),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::path_bytes;

    #[test]
    fn a_place_is_made_again_and_never_outside_its_root() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        let key = path_bytes(&root);
        let names = [b"a".to_vec(), b"b".to_vec(), b"f.txt".to_vec()];
        assert_eq!(origin(&key, &names).unwrap(), root.join("a/b"));
        assert!(root.join("a/b").is_dir());
        for bad in [&b".."[..], b"../x", b"/etc", b"a/b", b"", b"."] {
            assert!(origin(&key, &[bad.to_vec(), b"f".to_vec()]).is_err(), "{bad:?}");
        }
        assert!(origin(b"relative", &[b"f".to_vec()]).is_err());
        assert!(origin(&key, &[]).is_err());
        // a file, or a link, where a folder was
        std::fs::write(root.join("a/file"), b"x").unwrap();
        assert!(origin(&key, &[b"a".to_vec(), b"file".to_vec(), b"f".to_vec()]).is_err());
        #[cfg(unix)]
        {
            let out = d.path().join("outside");
            std::fs::create_dir(&out).unwrap();
            std::os::unix::fs::symlink(&out, root.join("link")).unwrap();
            assert!(origin(&key, &[b"link".to_vec(), b"new".to_vec(), b"f".to_vec()]).is_err());
            assert!(!out.join("new").exists());
        }
    }
}
