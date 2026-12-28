//! The person's TVs (docs/design/tv.md): each one's record in their own
//! storage, a TV let in and removed, and the letter it gets. What a TV may
//! play is given by the app it is of (Movies' movies_tv.rs), after a sync.
use crate::device::Device;
use crate::signin::Speak;
use commonty_accounts_core::log::Key;
use crate::tv_lock::Lock;
use commonty_app_core::commands::TvView;
use commonty_storage::catalog::BoxRec;
use commonty_storage_net::tv_give::{self, Brought, Giving, Signed, Tv};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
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

impl Device {
    /// The person's TVs. One whose record does not read now is left out
    pub fn tvs(&self) -> Result<Vec<Record>, String> {
        let names = self.with_client(|c| Ok(c.list_under(FOLDER)))?;
        let read = |name: &str| serde_json::from_slice::<Record>(&self.get_file(name).ok()?).ok().filter(|r| file(&r.tv.key) == name);
        Ok(names.iter().filter(|l| !l.conflict).filter_map(|l| read(&l.name)).collect())
    }

    pub(crate) fn tv_views(&self) -> Result<Vec<TvView>, String> {
        Ok(self.tvs()?.into_iter().map(|r| TvView { key: hex::encode(r.tv.key), name: r.name, added: r.added, pin: r.lock.is_some() }).collect())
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
        let bytes = self.get_file(&file(key))?;
        let mut record: Record = serde_json::from_slice(&bytes).map_err(|_| "this TV's record does not read")?;
        record.lock = pin.map(Lock::new).transpose()?;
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

    /// Gives a TV what `make` puts on its shelf: what each app lists, the items
    /// that names and the stored objects it needs. Only after a sync that took everything
    /// in, and once the TV's record is on the boxes; None before that
    pub fn give_tv(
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
