//! The person's TVs (docs/design/tv.md): each one's record in their own
//! storage, a TV let in and removed, and the letter it gets. What a TV may
//! play is given by the app it is of (Movies' movies_tv.rs), after a sync.
use crate::device::Device;
use crate::hooks;
use crate::signin::Speak;
use crate::sitting::OfSitting;
use commonty_accounts_core::log::Key;
use crate::tv_lock::Lock;
use commonty_app_core::commands::TvView;
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::Client;
use commonty_storage_net::tv_give::{self, Brought, Giving, Signed, Tv};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const FOLDER: &str = ".commonty/tvs/";
/// How old what this device took in may be when it gives a TV its films: an
/// older view would take back what another device gave
const NEW: u64 = 10 * 60;

/// A TV as the person's devices keep it. It holds what opens the TV's shelf
#[derive(Clone, Serialize, Deserialize)]
pub struct Record {
    /// what the TV calls itself
    pub name: String,
    pub added: u64,
    pub tv: Tv,
    /// what it was given of each app, in the app's own words; an app that is
    /// not named gave it nothing
    #[serde(default)]
    pub given: BTreeMap<String, Value>,
    /// its PIN, if it has one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<Lock>,
}

/// What `given` names Photos by
const PHOTOS: &str = "photos";

/// The list on a TV's shelf. Both must be there to read: a list from which the
/// PIN is missing by mistake is none
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    #[serde(deserialize_with = "Option::deserialize")]
    pub lock: Option<Lock>,
    /// what each app lists, in its own words
    pub apps: BTreeMap<String, Value>,
}

impl Listed {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(self).map_err(|e| e.to_string())
    }
    pub fn decode(bytes: &[u8]) -> Result<Listed, String> {
        serde_json::from_slice(bytes).map_err(|e| e.to_string())
    }
}

