// Restored paths are built only below the target, one checked name at a
// time, as the drive builds its names (files-drive.md, Names): a name from a
// backup is data, and `..`, separators or a drive prefix in it never move the
// path out of the target.

use crate::{Error, Result};
use std::path::{Component, Path, PathBuf};

/// Longer than a name may be here: 255 bytes, on Windows 255 UTF-16 units
pub fn too_long(name: &[u8]) -> bool {
    if cfg!(windows) {
        String::from_utf8_lossy(name).encode_utf16().count() > 255
    } else {
        name.len() > 255
    }
}

pub fn check_name(name: &[u8]) -> Result<()> {
    let bad = |why: &str| Err(Error::Refused(format!("unsafe name in backup: {why}")));
    if name.is_empty() {
        return bad("empty");
    }
    if name == b"." || name == b".." {
        return bad("dot entry");
    }
    if too_long(name) {
        return bad("longer than this system takes");
    }
    if name.iter().any(|&b| b == b'/' || b == 0) {
        return bad("separator or NUL");
    }
    // a backslash is a separator on Windows alone: elsewhere files have it in
    // their names, and must come back
    if cfg!(windows) && name.iter().any(|&b| b == b':' || b == b'\\' || b < 0x20) {
        return bad("separator, drive or stream marker");
    }
    Ok(())
}

#[cfg(unix)]
fn component(name: &[u8]) -> Result<&std::ffi::OsStr> {
    use std::os::unix::ffi::OsStrExt;
    Ok(std::ffi::OsStr::from_bytes(name))
}

#[cfg(not(unix))]
fn component(name: &[u8]) -> Result<&std::ffi::OsStr> {
    std::str::from_utf8(name)
        .map(std::ffi::OsStr::new)
        .map_err(|_| Error::Refused("a name that is not UTF-8 cannot be restored here".into()))
}

pub fn safe_join(target: &Path, names: &[Vec<u8>]) -> Result<PathBuf> {
    let mut p = target.to_path_buf();
    for n in names {
        check_name(n)?;
        let c = component(n)?;
        // one normal component, whatever the platform makes of the bytes
        let mut comps = Path::new(c).components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(_)), None) => p.push(c),
            _ => return Err(Error::Refused("unsafe name in backup".into())),
        }
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn hostile() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            Just(b"..".to_vec()),
            Just(b".".to_vec()),
            Just(b"/".to_vec()),
            Just(b"/etc".to_vec()),
            Just(b"a/../../b".to_vec()),
            Just(b"..\\..\\x".to_vec()),
            Just(b"C:".to_vec()),
            Just(b"C:\\Windows".to_vec()),
            Just(b"".to_vec()),
            Just(b"a\0b".to_vec()),
            proptest::collection::vec(any::<u8>(), 1..12),
            "[a-z.]{1,6}".prop_map(|s| s.into_bytes()),
        ]
    }

    proptest! {
        #[test]
        fn joined_paths_stay_below_target(names in proptest::collection::vec(hostile(), 0..6)) {
            let target = Path::new("/restore/target");
            if let Ok(p) = safe_join(target, &names) {
                prop_assert!(p.starts_with(target));
                let rest: Vec<_> = p.strip_prefix(target).unwrap().components().collect();
                prop_assert_eq!(rest.len(), names.len());
                prop_assert!(rest.iter().all(|c| matches!(c, Component::Normal(_))));
            }
        }
    }
}
