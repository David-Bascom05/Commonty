//! What stands in a shared space, for the person who looks at it: who has it
//! and what they may do, and taking back what one gave (docs/design/files.md,
//! Shared spaces). Taking back is the space's own edit that leaves a file out.
use crate::device::{now, Device};
use crate::shared::{read_limited, Way};
use commonty_accounts_core::access::{allows, role_of, Access, Rung, Service, Where, Who};
use commonty_accounts_core::log::Key;
use commonty_accounts_keys::content::trash_name;
use commonty_accounts_worker::content::Namespace;
use commonty_storage::{boxes::atomic_write, keys::seal_to};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

const LIMIT: usize = 16 * 1024 * 1024;
const NOT_NOW: &str = "You can no longer change files there";
/// How often a round tries one that a change of somebody else's came before
const TRIES: usize = 3;

/// One file of a space, just as it was shown: another that has its name by
/// then is not it
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Given {
    /// its shared namespace
    pub thing: String,
    pub name: String,
    pub size: u64,
    pub time: u64,
}

/// One deleted file or folder of a space: its item, none if it was never
/// sent, and its name in Trash
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Binned {
    pub thing: Option<String>,
    pub name: String,
}

/// What is picked in a space: a file, or a folder with its slash, and the
/// shared namespace it stands in. Two may have one name
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub thing: String,
    pub name: String,
}

// what is still to be taken back, sealed on this device until it is
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Back {
    account: Key,
    record: String,
    files: Vec<Given>,
}

/// Everyone the record of a space names
pub(crate) fn people(a: &Access) -> BTreeSet<Key> {
    let mut all: BTreeSet<Key> = a.org.members.iter().map(|m| m.key).chain(a.teams.iter().flat_map(|t| t.people.iter().copied())).collect();
    all.extend(a.grants.iter().filter_map(|g| match g.who { Who::Person(k) => Some(k), Who::Team(_) => None }));
    all
}

/// What Pages and Projects keep in a space, in the `files` service as its files
/// are: theirs to show and to delete, never Files'. A computer's backups belong
/// in no space; were they in one, a pack gone there would break several
pub fn an_apps(name: &str) -> bool {
    [".commonty/pages/", ".commonty/projects/", ".commonty/computers/"].iter().any(|own| name.starts_with(own))
}

fn picked(items: &[&Item], name: &str) -> bool {
    !an_apps(name) && items.iter().any(|i| if i.name.ends_with('/') { name.starts_with(i.name.as_str()) } else { i.name == name })
}

impl Device {
    fn access_of(&self, record: &str) -> Result<Access, String> {
        let device = self.with_client(|c| Ok(c.device_key()))?;
        Ok(self.users()?.access_read(&commonty_accounts::users::hex32(record)?, &self.account_key()?, &Way(device))?.access)
    }

    /// Who has `items` of a space and whether they
    /// may change them; and which of the files this person put there
    pub fn space_who(&self, items: &[Item], record: &str) -> Result<Value, String> {
        let account = self.account_key()?;
        let (mut mine, mut others) = (BTreeSet::new(), 0);
        let mut at = BTreeSet::new();
        for namespace in self.shared_namespaces(record, Service::Files)? {
            let thing = namespace.thing.clone();
            let here: Vec<&Item> = items.iter().filter(|i| i.thing == thing).collect();
            if here.is_empty() { continue; }
            let place = namespace.parsed().map_err(|e| e.message())?;
            self.with_shared(namespace, false, |content| {
                for e in content.entries().into_iter().filter(|e| picked(&here, &e.name)) {
                    at.insert(place.2);
                    // one whose author nothing vouches for is nobody's to take
                    if content.author(&e.name).ok().flatten() == Some(account) {
                        mine.insert(Given { thing: thing.clone(), name: e.name, size: e.size, time: e.time });
                    } else {
                        others += 1;
                    }
                }
                Ok(())
            })?;
        }
        if at.is_empty() {
            return Err("It is no longer there".into());
        }
        let a = self.access_of(record)?;
        let st = self.fresh_state()?;
        let may = |k: &Key, r: Rung| at.iter().any(|t| allows(&a, k, &Where::Thing(Service::Files, *t), r));
        // someone who was given a file and is not of the space is told of
        // nobody else in it (org.rs, view)
        let inside = role_of(&a, &account).is_some();
        let mut who: Vec<(bool, String, bool)> = people(&a).iter().filter(|k| (inside || **k == account) && may(k, Rung::Read))
            .map(|k| (*k != account, st.username(k).unwrap_or_else(|| hex::encode(&k[..4])), may(k, Rung::Write))).collect();
        who.sort();
        let mine = if may(&account, Rung::Write) { mine } else { BTreeSet::new() };
        Ok(json!({ "people": who.into_iter().map(|(_, name, change)| json!({ "name": name, "change": change })).collect::<Vec<_>>(), "all": inside, "mine": mine, "others": others }))
    }

