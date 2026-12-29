//! The device's read copy (docs/design/records.md, Reading on the device):
//! each table's shown values in pages of about 4,096 records, held in columns,
//! each column of each page sealed by itself and opened only when looked at.
//! Declared indexes and the word index are sorted pages of (key, record).
//! What changed since it was built is laid over it.
use std::sync::Arc;
use crate::{Key, Value};
use crate::batch::Kind;
use crate::codec::{Reader, Writer};
use crate::state::Cells;
use crate::{words, LogId, RecordId, Seal};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const MAGIC: &[u8; 4] = b"CRV1";
const ROWS: usize = 4096;
/// The pseudo-log view pages are sealed under
const PAGE_LOG: LogId = *b"records view\0\0\0\0";

/// A record's shown values by field; a set field's members, length-prefixed
pub type Record = BTreeMap<String, Vec<u8>>;

/// What is indexed: `(table, field)` pairs by value, and fields to search by word
#[derive(Clone, Debug, Default)]
pub struct Declared {
    pub by_value: Vec<(String, String)>,
    pub words: Vec<(String, String)>,
}

/// The record as an app sees it, or none if there is none or it is deleted
pub fn record(cells: &Cells, table: &str, id: &RecordId) -> Option<Record> {
    let of_it = cells.record(table, id);
    shape(of_it.iter().map(|(k, v)| (k, &**v)))
}

/// What the cells of one record show
fn shape<'a>(cells: impl Iterator<Item = (&'a Key, &'a [Value])> + Clone) -> Option<Record> {
    let mut out = Record::new();
    for (key, values) in cells.clone() {
        let Some(value) = crate::state::shown(key.kind, values) else { continue };
        if key.kind == Kind::Member {
            let mut w = Writer::default();
            w.bytes(&key.member);
            out.entry(key.field.to_string()).or_default().extend(w.0);
        } else if key.kind != Kind::Counter {
            out.insert(key.field.to_string(), value.bytes.clone());
        } else if !counted_elsewhere(cells.clone(), key, value) {
            let sum = out.get(&*key.field).map_or(0, |b| number(b)).wrapping_add(number(&value.bytes));
            out.insert(key.field.to_string(), sum.to_le_bytes().to_vec());
        }
    }
    (!out.is_empty() && !crate::state::marks_deleted(cells)).then_some(out)
}

/// What tells where a part of a counter that was made again came from: the one
/// it was counted as, from which batch of that log on
pub fn origin(was: &[u8], from: u64) -> [u8; 16] {
    let mut out = [0; 16];
    out.copy_from_slice(&crate::hash(&[&b"made again"[..], &from.to_le_bytes(), was].concat())[..16]);
    out
}

/// Whether what `key` holds was made again from a count that holds it itself:
/// the log it was written in counts after all, or a checkpoint counted it there.
/// Its last change is the same then. Nothing need be written for that, which
/// a log closed since could not
fn counted_elsewhere<'a>(cells: impl Iterator<Item = (&'a Key, &'a [Value])>, key: &Key, value: &Value) -> bool {
    let Some(from) = key.member.get(16..32) else { return false };
    let mut others = cells.filter(|(k, _)| k.kind == key.kind && k.field == key.field && k.member != key.member);
    others.any(|(k, v)| {
        let Some(there) = v.last().filter(|v| v.time == value.time && number(&v.bytes) >= number(&value.bytes)) else { return false };
        // made again twice from the same: one of them counts
        k.member.get(16..32) == Some(from) && (number(&there.bytes), &k.member) > (number(&value.bytes), &key.member)
            || k.member.len() == 16 && (0..=there.at.n).any(|n| origin(&k.member, n) == from)
    })
}

fn number(b: &[u8]) -> u64 {
    b.try_into().map_or(0, u64::from_le_bytes)
}

/// A column of one page: where each row's value ends, then the values
struct Column<'a> {
    ends: &'a [u8],
    values: &'a [u8],
}

impl<'a> Column<'a> {
    fn read(bytes: &'a [u8], rows: usize) -> Option<Column<'a>> {
        (bytes.len() >= rows * 4).then(|| {
            let (ends, values) = bytes.split_at(rows * 4);
            Column { ends, values }
        })
    }
    /// Empty means the record has no such field
    fn get(&self, row: usize) -> &'a [u8] {
        let end = |i: usize| self.ends.get(i * 4..i * 4 + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap_or_default()) as usize);
        let from = if row == 0 { 0 } else { end(row - 1) };
        self.values.get(from..end(row)).unwrap_or_default()
    }
}

