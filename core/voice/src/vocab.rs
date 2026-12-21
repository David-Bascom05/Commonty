//! Custom vocabulary and corrections (dictation.md, Vocabulary and
//! corrections). Corrections are exact "heard -> written" phrases; the
//! vocabulary's words also catch near misses by spelling and sound, as
//! Handy does ("common tea" -> "Commonty", "Charge B" -> "ChargeBee").

use serde::{Deserialize, Serialize};

use crate::text::{is_cjk, levenshtein, soundex};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    /// Seconds since the epoch of the last edit; merges keep the later one.
    #[serde(default)]
    pub edited: u64,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Correction {
    pub heard: String,
    pub written: String,
    #[serde(default)]
    pub edited: u64,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vocabulary {
    #[serde(default)]
    pub words: Vec<Word>,
    #[serde(default)]
    pub corrections: Vec<Correction>,
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

impl Vocabulary {
    pub fn live_words(&self) -> impl Iterator<Item = &str> {
        self.words.iter().filter(|w| !w.deleted).map(|w| w.text.as_str())
    }

    pub fn live_corrections(&self) -> impl Iterator<Item = &Correction> {
        self.corrections.iter().filter(|c| !c.deleted)
    }

    /// Two devices' copies, after a storage conflict: every entry of both,
    /// the later edit winning for the same word or the same `heard`.
    /// Deletions are kept as marks so they win over an older copy.
    pub fn merge(&self, other: &Vocabulary) -> Vocabulary {
        let mut words: Vec<Word> = Vec::new();
        for w in self.words.iter().chain(&other.words) {
            match words.iter_mut().find(|x| norm(&x.text) == norm(&w.text)) {
                Some(x) if w.edited > x.edited => *x = w.clone(),
                Some(_) => {}
                None => words.push(w.clone()),
            }
        }
        let mut corrections: Vec<Correction> = Vec::new();
        for c in self.corrections.iter().chain(&other.corrections) {
            match corrections.iter_mut().find(|x| norm(&x.heard) == norm(&c.heard)) {
                Some(x) if c.edited > x.edited => *x = c.clone(),
                Some(_) => {}
                None => corrections.push(c.clone()),
            }
        }
        words.sort_by(|a, b| a.text.cmp(&b.text));
        corrections.sort_by(|a, b| a.heard.cmp(&b.heard));
        Vocabulary { words, corrections }
    }

    /// Applies corrections, then near misses of vocabulary words.
    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_string();
        for c in self.live_corrections() {
            out = replace_phrase(&out, &c.heard, &c.written);
        }
        for w in self.live_words() {
            out = fuzzy_word(&out, w);
        }
        out
    }

    /// The words to give the recogniser as context, at most `max_chars`.
    pub fn context(&self, max_chars: usize) -> Vec<String> {
        let mut ws: Vec<&Word> = self.words.iter().filter(|w| !w.deleted).collect();
        ws.sort_by_key(|a| std::cmp::Reverse(a.edited));
        let mut used = 0;
        let mut out = Vec::new();
        for w in ws {
            used += w.text.chars().count() + 1;
            if used > max_chars {
                break;
            }
            out.push(w.text.clone());
        }
        out
    }
}

/// Case-insensitive whole-word replacement (CJK: any occurrence).
pub fn replace_phrase(text: &str, heard: &str, written: &str) -> String {
    if heard.trim().is_empty() {
        return text.to_string();
    }
    let lower = text.to_lowercase();
    let needle = heard.to_lowercase();
    if lower.len() != text.len() {
        // a lower-casing that changes byte lengths: exact matches only
        return text.replace(heard, written);
    }
    let cjk = needle.chars().any(is_cjk);
    let mut out = String::new();
    let mut i = 0;
    while let Some(off) = lower[i..].find(&needle) {
        let at = i + off;
        let end = at + needle.len();
        let before = text[..at].chars().last();
        let after = text[end..].chars().next();
        let bounded = cjk || (!before.is_some_and(|c| c.is_alphanumeric()) && !after.is_some_and(|c| c.is_alphanumeric()));
        out.push_str(&text[i..at]);
        out.push_str(if bounded { written } else { &text[at..end] });
        i = end;
    }
    out.push_str(&text[i..]);
    out
}

/// Whether a run of heard words is a near miss of `word`. `split` says the
/// recogniser heard more words than the vocabulary word has ("common tea"
/// for "Commonty"), which is itself a sign of a missed name, so the sound
/// match may be looser; a single heard word must be closer.
pub fn near(heard: &str, word: &str, split: bool) -> bool {
    let (h, w) = (norm(heard), norm(word));
    if w.chars().count() < 4 || h.chars().count() < 3 || !w.is_ascii() || !h.is_ascii() {
        return false;
    }
    if h == w {
        return true;
    }
    let d = levenshtein(&h, &w) as f32;
    let ratio = 1.0 - d / h.len().max(w.len()) as f32;
    let same_sound = soundex(&h) == soundex(&w) && h.as_bytes()[0] == w.as_bytes()[0];
    if split {
        same_sound && ratio >= 0.75 && h.len() <= w.len() + 1
    } else {
        ratio >= 0.88 || (same_sound && ratio >= 0.85)
    }
}

fn fuzzy_word(text: &str, word: &str) -> String {
    let parts: Vec<&str> = text.split(' ').collect();
    let n_word = word.split_whitespace().count().max(1);
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    'scan: while i < parts.len() {
        // windows of up to three heard words more than the word has
        for n in (1..=(n_word + 2).min(parts.len() - i)).rev() {
            let window = &parts[i..i + n];
            let core: Vec<&str> = window.iter().map(|p| p.trim_matches(|c: char| !c.is_alphanumeric())).collect();
            if core.iter().any(|c| c.is_empty()) {
                continue;
            }
            let joined = core.join(" ");
            if near(&joined, word, n > n_word) {
                let lead: String = window[0].chars().take_while(|c| !c.is_alphanumeric()).collect();
                let last = window[n - 1];
                let trail: String = last.chars().rev().take_while(|c| !c.is_alphanumeric()).collect::<Vec<_>>().into_iter().rev().collect();
                out.push(format!("{lead}{word}{trail}"));
                i += n;
                continue 'scan;
            }
        }
        out.push(parts[i].to_string());
        i += 1;
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab(words: &[&str], corr: &[(&str, &str)]) -> Vocabulary {
        Vocabulary {
            words: words.iter().map(|w| Word { text: w.to_string(), edited: 0, deleted: false }).collect(),
            corrections: corr
                .iter()
                .map(|(h, w)| Correction { heard: h.to_string(), written: w.to_string(), edited: 0, deleted: false })
                .collect(),
        }
    }

    #[test]
    fn corrections_are_whole_words() {
        let v = vocab(&[], &[("common tea", "Commonty"), ("林云", "Lingyun")]);
        assert_eq!(v.apply("I use Common Tea daily."), "I use Commonty daily.");
        assert_eq!(v.apply("uncommon teapot"), "uncommon teapot");
        assert_eq!(v.apply("跟林云说"), "跟Lingyun说");
    }

    #[test]
    fn near_misses_of_vocabulary() {
        let v = vocab(&["Commonty", "ChargeBee", "Lingyun", "Tauri"], &[]);
        assert_eq!(v.apply("push it to common tea today"), "push it to Commonty today");
        assert_eq!(v.apply("bill it in charge b, then stop"), "bill it in ChargeBee, then stop");
        assert_eq!(v.apply("ask ling yun."), "ask Lingyun.");
        assert_eq!(v.apply("the tower build"), "the tower build");
    }

    #[test]
    fn no_false_friends_on_a_fixed_list() {
        let v = vocab(&["Commonty", "Lingyun", "Tauri", "whisper.cpp"], &[]);
        for s in [
            "the community meeting is on monday",
            "a common type of error",
            "we went to the tavern",
            "linguistics is fun",
            "she whispered quietly",
            "comment on the commit",
        ] {
            assert_eq!(v.apply(s), s, "changed: {s}");
        }
    }

    #[test]
    fn merge_keeps_both_and_the_later_edit() {
        let mut a = vocab(&["Commonty"], &[("common tea", "Commonty")]);
        let mut b = vocab(&["Lingyun"], &[("common tea", "CommonTea")]);
        a.corrections[0].edited = 10;
        b.corrections[0].edited = 20;
        b.words.push(Word { text: "Commonty".into(), edited: 30, deleted: true });
        let m = a.merge(&b);
        assert_eq!(m.live_words().collect::<Vec<_>>(), vec!["Lingyun"]);
        assert_eq!(m.live_corrections().next().unwrap().written, "CommonTea");
        assert_eq!(m, b.merge(&a), "merge is symmetric");
    }

    #[test]
    fn context_is_bounded_and_recent_first() {
        let mut v = vocab(&["alpha", "beta", "gamma"], &[]);
        v.words[2].edited = 5;
        assert_eq!(v.context(12), vec!["gamma", "alpha"]);
        assert_eq!(v.context(11), vec!["gamma"]);
    }
}
