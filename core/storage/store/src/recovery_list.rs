//! Long signed lists (piece requirements, placement groups, receipt pins) kept
//! outside the object that signs them. The signed object names an ordered
//! index of content-addressed chunks; readers verify and decode one chunk at a
//! time, so memory stays at one chunk however long the list grows.
use crate::{recovery::{MetadataChunk, METADATA_CHUNK}, Error};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ListRef {
    pub count: u64,
    pub chunks: Vec<MetadataChunk>,
}

/// Lists longer than this leave the signed object.
pub const INLINE_LIMIT: usize = 8 << 10;
static INLINE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(INLINE_LIMIT);
/// Tests only: lower the inline limit so small fixtures take the chunked path.
#[doc(hidden)]
pub fn set_inline_limit_for_tests(limit: usize) { INLINE.store(limit.min(INLINE_LIMIT), std::sync::atomic::Ordering::Relaxed); }
/// 65,536 chunks of 256 KiB: far past any supported library, still a bound.
pub const MOST_CHUNKS: usize = 1 << 16;

pub type Fetch<'a> = &'a dyn Fn(&MetadataChunk) -> Result<Vec<u8>, Error>;
pub type Sink<'a> = &'a mut dyn FnMut(&str, &[u8]) -> Result<(), Error>;

/// The present inline limit.
pub fn inline_limit() -> usize { INLINE.load(std::sync::atomic::Ordering::Relaxed) }

/// Whether `items` stays inline: its compact JSON fits INLINE_LIMIT.
pub fn fits_inline<T: Serialize>(items: &[T]) -> bool {
    crate::recovery::bounded_json(&items, INLINE.load(std::sync::atomic::Ordering::Relaxed)).is_ok()
}

/// Packing into JSON arrays of at most METADATA_CHUNK bytes. A chunk ends at
/// the first item whose own hash says so, about every 16 KiB, or 64 KiB in a
/// list past 8 MiB (its index would grow too long): equal lists always give
/// equal chunks, so any party holding the list can recreate and check them, and
/// a list that changed in one place gives the same chunks but one or two.
pub fn split<T: Serialize>(items: &[T], sink: Sink) -> Result<ListRef, Error> { split_iter(items.iter(), sink) }

/// `split` over items made as they are asked for, twice: none is kept.
pub fn split_iter<T: Serialize>(items: impl Iterator<Item = T> + Clone, sink: Sink) -> Result<ListRef, Error> {
    let mut total = 0usize;
    for item in items.clone() { total = total.saturating_add(item_len(&item)?); }
    let mut splitter = Splitter::new(total, sink);
    for item in items { splitter.push(&item)?; }
    splitter.finish()
}

const CUT_ABOUT: usize = 16 << 10;
const LONG_LIST: usize = 8 << 20;

/// An item's bytes in a list: what `Splitter::new`'s total adds up.
pub fn item_len<T: Serialize>(item: &T) -> Result<usize, Error> {
    Ok(serde_json::to_vec(item).map_err(|_| Error::Corrupt("recovery list item"))?.len())
}

