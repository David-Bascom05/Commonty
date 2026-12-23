//! The learning spam filter (docs/design/email.md, Reading): naive Bayes over
//! the words of the sender, subject and body, trained only by the member
//! marking mail. Its state is a file of the member's own, sealed and synced
//! like any other, so every device filters alike. Nothing leaves the device.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// at least this sure, and with this much training, before mail is filtered
pub const THRESHOLD: f64 = 0.9;
pub const MIN_TRAINED: u64 = 5;
/// words kept, the most seen first, so the state stays small
pub const MAX_WORDS: usize = 20_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Filter {
    pub spam: u64,
    pub ham: u64,
    /// word -> (times in spam, times in other mail)
    pub words: BTreeMap<String, (u64, u64)>,
}

/// the words of a message, each once, lowercased, 2 to 30 characters
pub fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric() && c != '$' && c != '\'')
        .map(|w| w.trim_matches('\'').to_lowercase())
        .filter(|w| (2..=30).contains(&w.chars().count()))
        .collect();
    out.sort();
    out.dedup();
    out.truncate(2000);
    out
}

impl Filter {
    /// the member marked a message spam (true) or not (false)
    pub fn train(&mut self, text: &str, spam: bool) {
        for w in words(text) {
            let e = self.words.entry(w).or_insert((0, 0));
            if spam {
                e.0 += 1;
            } else {
                e.1 += 1;
            }
        }
        if spam {
            self.spam += 1;
        } else {
            self.ham += 1;
        }
        self.trim();
    }

    fn trim(&mut self) {
        if self.words.len() > MAX_WORDS {
            let mut by: Vec<(String, u64)> = self
                .words
                .iter()
                .map(|(w, (s, h))| (w.clone(), s + h))
                .collect();
            by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let keep: std::collections::BTreeSet<String> =
                by.into_iter().take(MAX_WORDS).map(|(w, _)| w).collect();
            self.words.retain(|w, _| keep.contains(w));
        }
    }

    /// a marked message marked the other way: its words move over
    pub fn retrain(&mut self, text: &str, now_spam: bool) {
        for w in words(text) {
            if let Some(e) = self.words.get_mut(&w) {
                if now_spam {
                    e.1 = e.1.saturating_sub(1);
                } else {
                    e.0 = e.0.saturating_sub(1);
                }
            }
        }
        if now_spam {
            self.ham = self.ham.saturating_sub(1);
        } else {
            self.spam = self.spam.saturating_sub(1);
        }
        self.train(text, now_spam);
    }

    /// how likely spam, 0 to 1; None until trained on both kinds
    pub fn score(&self, text: &str) -> Option<f64> {
        if self.spam == 0 || self.ham == 0 || self.spam + self.ham < MIN_TRAINED {
            return None;
        }
        let prior = (self.spam as f64 / self.ham as f64).ln();
        let mut log = prior;
        for w in words(text) {
            if let Some((s, h)) = self.words.get(&w) {
                // Laplace-smoothed per-class word likelihoods
                let ps = (*s as f64 + 1.0) / (self.spam as f64 + 2.0);
                let ph = (*h as f64 + 1.0) / (self.ham as f64 + 2.0);
                log += (ps / ph).ln();
            }
        }
        Some(1.0 / (1.0 + (-log).exp()))
    }

    pub fn is_spam(&self, text: &str) -> bool {
        self.score(text).is_some_and(|p| p >= THRESHOLD)
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn decode(b: &[u8]) -> Filter {
        Filter::read(b).unwrap_or_default()
    }

    /// none if these bytes are not a filter: never an untrained one instead
    pub fn read(b: &[u8]) -> Option<Filter> {
        serde_json::from_slice(b).ok()
    }

    /// two devices' training since `base`, joined: a count one side raised or
    /// lowered (a mark moved) is taken; where both did the same, the larger
    /// change, so nothing is counted twice. Without a base, `merge`
    pub fn merge3(base: Option<&Filter>, a: &Filter, b: &Filter) -> Filter {
        let Some(base) = base else {
            let mut out = a.clone();
            out.merge(b);
            out.trim();
            return out;
        };
        let count = |was: u64, a: u64, b: u64| {
            let up = a.max(b).saturating_sub(was);
            let down = was.saturating_sub(a.min(b));
            (was + up).saturating_sub(down)
        };
        let mut out = Filter {
            spam: count(base.spam, a.spam, b.spam),
            ham: count(base.ham, a.ham, b.ham),
            words: BTreeMap::new(),
        };
        for w in a.words.keys().chain(b.words.keys()) {
            let of = |f: &Filter| f.words.get(w).copied().unwrap_or_default();
            let (was, x, y) = (of(base), of(a), of(b));
            out.words.insert(w.clone(), (count(was.0, x.0, y.0), count(was.1, x.1, y.1)));
        }
        out.trim();
        out
    }

    /// two devices' training, joined: the larger count of each, as each device
    /// only ever adds to what it read last
    pub fn merge(&mut self, other: &Filter) {
        self.spam = self.spam.max(other.spam);
        self.ham = self.ham.max(other.ham);
        for (w, (s, h)) in &other.words {
            let e = self.words.entry(w.clone()).or_insert((0, 0));
            e.0 = e.0.max(*s);
            e.1 = e.1.max(*h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_learns_from_marks_only() {
        let mut f = Filter::default();
        assert_eq!(f.score("win money now"), None, "untrained: nothing filtered");
        for _ in 0..4 {
            f.train("WIN free money now, claim your prize casino", true);
            f.train("lunch on thursday? the plans for the garden", false);
        }
        assert!(f.is_spam("claim your free casino prize"));
        assert!(!f.is_spam("are the garden plans ready for thursday"));
        // a mistake corrected
        f.retrain("lunch on thursday? the plans for the garden", true);
        assert_eq!(f.spam, 5);
        assert_eq!(f.ham, 3);
        let g = Filter::decode(&f.encode());
        assert_eq!(f, g);
    }

    #[test]
    fn merging_keeps_both_devices_training() {
        let mut a = Filter::default();
        a.train("free prize", true);
        let mut b = a.clone();
        b.train("garden plans", false);
        a.merge(&b);
        assert_eq!((a.spam, a.ham), (1, 1));
        assert_eq!(a.words["garden"], (0, 1));
    }

    #[test]
    fn a_mark_moved_on_one_device_stays_moved_and_nothing_counts_twice() {
        let mut base = Filter::default();
        base.train("free prize", true);
        base.train("garden plans", false);
        let mut a = base.clone();
        a.retrain("free prize", false);
        let mut b = base.clone();
        b.train("cheap pills", true);
        let m = Filter::merge3(Some(&base), &a, &b);
        assert_eq!(m, Filter::merge3(Some(&base), &b, &a));
        assert_eq!((m.spam, m.ham), (1, 2));
        assert_eq!(m.words["free"], (0, 1), "the mark taken off stays off");
        assert_eq!(m.words["pills"], (1, 0));
        // merged again with a side it was made from: that side is now the base
        assert_eq!(Filter::merge3(Some(&a), &m, &a), m, "merged again");
        assert_eq!(Filter::merge3(Some(&b), &b, &m), m);
        assert_eq!(Filter::merge3(Some(&base), &m, &m), m);
        assert_eq!(Filter::merge3(None, &m, &m), m);
        assert_eq!(Filter::read(b"not a filter"), None);
    }
}
