//! What stands in a shared space, for the person who looks at it: who has it
//! and what they may do (docs/design/files.md, Shared spaces).
use crate::device::Device;
use crate::shared::Way;
use commonty_accounts_core::access::{allows, role_of, Access, Rung, Service, Where, Who};
use commonty_accounts_core::log::Key;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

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

    /// Who has `items` of a space, and whether they may change them
    pub fn space_who(&self, items: &[Item], record: &str) -> Result<Value, String> {
        let account = self.account_key()?;
        let mut at = BTreeSet::new();
        for namespace in self.shared_namespaces(record, Service::Files)? {
            let thing = namespace.thing.clone();
            let here: Vec<&Item> = items.iter().filter(|i| i.thing == thing).collect();
            if here.is_empty() { continue; }
            let place = namespace.parsed().map_err(|e| e.message())?;
            self.with_shared(namespace, false, |content| {
                if content.entries().iter().any(|e| picked(&here, &e.name)) { at.insert(place.2); }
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
        Ok(json!({ "people": who.into_iter().map(|(_, name, change)| json!({ "name": name, "change": change })).collect::<Vec<_>>(), "all": inside }))
    }
}
