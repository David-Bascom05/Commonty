//! Memory across conversations (monty.md, Memory; David 2026-12-21: on by
//! default, visible and editable). Notes come only from the member's own
//! words; retrieval is the top few by similarity; a note is data, never a
//! rule. Storage is a trait: the product seals notes in the member's space.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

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
}

pub const NOTE_MAX_CHARS: usize = 300;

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
    #[serde(default = "one")]
    next: u64,
}

fn one() -> u64 {
    1
}

impl Default for Memory {
    fn default() -> Self {
        Memory { on: true, notes: vec![], next: 1 }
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
        let id = self.next;
        self.next += 1;
        self.notes.push(Note { id, text: t.into(), created: now, from, kind, new: true });
        Ok(id)
    }

    pub fn edit(&mut self, id: u64, text: &str) -> Result<(), MemoryError> {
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
        }
        Ok(())
    }

    pub fn delete(&mut self, id: u64) {
        self.notes.retain(|n| n.id != id);
    }
    pub fn delete_all(&mut self) {
        self.notes.clear();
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
