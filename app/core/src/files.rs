//! Writing to a place the person picked (an attachment, an original, a
//! world saved from the app)

use std::io::Write;
use std::path::Path;

/// Why a place takes no file, in words a person can do something with
pub fn plain(e: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::PermissionDenied => "you may not save there".into(),
        K::ReadOnlyFilesystem => "that place can only be read".into(),
        K::StorageFull | K::QuotaExceeded => "there is no room left".into(),
        K::NotFound => "the folder is not there any more".into(),
        _ => e.to_string(),
    }
}

/// `name` for the `n`th try at a name nothing has: "plan.pdf", "plan (2).pdf"
pub fn numbered(name: &str, n: usize) -> String {
    match (n, name.rsplit_once('.')) {
        (0 | 1, _) => name.into(),
        (_, Some((stem, ext))) if !stem.is_empty() => format!("{stem} ({n}).{ext}"),
        _ => format!("{name} ({n})"),
    }
}

/// `bytes` in `dir` as `name`, or as the next name nothing there has: no file
/// that is there is written over
pub fn add_file(dir: &Path, name: &str, bytes: &[u8]) -> Result<std::path::PathBuf, String> {
    let to = (1..).map(|n| dir.join(numbered(name, n))).find(|p| p.symlink_metadata().is_err()).ok_or("no name is free")?;
    replace_file(&to, |f| f.write_all(bytes).map_err(|e| format!("{}: {}", to.display(), plain(&e))))?;
    Ok(to)
}

/// What `fill` writes, at `to`, whole or not at all: written beside it and
/// renamed over it once all of it is on the disk, so a full disk or a source
/// that stops leaves what `to` held, and nothing half written
pub fn replace_file<T>(to: &Path, fill: impl FnOnce(&mut std::fs::File) -> Result<T, String>) -> Result<T, String> {
    let why = |e: std::io::Error| format!("{}: {}", to.display(), plain(&e));
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let part = to.with_file_name(format!(".commonty-{}-{nanos}.part", std::process::id()));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&part).map_err(why)?;
    let done = fill(&mut f).and_then(|v| {
        f.flush().and_then(|()| f.sync_all()).map_err(why)?;
        std::fs::rename(&part, to).map_err(why)?;
        Ok(v)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}
