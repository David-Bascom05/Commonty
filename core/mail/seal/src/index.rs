// The inbox index (docs/design/email.md, Reading): one entry per message the
// device has opened, kept as a sealed file in the member's storage like any
// other and synced between their devices. One inbox, with filters; search
// runs here, on the device.

use crate::member::hex;
use crate::open::{Opened, Origin};
use crate::summary::Checks;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    // the message's id, hex
    pub id: String,
    pub received: u64,
    pub from: String,
    // the address the From header holds (outside mail only), shown beside
    // the display name, never replaced by it
    #[serde(default)]
    pub from_address: String,
    pub to: String,
    pub subject: String,
    pub date: String,
    pub size: u64,
    pub checks: Checks,
    // from a member, signature checked (open.rs): end to end, and `from`
    // is their username
    pub member: bool,
    // neither the hold nor a member vouched for it (open.rs)
    #[serde(default)]
    pub unverified: bool,
    #[serde(default)]
    pub read: bool,
    // marked by the member, which trains their filter
    #[serde(default)]
    pub spam: Option<bool>,
    #[serde(default)]
    pub labels: Vec<String>,
    // blake3 of the message as opened, hex: where the device keeps it, so a
    // later message reusing the id can never stand in for this one
    #[serde(default)]
    pub hash: String,
    // sent by this account (the copy sealed to its own mail key): `to` is
    // whom it went to
    #[serde(default)]
    pub sent: bool,
    #[serde(default)]
    pub attachments: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub unread: bool,
    pub members_only: bool,
    pub label: Option<String>,
    pub to: Option<String>,
    // shown: not marked spam (or spam alone, when set)
    pub spam: bool,
    // the sent mail (or the inbox, when not set)
    pub sent: bool,
    pub text: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    pub entries: Vec<Entry>,
}

impl Entry {
    // `username`: the member's current username, from the names table, for
    // mail from a member; the summary's From is never shown for it
    pub fn new(o: &Opened, username: Option<&str>) -> Entry {
        let s = &o.summary;
        let member = matches!(o.origin, Origin::Member(_));
        let from = match o.origin {
            Origin::Outside => s.from.clone(),
            Origin::Member(_) => username.unwrap_or_default().to_string(),
            Origin::Unverified => String::new(),
        };
        Entry {
            id: hex(&o.id),
            received: s.received,
            from,
            from_address: s.from_address.clone(),
            to: s.to.clone(),
            subject: s.subject.clone(),
            date: s.date.clone(),
            size: s.size,
            checks: s.checks.clone(),
            member,
            unverified: o.origin == Origin::Unverified,
            read: false,
            spam: None,
            labels: vec![],
            hash: blake3::hash(&o.raw).to_hex().to_string(),
            sent: false,
            attachments: 0,
        }
    }

    fn matches(&self, f: &Filter) -> bool {
        let text = |t: &str| {
            let t = t.to_lowercase();
            self.subject.to_lowercase().contains(&t)
                || self.from.to_lowercase().contains(&t)
                || self.from_address.contains(&t)
        };
        (!f.unread || !self.read)
            && (!f.members_only || self.member)
            && f.label.as_ref().is_none_or(|l| self.labels.contains(l))
            && f.to.as_ref().is_none_or(|a| &self.to == a)
            && (self.spam == Some(true)) == f.spam
            && self.sent == f.sent
            && f.text.as_deref().is_none_or(text)
    }
}

impl Index {
    // newest first; a message already in the index is not added twice
    pub fn add(&mut self, e: Entry) -> bool {
        if self.entries.iter().any(|x| x.id == e.id) {
            return false;
        }
        let at = self
            .entries
            .iter()
            .position(|x| (x.received, &x.id) < (e.received, &e.id))
            .unwrap_or(self.entries.len());
        self.entries.insert(at, e);
        true
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.id == id)
    }

    pub fn list(&self, f: &Filter) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.matches(f)).collect()
    }

    pub fn unread(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| !e.read && e.spam != Some(true))
            .count()
    }

    // Two devices' indexes, merged: every message either saw, read if read on
    // either, the latest spam mark and labels of either (both kept)
    pub fn merge(&mut self, other: &Index) {
        for e in &other.entries {
            match self.get_mut(&e.id) {
                Some(mine) => {
                    mine.read |= e.read;
                    if mine.spam.is_none() {
                        mine.spam = e.spam;
                    }
                    for l in &e.labels {
                        if !mine.labels.contains(l) {
                            mine.labels.push(l.clone());
                        }
                    }
                }
                None => {
                    self.add(e.clone());
                }
            }
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn decode(b: &[u8]) -> Option<Index> {
        serde_json::from_slice(b).ok()
    }
}
