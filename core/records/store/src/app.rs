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
use crate::rejoin::Recovered;
use crate::seal::Keys;
use crate::store::{Accepts, Error, Store};
use crate::syncing::Syncing;
use commonty_records::checkpoint::Frontier;
use commonty_records::codec::{Reader, Writer};
use commonty_records::replica::set;
use commonty_records::view::{self, Declared, Record, View};
use commonty_records::{Cells, Kind, LogId, Op, RecordId, Seal};
use commonty_storage::boxes::PieceStore;
use std::collections::BTreeSet;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The file of the read copy
pub(crate) const VIEW: &str = "view";
/// The table that says which app version may write another
pub(crate) const TABLES: &str = "_tables";
const VERSION: &str = "version";
const DELETED: &str = commonty_records::state::DELETED;
// past this many changed records a sync builds the read copy again, and an
// edit only past several times as many (a bulk import), so that no ordinary
// edit waits for it
const MOST_LAID: usize = 4096;
const MOST_LAID_EDITING: usize = 8 * MOST_LAID;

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

    pub const fn name(&self) -> &'static str {
        self.name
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
            pub const fn name(self) -> &'static str {
                self.0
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
    cells: &'a Cells,
    put_back: &'a dyn Fn(&str, &RecordId) -> Vec<Op>,
    ops: Vec<Op>,
    failed: bool,
}

impl Edit<'_> {
    /// An id that sorts by when it was made: the milliseconds, then 10 random
    /// bytes. Records made together stand together, so writing them changes
    /// few pages.
    pub fn new_record(&mut self) -> RecordId {
        let mut id = commonty_storage::crypto::random_bytes::<16>().unwrap_or_else(|_| {
            self.failed = true;
            [0; 16]
        });
        let ms = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis() as u64);
        id[..6].copy_from_slice(&ms.to_be_bytes()[2..]);
        id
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
                let cells = self.cells.record(self.table, &id);
                let (_, values) = cells.iter().find(|(k, _)| &*k.field == counter.0 && k.member == self.log)?;
                values.last().map(|v| v.bytes.clone())
            });
        let total = held.and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes).saturating_add(more);
        let log = self.log;
        self.push(id, counter.0, Kind::Counter, &log, Some(&total.to_le_bytes()));
    }

    /// Whether `member` is in the set as the store is now, what another device
    /// did and no screen showed yet included; not what this change does to it
    pub fn holds(&self, id: RecordId, set: Set, member: &str) -> bool {
        cell(self.cells, self.table, &id, set.0, Kind::Member, member.as_bytes()).is_ok_and(|v| v.is_some())
    }

    /// What a field shows, the same way: what a change is judged by
    pub fn bytes(&self, id: RecordId, field: impl Single) -> Option<Vec<u8>> {
        let (name, kind) = field.spec();
        let cells = self.cells.record(self.table, &id);
        let (_, values) = cells.iter().find(|(k, _)| &*k.field == name && k.kind == kind)?;
        commonty_records::state::shown(kind, values).map(|v| v.bytes.clone()).filter(|b| !b.is_empty())
    }

    /// Every value a [`Kept`] field holds, the same way: what a `put` replaces
    pub fn kept(&self, id: RecordId, field: Kept) -> Vec<String> {
        kept(self.cells, self.table, &id, field)
    }

    /// Takes the record out of the lists. Edits made elsewhere without knowing
    /// stay on it, and [`Edit::restore`] brings it back.
    pub fn delete(&mut self, id: RecordId) {
        self.push(id, DELETED, Kind::Latest, b"", Some(&[1]));
    }

    pub fn restore(&mut self, id: RecordId) {
        // what this same change writes stands
        let mut back = (self.put_back)(self.table, &id);
        back.retain(|b| b.field == DELETED || !self.ops.iter().any(|o| o.record == id && o.field == b.field && o.member == b.member));
        self.ops.retain(|o| !(o.record == id && o.field == DELETED));
        self.ops.append(&mut back);
    }
}

/// What takes one change back ([`Db::edit_undo`]), in memory only
#[derive(Clone)]
pub struct Undo {
    table: Table,
    was: Vec<Was>,
    /// the records the change made
    made: BTreeSet<RecordId>,
}

impl Undo {
    pub fn table(&self) -> &Table {
        &self.table
    }
}

#[derive(Clone)]
struct Was {
    record: RecordId,
    field: String,
    kind: Kind,
    member: Vec<u8>,
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
}