/// Where a built image is read from, a piece at a time: it need not be in memory
pub trait Image: Send + Sync {
    fn size(&self) -> usize;
    /// `len` bytes from `at`; none if they cannot all be had
    fn read(&self, at: usize, len: usize) -> Option<Vec<u8>>;
}

impl Image for Vec<u8> {
    fn size(&self) -> usize {
        self.len()
    }
    fn read(&self, at: usize, len: usize) -> Option<Vec<u8>> {
        Some(self.get(at..at.checked_add(len)?)?.to_vec())
    }
}

/// A sealed blob of the image
struct Blob {
    at: (usize, usize),
    /// the number it was sealed under
    n: u64,
}

/// The most opened pages kept at hand, in bytes
const CACHE: usize = 8 << 20;

/// The blobs opened lately, the least used let go first
#[derive(Default)]
struct Cache {
    held: BTreeMap<u64, (u64, Arc<Vec<u8>>)>,
    bytes: usize,
    clock: u64,
}

impl Cache {
    fn get(&mut self, n: u64) -> Option<Arc<Vec<u8>>> {
        self.clock += 1;
        let held = self.held.get_mut(&n)?;
        held.0 = self.clock;
        Some(held.1.clone())
    }

    fn put(&mut self, n: u64, bytes: Arc<Vec<u8>>) {
        self.clock += 1;
        self.bytes += bytes.len();
        if let Some((_, old)) = self.held.insert(n, (self.clock, bytes)) {
            self.bytes -= old.len();
        }
        while self.bytes > CACHE && self.held.len() > 1 {
            let Some(oldest) = self.held.iter().min_by_key(|(_, v)| v.0).map(|(n, _)| *n) else { break };
            if let Some((_, gone)) = self.held.remove(&oldest) {
                self.bytes -= gone.len();
            }
        }
    }
}

struct Page {
    first: RecordId,
    rows: usize,
    ids: Blob,
    columns: Vec<Blob>,
}

struct Table {
    fields: Vec<String>,
    pages: Vec<Page>,
}

/// Sorted `(key, id)` entries, in pages each known by its first key
struct Index {
    pages: Vec<(Vec<u8>, Blob)>,
}

pub struct View<S: Seal> {
    image: Box<dyn Image>,
    opened: Mutex<Cache>,
    seal: S,
    declared: Declared,
    tables: BTreeMap<String, Table>,
    by_value: BTreeMap<(String, String), Index>,
    by_word: BTreeMap<String, Index>,
    /// records changed since the image was built; none: gone
    over: BTreeMap<(String, RecordId), Option<Record>>,
    damaged: AtomicBool,
}

