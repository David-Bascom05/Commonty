//! Corrections (monty.md, Corrections and tuning; David 2026-12-21: per-member
//! memory and per-member tuning, an opt-in share button only on sessions with
//! many corrections). Device-local; nothing leaves unless the member presses
//! the share button.

use crate::decision::Decision;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    /// random, so two devices' corrections never clash
    #[serde(default = "crate::memory::random_id")]
    pub id: u64,
    pub message: String,
    pub state_digest: String,
    pub shown: Decision,
    pub wanted: Decision,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Corrections {
    items: Vec<Correction>,
    /// corrections made in the current session (not kept)
    #[serde(skip)]
    session: usize,
}

/// The share button appears only on sessions with lots of corrections.
pub const SHARE_OFFER_AT: usize = 5;

fn words(s: &str) -> std::collections::HashSet<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect()
}

impl Corrections {
    /// Two devices' corrections as one set: every correction from either.
    pub fn merge(&self, other: &Corrections) -> Corrections {
        let mut items = self.items.clone();
        for c in &other.items {
            if !items.iter().any(|x| x.id == c.id) {
                items.push(c.clone());
            }
        }
        Corrections { items, session: self.session }
    }
    pub fn add(&mut self, c: Correction) {
        self.items.push(c);
        self.session += 1;
    }
    pub fn all(&self) -> &[Correction] {
        &self.items
    }
    pub fn new_session(&mut self) {
        self.session = 0;
    }
    /// Use 1: the nearest few of the member's corrections, as few-shot lines.
    pub fn nearest(&self, message: &str, k: usize) -> Vec<&Correction> {
        let q = words(message);
        let mut v: Vec<(f64, usize, &Correction)> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let w = words(&c.message);
                let u = w.union(&q).count().max(1) as f64;
                (w.intersection(&q).count() as f64 / u, i, c)
            })
            .filter(|x| x.0 > 0.0)
            .collect();
        v.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap().then(b.1.cmp(&a.1)));
        v.into_iter().take(k).map(|x| x.2).collect()
    }
    /// The share button: shown only when the session has many corrections.
    /// Nothing is sent by this; the app sends only on the press.
    pub fn offer_share(&self) -> bool {
        self.session >= SHARE_OFFER_AT
    }
    /// What the share button would send, shown to the member first: the
    /// phrasing and the choice they wanted, nothing about their screen or
    /// files. Nothing is sent by building this.
    pub fn share_preview(&self) -> Vec<(String, Decision)> {
        self.items.iter().map(|c| (c.message.clone(), c.wanted.clone())).collect()
    }
    /// Use 2: "Check Monty on my corrections": accuracy of `decide` against
    /// what the member wanted.
    pub fn check(&self, mut decide: impl FnMut(&Correction) -> Decision) -> (usize, usize) {
        let ok = self.items.iter().filter(|c| decide(c) == c.wanted).count();
        (ok, self.items.len())
    }
}

/// Per-member tuning (David: both few-shot and a per-member adapter). The
/// adapter is trained on the member's strongest device by a dev-only tool and
/// used only if it scores no worse than the base on both sets.
pub fn adapter_wins(base: (usize, usize), tuned: (usize, usize), common_base: (usize, usize), common_tuned: (usize, usize)) -> bool {
    let r = |x: (usize, usize)| if x.1 == 0 { 1.0 } else { x.0 as f64 / x.1 as f64 };
    r(tuned) >= r(base) && r(common_tuned) >= r(common_base)
}
