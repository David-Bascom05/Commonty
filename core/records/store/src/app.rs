//! What an app uses (docs/design/records.md, Using it). An app declares its
//! tables and typed fields once; it then edits and reads through them. A field's
//! type fixes how it merges, so an app cannot write one field two ways, and it
//! never handles stamps, logs, keys or files.
//!
//! ```
//! use commonty_records_store::app::{Set, Table, Text};
//! const NOTES: Table = Table::new("notes", 1);
//! const TITLE: Text = Text::new("title");
//! const TAGS: Set = Set::new("tags");
//! # fn run(db: &mut commonty_records_store::app::Db) -> Result<(), commonty_records_store::Error> {
//! let note = db.edit(&NOTES, |e| {
//!     let note = e.new_record();
//!     e.put(note, TITLE, "Shopping");
//!     e.add(note, TAGS, "home");
//!     note
//! })?;
//! assert_eq!(db.text(&NOTES, note, TITLE).as_deref(), Some("Shopping"));
//! # Ok(()) }
//! ```
use crate::seal::Keys;
use crate::store::{Error, Store};
use commonty_records::codec::Reader;
use commonty_records::replica::set;
use commonty_records::view::{self, Declared, View};
use commonty_records::{Kind, LogId, Op, RecordId, Seal};
use commonty_storage::boxes::PieceStore;
use std::collections::BTreeSet;

/// The table that says which app version may write another
const TABLES: &str = "_tables";
const VERSION: &str = "version";
const DELETED: &str = commonty_records::state::DELETED;

/// A table an app declares. `version` is the app's version of it: raise it when
/// older apps must no longer write it, and they show it read-only.
#[derive(Clone, Copy, Debug)]
pub struct Table {
    name: &'static str,
    version: u64,
}

// a name an app may not take: the store's own
const fn own_name(name: &str) -> bool {
    let b = name.as_bytes();
    let d = DELETED.as_bytes();
    if b.is_empty() || b[0] == b'_' {
        return false;
    }
    if b.len() != d.len() {
        return true;
    }
    let mut i = 0;
    while i < b.len() {
        if b[i] != d[i] {
            return true;
        }
        i += 1;
    }
    false
}

impl Table {
    /// `name` must not start with `_` (checked when the app is compiled)
    pub const fn new(name: &'static str, version: u64) -> Table {
        assert!(own_name(name), "a table name the store keeps for itself");
        Table { name, version }
    }
}

macro_rules! field {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug)]
        pub struct $name(&'static str);
        impl $name {
            pub const fn new(name: &'static str) -> $name {
                assert!(own_name(name), "a field name the store keeps for itself");
                $name(name)
            }
        }
    };
}
field!(
    /// Text; the last write wins
    Text
);
field!(
    /// Bytes; the last write wins. For an ordered list, keep a
    /// [`position`] here.
    Bytes
);
field!(
    /// Text every value of which is kept when two devices change it apart, for
    /// the person to choose (a password)
    Kept
);
field!(
    /// Text where the latest by the writer's clock shows (where a film was
    /// left)
    Latest
);
field!(
    /// A set of texts: adding beats a removal that had not seen the addition
    Set
);
field!(
    /// A number every device adds to; nothing is lost when two add apart
    Counter
);

/// A field whose writes are one value
pub trait Single: Copy {
    #[doc(hidden)]
    fn spec(self) -> (&'static str, Kind);
}
macro_rules! single {
    ($($t:ident $kind:ident),*) => {$(
        impl Single for $t {
            fn spec(self) -> (&'static str, Kind) {
                (self.0, Kind::$kind)
            }
        }
    )*};
}
single!(Text Latest, Bytes Latest, Kept Both, Latest Newest);

/// One change being made: all of it is written, or none
pub struct Edit<'a> {
    table: &'static str,
    log: LogId,
    cells: &'a commonty_records::Cells,
    ops: Vec<Op>,
    failed: bool,
}