/// What a TV is told once it is let in, sealed to it alone
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Letter {
    /// whose TV it is
    pub name: String,
    /// the space its shelf is in
    pub owner: Key,
    pub shelf: Key,
    pub boxes: Vec<LetterBox>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LetterBox {
    pub place: u64,
    pub path: String,
    pub region: String,
    pub home: String,
    pub name: String,
}

impl From<&BoxRec> for LetterBox {
    fn from(b: &BoxRec) -> Self {
        LetterBox { place: b.place, path: b.path.clone(), region: b.region.clone(), home: b.home.clone(), name: b.name.clone() }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn file(key: &Key) -> String {
    format!("{FOLDER}{}", hex::encode(key))
}

/// What a TV gets of one app
#[derive(Default)]
pub struct TvPart {
    pub list: Value,
    /// every item the list names
    pub items: BTreeSet<String>,
    /// the stored objects of its files, for the pass
    pub objects: BTreeSet<Key>,
    /// nothing waits: until the app's files change there is no more to bring
    pub whole: bool,
}

#[derive(Default)]
struct Mem {
    // what each TV's list was made of when it last got it all
    whole: HashMap<Key, [u8; 32]>,
    // held while they are given: one round at a time
    giving: Arc<Mutex<()>>,
}
impl OfSitting for Mem {
    const APP: &'static str = "tvs";
}

// what a TV's shelf is made of, as it is now: where it is the same as at the
// last whole round, there is nothing to do
fn made_of(c: &Client, record: &Record, folders: &[&str], records: &[u64]) -> Result<[u8; 32], String> {
    let mut h = blake3::Hasher::new();
    let mut part = |b: &[u8]| {
        h.update(&(b.len() as u64).to_be_bytes());
        h.update(b);
    };
    part(&serde_json::to_vec(&record.given).map_err(|e| e.to_string())?);
    part(&record.lock.as_ref().map(|l| l.salt).unwrap_or_default());
    c.cat.boxes.iter().for_each(|b| part(&b.place.to_be_bytes()));
    for l in folders.iter().flat_map(|f| c.list_under(f)) {
        part(l.name.as_bytes());
        part(format!("{}.{}", l.version.device, l.version.seq).as_bytes());
    }
    records.iter().for_each(|turn| part(&turn.to_be_bytes()));
    Ok(*h.finalize().as_bytes())
}

impl Device {
    /// The person's TVs. One whose record does not read now is left out
    pub fn tvs(&self) -> Result<Vec<Record>, String> {
        let names = self.with_client(|c| Ok(c.list_under(FOLDER)))?;
        let read = |name: &str| serde_json::from_slice::<Record>(&self.get_file(name).ok()?).ok().filter(|r| file(&r.tv.key) == name);
        Ok(names.iter().filter(|l| !l.conflict).filter_map(|l| read(&l.name)).collect())
    }

    pub(crate) fn tv_views(&self) -> Result<Vec<TvView>, String> {
        let albums = |r: &Record| r.given.get(PHOTOS).and_then(|v| Vec::deserialize(v).ok()).unwrap_or_default();
        Ok(self.tvs()?.into_iter().map(|r| TvView { key: hex::encode(r.tv.key), added: r.added, pin: r.lock.is_some(), albums: albums(&r), name: r.name }).collect())
    }

    /// The record of a TV about to be let in, not kept yet
    pub(crate) fn tv_record(&self, account: &Key, key: Key, name: &str, given: BTreeMap<String, Value>) -> Result<Record, String> {
        // the same TV approved again: one pass, or the first could not be removed
        if self.file_exists(&file(&key))? {
            let bytes = self.get_file(&file(&key))?;
            return serde_json::from_slice(&bytes).map_err(|_| "this TV's record does not read".into());
        }
        let now = now();
        Ok(Record { name: name.to_string(), added: now, tv: Tv::new(*account, key, now)?, given, lock: None })
    }

    /// Kept once the TV has its letter. Until then, and until `give_tv` finds
    /// it on the boxes, no box lets the TV have anything: there is never one
    /// at work that no device of the person can remove
    pub(crate) fn keep_tv(&self, record: &Record) -> Result<(), String> {
        self.save_file(&file(&record.tv.key), &serde_json::to_vec(record).map_err(|e| e.to_string())?)
    }

    pub(crate) fn tv_letter(&self, name: &str, record: &Record) -> Result<Vec<u8>, String> {
        let letter = self.with_client(|c| {
            Ok(Letter {
                name: name.to_string(),
                owner: c.owner(),
                shelf: *record.tv.shelf_key().to_bytes(),
                boxes: c.cat.boxes.iter().map(LetterBox::from).collect(),
            })
        })?;
        serde_json::to_vec(&letter).map_err(|e| e.to_string())
    }

    /// A TV's PIN set, changed or, with None, taken away. The TV has it with
    /// its next list
    pub(crate) fn tv_pin(&self, key: &Key, pin: Option<&str>) -> Result<(), String> {
        let lock = pin.map(Lock::new).transpose()?;
        self.change_tv(key, |r| r.lock = lock)
    }

    /// The person's own photo albums a TV shows: these and no others
    pub(crate) fn tv_albums(&self, key: &Key, albums: &[String]) -> Result<(), String> {
        if albums.iter().any(|a| a.len() != 32 || !a.bytes().all(|c| c.is_ascii_hexdigit())) {
            return Err("say which albums".into());
        }
        self.change_tv(key, |r| match albums {
            [] => drop(r.given.remove(PHOTOS)),
            some => drop(r.given.insert(PHOTOS.into(), json!(some))),
        })
    }

    fn change_tv(&self, key: &Key, change: impl FnOnce(&mut Record)) -> Result<(), String> {
        let bytes = self.get_file(&file(key))?;
        let mut record: Record = serde_json::from_slice(&bytes).map_err(|_| "this TV's record does not read")?;
        change(&mut record);
        self.keep_tv(&record)?;
        self.sync_soon();
        Ok(())
    }

    // known here: the users service has the TV as removed, so its record opens
    // and stops nothing any more
    fn forget_tv(&self, key: &Key) -> Result<(), String> {
        let name = file(key);
        if !self.file_exists(&name)? {
            return Ok(());
        }
        self.with_client_mut(|c| c.delete(&name).map(|_| ()).map_err(|e| e.to_string()))
    }

    /// Removes a TV. Ok: every box refuses it within seconds
    pub(crate) fn remove_tv(&self, key: &Key) -> Result<(), String> {
        let bytes = self.get_file(&file(key))?;
        let record: Record = serde_json::from_slice(&bytes).map_err(|_| "this TV's record does not read")?;
        let (me, stores) = self.with_client(|c| Ok((c.device_key(), c.stores())))?;
        let users = self.users()?;
        tv_give::remove(&record.tv, &Signed(&users, &Speak(me.as_ref())), &stores, now())?;
        self.forget_tv(key)
    }

    /// What a TV left for `app`, as each box has it. The TV wrote it: what it
    /// says is held to what the TV was given, by the app
    pub fn tv_notes(&self, record: &Record, app: &str) -> Result<Vec<Value>, String> {
        let stores = self.with_client(|c| Ok(c.stores()))?;
        let read = |b: &Vec<u8>| serde_json::from_slice::<BTreeMap<String, Value>>(b).ok()?.remove(app);
        Ok(tv_give::notes(&record.tv, &stores).iter().filter_map(read).collect())
    }

    /// Every TV gets what it was given as it is now, and what they left is
    /// taken in. Behind a sync: nothing a person does waits for it
    pub fn give_tvs(&self) {
        let Some(sitting) = self.this_sitting() else { return };
        let Some(giving) = sitting.memory(|m: &mut Mem| m.giving.clone()) else { return };
        let Ok(_one) = giving.try_lock() else { return };
        let Ok(tvs) = self.tvs() else { return };
        for record in tvs {
            for app in record.given.keys() {
                if let Err(e) = hooks::tv_left(self, app, &record) {
                    eprintln!("what a TV left is not taken in: {e}");
                }
            }
            if let Err(e) = self.give_one(&record) {
                // the next sync brings it again
                eprintln!("a TV's list not brought: {e}");
            }
        }
    }

    fn give_one(&self, record: &Record) -> Result<(), String> {
        let folders = record.given.keys().map(|app| hooks::tv_folders(app)).collect::<Result<Vec<_>, _>>()?.concat();
        // what an app keeps as records counts as its files do
        let home = self.records_home().ok();
        let turn = home.and_then(|h| h.app("tvs").read(|db| db.turn()).ok()).unwrap_or(0);
        let now = self.with_client(|c| made_of(c, record, &folders, &[turn]))?;
        let sitting = self.this_sitting().ok_or("locked")?;
        if sitting.memory(|m: &mut Mem| m.whole.get(&record.tv.key) == Some(&now)).ok_or("locked")? {
            return Ok(());
        }
        let mut whole = true;
        let brought = self.give_tv(record, |giving| {
            let (mut lists, mut items, mut objects) = (BTreeMap::new(), BTreeSet::new(), BTreeSet::new());
            for (app, given) in &record.given {
                let part = hooks::tv_part(self, app, given, giving)?;
                lists.insert(app.clone(), part.list);
                items.extend(part.items);
                objects.extend(part.objects);
                whole &= part.whole;
            }
            Ok((lists, items, objects))
        })?;
        if whole && brought == Some(Brought::Whole) {
            sitting.memory(|m: &mut Mem| m.whole.insert(record.tv.key, now));
        }
        Ok(())
    }

    /// Gives a TV what `make` puts on its shelf: what each app lists, the items
    /// that names and the stored objects it needs. Only after a sync that took everything
    /// in, and once the TV's record is on the boxes; None before that
    fn give_tv(
        &self,
        record: &Record,
        make: impl FnOnce(&mut Giving) -> Result<(BTreeMap<String, Value>, BTreeSet<String>, BTreeSet<Key>), String>,
    ) -> Result<Option<Brought>, String> {
        let name = file(&record.tv.key);
        if self.view_age().is_none_or(|a| a > NEW) {
            return Ok(None);
        }
        let Some((me, stores)) = self.with_client(|c| Ok(c.keyed_file(&name).is_ok().then(|| (c.device_key(), c.stores()))))? else {
            return Ok(None);
        };
        let users = self.users()?;
        let speak = Speak(me.as_ref());
        let signed = Signed(&users, &speak);
        let mut giving = Giving::start(&record.tv, &signed, &stores);
        let (apps, items, objects) = make(&mut giving)?;
        let list = Listed { lock: record.lock.clone(), apps }.encode()?;
        let brought = giving.bring(&list, &items, objects)?;
        if brought == Brought::Removed {
            self.forget_tv(&record.tv.key)?;
        }
        Ok(Some(brought))
    }
}
