//! Saved texts (dictation.md, The library): dictations, meeting notes and
//! transcripts as a small file system of their own, sortable and searched
//! on the device through an index kept in memory. Latin-script words are
//! indexed whole and by prefix; Chinese, Japanese and Korean by single
//! characters and pairs, so a search for "存储" or "stor" finds its text
//! without a dictionary.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::text::is_cjk;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Dictation,
    Meeting,
    Transcript,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub kind: Kind,
    /// "/" separated, "" for the top
    pub folder: String,
    pub title: String,
    pub text: String,
    /// seconds since the epoch
    pub created: u64,
    pub edited: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Newest,
    Oldest,
    Title,
    Edited,
}

/// Index keys of a text: whole words, their prefixes (at least two
/// letters), CJK characters and CJK pairs.
pub fn keys(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut word = String::new();
    let mut prev_cjk: Option<char> = None;
    let flush = |w: &mut String, out: &mut BTreeSet<String>| {
        if !w.is_empty() {
            let cs: Vec<char> = w.chars().collect();
            for n in 2..=cs.len().min(12) {
                out.insert(cs[..n].iter().collect());
            }
            if cs.len() == 1 || cs.len() > 12 {
                out.insert(w.clone());
            }
            w.clear();
        }
    };
    for c in text.chars().flat_map(|c| c.to_lowercase()) {
        if is_cjk(c) {
            flush(&mut word, &mut out);
            out.insert(c.to_string());
            if let Some(p) = prev_cjk {
                out.insert(format!("{p}{c}"));
            }
            prev_cjk = Some(c);
        } else if c.is_alphanumeric() {
            prev_cjk = None;
            word.push(c);
        } else {
            prev_cjk = None;
            flush(&mut word, &mut out);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// The keys a query must all match: its words (as prefixes, up to 12
/// letters) and its CJK pairs (or the single character).
fn query_keys(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut run: Vec<char> = Vec::new();
    let end_run = |run: &mut Vec<char>, out: &mut Vec<String>| {
        if run.len() == 1 {
            out.push(run[0].to_string());
        }
        for w in run.windows(2) {
            out.push(w.iter().collect());
        }
        run.clear();
    };
    let end_word = |w: &mut String, out: &mut Vec<String>| {
        if !w.is_empty() {
            out.push(w.chars().take(12).collect());
            w.clear();
        }
    };
    for c in q.chars().flat_map(|c| c.to_lowercase()) {
        if is_cjk(c) {
            end_word(&mut word, &mut out);
            run.push(c);
        } else if c.is_alphanumeric() {
            end_run(&mut run, &mut out);
            word.push(c);
        } else {
            end_run(&mut run, &mut out);
            end_word(&mut word, &mut out);
        }
    }
    end_run(&mut run, &mut out);
    end_word(&mut word, &mut out);
    out
}

#[derive(Default)]
pub struct Library {
    entries: HashMap<String, Entry>,
    index: BTreeMap<String, BTreeSet<String>>,
}

impl Library {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id)
    }

    /// Adds or replaces an entry (a sync, an edit).
    pub fn put(&mut self, e: Entry) {
        self.remove(&e.id);
        for k in keys(&format!("{}\n{}", e.title, e.text)) {
            self.index.entry(k).or_default().insert(e.id.clone());
        }
        self.entries.insert(e.id.clone(), e);
    }

    pub fn remove(&mut self, id: &str) -> Option<Entry> {
        let old = self.entries.remove(id)?;
        for k in keys(&format!("{}\n{}", old.title, old.text)) {
            if let Some(set) = self.index.get_mut(&k) {
                set.remove(id);
                if set.is_empty() {
                    self.index.remove(&k);
                }
            }
        }
        Some(old)
    }

    /// Entries in a folder (not below it), sorted.
    pub fn list(&self, folder: &str, sort: Sort) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.entries.values().filter(|e| e.folder == folder).collect();
        sort_entries(&mut v, sort);
        v
    }

    /// The folders directly below `folder`.
    pub fn folders(&self, folder: &str) -> Vec<String> {
        let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        let mut out = BTreeSet::new();
        for e in self.entries.values() {
            if let Some(rest) = e.folder.strip_prefix(&prefix) {
                if let Some(first) = rest.split('/').next().filter(|s| !s.is_empty()) {
                    out.insert(first.to_string());
                }
            }
        }
        out.into_iter().collect()
    }

    /// Every entry matching all of the query's words, of the kinds asked
    /// (all when empty), sorted.
    pub fn search(&self, query: &str, kinds: &[Kind], sort: Sort) -> Vec<&Entry> {
        let qk = query_keys(query);
        let mut hits: Option<BTreeSet<String>> = None;
        for k in &qk {
            let set = self.index.get(k).cloned().unwrap_or_default();
            hits = Some(match hits {
                None => set,
                Some(h) => h.intersection(&set).cloned().collect(),
            });
            if hits.as_ref().is_some_and(|h| h.is_empty()) {
                break;
            }
        }
        let ids: Vec<&String> = match &hits {
            Some(h) => h.iter().collect(),
            None => self.entries.keys().collect(),
        };
        let mut v: Vec<&Entry> = ids
            .into_iter()
            .filter_map(|id| self.entries.get(id))
            .filter(|e| kinds.is_empty() || kinds.contains(&e.kind))
            .collect();
        sort_entries(&mut v, sort);
        v
    }
}

