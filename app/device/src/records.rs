//! The person's records (docs/design/records.md, The way in): one store for
//! all apps, opened when it is first asked for in a sitting, synced behind the
//! window and closed by a lock. An app calls `Device::records` each time and
//! keeps nothing of it.
use crate::device::Device;
use crate::sitting::{Held, Sitting};
use commonty_records_store::app::Indexes;
use commonty_records_store::home::{App, Brought, Care, Home};
use commonty_records_store::rejoin::Recovered;
use commonty_records_store::seal::Keys;
use commonty_records_store::{Error, Standing};
use commonty_storage::boxes::PieceStore;
use commonty_storage::client::Client;
use std::collections::BTreeSet;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// The store's folder, in the account's own on this device: it goes with that
const FOLDER: &str = "records";
/// Which store it is, in the names the boxes see scrambled
const PERSONAL: &str = "personal";
/// Changes made one after another go up together
const TOGETHER: Duration = Duration::from_millis(300);
/// The last sitting's sync lets go at its next call to a box
const LETS_GO: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(crate) struct Records {
    open: Held<Open>,
    // one sync at a time, and whether another is due after it
    syncing: Mutex<()>,
    due: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
}

impl Records {
    pub(crate) fn forget(&self, ended: u64) {
        self.open.forget(ended);
    }
}

/// Who is in the account, and who ever was, as last synced
#[derive(Default)]
struct Members {
    now: BTreeSet<[u8; 32]>,
    ever: BTreeSet<[u8; 32]>,
}

impl Members {
    fn of(c: &Client) -> Members {
        let account = c.account();
        if account.devices().is_empty() {
            // no account on a box yet: there is no other device
            return Members { now: [c.device_key().public()].into(), ever: BTreeSet::new() };
        }
        Members { now: account.signers().devices.into_iter().collect(), ever: account.signers_ever().devices.into_iter().collect() }
    }
}

/// The store of one sitting. Dropped, it is closed for everyone who still has
/// a handle
#[derive(Default)]
struct Open {
    home: Option<Home>,
    members: Arc<RwLock<Members>>,
    // the device's key and the key generations it was opened with
    keys: ([u8; 32], BTreeSet<u64>),
    recovered: Option<Recovered>,
    // the last sync found no box that keeps records
    no_box: bool,
}

impl Drop for Open {
    fn drop(&mut self) {
        if let Some(home) = &self.home {
            home.close();
        }
    }
}

/// What the one place for all apps shows of the records (records.md, What a
/// screen must show)
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub care: Care,
    /// why the store does not open: `Device::records_recover` is offered
    pub closed: Option<String>,
    /// what a recovery could not read
    pub recovered: Option<Recovered>,
    /// no box of the person's keeps records: one has to be updated
    pub no_box: bool,
}

/// One of the account's boxes for as long as the sitting stands. One not
/// reached is still there, and does not answer
struct Place {
    store: Option<Arc<dyn PieceStore>>,
    sitting: Sitting,
}

impl Place {
    fn there(&self) -> io::Result<&dyn PieceStore> {
        if !self.sitting.now() {
            return Err(io::Error::other("locked"));
        }
        self.store.as_deref().ok_or_else(|| io::ErrorKind::NotConnected.into())
    }
}

impl PieceStore for Place {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> { self.there()?.put(name, bytes) }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> { self.there()?.get(name) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> { self.there()?.get_range(name, offset, len) }
    fn exists(&self, name: &str) -> io::Result<bool> { self.there()?.exists(name) }
    fn delete(&self, name: &str) -> io::Result<()> { self.there()?.delete(name) }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> { self.there()?.list(prefix) }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> { self.there()?.list_page(prefix, after, limit) }
    fn free(&self) -> io::Result<u64> { self.there()?.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.there()?.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.there()?.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { self.there()?.takes_checkpoints() }
    fn takes_records(&self) -> io::Result<bool> { self.there()?.takes_records() }
    fn takes_later_kinds(&self) -> io::Result<bool> { self.there()?.takes_later_kinds() }
    commonty_storage::no_retention!();
}

/// The account's boxes in the order every device has them: by the number that
/// is made from a box's key, those taken off the account left out
fn places(c: &Client, sitting: &Sitting) -> Vec<Place> {
    let all: BTreeSet<u64> = c.cat.boxes.iter().map(|b| b.place).filter(|p| !c.drained.contains_key(p)).collect();
    all.into_iter().map(|p| Place { store: c.store(p).cloned(), sitting: sitting.clone() }).collect()
}

fn lent(places: &[Place]) -> Vec<&dyn PieceStore> {
    places.iter().map(|p| p as &dyn PieceStore).collect()
}

fn told(e: Error) -> String {
    e.to_string()
}

impl Device {
    /// The person's records as `app` may use them: its own tables, named
    /// `<app>.<table>`. Asked for again each time, as a change of the
    /// account's keys opens the store anew. Waits for no box
    pub fn records(&self, app: &'static str) -> Result<App, String> {
        Ok(self.records_home()?.app(app))
    }