/// What a cell shows; `Err` where it holds more than one value
fn cell(cells: &Cells, table: &str, record: &RecordId, field: &str, kind: Kind, member: &[u8]) -> Result<Option<Vec<u8>>, ()> {
    let key = commonty_records::state::Key { table: table.into(), record: *record, field: field.into(), member: member.to_vec(), kind };
    let Some(values) = cells.get(&key) else { return Ok(None) };
    if kind == Kind::Both && values.len() > 1 {
        return Err(());
    }
    // an empty value reads as none, but for a set, whose members are all empty
    Ok(commonty_records::state::shown(kind, &values).map(|v| v.bytes.clone()).filter(|b| kind == Kind::Member || !b.is_empty()))
}

/// Every value a [`Kept`] field holds
fn kept(cells: &Cells, table: &str, id: &RecordId, field: Kept) -> Vec<String> {
    let of_it = cells.record(table, id);
    let values = of_it.iter().filter(|(k, _)| &*k.field == field.0).flat_map(|(_, v)| v.iter());
    values.filter(|v| !v.bytes.is_empty()).map(|v| String::from_utf8_lossy(&v.bytes).into_owned()).collect()
}

/// Seals the read copy's pages with the device's local key
struct Local(Keys);

impl Seal for Local {
    fn list_keys(&self) -> commonty_records::ListKeys {
        self.0.list_keys()
    }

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

type Loading = std::thread::JoinHandle<Result<Store, Error>>;

/// A store still loading holds its lock: closing waits for it, so that it may
/// be opened again at once
impl Drop for Db {
    fn drop(&mut self) {
        if let Some(loading) = self.loading.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = loading.join();
        }
    }
}

/// A store as an app uses it. Opening shows the read copy kept on the device
/// at once; the store itself loads meanwhile, and the first change waits for it.
/// How far the read copy has followed the store
struct Mark {
    applied: Frontier,
    settled: Option<commonty_records::Hash>,
    own: bool,
    version: u64,
    log: LogId,
}

impl Mark {
    fn of(store: &Store, log: LogId) -> Mark {
        Mark { applied: store.replica.applied().clone(), settled: store.replica.settled_id(), own: store.replica.shows_own(), version: store.replica.access().version, log }
    }
}

/// Syncs the store of a [`Db`] from another thread: the app reads and writes
/// meanwhile, waiting at most for the store's own work and never for a box.
/// What arrived is read once [`Db::refresh`] is called
pub struct Syncer {
    store: Arc<Mutex<Store>>,
    one: Arc<Mutex<()>>,
}

impl Syncer {
    /// [`Store::sync`]
    pub fn sync(&self, boxes: &[&dyn PieceStore]) -> Result<(), Error> {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        Syncing::shared(&self.store).sync(boxes)
    }

    /// [`Store::sync_at`]
    #[doc(hidden)]
    pub fn sync_at(&self, boxes: &[&dyn PieceStore], now: u64) -> Result<(), Error> {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        Syncing::shared(&self.store).sync_at(boxes, now)
    }

    /// [`Store::heard`]: what it says yes to, [`Db::refresh`] shows
    pub fn heard(&self, boxes: &[&dyn PieceStore]) -> bool {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        Syncing::shared(&self.store).heard(boxes)
    }

    /// [`Store::checkpoint`]
    pub fn checkpoint(&self, boxes: &[&dyn PieceStore]) -> Result<(), Error> {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        Syncing::shared(&self.store).checkpoint(boxes)
    }
}

pub struct Db {
    /// shared with any [`Syncer`]
    store: OnceLock<Result<Arc<Mutex<Store>>, String>>,
    /// what of the store the read copy shows
    seen: Mutex<Option<Mark>>,
    /// one sync at a time
    syncing: Arc<Mutex<()>>,
    loading: Mutex<Option<Loading>>,
    keys: Keys,
    log: LogId,
    declared: Declared,
    view: View<Local>,
    /// what is read in place of a view found damaged, until it is built again
    mended: OnceLock<Option<View<Local>>>,
    /// the records whose change the copy kept on the device missed, as when the
    /// disk was full: it is given none after them without them
    missed: BTreeSet<(String, RecordId)>,
    /// the tables others changed since [`Db::refresh_told`] last said so; none: any
    news: Option<BTreeSet<String>>,
    turn: u64,
    dir: PathBuf,
}

