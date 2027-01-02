//! One store, opened once on a device and lent to every app
//! (docs/design/records.md, The way in). The device opens, syncs and closes
//! it; an app reads and edits through its [`App`] and holds no store, key or
//! file. Once closed, every handle still out answers [`Error::Closed`].
//!
//! ```
//! use commonty_records_store::app::{Table, Text};
//! use commonty_records_store::home::Home;
//! const NOTES: Table = Table::new("notes.pages", 1);
//! const TITLE: Text = Text::new("title");
//! # fn run(home: &Home) -> Result<(), commonty_records_store::Error> {
//! let notes = home.app("notes");
//! let (note, undo) = notes.edit_undo(&NOTES, |e| {
//!     let note = e.new_record();
//!     e.put(note, TITLE, "Shopping");
//!     note
//! })?;
//! assert_eq!(notes.read(|db| db.text(&NOTES, note, TITLE))?.as_deref(), Some("Shopping"));
//! notes.undo(&undo)?;
//! # Ok(()) }
//! ```
use crate::app::{Db, Edit, Indexes, Table, Undo};
use crate::rejoin::{Recovered, Unsent};
use crate::seal::Keys;
use crate::store::{Accepts, Error, Withheld};
use commonty_storage::boxes::PieceStore;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

#[derive(Clone)]
pub struct Home(Arc<RwLock<Option<Db>>>, Option<Arc<Edited>>);

/// What is called after each change an app made, with the app's name
pub type Edited = dyn Fn(&'static str) + Send + Sync;

/// What a sync brought
pub struct Brought {
    /// how the sync ended: a box that failed is said here, and what the others
    /// gave is in all the same
    pub ended: Result<(), Error>,
    /// the tables in which something may differ; none: any of them
    pub tables: Option<BTreeSet<String>>,
}

impl Brought {
    /// Whether something of `app` may differ
    pub fn of(&self, app: &str) -> bool {
        self.tables.as_ref().is_none_or(|t| t.iter().any(|t| owner(t) == app))
    }
}

/// What one place in the app shows a person for all apps (records.md, What a
/// screen must show)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Care {
    /// changes of this device that were not made again by themselves, by app:
    /// the person chooses, and then [`Home::dismiss_unsent`]
    pub unsent: BTreeMap<String, Vec<Unsent>>,
    /// what a box lost or holds back, or an app too old to read all
    pub withheld: Option<Withheld>,
    /// how many changes are on this device alone
    pub not_on_boxes: usize,
}

/// The app a table belongs to: `photos` of `photos.entries`
fn owner(table: &str) -> &str {
    table.split_once('.').map_or(table, |t| t.0)
}

impl Home {
    fn of(db: Db) -> Home {
        Home(Arc::new(RwLock::new(Some(db))), None)
    }

    /// [`Db::open`], with the tables and indexes of every app
    pub fn open(dir: &Path, keys: Keys, accepts: Accepts, indexes: Indexes) -> Result<Home, Error> {
        Db::open(dir, keys, accepts, indexes).map(Home::of)
    }

    /// [`Db::recover`], once a person asked for it: what it names is shown
    pub fn recover(dir: &Path, keys: Keys, accepts: Accepts, indexes: Indexes) -> Result<(Home, Recovered), Error> {
        Db::recover(dir, keys, accepts, indexes).map(|(db, recovered)| (Home::of(db), recovered))
    }

    /// The same store, `edited` called for each change made through it
    pub fn telling(self, edited: Arc<Edited>) -> Home {
        Home(self.0, Some(edited))
    }