/// Builds the sealed image of `cells`
pub fn build<S: Seal>(cells: &Cells, declared: &Declared, seal: &S) -> Vec<u8> {
    // ids and field names first; the records themselves a page at a time, so
    // that they are never all held a second time
    let mut tables: BTreeMap<Arc<str>, (Vec<RecordId>, BTreeSet<String>)> = BTreeMap::new();
    let mut last: Option<(Arc<str>, RecordId)> = None;
    let mut of_one: Vec<(Key, Vec<Value>)> = Vec::new();
    let mut note = |of_one: &[(Key, Vec<Value>)]| {
        let Some((key, _)) = of_one.first() else { return };
        if let Some(r) = shape(of_one.iter().map(|(k, v)| (k, v.as_slice()))) {
            let (ids, fields) = tables.entry(key.table.clone()).or_default();
            ids.push(key.record);
            for name in r.into_keys() {
                if !fields.contains(&name) {
                    fields.insert(name);
                }
            }
        }
    };
    cells.each(|key, values| {
        if last.as_ref() != Some(&(key.table.clone(), key.record)) {
            note(&of_one);
            of_one.clear();
            last = Some((key.table.clone(), key.record));
        }
        of_one.push((key.clone(), values.to_vec()));
    });
    note(&of_one);
    let mut blobs = Writer::default();
    let mut n = 0u64;
    let mut put = |dir: &mut Writer, plain: &[u8]| {
        let sealed = seal.seal(&PAGE_LOG, n, plain);
        n += 1;
        dir.varint(blobs.0.len() as u64);
        dir.varint(sealed.len() as u64);
        blobs.raw(&sealed);
    };
    let searched: BTreeSet<&str> = declared.words.iter().map(|w| w.0.as_str()).collect();
    let mut by_value: Vec<Vec<(Vec<u8>, RecordId)>> = vec![Vec::new(); declared.by_value.len()];
    let mut by_word: Vec<Vec<(Vec<u8>, RecordId)>> = vec![Vec::new(); searched.len()];
    let mut dir = Writer::default();
    dir.varint(tables.len() as u64);
    for (name, (ids, fields)) in &tables {
        dir.bytes(name.as_bytes());
        dir.varint(fields.len() as u64);
        for f in fields {
            dir.bytes(f.as_bytes());
        }
        dir.varint(ids.len().div_ceil(ROWS) as u64);
        for page in ids.chunks(ROWS) {
            let rows: Vec<(RecordId, Record)> = page.iter().filter_map(|id| Some((*id, record(cells, name, id)?))).collect();
            dir.raw(&page[0]);
            dir.varint(page.len() as u64);
            put(&mut dir, &page.concat());
            for field in fields {
                let mut ends = Vec::with_capacity(page.len() * 4);
                let mut values = Vec::new();
                for (_, r) in &rows {
                    values.extend_from_slice(r.get(field).map_or(&[][..], Vec::as_slice));
                    ends.extend_from_slice(&(values.len() as u32).to_le_bytes());
                }
                ends.extend(values);
                put(&mut dir, &ends);
            }
            for (id, r) in &rows {
                for ((table, field), entries) in declared.by_value.iter().zip(&mut by_value) {
                    if table.as_str() == &**name {
                        entries.extend(r.get(field).map(|v| (v.clone(), *id)));
                    }
                }
                if let Some(i) = searched.iter().position(|t| **t == **name) {
                    by_word[i].extend(filed(declared, name, r).into_iter().map(|w| (w.into_bytes(), *id)));
                }
            }
        }
    }
    let mut index = |dir: &mut Writer, mut entries: Vec<(Vec<u8>, RecordId)>| {
        entries.sort_unstable();
        dir.varint(entries.len().div_ceil(ROWS) as u64);
        for page in entries.chunks(ROWS) {
            let mut w = Writer::default();
            for (key, id) in page {
                w.bytes(key);
                w.raw(id);
            }
            dir.bytes(&page[0].0);
            put(dir, &w.0);
        }
    };
    dir.varint(declared.by_value.len() as u64);
    for ((table, field), entries) in declared.by_value.iter().zip(by_value) {
        dir.bytes(table.as_bytes());
        dir.bytes(field.as_bytes());
        index(&mut dir, entries);
    }
    dir.varint(searched.len() as u64);
    for (table, entries) in searched.iter().zip(by_word) {
        dir.bytes(table.as_bytes());
        index(&mut dir, entries);
    }
    let mut image = Writer::default();
    image.raw(MAGIC);
    let sealed = seal.seal(&PAGE_LOG, u64::MAX, &dir.0);
    image.bytes(&sealed);
    image.raw(&blobs.0);
    image.0
}