// where a store that is opened begins to count its turns: not where the one
// before it did, or what an app read then would pass for what there is now
fn another() -> Result<u64, Error> {
    let random = commonty_storage::crypto::random_bytes::<8>().map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
    Ok(u64::from_le_bytes(random) >> 1)
}

impl Db {
    /// Opens (or begins) the store kept in `dir`
    pub fn open(dir: &Path, keys: Keys, accepts: Accepts, indexes: Indexes) -> Result<Db, Error> {
        let declared = indexes.0;
        // first: nothing is read that another program is writing
        let lock = crate::store::lock(dir)?;
        // a folder that lacks a file is said at once, not shown from a copy
        crate::files::check(dir, &keys)?;
        let kept = copy::read(dir, &keys, &declared, accepts(&keys.device.public()) == crate::store::Standing::Now);
        let (at, open_keys) = (dir.to_path_buf(), keys.clone());
        let open = move || Store::open_locked(&at, open_keys, accepts, lock);
        let (store, loading, log, view, seen) = match kept {
            Some((log, view)) => (OnceLock::new(), Some(std::thread::spawn(open)), log, view, None),
            None => {
                let mut store = open()?;
                let view = copy::save(dir, &keys, &declared, &mut store)?;
                let log = store.log();
                let seen = Mark::of(&store, log);
                (OnceLock::from(Ok(Arc::new(Mutex::new(store)))), None, log, view, Some(seen))
            }
        };
        Ok(Db { store, seen: Mutex::new(seen), syncing: Arc::default(), loading: Mutex::new(loading), keys, log, declared, view, mended: OnceLock::new(), missed: BTreeSet::new(), news: Some(BTreeSet::new()), turn: another()?, dir: dir.to_path_buf() })
    }

    /// [`Store::recover`], as an app opens: the way back in after
    /// [`Db::open`] failed on the journal. An app shows what
    /// [`Recovered`] names, and then [`Db::unsent`]
    pub fn recover(dir: &Path, keys: Keys, accepts: Accepts, indexes: Indexes) -> Result<(Db, Recovered), Error> {
        let declared = indexes.0;
        let lock = crate::store::lock(dir)?;
        let (mut store, recovered) = Store::recover_locked(dir, keys.clone(), accepts, lock)?;
        let view = copy::save(dir, &keys, &declared, &mut store)?;
        let log = store.log();
        let seen = Mutex::new(Some(Mark::of(&store, log)));
        let store = OnceLock::from(Ok(Arc::new(Mutex::new(store))));
        Ok((Db { store, seen, syncing: Arc::default(), loading: Mutex::new(None), keys, log, declared, view, mended: OnceLock::new(), missed: BTreeSet::new(), news: Some(BTreeSet::new()), turn: another()?, dir: dir.to_path_buf() }, recovered))
    }

    fn shared(&self) -> Result<&Arc<Mutex<Store>>, Error> {
        let store = self.store.get_or_init(|| {
            let loading = self.loading.lock().unwrap_or_else(|e| e.into_inner()).take();
            match loading.map(Loading::join) {
                Some(Ok(Ok(store))) => {
                    // the copy shown is the one kept: it follows from here
                    *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(Mark::of(&store, self.log));
                    Ok(Arc::new(Mutex::new(store)))
                }
                Some(Ok(Err(e))) => Err(e.to_string()),
                _ => Err("the store did not load".into()),
            }
        });
        store.as_ref().map_err(|e| Error::Io(std::io::Error::other(e.clone())))
    }

    /// Whether the disk did not take something: what is held can be read, and
    /// nothing is written until the store is opened again. Waits for nothing
    pub fn broken(&self) -> bool {
        self.store.get().and_then(|s| s.as_ref().ok()).and_then(|s| s.try_lock().ok()).is_some_and(|s| s.replica.broken())
    }