/// `split` one item at a time, for sequences produced by a callback.
pub struct Splitter<'a> {
    sink: Sink<'a>,
    chunks: Vec<MetadataChunk>,
    count: u64,
    buf: Vec<u8>,
    about: usize,
}
impl<'a> Splitter<'a> {
    /// `total`: the items' `item_len`s together, which decides the cutting.
    pub fn new(total: usize, sink: Sink<'a>) -> Self {
        Self { sink, chunks: Vec::new(), count: 0, buf: b"[".to_vec(), about: if total > LONG_LIST { CUT_ABOUT * 4 } else { CUT_ABOUT } }
    }
    fn emit(&mut self) -> Result<(), Error> {
        self.buf.push(b']');
        let part = MetadataChunk { digest: *blake3::hash(&self.buf).as_bytes(), len: self.buf.len() as u32 };
        (self.sink)(&part.name(), &self.buf)?;
        self.chunks.push(part);
        if self.chunks.len() > MOST_CHUNKS { return Err(Error::Refused("recovery list exceeds its chunk count".into())); }
        self.buf.clear();
        self.buf.push(b'[');
        Ok(())
    }
    pub fn push<T: Serialize>(&mut self, item: &T) -> Result<(), Error> {
        self.count += 1;
        let json = serde_json::to_vec(item).map_err(|_| Error::Corrupt("recovery list item"))?;
        if json.len() + 2 > METADATA_CHUNK { return Err(Error::Refused("recovery list item exceeds its chunk".into())); }
        if self.buf.len() > 1 && self.buf.len() + 1 + json.len() + 1 > METADATA_CHUNK { self.emit()?; }
        if self.buf.len() > 1 { self.buf.push(b','); }
        // the chance in proportion to the item's size
        let ends = u64::from_le_bytes(blake3::hash(&json).as_bytes()[..8].try_into().unwrap()) % (self.about as u64) < json.len() as u64;
        self.buf.extend(json);
        if ends && self.buf.len() >= self.about / 4 { self.emit()?; }
        Ok(())
    }
    pub fn finish(mut self) -> Result<ListRef, Error> {
        if self.buf.len() > 1 { self.emit()?; }
        Ok(ListRef { count: self.count, chunks: self.chunks })
    }
}

/// Reads a list chunk by chunk, checking each chunk's length and digest
/// before decoding it, and the total count at the end.
pub struct Cursor<'a, T> {
    list: &'a ListRef,
    fetch: Fetch<'a>,
    next_chunk: usize,
    items: std::vec::IntoIter<T>,
    seen: u64,
}

impl<'a, T: DeserializeOwned> Cursor<'a, T> {
    pub fn new(list: &'a ListRef, fetch: Fetch<'a>) -> Result<Self, Error> {
        if list.chunks.len() > MOST_CHUNKS || list.chunks.iter().any(|c| c.len as usize > METADATA_CHUNK || c.len < 2) {
            return Err(Error::Tampered("recovery list index"));
        }
        Ok(Self { list, fetch, next_chunk: 0, items: Vec::new().into_iter(), seen: 0 })
    }
    pub fn read(&mut self) -> Result<Option<T>, Error> {
        loop {
            if let Some(item) = self.items.next() {
                self.seen += 1;
                if self.seen > self.list.count { return Err(Error::Tampered("recovery list count")); }
                return Ok(Some(item));
            }
            let Some(part) = self.list.chunks.get(self.next_chunk) else {
                if self.seen != self.list.count { return Err(Error::Tampered("recovery list count")); }
                return Ok(None);
            };
            self.next_chunk += 1;
            let bytes = (self.fetch)(part)?;
            if bytes.len() != part.len as usize || blake3::hash(&bytes).as_bytes() != &part.digest {
                return Err(Error::Tampered("recovery list chunk"));
            }
            let items: Vec<T> = serde_json::from_slice(&bytes).map_err(|_| Error::Corrupt("recovery list chunk"))?;
            if items.is_empty() { return Err(Error::Tampered("empty recovery list chunk")); }
            self.items = items.into_iter();
        }
    }
}