/// The words a record is filed under
fn filed(declared: &Declared, table: &str, r: &Record) -> Vec<String> {
    let mut out: Vec<String> = declared
        .words
        .iter()
        .filter(|w| w.0 == table)
        .filter_map(|w| r.get(&w.1))
        .flat_map(|v| words::index(&String::from_utf8_lossy(v)))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

impl<S: Seal + Sync> View<S> {
    /// Reads the directory only: what it costs grows with pages, not records
    pub fn open(image: impl Image + 'static, declared: Declared, seal: S) -> Option<View<S>> {
        let size = image.size();
        let head = image.read(0, size.min(MAGIC.len() + 10))?;
        let mut r = Reader(&head);
        if r.raw(4)? != MAGIC {
            return None;
        }
        let len = usize::try_from(r.varint()?).ok()?;
        let from = head.len() - r.0.len();
        let dir = seal.open(&PAGE_LOG, u64::MAX, &image.read(from, len)?)?;
        let base = from + len;
        let mut n = 0u64;
        let mut blob = |d: &mut Reader| -> Option<Blob> {
            let at = base.checked_add(usize::try_from(d.varint()?).ok()?)?;
            let len = usize::try_from(d.varint()?).ok()?;
            let at = (at, at.checked_add(len).filter(|end| *end <= size)?);
            n += 1;
            Some(Blob { at, n: n - 1 })
        };
        let mut d = Reader(&dir);
        let mut tables = BTreeMap::new();
        for _ in 0..d.count(3)? {
            let name = d.str()?.to_string();
            let mut fields = Vec::new();
            for _ in 0..d.count(1)? {
                fields.push(d.str()?.to_string());
            }
            let mut pages = Vec::new();
            for _ in 0..d.count(19)? {
                let first = d.array()?;
                let rows = usize::try_from(d.varint()?).ok().filter(|r| *r <= ROWS)?;
                let ids = blob(&mut d)?;
                let mut columns = Vec::with_capacity(fields.len());
                for _ in 0..fields.len() {
                    columns.push(blob(&mut d)?);
                }
                pages.push(Page { first, rows, ids, columns });
            }
            tables.insert(name, Table { fields, pages });
        }
        let mut index = |d: &mut Reader| -> Option<Index> {
            let mut pages = Vec::new();
            for _ in 0..d.count(3)? {
                let first = d.bytes()?.to_vec();
                pages.push((first, blob(d)?));
            }
            Some(Index { pages })
        };
        let mut by_value = BTreeMap::new();
        for _ in 0..d.count(3)? {
            let key = (d.str()?.to_string(), d.str()?.to_string());
            by_value.insert(key, index(&mut d)?);
        }
        let mut by_word = BTreeMap::new();
        for _ in 0..d.count(2)? {
            let table = d.str()?.to_string();
            by_word.insert(table, index(&mut d)?);
        }
        d.done().then_some(View { image: Box::new(image), opened: Mutex::default(), seal, declared, tables, by_value, by_word, over: BTreeMap::new(), damaged: AtomicBool::new(false) })
    }

    /// Lays a record's state now over the image
    pub fn changed(&mut self, cells: &Cells, table: &str, id: RecordId) {
        self.lay(table, id, record(cells, table, &id));
    }

    /// The same, from a record's state kept with the image; none: gone
    pub fn lay(&mut self, table: &str, id: RecordId, state: Option<Record>) {
        self.over.insert((table.to_string(), id), state);
    }

    /// How many records are laid over the image
    pub fn laid(&self) -> usize {
        self.over.len()
    }

    /// A blob that does not open reads as empty and marks the image damaged
    fn bytes(&self, blob: &Blob) -> Arc<Vec<u8>> {
        if let Some(held) = self.opened.lock().ok().and_then(|mut c| c.get(blob.n)) {
            return held;
        }
        let sealed = self.image.read(blob.at.0, blob.at.1 - blob.at.0);
        let Some(plain) = sealed.and_then(|s| self.seal.open(&PAGE_LOG, blob.n, &s)) else {
            self.damaged.store(true, Ordering::Relaxed);
            return Arc::default();
        };
        let plain = Arc::new(plain);
        if let Ok(mut cache) = self.opened.lock() {
            cache.put(blob.n, plain.clone());
        }
        plain
    }

    /// Whether a page looked at did not open: the image is to be built again
    pub fn damaged(&self) -> bool {
        self.damaged.load(Ordering::Relaxed)
    }

    fn id(ids: &[u8], row: usize) -> Option<RecordId> {
        ids.get(row * 16..row * 16 + 16)?.try_into().ok()
    }

    /// Up to `limit` record ids of a table, in id order: a screen's first list
    pub fn list(&self, table: &str, limit: usize) -> Vec<RecordId> {
        let mut out: BTreeSet<RecordId> = self.over.iter().filter(|(k, v)| k.0 == table && v.is_some()).map(|(k, _)| k.1).collect();
        if let Some(t) = self.tables.get(table) {
            let mut taken = 0;
            'pages: for page in &t.pages {
                let ids = self.bytes(&page.ids);
                for row in 0..page.rows {
                    let Some(id) = Self::id(&ids, row) else { continue };
                    if !self.over.contains_key(&(table.to_string(), id)) {
                        out.insert(id);
                        taken += 1;
                        if taken >= limit {
                            break 'pages;
                        }
                    }
                }
            }
        }
        out.into_iter().take(limit).collect()
    }

    /// One field of one record
    pub fn get(&self, table: &str, id: &RecordId, field: &str) -> Option<Vec<u8>> {
        if let Some(over) = self.over.get(&(table.to_string(), *id)) {
            return over.as_ref()?.get(field).cloned();
        }
        let t = self.tables.get(table)?;
        let column = t.fields.iter().position(|f| f == field)?;
        let p = t.pages.partition_point(|p| p.first <= *id).checked_sub(1)?;
        let page = &t.pages[p];
        let ids = self.bytes(&page.ids);
        let (mut low, mut high) = (0, page.rows);
        while low < high {
            let mid = (low + high) / 2;
            match Self::id(&ids, mid)?.cmp(id) {
                std::cmp::Ordering::Less => low = mid + 1,
                std::cmp::Ordering::Greater => high = mid,
                std::cmp::Ordering::Equal => {
                    let column = self.bytes(&page.columns[column]);
                    let value = Column::read(&column, page.rows)?.get(mid);
                    return (!value.is_empty()).then(|| value.to_vec());
                }
            }
        }
        None
    }

    /// Every record whose `field` passes `keep`, without an index: one column
    /// of each page, on every core
    pub fn scan(&self, table: &str, field: &str, keep: impl Fn(&[u8]) -> bool + Sync) -> Vec<RecordId> {
        let mut out: Vec<RecordId> = Vec::new();
        if let Some((t, column)) = self.tables.get(table).and_then(|t| Some((t, t.fields.iter().position(|f| f == field)?))) {
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            let each = t.pages.len().div_ceil(cores).max(1);
            let keep = &keep;
            std::thread::scope(|s| {
                let threads: Vec<_> = t
                    .pages
                    .chunks(each)
                    .map(|pages| {
                        s.spawn(move || {
                            let mut found = Vec::new();
                            for page in pages {
                                let column = self.bytes(&page.columns[column]);
                                let Some(values) = Column::read(&column, page.rows) else { continue };
                                let mut ids = None;
                                for row in 0..page.rows {
                                    let v = values.get(row);
                                    if !v.is_empty() && keep(v) {
                                        let ids = ids.get_or_insert_with(|| self.bytes(&page.ids));
                                        found.extend(Self::id(ids, row));
                                    }
                                }
                            }
                            found
                        })
                    })
                    .collect();
                for t in threads {
                    out.extend(t.join().unwrap_or_default());
                }
            });
        }
        if !self.over.is_empty() {
            out.retain(|id| !self.over.contains_key(&(table.to_string(), *id)));
            let now = self.over.iter().filter(|(k, v)| k.0 == table && v.as_ref().and_then(|v| v.get(field)).is_some_and(|v| !v.is_empty() && keep(v)));
            out.extend(now.map(|(k, _)| k.1));
            out.sort_unstable();
        }
        out
    }

    /// The ids filed under the keys from `from` on while `matches` holds
    fn walk(&self, index: &Index, from: &[u8], matches: impl Fn(&[u8]) -> bool) -> Vec<RecordId> {
        let mut out = Vec::new();
        // the last page that begins before `from` may hold it
        let start = index.pages.partition_point(|p| p.0.as_slice() < from).saturating_sub(1);
        'pages: for (first, blob) in index.pages.iter().skip(start) {
            if first.as_slice() > from && !matches(first) {
                break;
            }
            let held = self.bytes(blob);
            let mut r = Reader(&held);
            while !r.done() {
                let Some((key, id)) = r.bytes().and_then(|k| Some((k, r.array()?))) else { break };
                if key < from {
                    continue;
                }
                if !matches(key) {
                    break 'pages;
                }
                out.push(id);
            }
        }
        out
    }

    /// Records whose indexed `field` is exactly `value`; none if not declared
    pub fn find(&self, table: &str, field: &str, value: &[u8]) -> Vec<RecordId> {
        let key = (table.to_string(), field.to_string());
        let Some(index) = self.by_value.get(&key) else { return Vec::new() };
        let mut out = self.walk(index, value, |k| k == value);
        if !self.over.is_empty() {
            out.retain(|id| !self.over.contains_key(&(table.to_string(), *id)));
            out.extend(self.over.iter().filter(|(k, v)| k.0 == table && v.as_ref().is_some_and(|v| v.get(field).is_some_and(|v| v == value))).map(|(k, _)| k.1));
            out.sort_unstable();
        }
        out
    }

    /// Records with a filed word beginning with each word of `text`
    pub fn search(&self, table: &str, text: &str) -> Vec<RecordId> {
        let wanted = words::query(text);
        let mut found: Option<BTreeSet<RecordId>> = None;
        for word in &wanted {
            let w = word.as_bytes();
            let ids: BTreeSet<RecordId> = self.by_word.get(table).map_or_else(Vec::new, |i| self.walk(i, w, |k| k.starts_with(w))).into_iter().collect();
            found = Some(match found {
                Some(f) => f.intersection(&ids).copied().collect(),
                None => ids,
            });
        }
        let mut out = found.unwrap_or_default();
        if !self.over.is_empty() && !wanted.is_empty() {
            out.retain(|id| !self.over.contains_key(&(table.to_string(), *id)));
            for ((t, id), r) in &self.over {
                let Some(r) = r.as_ref().filter(|_| t == table) else { continue };
                let filed = filed(&self.declared, table, r);
                if wanted.iter().all(|w| filed.iter().any(|f| f.starts_with(w.as_str()))) {
                    out.insert(*id);
                }
            }
        }
        out.into_iter().collect()
    }
}