    /// The store, waiting for it if it is still loading
    pub fn store(&self) -> Result<MutexGuard<'_, Store>, Error> {
        Ok(self.shared()?.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// For syncing on another thread while the app goes on
    pub fn syncer(&self) -> Result<Syncer, Error> {
        Ok(Syncer { store: self.shared()?.clone(), one: self.syncing.clone() })
    }

    /// Reads from here on what a [`Syncer`] brought
    pub fn refresh(&mut self) -> Result<(), Error> {
        let shared = self.shared()?.clone();
        let mut store = shared.lock().unwrap_or_else(|e| e.into_inner());
        self.hear(&mut store, MOST_LAID)
    }

    /// The same, and the tables in which something may differ since it last
    /// followed; none: any of them
    pub fn refresh_told(&mut self) -> Result<Option<BTreeSet<String>>, Error> {
        let shared = self.shared()?.clone();
        let mut store = shared.lock().unwrap_or_else(|e| e.into_inner());
        self.hear(&mut store, MOST_LAID)?;
        Ok(self.news.replace(BTreeSet::new()))
    }

    /// Follows what a sync brought, and notes whose it was until that is told
    fn hear(&mut self, store: &mut Store, most: usize) -> Result<(), Error> {
        let told = self.follow(store, BTreeSet::new(), most)?;
        self.news = self.news.take().zip(told).map(|(mut all, more)| {
            all.extend(more);
            all
        });
        Ok(())
    }

    fn table_id(table: &Table) -> RecordId {
        let mut id = [0; 16];
        id.copy_from_slice(&commonty_records::hash(table.name.as_bytes())[..16]);
        id
    }

    fn needed(cells: &Cells, table: &Table) -> u64 {
        let id = Self::table_id(table);
        let of_it = cells.record(TABLES, &id);
        let mut versions = of_it.iter().flat_map(|(_, v)| v.iter());
        versions.try_fold(0, |most, v| Some(most.max(u64::from_le_bytes(v.bytes.as_slice().try_into().ok()?)))).unwrap_or(u64::MAX)
    }

    /// Whether this app may write the table: not once a newer one has said so
    pub fn writable(&self, table: &Table) -> bool {
        self.store().is_ok_and(|s| Self::needed(s.replica.cells(), table) <= table.version)
    }

    /// Writes what `change` does as one batch: on this device when it returns,
    /// on the boxes at the next sync
    pub fn edit<T>(&mut self, table: &Table, change: impl FnOnce(&mut Edit) -> T) -> Result<T, Error> {
        self.edit_with(table, change, None)
    }

    /// [`Db::edit`], and what takes it back
    pub fn edit_undo<T>(&mut self, table: &Table, change: impl FnOnce(&mut Edit) -> T) -> Result<(T, Undo), Error> {
        let mut undo = Undo { table: *table, was: Vec::new(), made: BTreeSet::new() };
        let out = self.edit_with(table, change, Some(&mut undo))?;
        Ok((out, undo))
    }

    /// Puts back what a change wrote over, as a new change, and gives what takes
    /// that back. What was written over since, here or on another device, stays
    /// as it is, and so does a count, and a field that held several values.
    pub fn undo(&mut self, undo: &Undo) -> Result<Undo, Error> {
        let mut again = Undo { table: undo.table, was: Vec::new(), made: BTreeSet::new() };
        self.edit_with(
            &undo.table,
            |e| {
                // one it made goes whole, where nobody wrote in it since
                let whole: BTreeSet<&RecordId> = undo.made.iter().filter(|id| e.cells.record(e.table, id).iter().all(|(k, v)| {
                    let shown = commonty_records::state::shown(k.kind, v).map(|v| &v.bytes).filter(|b| k.kind == Kind::Member || !b.is_empty());
                    undo.was.iter().any(|w| w.record == **id && *w.field == *k.field && w.member == k.member && w.after.as_ref() == shown)
                })).collect();
                whole.iter().for_each(|id| e.delete(**id));
                for w in undo.was.iter().filter(|w| !whole.contains(&w.record)) {
                    if cell(e.cells, e.table, &w.record, &w.field, w.kind, &w.member) != Ok(w.after.clone()) {
                        continue;
                    }
                    match (w.field == DELETED, w.before.as_deref() == Some(&[1])) {
                        (true, true) => e.delete(w.record),
                        (true, false) => e.restore(w.record),
                        _ => e.push(w.record, &w.field, w.kind, &w.member, w.before.as_deref()),
                    }
                }
            },
            Some(&mut again),
        )?;
        Ok(again)
    }

    fn edit_with<T>(&mut self, table: &Table, change: impl FnOnce(&mut Edit) -> T, undo: Option<&mut Undo>) -> Result<T, Error> {
        let shared = self.shared()?.clone();
        let mut store = shared.lock().unwrap_or_else(|e| e.into_inner());
        // what a sync brought that nobody was told of yet: told as its own
        if self.touched(&store).is_none_or(|t| !t.is_empty()) {
            self.hear(&mut store, MOST_LAID_EDITING)?;
        }
        // a sync may have gone on to a new log since this copy last followed
        let log = store.log();
        let needed = Self::needed(store.replica.cells(), table);
        if needed > table.version {
            return Err(Error::NewerApp);
        }
        let mut edit = Edit { table: table.name, log, cells: store.replica.cells(), put_back: &|table, id| store.replica.put_back(table, id), ops: Vec::new(), failed: false };
        let out = change(&mut edit);
        let (mut ops, failed) = (edit.ops, edit.failed);
        if failed {
            return Err(Error::Keys);
        }
        if ops.is_empty() {
            return Ok(out);
        }
        if let Some(undo) = undo {
            undo.made = ops.iter().map(|o| o.record).filter(|id| store.replica.cells().record(table.name, id).is_empty()).collect();
            // what a record brought back repeats is no change of its own
            for o in ops.iter().filter(|o| o.kind != Kind::Counter && o.extra.is_none()) {
                if let Ok(before) = cell(store.replica.cells(), &o.table, &o.record, &o.field, o.kind, &o.member) {
                    undo.was.push(Was { record: o.record, field: o.field.clone(), kind: o.kind, member: o.member.clone(), before, after: o.value.clone() });
                }
            }
        }
        let touched: BTreeSet<(String, RecordId)> = ops.iter().map(|o| (o.table.clone(), o.record)).collect();
        if needed < table.version {
            ops.push(set(TABLES, Self::table_id(table), VERSION, Kind::Both, b"", Some(&table.version.to_le_bytes())));
        }
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        store.write(ops, time)?;
        self.follow(&mut store, touched, MOST_LAID_EDITING)?;
        Ok(out)
    }

    /// The records that may differ since this copy last followed; none: any
    fn touched(&self, store: &Store) -> Option<BTreeSet<(String, RecordId)>> {
        // a device that joined again writes under its new log
        let log = store.log();
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.as_ref().filter(|s| s.log == log && s.own == store.replica.shows_own() && s.version == store.replica.access().version).and_then(|s| store.replica.changed_since(&s.applied, s.settled))
    }

    /// Lays what changed over the read copy, keeping both on the device: the
    /// records `wrote` names and those that arrived since it last followed.
    /// With no saying what changed, or too long a list, the copy is built again
    fn follow(&mut self, store: &mut Store, wrote: BTreeSet<(String, RecordId)>, most: usize) -> Result<Option<BTreeSet<String>>, Error> {
        let touched = self.touched(store);
        let log = store.log();
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let missed = std::mem::take(&mut self.missed);
        let touched = touched.map(|mut t| {
            t.extend(missed);
            t.extend(wrote);
            t
        });
        self.log = log;
        if touched.as_ref().is_none_or(|t| !t.is_empty()) {
            self.turn += 1;
        }
        let tables = touched.as_ref().map(|t| t.iter().map(|(table, _)| table.clone()).collect());
        match touched {
            Some(touched) if self.view.laid() + touched.len() <= most && !self.view.damaged() => {
                for (table, id) in &touched {
                    self.view.changed(store.replica.cells(), table, *id);
                }
                if !copy::add(&self.dir, &self.keys, &self.declared, store, &touched) {
                    self.missed = touched;
                }
            }
            _ => self.view = copy::save(&self.dir, &self.keys, &self.declared, store)?,
        }
        self.mended = OnceLock::new();
        *seen = Some(Mark::of(store, log));
        Ok(tables)
    }

    /// Both ways with the boxes; what arrived is read from here on. An app
    /// that must not wait uses a [`Db::syncer`] instead
    pub fn sync(&mut self, boxes: &[&dyn PieceStore]) -> Result<(), Error> {
        let synced = self.syncer()?.sync(boxes);
        self.refresh()?;
        synced
    }

    /// Folds what is here into a checkpoint and offers it to the other
    /// writers: clean-up of the boxes starts here
    pub fn checkpoint(&mut self, boxes: &[&dyn PieceStore]) -> Result<(), Error> {
        let done = self.syncer()?.checkpoint(boxes);
        self.refresh()?;
        done
    }

    /// Changes this device made while away that it could not make by itself
    /// on coming back: the person chooses, then [`Db::dismiss_unsent`]
    pub fn unsent(&self) -> Vec<crate::rejoin::Unsent> {
        self.store().map_or_else(|_| Vec::new(), |s| s.unsent())
    }

    /// What a box lost or holds back, to be shown to the person
    pub fn withheld(&self) -> Option<crate::Withheld> {
        self.store().ok()?.withheld()
    }

    pub fn dismiss_unsent(&mut self) -> Result<(), Error> {
        self.store()?.dismiss_unsent()
    }

    /// How many changes made here are on this device only, because no box has
    /// them yet: an app says so wherever losing the device would matter
    pub fn not_on_boxes(&self) -> usize {
        self.store().map_or(0, |s| s.not_on_boxes())
    }

    /// Reads the copy, or, where a page of it turns out damaged, one built from
    /// the store there and then: what is not shown would be taken for gone
    fn read<T>(&self, f: impl Fn(&View<Local>) -> T) -> T {
        let out = f(&self.view);
        if !self.view.damaged() {
            return out;
        }
        let mended = self.mended.get_or_init(|| {
            let store = self.store().ok()?;
            let image = view::build(store.replica.cells(), &self.declared, &Local(self.keys.clone()));
            View::open(image, self.declared.clone(), Local(self.keys.clone()))
        });
        mended.as_ref().map_or(out, f)
    }

    /// Up to `limit` records: a screen's first list
    pub fn list(&self, table: &Table, limit: usize) -> Vec<RecordId> {
        self.read(|v| v.list(table.name, limit))
    }

    pub fn bytes(&self, table: &Table, id: RecordId, field: impl Single) -> Option<Vec<u8>> {
        self.read(|v| v.get(table.name, &id, field.spec().0)).filter(|b| !b.is_empty())
    }

    pub fn text(&self, table: &Table, id: RecordId, field: impl Single) -> Option<String> {
        self.bytes(table, id, field).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// Every value a [`Kept`] field holds; more than one when devices changed
    /// it apart, until one is written over them
    pub fn kept(&self, table: &Table, id: RecordId, field: Kept) -> Vec<String> {
        self.store().map_or_else(|_| Vec::new(), |store| kept(store.replica.cells(), table.name, &id, field))
    }

    pub fn members(&self, table: &Table, id: RecordId, set: Set) -> Vec<String> {
        let held = self.read(|v| v.get(table.name, &id, set.0)).unwrap_or_default();
        members(&held).map(|m| String::from_utf8_lossy(m).into_owned()).collect()
    }

    pub fn total(&self, table: &Table, id: RecordId, counter: Counter) -> u64 {
        self.read(|v| v.get(table.name, &id, counter.0).and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes))
    }

    /// The records whose field is exactly `value`
    pub fn find(&self, table: &Table, field: impl Single, value: impl AsRef<[u8]>) -> Vec<RecordId> {
        self.read(|v| v.find(table.name, field.spec().0, value.as_ref()))
    }

    /// The records whose field passes `keep`; reads that column of the table
    pub fn filter(&self, table: &Table, field: impl Single, keep: impl Fn(&[u8]) -> bool + Sync) -> Vec<RecordId> {
        self.read(|v| v.scan(table.name, field.spec().0, &keep))
    }

    /// What `read` makes of every value of the field, with its record, in the
    /// records' order; reads that column of the table, on every core. None
    /// leaves a record out, as one without a value is
    pub fn column<T: Send>(&self, table: &Table, field: impl Single, read: impl Fn(&[u8]) -> Option<T> + Sync) -> Vec<(RecordId, T)> {
        self.column_by(table, field, |_, v| read(v))
    }

    /// The same, `read` told whose value it is
    pub fn column_by<T: Send>(&self, table: &Table, field: impl Single, read: impl Fn(&RecordId, &[u8]) -> Option<T> + Sync) -> Vec<(RecordId, T)> {
        self.read(|v| v.column(table.name, field.spec().0, &read))
    }

    /// The same of a set: `read` is given the members of one record
    pub fn column_of<T: Send>(&self, table: &Table, set: Set, read: impl Fn(&mut dyn Iterator<Item = &[u8]>) -> Option<T> + Sync) -> Vec<(RecordId, T)> {
        self.read(|v| {
            v.column(table.name, set.0, |_, held| read(&mut members(held)))
        })
    }

    /// What `read` makes of each record from these of its fields, by name, as
    /// `bytes` gives them and a set as `members` reads it; empty for none
    pub fn rows<T: Send>(&self, table: &Table, fields: &[&str], read: impl Fn(&RecordId, &[&[u8]]) -> Option<T> + Sync) -> Vec<(RecordId, T)> {
        self.read(|v| v.rows(table.name, fields, &read))
    }

    /// These fields of one record, in the same form
    pub fn row(&self, table: &Table, id: RecordId, fields: &[&str]) -> Vec<Vec<u8>> {
        self.read(|v| fields.iter().map(|f| v.get(table.name, &id, f).unwrap_or_default()).collect())
    }

    /// This device, as the others know it
    pub fn device(&self) -> [u8; 32] {
        self.keys.device.public()
    }

    /// Another number whenever what is read here may differ, whoever changed
    /// it, and another each time the store is opened
    pub fn turn(&self) -> u64 {
        self.turn
    }

    /// The records holding every word of `text` in an indexed field
    pub fn search(&self, table: &Table, text: &str) -> Vec<RecordId> {
        self.read(|v| v.search(table.name, text))
    }
}

/// The members of a set, as `Db::rows` gives it
pub fn members(held: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut r = Reader(held);
    std::iter::from_fn(move || r.bytes())
}

/// The read copy as the device keeps it: one file, the image and then what
/// changed since, each entry saying what the journal was when it was written.
/// Only a cache: when it is not whole and current, the store is loaded first.
mod copy {
    use super::*;

