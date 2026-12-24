//! Writing to a place the person picked (an attachment, an original, a
//! world saved from the app)

use std::io::Write;
use std::path::Path;

/// What `fill` writes, at `to`, whole or not at all: written beside it and
/// renamed over it once all of it is on the disk, so a full disk or a source
/// that stops leaves what `to` held, and nothing half written
pub fn replace_file<T>(to: &Path, fill: impl FnOnce(&mut std::fs::File) -> Result<T, String>) -> Result<T, String> {
    let why = |e: std::io::Error| format!("{}: {e}", to.display());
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
