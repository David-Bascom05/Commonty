//! What a box keeps for Commonty Records (docs/design/records.md, Boxes): each
//! object signed, written once and never changed, and a dropped one kept for
//! 90 days. A box needs no key for any of it.
use commonty_records_store::envelope;
use commonty_storage::boxes::PieceStore;
use std::io;

/// Where dropped objects wait, in the same owner's space
const DROPPED: &str = "dropped-records";
/// How long a dropped object is kept
pub const KEPT_SECS: u64 = 90 * 24 * 3600;
// old dropped objects cleared at one drop, so no request does unbounded work
const CLEARED: usize = 16;

pub enum Put {
    Stored,
    /// something else is already there: it is never changed
    Held,
    /// not signed for this name
    Unsigned,
}

/// Writes `name` (`inner` within its owner's space) if nothing whole is there
pub fn put(store: &dyn PieceStore, name: &str, inner: &str, body: &[u8]) -> io::Result<Put> {
    let Some(signed) = envelope::signed_name(inner, body) else { return Ok(Put::Unsigned) };
    if envelope::read(signed, body).is_none() {
        return Ok(Put::Unsigned);
    }
    match store.get(name) {
        Ok(held) if held == body => return Ok(Put::Stored),
        // one that no longer verifies has rotted: a whole copy replaces it
        Ok(held) if envelope::signed_name(inner, &held).is_some_and(|n| envelope::read(n, &held).is_some()) => return Ok(Put::Held),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    store.put(name, body).map(|_| Put::Stored)
}

/// Takes `name` out of the store, keeping it aside; `space` is the owner's
/// prefix of it
pub fn drop_one(store: &dyn PieceStore, space: &str, inner: &str, now: u64) -> io::Result<()> {
    let name = format!("{space}{inner}");
    let held = match store.get(&name) {
        Ok(held) => held,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    store.put(&format!("{space}{DROPPED}/{now:020}/{inner}"), &held)?;
    store.delete(&name)?;
    // the oldest come first by name
    let dir = format!("{space}{DROPPED}/");
    for old in store.list_page(&dir, "", CLEARED)? {
        let at = old.strip_prefix(&dir).and_then(|r| r.split('/').next()).and_then(|t| t.parse::<u64>().ok());
        if at.is_none_or(|at| now.saturating_sub(at) <= KEPT_SECS) {
            break;
        }
        store.delete(&old)?;
    }
    Ok(())
}

/// Whether a name in an owner's space is a records object
pub fn holds(inner: &str) -> bool {
    inner.starts_with("records/")
}