    const FILE: &str = VIEW;
    /// How much of each end of the journal tells it from another of its length
    const ENDS: u64 = 4096;

    /// The image at the head of the file, behind its length. Opened for each
    /// read, so that no file is held while another takes its place
    struct FileImage {
        path: PathBuf,
        from: u64,
        len: usize,
    }

    impl FileImage {
        fn open(path: &Path) -> Option<FileImage> {
            let mut head = Vec::new();
            std::fs::File::open(path).ok()?.take(10).read_to_end(&mut head).ok()?;
            let mut r = Reader(&head);
            let len = usize::try_from(r.varint()?).ok()?;
            let from = (head.len() - r.0.len()) as u64;
            (std::fs::metadata(path).ok()?.len() >= from.checked_add(len as u64)?).then(|| FileImage { path: path.to_path_buf(), from, len })
        }

        /// What follows the image
        fn after(&self) -> Option<Vec<u8>> {
            let mut file = std::fs::File::open(&self.path).ok()?;
            file.seek(SeekFrom::Start(self.from + self.len as u64)).ok()?;
            let mut out = Vec::new();
            file.read_to_end(&mut out).ok()?;
            Some(out)
        }
    }

    impl view::Image for FileImage {
        fn size(&self) -> usize {
            self.len
        }
        fn read(&self, at: usize, len: usize) -> Option<Vec<u8>> {
            (at.checked_add(len)? <= self.len).then_some(())?;
            let mut file = std::fs::File::open(&self.path).ok()?;
            file.seek(SeekFrom::Start(self.from + at as u64)).ok()?;
            let mut out = vec![0; len];
            file.read_exact(&mut out).ok()?;
            Some(out)
        }
    }