    /// Files this person gave to a space are gone from it, for everyone. Kept
    /// here until the space has it, so what cuts the network off loses nothing
    pub fn take_back(&self, files: &[Given], record: &str) -> Result<Value, String> {
        self.may_write_space()?;
        commonty_accounts::users::hex32(record)?;
        if files.is_empty() {
            return Err("Only who added it can take it back".into());
        }
        let back = Back { account: self.account_key()?, record: record.into(), files: files.to_vec() };
        let plain = Zeroizing::new(serde_json::to_vec(&back).map_err(|e| e.to_string())?);
        if plain.len() > LIMIT {
            return Err("Too many files at once".into());
        }
        let public = self.with_client(|c| Ok(c.device_key().seal_public()))?;
        let sealed = seal_to(&public, &plain).map_err(|e| e.to_string())?;
        let name = format!("{}.back", blake3::hash(&sealed).to_hex());
        atomic_write(&self.dir.join("shared/taken"), &name, &sealed, None).map_err(|e| e.to_string())?;
        self.back_one(&name)?;
        Ok(json!({}))
    }

    // None are kept only when nothing was ever asked back here
    fn backs(&self) -> Result<Vec<String>, String> {
        let dir = match std::fs::read_dir(self.dir.join("shared/taken")) {
            Ok(dir) => dir,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        let mut all = Vec::new();
        for e in dir {
            let name = e.map_err(|e| e.to_string())?.file_name().into_string().unwrap_or_default();
            if name.ends_with(".back") { all.push(name); }
        }
        all.sort();
        Ok(all)
    }

    fn back_read(&self, name: &str) -> Result<Back, String> {
        let sealed = read_limited(&self.dir.join("shared/taken").join(name), LIMIT + 4096).map_err(|e| e.to_string())?;
        let plain = Zeroizing::new(self.with_client(|c| c.device_key().unseal(&sealed).map_err(|e| e.to_string()))?);
        serde_json::from_slice(&plain).map_err(|e| e.to_string())
    }

    // one round for one of them. An error is the space's no, and it is let go;
    // what may go another time is kept for the next round
    fn back_one(&self, name: &str) -> Result<(), String> {
        let back = self.back_read(name)?;
        let account = self.account_key()?;
        if back.account != account {
            return Ok(());
        }
        let mut by: BTreeMap<&str, Vec<&Given>> = BTreeMap::new();
        for f in &back.files {
            by.entry(&f.thing).or_default().push(f);
        }
        let mut refused = false;
        for (thing, files) in by {
            let namespace = Namespace { record: back.record.clone(), service: "files".into(), thing: thing.into() };
            let place = namespace.parsed().map_err(|e| e.message())?;
            let mut went = Ok(());
            for _ in 0..TRIES {
                went = self.with_shared(namespace.clone(), true, |content| {
                    let there: BTreeSet<Given> = content.entries().into_iter().map(|e| Given { thing: thing.into(), name: e.name, size: e.size, time: e.time }).collect();
                    let mut left_out = false;
                    for f in files.iter().filter(|f| there.contains(**f) && !an_apps(&f.name)) {
                        // the one it was asked for, and this person's own
                        if content.author(&f.name).ok().flatten() == Some(account) {
                            // nothing of a space is deleted for good
                            content.rename(&f.name, &trash_name(&f.name, now()))?;
                            left_out = true;
                        }
                    }
                    if left_out { content.commit().map(|_| ()) } else { Ok(()) }
                });
                if went.is_ok() { break; }
            }
            let Err(why) = went else { continue };
            match self.access_of(&back.record) {
                Ok(a) if !allows(&a, &account, &Where::Thing(place.1, place.2), Rung::Write) => refused = true,
                Err(e) if crate::shared::not_theirs(&e) => refused = true,
                _ => {
                    eprintln!("to be taken back from a shared space, later: {why}");
                    return Ok(());
                }
            }
        }
        std::fs::remove_file(self.dir.join("shared/taken").join(name)).map_err(|e| e.to_string())?;
        if refused { Err(NOT_NOW.into()) } else { Ok(()) }
    }

    /// What could not be taken back when it was asked, with the spaces' rounds
    pub(crate) fn backs_left(&self) {
        let all = self.backs().unwrap_or_else(|e| {
            eprintln!("what is to be taken back from shared spaces cannot be read now: {e}");
            Vec::new()
        });
        for name in all {
            if let Err(e) = self.back_one(&name) {
                eprintln!("not taken back from a shared space: {e}");
            }
        }
    }

    /// A space's files without those already asked back. Where that cannot be
    /// read they are shown: they are still there
    pub(crate) fn without_backs(&self, record: &str, mut things: Vec<commonty_app_core::commands::Thing>) -> Vec<commonty_app_core::commands::Thing> {
        let read = self.backs().and_then(|all| all.iter().map(|n| self.back_read(n)).collect::<Result<Vec<_>, _>>());
        let gone: BTreeSet<Given> = match read {
            Ok(all) => all.into_iter().filter(|b| b.record == record).flat_map(|b| b.files).collect(),
            Err(e) => {
                eprintln!("what is to be taken back from shared spaces cannot be read now: {e}");
                return things;
            }
        };
        if !gone.is_empty() {
            things.retain(|t| !gone.contains(&Given { thing: t.namespace.clone().unwrap_or_default(), name: t.name.clone(), size: t.size, time: t.time }));
        }
        things
    }
}
