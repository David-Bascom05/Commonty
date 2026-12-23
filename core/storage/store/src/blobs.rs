//! The account's storage as an app gives it to the crates that keep its
//! things (Photos, Movies, Music): by name, by range, listed with a stamp,
//! and a record other devices write too changed in one step. It is here, in
//! core, so that no app has to use another's.

pub trait Blobs: Sync {
    fn get(&self, name: &str) -> Result<Vec<u8>, String>;
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
    /// A record other devices write too: read as they all left it, `change`d,
    /// and written over what was read. `join` merges conflict copies, where
    /// storage keeps them (`crate::merged::update`, which a
    /// person's own storage answers with); without any, this read then write.
    /// The record as it now is
    fn update(&self, name: &str, _join: crate::merged::Join, change: &mut crate::merged::Change) -> Result<Option<Vec<u8>>, String> {
        let there = self.list(name)?.iter().any(|(n, _)| n == name);
        let now = if there { Some(self.get(name)?) } else { None };
        match change(now.as_deref())? {
            Some(new) if Some(&new) != now.as_ref() => {
                self.put(name, &new)?;
                Ok(Some(new))
            }
            _ => Ok(now),
        }
    }
    /// Names under a prefix, each with a stamp that changes when it does.
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String>;
    /// Seconds since this device last took storage's state, if it has.
    fn age(&self) -> Option<i64>;
    /// A file written from a reader, for one too large to hold whole.
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        let mut all = Vec::new();
        r.read_to_end(&mut all).map_err(|e| e.to_string())?;
        self.put(name, &all)
    }

    /// `len` bytes of a file from `offset`, fewer at its end: a video's
    /// seek reads only what it shows.
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        let all = self.get(name)?;
        let start = usize::try_from(offset).unwrap_or(usize::MAX).min(all.len());
        let end = usize::try_from(offset.saturating_add(len)).unwrap_or(usize::MAX).min(all.len());
        Ok(all[start..end].to_vec())
    }

    /// A file whose bytes this device has elsewhere (an import's original,
    /// the pictures made from it): sent straight to the boxes where the
    /// app can, never kept in its cache (photos.md, Import). It may be named
    /// only once `sources_done` says every such file is stored.
    fn put_source(&self, name: &str, r: &mut dyn std::io::Read, _len: u64) -> Result<(), String> { self.put_reader(name, r) }
    /// Every `put_source` so far is stored.
    fn sources_done(&self) -> Result<(), String> { Ok(()) }
}

