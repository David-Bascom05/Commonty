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
    // beside another of that name dropped in the same second, never over it
    let mut at = now;
    let aside = loop {
        let aside = format!("{space}{DROPPED}/{at:020}/{inner}");
        match store.get(&aside) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => break aside,
            Err(e) => return Err(e),
            Ok(there) if there == held => break aside,
            Ok(_) => at += 1,
        }
    };
    store.put(&aside, &held)?;
    store.delete(&name)?;
    // the oldest come first by name. `now` is the box's clock, and the device
    // that asks signed with its own within two minutes of it; one dated ahead
    // of now stays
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

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::boxes::MemStore;

    const DAY: u64 = 24 * 3600;

    /// Dropped objects go only past their 90 days, the one asked for never at
    /// once, and one dated ahead of now or without a date not at all
    #[test]
    fn what_is_dropped_waits_its_ninety_days() {
        let store = MemStore::default();
        let drop = |name: &str, bytes: &[u8], day: u64| {
            store.put(&format!("o/x/records/{name}"), bytes).unwrap();
            drop_one(&store, "o/x/", &format!("records/{name}"), day * DAY).unwrap();
            store.list("o/x/dropped-records/").unwrap().len()
        };
        assert_eq!(drop("a", b"a", 100), 1);
        // the same name in the same second: beside it, not over it
        assert_eq!(drop("a", b"another", 100), 2);
        assert_eq!(drop("b", b"b", 190), 3);
        // a second past the ninety days
        store.put("o/x/records/c", b"c").unwrap();
        drop_one(&store, "o/x/", "records/c", 190 * DAY + 2).unwrap();
        assert_eq!(store.list("o/x/dropped-records/").unwrap().len(), 2, "both of day 100 go");
        // a clock that was years ahead for one drop, and right again
        let ahead = MemStore::default();
        ahead.put("o/x/records/d", b"d").unwrap();
        drop_one(&ahead, "o/x/", "records/d", 9000 * DAY).unwrap();
        ahead.put("o/x/records/e", b"e").unwrap();
        drop_one(&ahead, "o/x/", "records/e", 200 * DAY).unwrap();
        assert_eq!(ahead.list("o/x/dropped-records/").unwrap().len(), 2);
        ahead.put("o/x/dropped-records/undated/records/f", b"f").unwrap();
        ahead.put("o/x/records/g", b"g").unwrap();
        drop_one(&ahead, "o/x/", "records/g", 400 * DAY).unwrap();
        assert!(ahead.get("o/x/dropped-records/undated/records/f").is_ok());
    }
}
