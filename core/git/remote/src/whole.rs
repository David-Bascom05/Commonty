// Whether every pack of a repository is on this device. A small pack can be
// here while a large one is still to come: the branches stand, and files are
// missing. What is then made of the files (the search index, the counts of a
// front page) is made again once more is here. What an app before this kept
// says nothing of it, and is made again once
use std::path::Path;

pub(crate) const WHOLE: &str = "whole";
// what is here of the packs, and of which of these the index was made
const HELD: &str = "held";
const INDEXED: &str = "indexed";

fn read(kept: &Path, name: &str) -> Result<Option<String>, String> {
    let at = kept.join(name);
    let b = commonty_storage::kept::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    Ok(b.map(|b| String::from_utf8_lossy(&b).into_owned()))
}

fn write(kept: &Path, name: &str, held: &str) -> Result<(), String> {
    commonty_storage::boxes::atomic_write(kept, name, held.as_bytes(), None).map_err(|e| e.to_string())
}

/// What is here, as last taken in
pub(crate) fn held(kept: &Path) -> Result<Option<String>, String> {
    read(kept, HELD)
}

/// Packs were taken in, `packs` in all, before they are noted as here.
/// Without `more` nothing changed, whatever the boxes listed
pub(crate) fn took_in(kept: &Path, whole: bool, packs: usize, more: bool) -> Result<String, String> {
    let before = held(kept)?;
    if let Some(b) = before.as_ref().filter(|_| !more) {
        return Ok(b.clone());
    }
    let now = if whole { WHOLE.to_string() } else { format!("{packs} packs") };
    let stale = before.as_deref() != Some(WHOLE);
    if stale {
        crate::about::forget(kept)?;
    }
    if before.as_ref() != Some(&now) {
        write(kept, HELD, &now)?;
    }
    // and one that a count put there meanwhile
    if stale {
        crate::about::forget(kept)?;
    }
    Ok(now)
}

/// Whether the search index was made of all that is here
pub(crate) fn stands(kept: &Path, held: &str) -> Result<bool, String> {
    Ok(read(kept, INDEXED)?.is_some_and(|i| i == WHOLE || i == held))
}

/// Keeps the index with `save`, made of what is `held`
pub(crate) fn made(kept: &Path, held: &str, save: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let at = kept.join(INDEXED);
    std::fs::remove_file(&at).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| format!("{}: {e}", at.display()))?;
    save()?;
    write(kept, INDEXED, held)
}