/// An inline list or a chunked one, read the same way.
pub enum Items<'a, T> {
    Inline(std::slice::Iter<'a, T>),
    Listed(Cursor<'a, T>),
}

impl<'a, T: DeserializeOwned + Clone> Items<'a, T> {
    pub fn of(inline: &'a [T], list: Option<&'a ListRef>, fetch: Fetch<'a>) -> Result<Self, Error> {
        match list {
            None => Ok(Items::Inline(inline.iter())),
            Some(_) if !inline.is_empty() => Err(Error::Tampered("recovery list both inline and chunked")),
            Some(list) => Ok(Items::Listed(Cursor::new(list, fetch)?)),
        }
    }
    pub fn read(&mut self) -> Result<Option<T>, Error> {
        match self {
            Items::Inline(items) => Ok(items.next().cloned()),
            Items::Listed(cursor) => cursor.read(),
        }
    }
}

/// A commit's pin list sent as chunks (any size; the request carries only the
/// index). Each chunk is read from `store` under the commit's namespace
/// `prefix`, checked for length and digest, and every pin must follow the one
/// before it (the sorted, deduplicated list `split` packs). `each` sees the
/// namespace-relative pin; one chunk is held at a time.
pub fn each_pin(store: &dyn crate::boxes::PieceStore, prefix: &str, list: &ListRef,
    each: &mut dyn FnMut((String, [u8; 32])) -> Result<(), Error>) -> Result<(), Error> {
    let fetch = |part: &MetadataChunk| Ok(store.get_range(&format!("{prefix}{}", part.name()), 0, part.len as u64 + 1)?);
    let mut cursor = Cursor::<(String, [u8; 32])>::new(list, &fetch)?;
    let mut last: Option<(String, [u8; 32])> = None;
    while let Some(pin) = cursor.read()? {
        if last.as_ref().is_some_and(|l| *l >= pin) { return Err(Error::Tampered("unordered recovery pin list")); }
        last = Some(pin.clone());
        each(pin)?;
    }
    Ok(())
}

/// The whole list, each pin under `prefix`: what the authority's ledger holds.
pub fn read_pins(store: &dyn crate::boxes::PieceStore, prefix: &str, list: &ListRef) -> std::io::Result<Vec<(String, [u8; 32])>> {
    let mut pins = Vec::with_capacity((list.count as usize).min(1 << 20));
    each_pin(store, prefix, list, &mut |(name, digest)| { pins.push((format!("{prefix}{name}"), digest)); Ok(()) }).map_err(|e| match e {
        Error::Io(e) => e,
        e => std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()),
    })?;
    Ok(pins)
}

pub fn no_chunks(_: &MetadataChunk) -> Result<Vec<u8>, Error> {
    Err(Error::NotFound("recovery list chunk resolver required".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    #[test]
    fn split_is_deterministic_and_cursor_rejects_tampering() {
        let items: Vec<(String, [u8; 32])> = (0..20_000u32).map(|i| (format!("pieces/{i:08}"), [i as u8; 32])).collect();
        let mut store = BTreeMap::new();
        let list = split(&items, &mut |name, bytes| { store.insert(name.to_string(), bytes.to_vec()); Ok(()) }).unwrap();
        assert!(list.chunks.len() > 4);
        assert_eq!(split(&items, &mut |_, _| Ok(())).unwrap(), list);
        assert!(store.values().all(|b| b.len() <= METADATA_CHUNK));
        let fetch = |p: &MetadataChunk| store.get(&p.name()).cloned().ok_or(Error::NotFound("chunk".into()));
        let mut cursor = Cursor::<(String, [u8; 32])>::new(&list, &fetch).unwrap();
        let mut read = Vec::new();
        while let Some(item) = cursor.read().unwrap() { read.push(item); }
        assert_eq!(read, items);
        let mut short = list.clone(); short.count -= 1;
        let mut cursor = Cursor::<(String, [u8; 32])>::new(&short, &fetch).unwrap();
        assert!((0..items.len()).try_for_each(|_| cursor.read().map(|_| ())).is_err());
        let mut swapped = list.clone(); swapped.chunks.swap(0, 1);
        let mut cursor = Cursor::<(String, [u8; 32])>::new(&swapped, &fetch).unwrap();
        let first = cursor.read().unwrap().unwrap();
        assert_ne!(first, items[0], "order is the index's order; callers check sortedness");
        let mut corrupt = store.clone(); corrupt.values_mut().next().unwrap()[5] ^= 1;
        let fetch = |p: &MetadataChunk| corrupt.get(&p.name()).cloned().ok_or(Error::NotFound("chunk".into()));
        let mut cursor = Cursor::<(String, [u8; 32])>::new(&list, &fetch).unwrap();
        assert!((0..items.len()).try_for_each(|_| cursor.read().map(|_| ())).is_err());
    }
}