impl Edit<'_> {
    pub fn new_record(&mut self) -> RecordId {
        commonty_storage::crypto::random_bytes::<16>().unwrap_or_else(|_| {
            self.failed = true;
            [0; 16]
        })
    }

    fn push(&mut self, id: RecordId, field: &str, kind: Kind, member: &[u8], value: Option<&[u8]>) {
        // the last of two writes to one cell in one change is the change
        self.ops.retain(|o| !(o.record == id && o.field == field && o.member == member));
        self.ops.push(set(self.table, id, field, kind, member, value));
    }

    pub fn put(&mut self, id: RecordId, field: impl Single, value: impl AsRef<[u8]>) {
        let (name, kind) = field.spec();
        // an empty value reads as none
        let value = value.as_ref();
        self.push(id, name, kind, b"", (!value.is_empty()).then_some(value));
    }

    pub fn add(&mut self, id: RecordId, set: Set, member: &str) {
        self.push(id, set.0, Kind::Member, member.as_bytes(), Some(&[]));
    }

    pub fn remove(&mut self, id: RecordId, set: Set, member: &str) {
        self.push(id, set.0, Kind::Member, member.as_bytes(), None);
    }

    pub fn count(&mut self, id: RecordId, counter: Counter, more: u64) {
        // this device's own running total, as written or as being written
        let held = self
            .ops
            .iter()
            .find(|o| o.record == id && o.field == counter.0)
            .and_then(|o| o.value.clone())
            .or_else(|| {
                let own = self.cells.record(self.table, &id).find(|(k, _)| &*k.field == counter.0 && k.member == self.log);
                own.and_then(|(k, _)| self.cells.shown(k)).map(|v| v.bytes.clone())
            });
        let total = held.and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes).saturating_add(more);
        let log = self.log;
        self.push(id, counter.0, Kind::Counter, &log, Some(&total.to_le_bytes()));
    }

    /// Takes the record out of the lists. Edits made elsewhere without knowing
    /// stay on it, and [`Edit::restore`] brings it back.
    pub fn delete(&mut self, id: RecordId) {
        self.push(id, DELETED, Kind::Latest, b"", Some(&[1]));
    }

    pub fn restore(&mut self, id: RecordId) {
        self.push(id, DELETED, Kind::Latest, b"", Some(&[0]));
    }
}

/// Seals the read copy's pages with the device's local key
struct Local(Keys);

impl Seal for Local {
    fn seal(&self, _: &LogId, _: u64, plain: &[u8]) -> Vec<u8> {
        self.0.seal_local(plain)
    }
    fn open(&self, _: &LogId, _: u64, sealed: &[u8]) -> Option<Vec<u8>> {
        self.0.open_local(sealed)
    }
    fn seal_local(&self, plain: &[u8]) -> Vec<u8> {
        self.0.seal_local(plain)
    }
    fn open_local(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        self.0.open_local(sealed)
    }
}

/// A store as an app uses it
pub struct Db {
    store: Store,
    declared: Declared,
    view: View<Local>,
}

fn build(store: &Store, keys: &Keys, declared: &Declared) -> Result<View<Local>, Error> {
    let seal = Local(keys.clone());
    let image = view::build(store.replica.cells(), declared, &seal);
    View::open(image, declared.clone(), seal).ok_or(Error::Keys)
}

/// What an app wants found quickly
#[derive(Clone, Default)]
pub struct Indexes(Declared);

impl Indexes {
    /// [`Db::find`] on this field costs what it finds, not the table
    pub fn by_value(mut self, table: &Table, field: impl Single) -> Indexes {
        self.0.by_value.push((table.name.into(), field.spec().0.into()));
        self
    }
    /// [`Db::search`] looks in this field
    pub fn words(mut self, table: &Table, field: impl Single) -> Indexes {
        self.0.words.push((table.name.into(), field.spec().0.into()));
        self
    }
}

impl Db {
    pub fn new(store: Store, keys: &Keys, indexes: Indexes) -> Result<Db, Error> {
        let view = build(&store, keys, &indexes.0)?;
        Ok(Db { store, declared: indexes.0, view })
    }

    fn table_id(table: &Table) -> RecordId {
        let mut id = [0; 16];
        id.copy_from_slice(&commonty_records::hash(table.name.as_bytes())[..16]);
        id
    }

    fn needed(&self, table: &Table) -> u64 {
        let cells = self.store.replica.cells();
        let id = Self::table_id(table);
        let mut versions = cells.record(TABLES, &id).flat_map(|(_, v)| v.iter());
        versions.try_fold(0, |most, v| Some(most.max(u64::from_le_bytes(v.bytes.as_slice().try_into().ok()?)))).unwrap_or(u64::MAX)
    }

    /// Whether this app may write the table: not once a newer one has said so
    pub fn writable(&self, table: &Table) -> bool {
        self.needed(table) <= table.version
    }

