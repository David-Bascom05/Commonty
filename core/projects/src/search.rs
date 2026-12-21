//! Search on the device (docs/design/projects.md, Search): an index of our
//! own, words and their prefixes in memory, rebuilt from the issues and kept
//! up as they change. Every word of a query must start some word of the
//! issue
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub type Ref = (String, String);

#[derive(Default)]
pub struct Index {
    words: BTreeMap<String, BTreeSet<Ref>>,
    of: HashMap<Ref, Vec<String>>,
}

/// Lower-case words: letters and digits, the rest splits; at most 64 bytes
/// a word and 20,000 words a text
pub fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(20_000)
        .map(|w| w.to_lowercase().chars().take(64).collect())
        .collect();
    out.sort();
    out.dedup();
    out
}

impl Index {
    pub fn put(&mut self, r: Ref, text: &str) {
        self.remove(&r);
        let ws = words(text);
        for w in &ws {
            self.words.entry(w.clone()).or_default().insert(r.clone());
        }
        self.of.insert(r, ws);
    }

    pub fn remove(&mut self, r: &Ref) {
        if let Some(ws) = self.of.remove(r) {
            for w in ws {
                if let Some(s) = self.words.get_mut(&w) {
                    s.remove(r);
                    if s.is_empty() {
                        self.words.remove(&w);
                    }
                }
            }
        }
    }

    pub fn refs(&self) -> impl Iterator<Item = &Ref> {
        self.of.keys()
    }

    pub fn len(&self) -> usize {
        self.of.len()
    }

    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// Issues with a word starting with each word of the query, at most
    /// `limit`
    pub fn query(&self, q: &str, limit: usize) -> Vec<Ref> {
        let qs = words(q);
        if qs.is_empty() {
            return vec![];
        }
        let mut sets: Vec<BTreeSet<&Ref>> = qs
            .iter()
            .take(16)
            .map(|p| self.words.range(p.clone()..).take_while(|(w, _)| w.starts_with(p.as_str())).flat_map(|(_, s)| s.iter()).collect())
            .collect();
        sets.sort_by_key(|s| s.len());
        let first = sets.remove(0);
        first.into_iter().filter(|r| sets.iter().all(|s| s.contains(r))).take(limit).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_and_updates() {
        let mut ix = Index::default();
        let r = |i: &str| ("t".to_string(), i.to_string());
        ix.put(r("a"), "ENG-42 Fix the gate's lock");
        ix.put(r("b"), "Paint the gate");
        assert_eq!(ix.query("gat", 10).len(), 2);
        assert_eq!(ix.query("fix GATE", 10), vec![r("a")]);
        assert_eq!(ix.query("eng 42", 10), vec![r("a")]);
        ix.put(r("a"), "Something else");
        assert_eq!(ix.query("gate", 10), vec![r("b")]);
        ix.remove(&r("b"));
        assert!(ix.query("gate", 10).is_empty());
        assert!(ix.query("   ", 10).is_empty());
    }
}
