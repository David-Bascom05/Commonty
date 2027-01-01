//! What a person chose about their recovery contact, one record that every
//! device of theirs changes, in their own storage. The only place these facts
//! are read and written.
use crate::{unhex, Key};
use commonty_accounts_contacts::decide::Switches;
use commonty_app_device::sitting::Sitting;
use commonty_storage::merged::Mergeable;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

const FILE: &str = ".commonty/recovery/choices";

/// On or off, and when that was said (seconds since 1970)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub on: bool,
    pub at: u64,
}

/// An invitation made on one of the person's devices: what their friend's app
/// needs to answer it. Kept by the one-off key's public half, which is what the
/// log names
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    /// the contact's account
    pub to: String,
    pub salt: String,
    pub secret: String,
    pub at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// the one switch of the account: on unless it was turned off, since
    /// nothing goes anywhere before someone is chosen
    pub account: Option<Said>,
    /// the apps the person chose about; one that isn't here was not chosen yet
    pub apps: BTreeMap<String, Said>,
    pub invites: BTreeMap<String, Invite>,
    /// the devices whose app knows recovery contacts, and since when
    pub devices: BTreeMap<String, u64>,
    /// the last step that stopped the contact
    pub stop: Option<Stop>,
}

/// A step that stops the contact, as it was signed: sent until the log has it
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stop {
    /// its number in the log
    pub seq: u64,
    /// the contact is ended, not only refused
    pub end: bool,
    pub step: String,
}

// the later; at the same moment off, so a tie never lets anything in
fn later(a: Said, b: Said) -> Said {
    if a.at == b.at { Said { on: a.on && b.on, at: a.at } } else if a.at > b.at { a } else { b }
}

impl Mergeable for Choices {
    fn decode(bytes: &[u8]) -> Option<Choices> {
        serde_json::from_slice(bytes).ok()
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("plain values")
    }
    // no base needed: each says when, and nothing is ever taken away but by a
    // later word
    fn merge(_: Option<&Choices>, a: &Choices, b: &Choices) -> Choices {
        let mut out = a.clone();
        out.account = match (a.account, b.account) {
            (Some(x), Some(y)) => Some(later(x, y)),
            (x, y) => x.or(y),
        };
        for (k, s) in &b.apps {
            let s = out.apps.get(k).map_or(*s, |mine| later(*mine, *s));
            out.apps.insert(k.clone(), s);
        }
        for (k, i) in &b.invites {
            let mine = out.invites.entry(k.clone()).or_insert_with(|| i.clone());
            if (i.at, &i.to, &i.salt, &i.secret) < (mine.at, &mine.to, &mine.salt, &mine.secret) {
                *mine = i.clone();
            }
        }
        for (k, at) in &b.devices {
            let mine = out.devices.entry(k.clone()).or_insert(*at);
            *mine = (*mine).min(*at);
        }
        out.stop = a.stop.clone().max(b.stop.clone());
        out
    }
}

impl Choices {
    pub fn on(&self) -> bool {
        self.account.is_none_or(|s| s.on)
    }

    pub fn app(&self, app: &str) -> Option<bool> {
        self.apps.get(app).map(|s| s.on)
    }

    /// When that was last said of it; 0: never
    pub fn app_at(&self, app: &str) -> u64 {
        self.apps.get(app).map_or(0, |s| s.at)
    }

    /// Whether somebody was invited within the month: the log may not show yet
    /// what became of it
    pub fn named_lately(&self, now: u64) -> bool {
        self.invites.values().any(|i| now < i.at.saturating_add(30 * 24 * 60 * 60))
    }

    /// As the one function that decides takes them
    pub fn switches(&self) -> Switches {
        Switches { account: self.on(), apps: self.apps.iter().filter(|(_, s)| s.on).map(|(k, _)| k.clone()).collect() }
    }

    /// Who was named by the one-off key `key`, and the salt they were given
    pub fn named(&self, key: &Key) -> Option<(Key, &Invite)> {
        let i = self.invites.get(&hex::encode(key))?;
        Some((unhex(&i.to).ok()?, i))
    }
}

pub fn read(s: &Sitting) -> Result<Arc<Choices>, String> {
    Ok(s.device().saves(crate::APP).record::<Choices>(FILE)?.unwrap_or_default())
}

/// `change` made to them, and kept before this returns
pub fn change(s: &Sitting, change: impl FnOnce(&mut Choices)) -> Result<(), String> {
    s.device().saves(crate::APP).update::<Choices>(FILE, |now| {
        let old = now.cloned().unwrap_or_default();
        let mut new = old.clone();
        change(&mut new);
        Ok((now.is_none() || new != old).then_some(new))
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_devices_choices_become_one_the_same_either_way_and_a_tie_is_off() {
        let said = |on, at| Said { on, at };
        let a = Choices { account: Some(said(true, 5)), apps: [("photos".into(), said(true, 9)), ("files".into(), said(true, 4))].into(), devices: [("x".into(), 3)].into(), stop: Some(Stop { seq: 4, end: false, step: "no".into() }), ..Default::default() };
        let b = Choices { account: Some(said(false, 5)), apps: [("photos".into(), said(false, 8)), ("files".into(), said(false, 6))].into(), devices: [("x".into(), 9), ("y".into(), 1)].into(), ..Default::default() };
        let one = Choices::merge(None, &a, &b);
        assert_eq!(one, Choices::merge(None, &b, &a));
        assert_eq!(Choices::merge(None, &a, &a), a);
        assert!(!one.on());
        assert_eq!((one.app("photos"), one.app("files"), one.app("mail")), (Some(true), Some(false), None));
        assert_eq!(one.devices, [("x".into(), 3), ("y".into(), 1)].into());
        assert_eq!(one.switches().apps.into_iter().collect::<Vec<_>>(), ["photos"]);
        assert_eq!(Choices::decode(&one.encode()), Some(one));
        // nothing chosen yet: on, and no app in
        assert!(Choices::default().on() && Choices::default().switches().apps.is_empty());
    }
}