    /// What the copy must match: the journal and the access chain as they are,
    /// and the indexes the app declares
    fn stamp(dir: &Path, declared: &Declared) -> Option<Vec<u8>> {
        let mut w = Writer::default();
        let log: LogId = crate::files::log_of(dir).ok()??;
        w.raw(&log);
        for file in [crate::store::journal_path(dir, &log), dir.join("access")] {
            let mut ends = Vec::new();
            let mut len = 0;
            if let Ok(mut f) = std::fs::File::open(file) {
                len = f.metadata().ok()?.len();
                (&mut f).take(ENDS).read_to_end(&mut ends).ok()?;
                f.seek(SeekFrom::Start(len.saturating_sub(ENDS))).ok()?;
                f.take(ENDS).read_to_end(&mut ends).ok()?;
            }
            w.varint(len);
            w.raw(&commonty_records::hash(&ends));
        }
        for list in [&declared.by_value, &declared.words] {
            w.varint(list.len() as u64);
            for (table, field) in list {
                w.bytes(table.as_bytes());
                w.bytes(field.as_bytes());
            }
        }
        Some(w.0)
    }

    fn entry(keys: &Keys, dir: &Path, declared: &Declared, store: &Store, records: &[(&str, RecordId, Option<Record>)]) -> Option<Vec<u8>> {
        let mut w = Writer::default();
        w.raw(&store.log());
        w.bytes(&stamp(dir, declared)?);
        // what a closed log wrote past its end shows while its device may write
        w.u8(match store.set_aside_here() {
            true => u8::from(store.replica.shows_own()),
            false => 2,
        });
        w.varint(records.len() as u64);
        for (table, id, state) in records {
            w.bytes(table.as_bytes());
            w.raw(id);
            w.u8(u8::from(state.is_some()));
            if let Some(state) = state {
                w.varint(state.len() as u64);
                for (name, value) in state {
                    w.bytes(name.as_bytes());
                    w.bytes(value);
                }
            }
        }
        let mut out = Writer::default();
        out.bytes(&keys.seal_local(&w.0));
        Some(out.0)
    }