fn sort_entries(v: &mut [&Entry], sort: Sort) {
    match sort {
        Sort::Newest => v.sort_by_key(|e| std::cmp::Reverse((e.created, e.id.clone()))),
        Sort::Oldest => v.sort_by_key(|e| (e.created, e.id.clone())),
        Sort::Edited => v.sort_by_key(|e| std::cmp::Reverse((e.edited, e.id.clone()))),
        Sort::Title => v.sort_by_key(|e| (e.title.to_lowercase(), e.id.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: &str, kind: Kind, folder: &str, title: &str, text: &str, at: u64) -> Entry {
        Entry { id: id.into(), kind, folder: folder.into(), title: title.into(), text: text.into(), created: at, edited: at }
    }

    fn lib() -> Library {
        let mut l = Library::new();
        l.put(e("1", Kind::Dictation, "", "Email to Lingyun", "I won't be home until seven.", 10));
        l.put(e("2", Kind::Meeting, "Work/Standups", "Standup", "我们明天 review 一下 Commonty 的 storage design", 30));
        l.put(e("3", Kind::Transcript, "Work", "Lecture 4", "Storage engines and log-structured merge trees", 20));
        l
    }

    #[test]
    fn finds_words_prefixes_and_chinese() {
        let l = lib();
        let ids = |q: &str| l.search(q, &[], Sort::Newest).iter().map(|e| e.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids("storage"), vec!["2", "3"]);
        assert_eq!(ids("stor"), vec!["2", "3"]);
        assert_eq!(ids("明天"), vec!["2"]);
        assert_eq!(ids("明"), vec!["2"]);
        assert_eq!(ids("明白"), Vec::<String>::new());
        assert_eq!(ids("storage lecture"), vec!["3"]);
        assert_eq!(ids("LINGYUN seven"), vec!["1"]);
        assert_eq!(ids(""), vec!["2", "3", "1"]);
        assert_eq!(l.search("storage", &[Kind::Meeting], Sort::Newest).len(), 1);
    }

    #[test]
    fn edits_and_removals_leave_no_stale_keys() {
        let mut l = lib();
        l.put(e("1", Kind::Dictation, "", "Email", "Dinner at eight instead.", 11));
        assert!(l.search("seven", &[], Sort::Newest).is_empty());
        assert_eq!(l.search("eight", &[], Sort::Newest).len(), 1);
        l.remove("1");
        assert!(l.search("eight", &[], Sort::Newest).is_empty());
        assert!(!l.index.values().any(|s| s.contains("1")));
    }

    #[test]
    fn folders_and_sorting() {
        let l = lib();
        assert_eq!(l.folders(""), vec!["Work"]);
        assert_eq!(l.folders("Work"), vec!["Standups"]);
        assert_eq!(l.list("Work", Sort::Title).len(), 1);
        let titles: Vec<&str> = l.search("", &[], Sort::Title).iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["Email to Lingyun", "Lecture 4", "Standup"]);
    }

    #[test]
    fn ten_thousand_texts_search_fast() {
        let mut l = Library::new();
        for i in 0..10_000u64 {
            l.put(e(&i.to_string(), Kind::Dictation, "", &format!("note {i}"), &format!("word{} common text about storage and 会议 {i}", i % 97), i));
        }
        let t = std::time::Instant::now();
        let n = l.search("storage word42 会议", &[], Sort::Newest).len();
        assert!(n > 50);
        assert!(t.elapsed() < std::time::Duration::from_millis(100), "{:?}", t.elapsed());
    }
}
