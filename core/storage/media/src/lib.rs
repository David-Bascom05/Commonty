//! What a library of a person's photos or films over a space's storage is
//! kept with, on a device: the storage as the app gives it (`Blobs`), the
//! fingerprint that keeps one file once, a kept original's header, the
//! device's own sealed copies (`cache`), and when a freed file may go
pub mod cache;
pub mod fingerprint;
pub mod kept;

/// How long an original marked unreferenced is kept before it is freed.
pub const GRACE: i64 = 7 * 86_400;
/// A mark dated this far past this device's clock means the clocks
/// disagree: nothing is freed while they do.
pub const CLOCK_DOUBT: i64 = 3600;

/// The account's storage, as the app gives it.
pub trait Blobs: Sync {
    fn get(&self, name: &str) -> Result<Vec<u8>, String>;
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
    /// A record other devices write too: read as they all left it, `change`d,
    /// and written over what was read. `join` merges conflict copies, where
    /// storage keeps them (`commonty_storage::merged::update`, which a
    /// person's own storage answers with); without any, this read then write.
    /// The record as it now is
    fn update(&self, name: &str, _join: commonty_storage::merged::Join, change: &mut commonty_storage::merged::Change) -> Result<Option<Vec<u8>>, String> {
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
    /// `mine`, a record as a person here changed it (or, with `_person` false,
    /// as the app did by itself), made from `before`, which
    /// this device read when its stamp was `seen`: saved without waiting for
    /// what is only elsewhere (`commonty_storage::merged::change_on`, which a
    /// person's own storage answers with). Its stamp, and the record as it
    /// now is; no stamp where that is not known
    fn change(&self, name: &str, join: commonty_storage::merged::Join, _seen: Option<&str>, before: &[u8], mine: &[u8], _person: bool) -> Result<(Option<String>, Vec<u8>), String> {
        let gone = "another device removed it";
        let now = self.update(name, join, &mut |now| {
            join(Some(before), now.ok_or(gone)?, mine).map(Some).ok_or_else(|| format!("{name} does not read, so it is left as it is"))
        })?;
        Ok((None, now.ok_or(gone)?))
    }
    /// `update`, without waiting for what is only elsewhere: then `change` is
    /// told of nothing, and what it makes is joined with that later
    fn update_here(&self, name: &str, join: commonty_storage::merged::Join, change: &mut commonty_storage::merged::Change) -> Result<Option<Vec<u8>>, String> {
        self.update(name, join, change)
    }
    /// The records under a prefix that stand though another device deleted them
    /// (`commonty_storage::merged::outlived`), where storage can say so
    fn outlived(&self, _prefix: &str) -> Result<Vec<commonty_storage::merged::Outlived>, String> { Ok(vec![]) }
    /// Such a record is to stay (`commonty_storage::merged::stands`). False:
    /// not now, and `outlived` still has it
    fn stands(&self, _name: &str) -> Result<bool, String> { Ok(false) }
    /// The names under a prefix that were deleted; `update` still reads what
    /// each said last
    fn deleted(&self, _prefix: &str) -> Result<Vec<String>, String> { Ok(vec![]) }
    /// A new file; its stamp where that is known
    fn put_stamped(&self, name: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.put(name, bytes)?;
        Ok(None)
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