    /// The copy kept in `dir`, if it says what the journal does. `writes`:
    /// whether this device may write now
    pub(super) fn read(dir: &Path, keys: &Keys, declared: &Declared, writes: bool) -> Option<(LogId, View<Local>)> {
        let image = FileImage::open(&dir.join(FILE))?;
        let changes = image.after()?;
        let mut r = Reader(&changes);
        let mut view = View::open(image, declared.clone(), Local(keys.clone()))?;
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
        let mut last = None;
        while !r.done() {
            let plain = keys.open_local(r.bytes()?)?;
            let mut e = Reader(&plain);
            let log: LogId = e.array()?;
            let at = e.bytes()?.to_vec();
            let own = e.u8()?;
            for _ in 0..e.count(18)? {
                let table = text(e.bytes()?)?;
                let id = e.array()?;
                let state = match e.u8()? {
                    0 => None,
                    _ => {
                        let mut state = Record::new();
                        for _ in 0..e.count(2)? {
                            state.insert(text(e.bytes()?)?, e.bytes()?.to_vec());
                        }
                        Some(state)
                    }
                };
                view.lay(&table, id, state);
            }
            last = Some((log, at, own));
        }
        let (log, at, own) = last?;
        (at == stamp(dir, declared)? && (own == 2 || (own == 1) == writes)).then_some((log, view))
    }