    /// The same for what is kept in the device's memory, which must not hold
    /// the device: it asks again each time
    pub fn records_lent(&self, app: &'static str) -> impl Fn() -> Result<App, String> + Send + Sync + 'static {
        let faint = self.faint();
        move || faint.device().ok_or("locked")?.records(app)
    }

    pub(crate) fn records_home(&self) -> Result<Home, String> {
        self.open_records(false)
    }

    fn open_records(&self, recover: bool) -> Result<Home, String> {
        let sitting = self.this_sitting().ok_or("locked")?;
        let c = self.read_copy()?;
        let keys = (c.device_key().public(), c.ring().gens.keys().copied().collect());
        let out = self.records.open.with(|| sitting.stands(), |open| {
            if let Some(home) = open.home.as_ref().filter(|home| open.keys == keys && !recover && !home.broken()) {
                return Ok(home.clone());
            }
            if let Some(old) = open.home.take() {
                old.close();
            }
            *open.members.write().unwrap_or_else(|e| e.into_inner()) = Members::of(&c);
            let members = open.members.clone();
            let accepts = move || -> commonty_records_store::Accepts {
                let members = members.clone();
                Box::new(move |signer| {
                    let m = members.read().unwrap_or_else(|e| e.into_inner());
                    match (m.now.contains(signer), m.ever.contains(signer)) {
                        (true, _) => Standing::Now,
                        (_, true) => Standing::Before,
                        _ => Standing::Never,
                    }
                })
            };
            let sealed = Keys::new(Arc::new(c.ring().clone()), c.device_key(), PERSONAL);
            // a lock since the copy was read: these would be no keys
            if c.is_revoked() {
                return Err("locked".into());
            }
            let dir = self.storage_dir().join(FOLDER);
            let indexes = || crate::hooks::records().into_iter().fold(Indexes::default(), |all, (_, adds)| adds(all));
            let began = Instant::now();
            let home = loop {
                let tried = match recover {
                    true => Home::recover(&dir, sealed.clone(), accepts(), indexes()).map(|(home, what)| {
                        open.recovered = Some(what);
                        home
                    }),
                    false => Home::open(&dir, sealed.clone(), accepts(), indexes()),
                };
                match tried {
                    Err(Error::InUse) if began.elapsed() < LETS_GO && sitting.now() => std::thread::sleep(Duration::from_millis(20)),
                    tried => break tried.map_err(told)?,
                }
            };
            let faint = self.faint();
            let home = home.telling(Arc::new(move |_| {
                if let Some(d) = faint.device() {
                    d.records_soon(TOGETHER);
                }
            }));
            (open.home, open.keys) = (Some(home.clone()), keys);
            Ok(home)
        });
        out.ok_or("locked")?
    }

    fn with_open<T>(&self, f: impl FnOnce(&mut Open) -> T) -> Option<T> {
        self.records.open.with(|| self.sitting(), f)
    }

    /// The records synced behind the window after `wait`; one under way is
    /// followed by another. An app asks for nothing: each change does
    pub(crate) fn records_soon(&self, wait: Duration) {
        self.records.due.store(true, SeqCst);
        if self.records.running.swap(true, SeqCst) {
            return;
        }
        let (d, running) = (self.clone(), self.records.running.clone());
        let begun = std::thread::Builder::new().name("records".into()).spawn(move || {
            loop {
                std::thread::sleep(wait);
                while d.records.due.swap(false, SeqCst) {
                    if let Err(e) = commonty_storage_net::relay_budget::background(|| d.records_sync()) {
                        eprintln!("records: {e}");
                    }
                    // both follow an app's records as they follow its files
                    d.here_soon();
                    d.behind("tvs", |s| s.device().give_tvs());
                }
                running.store(false, SeqCst);
                // asked for between the two
                if !d.records.due.load(SeqCst) || running.swap(true, SeqCst) {
                    return;
                }
            }
        });
        if begun.is_err() {
            self.records.running.store(false, SeqCst);
        }
    }

    /// The records synced now, and the apps told of what came. Nothing while
    /// no app keeps any, or this device may not write for the account
    pub fn records_sync(&self) -> Result<(), String> {
        if !self.storage_dir().join(FOLDER).exists() && crate::hooks::records().is_empty() {
            return Ok(());
        }
        let _one = self.records.syncing.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sitting) = self.this_sitting() else { return Ok(()) };
        // signed in a moment ago, it was not asked yet; the service away or the
        // account closed, it is asked at each sync, and nothing is sent
        if !self.may_save_content() {
            self.content_allowed_again();
            if !self.may_save_content() {
                return Ok(());
            }
        }
        let (c, home) = (self.read_copy()?, self.records_home()?);
        if let Some(members) = self.with_open(|o| o.members.clone()) {
            *members.write().unwrap_or_else(|e| e.into_inner()) = Members::of(&c);
        }
        let places = places(&c, &sitting);
        drop(c);
        if places.is_empty() {
            return Ok(());
        }
        let brought = home.sync(&lent(&places)).map_err(told)?;
        self.with_open(|o| o.no_box = matches!(brought.ended, Err(Error::NoBox)) && places.iter().all(|p| p.takes_records().is_ok()));
        self.records_came(&brought);
        match brought.ended {
            // said where the person looks, not with every sync
            Ok(()) | Err(Error::NoBox | Error::FirstBoxAway) => Ok(()),
            Err(e) => Err(told(e)),
        }
    }

