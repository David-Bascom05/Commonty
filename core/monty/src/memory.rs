//! Memory across conversations (monty.md, Memory; David 2026-12-21: on by
//! default, visible and editable). Notes come only from the member's own
//! words; retrieval is the top few by similarity; a note is data, never a
//! rule. Storage is a trait: the product seals notes in the member's space.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Fact,
    Preference,
    Correction,
    Person,
    Place,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub text: String,
    pub created: u64,
    /// the chat and message it came from (for "Why")
    pub from: Option<(String, u64)>,
    pub kind: Kind,
    /// shown with a "new" mark until the member has seen it
    pub new: bool,
    /// when it was last written or edited: the newer copy wins in a merge
    #[serde(default)]
    pub updated: u64,
}

pub const NOTE_MAX_CHARS: usize = 300;

/// A random 64-bit id: two devices adding notes at once never clash (the old
/// counter gave both their first note the id 1). std's hasher keys come from
/// the system's randomness; ids are for uniqueness, not secrecy.
pub fn random_id() -> u64 {
    std::collections::hash_map::RandomState::new().build_hasher().finish() | 1
}

#[derive(Debug, PartialEq, Eq)]
pub enum MemoryError {
    Off,
    TooLong,
    Empty,
    /// the text came from somewhere but the member's own words
    NotFromMember,
}

#[derive(Serialize, Deserialize)]
pub struct Memory {
    /// Settings, Monty: on by default
    pub on: bool,
    #[serde(default)]
    notes: Vec<Note>,
    /// when the switch was last set; the later setting wins in a merge
    #[serde(default)]
    pub on_at: u64,
    /// deleted notes: (id, when). A delete must beat an older copy of the
    /// note from another device, so it is kept
    #[serde(default)]
    gone: Vec<(u64, u64)>,
}

impl Default for Memory {
    fn default() -> Self {
        Memory { on: true, notes: vec![], on_at: 0, gone: vec![] }
    }
}

fn words(s: &str) -> HashSet<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 2).map(|w| w.to_lowercase()).collect()
}

impl Memory {
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// `from_member` must be true: a pass over tool results, items, screen
    /// text or Monty's own words is refused here, by type of caller.
    pub fn add(&mut self, text: &str, kind: Kind, from: Option<(String, u64)>, from_member: bool, now: u64) -> Result<u64, MemoryError> {
        if !self.on {
            return Err(MemoryError::Off);
        }
        if !from_member {
            return Err(MemoryError::NotFromMember);
        }
        let t = text.trim();
        if t.is_empty() {
            return Err(MemoryError::Empty);
        }
        if t.chars().count() > NOTE_MAX_CHARS {
            return Err(MemoryError::TooLong);
        }
        let mut id = random_id();
        while self.notes.iter().any(|n| n.id == id) || self.gone.iter().any(|g| g.0 == id) {
            id = random_id();
        }
        self.notes.push(Note { id, text: t.into(), created: now, from, kind, new: true, updated: now });
        Ok(id)
    }

    pub fn edit(&mut self, id: u64, text: &str, now: u64) -> Result<(), MemoryError> {
        let t = text.trim();
        if t.is_empty() {
            return Err(MemoryError::Empty);
        }
        if t.chars().count() > NOTE_MAX_CHARS {
            return Err(MemoryError::TooLong);
        }
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
            n.text = t.into();
            n.new = false;
            n.updated = now.max(n.updated + 1);
        }
        Ok(())
    }

    pub fn delete(&mut self, id: u64, now: u64) {
        if let Some(n) = self.notes.iter().find(|n| n.id == id) {
            let at = now.max(n.updated + 1);
            self.gone.push((id, at));
        }
        self.notes.retain(|n| n.id != id);
    }
    pub fn delete_all(&mut self, now: u64) {
        let ids: Vec<u64> = self.notes.iter().map(|n| n.id).collect();
        for id in ids {
            self.delete(id, now);
        }
    }
    /// The Settings switch, stamped so another device's older setting loses.
    pub fn set_on(&mut self, on: bool, now: u64) {
        self.on = on;
        self.on_at = now.max(self.on_at + 1);
    }

    /// Two copies of the memory (two devices, or a conflict copy of the file)
    /// as one: every note from either, the newer edit of a note, a delete
    /// beating an older copy, the later switch. Merging is idempotent, so a
    /// conflict copy left in place does no harm.
    pub fn merge(&self, other: &Memory) -> Memory {
        let mut gone: HashMap<u64, u64> = HashMap::new();
        for (id, at) in self.gone.iter().chain(&other.gone) {
            let e = gone.entry(*id).or_insert(0);
            *e = (*e).max(*at);
        }
        let mut best: HashMap<u64, &Note> = HashMap::new();
        for n in self.notes.iter().chain(&other.notes) {
            match best.get(&n.id) {
                Some(b) if (b.updated, &b.text) >= (n.updated, &n.text) => {}
                _ => {
                    best.insert(n.id, n);
                }
            }
        }
        let mut notes: Vec<Note> = best.into_values().filter(|n| gone.get(&n.id).is_none_or(|at| *at < n.updated)).cloned().collect();
        notes.sort_by_key(|n| (n.created, n.id));
        let mut gone: Vec<(u64, u64)> = gone.into_iter().collect();
        gone.sort();
        // the later switch wins; a tie keeps it off, the private side
        let (on, on_at) = if self.on_at != other.on_at {
            if self.on_at > other.on_at { (self.on, self.on_at) } else { (other.on, other.on_at) }
        } else {
            (self.on && other.on, self.on_at)
        };
        Memory { on, on_at, notes, gone }
    }
    pub fn mark_seen(&mut self) {
        for n in &mut self.notes {
            n.new = false;
        }
    }

    /// Off: nothing is read. The top `k` notes by word overlap (embedding
    /// similarity joins when the catalogue's model is wired), newest first on ties.
    pub fn retrieve(&self, query: &str, k: usize) -> Vec<&Note> {
        if !self.on {
            return vec![];
        }
        let q = words(query);
        let mut scored: Vec<(usize, &Note)> = self.notes.iter().map(|n| (words(&n.text).intersection(&q).count(), n)).filter(|(s, _)| *s > 0).collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.created.cmp(&a.1.created)).then(b.1.id.cmp(&a.1.id)));
        scored.into_iter().take(k).map(|x| x.1).collect()
    }

    /// "What do you know about me?" is a listing, not a model recall.
    pub fn listing(&self) -> Vec<String> {
        self.notes.iter().map(|n| n.text.clone()).collect()
    }
}

/// Settings, AI, Connectors row "Monty's memory": same four ticks as services,
/// default devices and boxes. The decision model's route is always inside the first two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryTicks {
    pub devices: bool,
    pub boxes: bool,
    pub community: bool,
    pub providers: bool,
}

impl Default for MemoryTicks {
    fn default() -> Self {
        MemoryTicks { devices: true, boxes: true, community: false, providers: false }
    }
}

impl MemoryTicks {
    pub fn allows(&self, r: crate::route::Route) -> bool {
        use crate::route::Route::*;
        match r {
            Device | Helper => self.devices,
            OwnBox | FamilyBox => self.boxes,
            CommunityBox => self.community,
            Provider => self.providers,
        }
    }
}