    /// Builds the copy from the store and keeps it
    pub(super) fn save(dir: &Path, keys: &Keys, declared: &Declared, store: &mut Store) -> Result<View<Local>, Error> {
        let image = view::build(store.replica.cells(), declared, &Local(keys.clone()));
        let mut file = Writer::default();
        file.bytes(&image);
        let mut kept = false;
        // on the disk before the copy says it belongs to it
        let synced = store.replica.keep().is_ok();
        if let Some(stamp) = synced.then(|| entry(keys, dir, declared, store, &[])).flatten() {
            file.raw(&stamp);
            // a copy not kept only makes the next open slower
            kept = commonty_storage::boxes::atomic_write(dir, FILE, &file.0, None).is_ok();
        }
        drop(file);
        // the one from before lacks what came since: what is added to it later
        // would have it pass for this one
        if !kept && std::fs::remove_file(dir.join(FILE)).is_err() {
            let _ = std::fs::OpenOptions::new().write(true).open(dir.join(FILE)).and_then(|file| file.set_len(0));
        }
        // read from the file from here on, and from memory only if none was kept
        let from_file = kept.then(|| FileImage::open(&dir.join(FILE))).flatten();
        match from_file {
            Some(from_file) => View::open(from_file, declared.clone(), Local(keys.clone())),
            None => View::open(image, declared.clone(), Local(keys.clone())),
        }
        .ok_or(Error::Keys)
    }

    /// Keeps the changed records after the image, not synced: a lost entry
    /// only makes the next open slower. False if the file may lack them
    pub(super) fn add(dir: &Path, keys: &Keys, declared: &Declared, store: &mut Store, touched: &BTreeSet<(String, RecordId)>) -> bool {
        if store.replica.keep().is_err() {
            return false;
        }
        let records: Vec<_> = touched.iter().map(|(t, id)| (t.as_str(), *id, view::record(store.replica.cells(), t, id))).collect();
        let Some(entry) = entry(keys, dir, declared, store, &records) else { return false };
        std::fs::OpenOptions::new().append(true).open(dir.join(FILE)).and_then(|mut file| file.write_all(&entry)).is_ok()
    }
}

/// A place in an ordered list between two others (empty: the start or the end),
/// kept in a [`Bytes`] field and compared byte by byte. Two devices may have
/// picked one place apart: nothing lies between those two, and the place given
/// is after both
pub fn position(after: &[u8], before: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // zeros at the end add no room below: nothing is between `a` and `a, 0`
    let before = &before[..before.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1)];
    let mut bounded = before > after;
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