    fn reading(&self) -> RwLockReadGuard<'_, Option<Db>> {
        self.0.read().unwrap_or_else(|e| e.into_inner())
    }

    fn writing(&self) -> RwLockWriteGuard<'_, Option<Db>> {
        self.0.write().unwrap_or_else(|e| e.into_inner())
    }

    fn with<T>(&self, f: impl FnOnce(&Db) -> T) -> Result<T, Error> {
        self.reading().as_ref().map(f).ok_or(Error::Closed)
    }

    fn with_mut<T>(&self, f: impl FnOnce(&mut Db) -> Result<T, Error>) -> Result<T, Error> {
        // waited for beside the readers, who show the copy meanwhile
        self.whole()?;
        self.writing().as_mut().map_or(Err(Error::Closed), f)
    }

    /// The store as the app `name` may use it
    pub fn app(&self, name: &'static str) -> App {
        App { home: self.clone(), name }
    }

    /// [`Db::broken`]: whoever lends the store to apps opens it again
    pub fn broken(&self) -> bool {
        self.with(Db::broken).unwrap_or(false)
    }

    /// Waits for the store itself, which loads behind what is shown, and says
    /// why it did not open: then [`Home::recover`] is offered
    pub fn whole(&self) -> Result<(), Error> {
        self.with(|db| db.store().map(drop))?
    }

    /// Both ways with all the store's boxes, in the order every device of it
    /// has them. No app waits for it
    pub fn sync(&self, boxes: &[&dyn PieceStore]) -> Result<Brought, Error> {
        let syncer = self.with(Db::syncer)??;
        let ended = syncer.sync(boxes);
        let tables = self.with_mut(Db::refresh_told)?;
        Ok(Brought { ended, tables })
    }

    /// [`crate::store::Store::heard`], with all it says yes to shown here
    pub fn heard(&self, boxes: &[&dyn PieceStore]) -> Result<bool, Error> {
        let syncer = self.with(Db::syncer)??;
        let heard = syncer.heard(boxes);
        // whose it was is told by the next sync
        self.with_mut(Db::refresh)?;
        Ok(heard)
    }

    pub fn care(&self) -> Result<Care, Error> {
        self.with(|db| {
            let mut unsent: BTreeMap<String, Vec<Unsent>> = BTreeMap::new();
            for u in db.unsent() {
                unsent.entry(owner(&u.table).to_string()).or_default().push(u);
            }
            Care { unsent, withheld: db.withheld(), not_on_boxes: db.not_on_boxes() }
        })
    }

    /// The person has seen them all and chosen
    pub fn dismiss_unsent(&self) -> Result<(), Error> {
        self.with_mut(Db::dismiss_unsent)
    }

    /// The store and all that was read from it goes from memory. A change under
    /// way is waited for, a sync is not: it ends at its next call to a box
    pub fn close(&self) {
        drop(self.writing().take());
    }
}

/// The store as one app uses it: tables named `<app>.<table>` alone
#[derive(Clone)]
pub struct App {
    home: Home,
    name: &'static str,
}

impl App {
    fn own(&self, table: &Table) -> Result<(), Error> {
        match owner(table.name()) == self.name {
            true => Ok(()),
            false => Err(Error::NotItsTable),
        }
    }

    fn change<T>(&self, table: &Table, f: impl FnOnce(&mut Db) -> Result<T, Error>) -> Result<T, Error> {
        self.own(table)?;
        let out = self.home.with_mut(f)?;
        if let Some(edited) = &self.home.1 {
            edited(self.name);
        }
        Ok(out)
    }

    /// Reads what is on this device, and waits for no box
    pub fn read<T>(&self, f: impl FnOnce(&Db) -> T) -> Result<T, Error> {
        self.home.with(f)
    }

    /// [`Db::edit`]: on the disk when it returns
    pub fn edit<T>(&self, table: &Table, change: impl FnOnce(&mut Edit) -> T) -> Result<T, Error> {
        self.change(table, |db| db.edit(table, change))
    }

    /// [`Db::edit_undo`]
    pub fn edit_undo<T>(&self, table: &Table, change: impl FnOnce(&mut Edit) -> T) -> Result<(T, Undo), Error> {
        self.change(table, |db| db.edit_undo(table, change))
    }

    /// [`Db::undo`]
    pub fn undo(&self, undo: &Undo) -> Result<Undo, Error> {
        self.change(undo.table(), |db| db.undo(undo))
    }
}