    /// Writes what `change` does as one batch: on this device when it returns,
    /// on the boxes at the next sync
    pub fn edit<T>(&mut self, table: &Table, change: impl FnOnce(&mut Edit) -> T) -> Result<T, Error> {
        if !self.writable(table) {
            return Err(Error::NewerApp);
        }
        let mut edit = Edit { table: table.name, log: self.store.log(), cells: self.store.replica.cells(), ops: Vec::new(), failed: false };
        let out = change(&mut edit);
        let (mut ops, failed) = (edit.ops, edit.failed);
        if failed {
            return Err(Error::Keys);
        }
        if ops.is_empty() {
            return Ok(out);
        }
        let touched: BTreeSet<RecordId> = ops.iter().map(|o| o.record).collect();
        if self.needed(table) < table.version {
            ops.push(set(TABLES, Self::table_id(table), VERSION, Kind::Both, b"", Some(&table.version.to_le_bytes())));
        }
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        self.store.write(ops, time)?;
        for id in touched {
            self.view.changed(self.store.replica.cells(), table.name, id);
        }
        Ok(out)
    }

    /// Both ways with the boxes; what arrived is read from here on
    pub fn sync(&mut self, keys: &Keys, boxes: &[&dyn PieceStore]) -> Result<(), Error> {
        let before = self.store.replica.applied().clone();
        let synced = self.store.sync(boxes);
        if *self.store.replica.applied() != before || self.view.damaged() {
            self.view = build(&self.store, keys, &self.declared)?;
        }
        synced
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Up to `limit` records: a screen's first list
    pub fn list(&self, table: &Table, limit: usize) -> Vec<RecordId> {
        self.view.list(table.name, limit)
    }

    pub fn bytes(&self, table: &Table, id: RecordId, field: impl Single) -> Option<Vec<u8>> {
        self.view.get(table.name, &id, field.spec().0)
    }

    pub fn text(&self, table: &Table, id: RecordId, field: impl Single) -> Option<String> {
        self.bytes(table, id, field).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// Every value a [`Kept`] field holds; more than one when devices changed
    /// it apart, until one is written over them
    pub fn kept(&self, table: &Table, id: RecordId, field: Kept) -> Vec<String> {
        let cells = self.store.replica.cells();
        cells
            .record(table.name, &id)
            .filter(|(k, _)| &*k.field == field.0)
            .flat_map(|(_, v)| v.iter().map(|v| String::from_utf8_lossy(&v.bytes).into_owned()))
            .collect()
    }

    pub fn members(&self, table: &Table, id: RecordId, set: Set) -> Vec<String> {
        let held = self.view.get(table.name, &id, set.0).unwrap_or_default();
        let mut r = Reader(&held);
        std::iter::from_fn(|| r.bytes().map(|m| String::from_utf8_lossy(m).into_owned())).collect()
    }

    pub fn total(&self, table: &Table, id: RecordId, counter: Counter) -> u64 {
        self.view.get(table.name, &id, counter.0).and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes)
    }

    /// The records whose field is exactly `value`
    pub fn find(&self, table: &Table, field: impl Single, value: impl AsRef<[u8]>) -> Vec<RecordId> {
        self.view.find(table.name, field.spec().0, value.as_ref())
    }

    /// The records whose field passes `keep`; reads that column of the table
    pub fn filter(&self, table: &Table, field: impl Single, keep: impl Fn(&[u8]) -> bool + Sync) -> Vec<RecordId> {
        self.view.scan(table.name, field.spec().0, keep)
    }

    /// The records holding every word of `text` in an indexed field
    pub fn search(&self, table: &Table, text: &str) -> Vec<RecordId> {
        self.view.search(table.name, text)
    }
}

/// A place in an ordered list between two others (empty: the start or the end),
/// kept in a [`Bytes`] field and compared byte by byte
pub fn position(after: &[u8], before: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut bounded = !before.is_empty();
    for i in 0.. {
        let low = u16::from(after.get(i).copied().unwrap_or(0));
        let high = if bounded { u16::from(before.get(i).copied().unwrap_or(0)) } else { 256 };
        if high > low + 1 {
            // never ends in 0, so there is always room below it
            out.push(((low + high) / 2) as u8);
            return out;
        }
        out.push(low as u8);
        // already below `before`: nothing above bounds what follows
        bounded = bounded && low == high;
    }
    out
}