    fn records_came(&self, brought: &Brought) {
        let apps: BTreeSet<&'static str> = crate::hooks::records().into_iter().map(|(name, _)| name).filter(|name| brought.of(name)).collect();
        if apps.is_empty() {
            return;
        }
        crate::hooks::synced(self, &apps);
        for app in apps {
            self.tell_page(app);
        }
    }

    /// Whether, as of now, all that every device of the account sent to any of
    /// its boxes is here and was read, files and records alike. What an app
    /// asks before it lets something go for good, and `records_heard` again
    /// right before each. Every doubt is a no
    pub fn heard_all(&self) -> bool {
        self.sync_whole() == Ok(true) && self.records_sync().is_ok() && self.records_heard()
    }

    /// The records' part of it, asked of each box now
    pub fn records_heard(&self) -> bool {
        let heard = || -> Option<bool> {
            let (sitting, c) = (self.this_sitting()?, self.read_copy().ok()?);
            self.records_home().ok()?.heard(&lent(&places(&c, &sitting))).ok()
        };
        heard().unwrap_or(false)
    }

    /// What is shown of the records in one place for all apps
    pub fn records_shown(&self) -> Result<Shown, String> {
        let home = match self.records_home() {
            Ok(home) => home,
            Err(e) if self.this_sitting().is_some() => return Ok(Shown { closed: Some(e), ..Shown::default() }),
            Err(e) => return Err(e),
        };
        let closed = home.whole().err().map(told);
        let care = if closed.is_none() { home.care().map_err(told)? } else { Care::default() };
        let (recovered, no_box) = self.with_open(|o| (o.recovered.clone(), o.no_box)).ok_or("locked")?;
        Ok(Shown { care, closed, recovered, no_box })
    }

    /// The same for the page that shows it, and what the person does there
    pub fn records_page(&self, action: &serde_json::Value) -> Result<serde_json::Value, String> {
        match action["do"].as_str() {
            Some("shown") => {}
            Some("recover") => self.records_recover()?,
            Some("dismiss") => self.records_dismiss()?,
            _ => return Err("no such action".into()),
        }
        let Shown { care, closed, recovered, no_box } = self.records_shown()?;
        // the app, and how many of its changes
        let unsent: Vec<_> = care.unsent.iter().map(|(app, all)| serde_json::json!({ "app": app, "count": all.len() })).collect();
        Ok(serde_json::json!({
            "closed": closed, "withheld": care.withheld.map(|w| w.to_string()), "unsent": unsent, "here": care.not_on_boxes, "noBox": no_box,
            "lost": recovered.is_some_and(|r| r.settled_lost || !r.unreadable.is_empty() || !r.missing.is_empty() || !r.unopened.is_empty()),
        }))
    }

    /// The way back into a store that does not open, when the person asks for
    /// it: what it could not read is in `records_shown`, and nothing is erased
    pub fn records_recover(&self) -> Result<(), String> {
        self.open_records(true).map(drop)
    }

    /// The person saw the changes that were not made again, and chose
    pub fn records_dismiss(&self) -> Result<(), String> {
        self.records_home()?.dismiss_unsent().map_err(told)
    }
}
