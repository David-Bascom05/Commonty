// The inbox index (docs/design/email.md, Reading): one entry per message the
// device has opened, kept as a sealed file in the member's storage like any
// other and synced between their devices. One inbox, with filters; search
// runs here, on the device.

use crate::summary::{Checks, Summary};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    // the message's id, hex
    pub id: String,
    pub received: u64,
    pub from: String,
    pub to: String,
    pub subject: String,
    pub date: String,
    pub size: u64,
    pub checks: Checks,
    // from a member, signature checked (member::from_member): end to end
    pub member: bool,
    #[serde(default)]
    pub read: bool,
    // marked by the member, which trains their filter
    #[serde(default)]
    pub spam: Option<bool>,
    #[serde(default)]
    pub labels: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub unread: bool,
    pub members_only: bool,
    pub label: Option<String>,
    pub to: Option<String>,
    // shown: not marked spam (or spam alone, when set)
    pub spam: bool,
    pub text: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    pub entries: Vec<Entry>,
}

impl Entry {
    pub fn new(id: &str, s: &Summary, member: bool) -> Entry {
        Entry {
            id: id.to_string(),
            received: s.received,
            from: s.from.clone(),
            to: s.to.clone(),
            subject: s.subject.clone(),
            date: s.date.clone(),
            size: s.size,
            checks: s.checks.clone(),
            member,
            read: false,
            spam: None,
            labels: vec![],
        }
    }

    fn matches(&self, f: &Filter) -> bool {
        let text = |t: &str| {
            let t = t.to_lowercase();
            self.subject.to_lowercase().contains(&t) || self.from.to_lowercase().contains(&t)
        };
        (!f.unread || !self.read)
            && (!f.members_only || self.member)
            && f.label.as_ref().is_none_or(|l| self.labels.contains(l))
            && f.to.as_ref().is_none_or(|a| &self.to == a)
            && (self.spam == Some(true)) == f.spam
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
