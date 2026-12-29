//! People a mail goes to together, under one name (docs/design/email.md,
//! Groups), in a synced file of its own. A mail never has the group: the
//! window puts its people into To, where the person sees who they are.
use crate::{records, send};
use commonty_app_core::commands::MailGroup;
use commonty_app_device::device::Device;
use commonty_storage::merged::Mergeable;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const GROUPS: &str = commonty_app_device::reads::MAIL_GROUPS;

/// as many as a mail goes to
const PEOPLE: usize = 50;
const MOST: usize = 200;
const LONGEST: usize = 60;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Group {
    name: String,
    /// when it was named, in seconds
    at: u64,
    people: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Groups {
    groups: BTreeMap<String, Group>,
}

impl Group {
    // of two names given at once the later; whom one side added is in it, and
    // whom one took out is not
    fn joined(base: &Group, a: &Group, b: &Group) -> Group {
        let named = if a.name == base.name { b } else if b.name == base.name { a } else { std::cmp::max_by_key(a, b, |g| (g.at, g.name.clone())) };
        let people = a.people.union(&b.people).filter(|p| (a.people.contains(*p) && b.people.contains(*p)) || !base.people.contains(*p)).cloned().collect();
        Group { name: named.name.clone(), at: named.at, people }
    }
}

impl Mergeable for Groups {
    fn decode(b: &[u8]) -> Option<Groups> {
        serde_json::from_slice(b).ok()
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    // one deleted here and changed there stays, as it was changed
    fn merge(base: Option<&Groups>, a: &Groups, b: &Groups) -> Groups {
        let none = Group::default();
        let was = |id: &String| base.and_then(|g| g.groups.get(id));
        let one = |id: &String| {
            let now = match (a.groups.get(id), b.groups.get(id)) {
                (Some(x), Some(y)) => Group::joined(was(id).unwrap_or(&none), x, y),
                (Some(x), None) | (None, Some(x)) if was(id) != Some(x) => x.clone(),
                _ => return None,
            };
            Some((id.clone(), now))
        };
        Groups { groups: a.groups.keys().chain(b.groups.keys()).filter_map(one).collect() }
    }
}

/// By name
pub(crate) fn all(d: &Device) -> Vec<MailGroup> {
    let mut all: Vec<MailGroup> = records::here::<Groups>(d, GROUPS).groups.iter().map(|(id, g)| MailGroup { id: id.clone(), name: g.name.clone(), people: g.people.iter().cloned().collect() }).collect();
    all.sort_by_cached_key(|g| (g.name.to_lowercase(), g.id.clone()));
    all
}

/// A new one, or `id` as it is from now on
pub(crate) fn save(d: &Device, id: Option<&str>, name: &str, people: &[String]) -> Result<(), String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > LONGEST || name.chars().any(char::is_control) {
        return Err(format!("a group's name has 1 to {LONGEST} characters"));
    }
    let people: BTreeSet<String> = people.iter().flat_map(|p| send::names(p)).map(|p| send::address(d, p)).filter(|p| !p.is_empty()).collect();
    if people.is_empty() || people.len() > PEOPLE {
        return Err(format!("a group has 1 to {PEOPLE} people"));
    }
    if let Some(p) = people.iter().find(|p| p.len() > 254 || p.contains(['<', '>', '"']) || p.chars().any(char::is_control)) {
        return Err(format!("{p} is no address"));
    }
    change(d, |g, read| {
        // whom this leaves out is not known where the group is not read
        if id.is_some() && !read {
            return Err(records::UNREAD.into());
        }
        let id = match id {
            Some(id) if g.groups.contains_key(id) => id.to_string(),
            Some(_) => return Err("no such group".into()),
            None => hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?),
        };
        if g.groups.iter().any(|(other, x)| *other != id && x.name.to_lowercase() == name.to_lowercase()) {
            return Err(format!("There is a group {name} already"));
        }
        let was = g.groups.entry(id).or_default();
        if was.name != name {
            (was.name, was.at) = (name, records::now());
        }
        was.people = people;
        if g.groups.len() > MOST { Err(format!("at most {MOST} groups")) } else { Ok(()) }
    })
}

pub(crate) fn let_go(d: &Device, id: &str) -> Result<(), String> {
    change(d, |g, read| {
        if !read {
            return Err(records::UNREAD.into());
        }
        g.groups.remove(id);
        Ok(())
    })
}

fn change(d: &Device, f: impl FnOnce(&mut Groups, bool) -> Result<(), String>) -> Result<(), String> {
    records::update_seen(d, GROUPS, |was: Option<&Groups>, read| {
        let mut now = was.cloned().unwrap_or_default();
        f(&mut now, read)?;
        Ok((Some(&now) != was).then_some(now))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(all: &[(&str, &str, u64, &[&str])]) -> Groups {
        Groups { groups: all.iter().map(|(id, name, at, people)| (id.to_string(), Group { name: name.to_string(), at: *at, people: people.iter().map(|p| p.to_string()).collect() })).collect() }
    }

    #[test]
    fn two_devices_changes_are_joined() {
        let base = of(&[("1", "Family", 1, &["bob", "carol"]), ("2", "Work", 1, &["dan"]), ("3", "Old", 1, &["eve"])]);
        let a = of(&[("1", "Family", 1, &["bob", "carol", "dan"]), ("2", "Office", 5, &["dan"]), ("4", "New", 6, &["gus"])]);
        let b = of(&[("1", "Home", 4, &["bob"]), ("2", "Job", 7, &["dan"]), ("3", "Old", 1, &["eve"])]);
        let both = of(&[("1", "Home", 4, &["bob", "dan"]), ("2", "Job", 7, &["dan"]), ("4", "New", 6, &["gus"])]);
        assert_eq!((Groups::merge(Some(&base), &a, &b), Groups::merge(Some(&base), &b, &a)), (both.clone(), both));
        // deleted there, changed here: it stays
        let kept = of(&[("3", "Old", 1, &["eve", "fay"])]);
        assert_eq!(Groups::merge(Some(&base), &kept, &of(&[])), kept);
    }
}
