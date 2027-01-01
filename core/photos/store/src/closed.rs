//! What shows as one in the timeline (commonty-photos-core, closed.rs), as
//! this device last worked it out: kept sealed here and never in storage.
//! It may be older than the library, so a photo is left out of the timeline
//! only while the one on top of it is in it.
use crate::Photos;
use commonty_photos_core::closed::Closed;
use commonty_photos_core::index::Entry;
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, PoisonError, RwLock};

const KEPT: &str = "closed";

/// Shared by every copy of the library; none until it is asked for.
pub(crate) type Held = Arc<RwLock<Option<Arc<Closed>>>>;

/// The timeline with each group as the one on top of it.
pub(crate) fn as_one(c: &Closed, all: Vec<Entry>) -> Vec<Entry> {
    if c.is_empty() { return all; }
    let there: HashSet<[u8; 32]> = all.iter().filter(|e| c.of(&e.id).is_some()).map(|e| e.id).collect();
    all.into_iter().filter(|e| c.over(&e.id).is_none_or(|top| !there.contains(top))).collect()
}

impl Photos {
    /// Another number after every change.
    pub fn turn(&self) -> u64 { self.turn }

    /// A record that does not read is none: it is made again.
    pub fn closed(&self) -> Arc<Closed> {
        if let Some(c) = self.closed.read().unwrap_or_else(PoisonError::into_inner).as_ref() { return c.clone(); }
        let read = || Arc::new(self.locals().get(KEPT).ok().flatten().and_then(|b| Closed::read(&b)).unwrap_or_default());
        self.closed.write().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(read).clone()
    }

    /// How many of the timeline's photos are under another, by the month that
    /// one is in: its months count what shows, and the person has these too.
    pub fn under(&self) -> BTreeMap<u32, u32> {
        let mut by = BTreeMap::new();
        for (top, of) in self.closed().tops().filter_map(|top| Some((self.get(top, false)?, self.shows_for(top)?))) {
            *by.entry(commonty_photos_core::library::entry(top).month()).or_default() += of.len() as u32 - 1;
        }
        by
    }

    /// Whether it is another than before. Nothing is left of it on the disk
    /// once it is empty.
    pub fn close(&self, c: Closed) -> Result<bool, String> {
        if *self.closed() == c { return Ok(false); }
        self.locals().put(KEPT, &c.bytes())?;
        *self.closed.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(c));
        Ok(true)
    }

    /// Those a photo of the timeline shows for, itself among them; none for
    /// one that shows for itself.
    pub fn shows_for(&self, id: &[u8; 32]) -> Option<Vec<[u8; 32]>> {
        let of: Vec<_> = self.closed().of(id)?.iter().filter(|i| self.get(i, false).is_some_and(|x| x.trashed.is_none() && !x.hidden && !x.archived())).copied().collect();
        (of.len() > 1 && of.contains(id)).then_some(of)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::index::Media;
    fn e(n: u8) -> Entry { Entry { id: [n; 32], taken: i64::from(n), offset_minutes: 0, bytes: 1, width: 1, height: 1, media: Media::Photo, flags: 0, sure: commonty_photos_core::dates::Sure::Minute, duration_ms: 0 } }

    #[test]
    fn an_old_grouping_never_makes_a_photo_vanish() {
        let b: Vec<u8> = [&[1u8; 32][..], &3u32.to_le_bytes(), &[1; 32], &[2; 32], &[3; 32]].concat();
        let c = Closed::read(&b).unwrap();
        let is = |all: &[u8]| as_one(&c, all.iter().map(|n| e(*n)).collect()).iter().map(|e| e.id[0]).collect::<Vec<_>>();
        assert_eq!(is(&[1, 2, 3, 4]), [1, 4]);
        // the one on top went meanwhile, to Trash, Hidden or the Archive
        assert_eq!(is(&[2, 3, 4]), [2, 3, 4]);
    }
}
