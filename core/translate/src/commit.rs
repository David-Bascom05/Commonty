//! Which words of a translation that keeps changing are shown as final. They
//! are never taken back, so the next translation is made to continue them.

use crate::text::{self, key};

/// A word is final where two translations in a row agree, and in any case in
/// the third that has a word in its place: waiting on made the slowest tenth
/// late and the words no better
const TRANSLATIONS: usize = 3;

/// One line's translation
#[derive(Debug, Default)]
pub struct Committer {
    committed: Vec<String>,
    previous: Vec<String>,
    /// for each place after `committed`: in how many translations it had a word
    seen: Vec<usize>,
}

impl Committer {
    pub fn committed(&self) -> String {
        self.committed.concat()
    }

    /// Takes the beginning of the translation that `offer` gets next: what in
    /// it will be final then is final now. Its last word may still grow, so it
    /// waits.
    pub fn begin(&mut self, made: &str, last: bool) {
        let mut units = text::units(whole(made, last));
        units.pop();
        let upto = if last { units.len() } else { self.agreed(&units) };
        self.take(&units, upto);
    }

    /// Takes a new translation of the whole line. `last`: nothing follows, so
    /// all of it is final.
    pub fn offer(&mut self, translation: &str, last: bool) {
        let units = text::units(whole(translation, last));
        let have = self.committed.len();
        self.seen.resize(units.len().saturating_sub(have), 0);
        self.seen.iter_mut().for_each(|n| *n += 1);
        let waited = have + self.seen.iter().take_while(|n| **n >= TRANSLATIONS).count();
        let upto = if last { units.len() } else { self.agreed(&units).max(waited) };
        self.take(&units, upto);
        self.previous = units;
    }

    /// How many words from the start are as in the translation before
    fn agreed(&self, units: &[String]) -> usize {
        units.iter().zip(&self.previous).take_while(|(a, b)| key(a) == key(b)).count()
    }

    fn take(&mut self, units: &[String], upto: usize) {
        if let Some(new) = units.get(self.committed.len()..upto) {
            self.committed.extend_from_slice(new);
            self.seen.drain(..new.len().min(self.seen.len()));
        }
    }
}

/// Where the line still goes on, "…" stands for words not said yet, and what
/// comes after it is a guess
fn whole(translation: &str, last: bool) -> &str {
    let upto = ["…", "..."].iter().filter_map(|gap| translation.find(gap)).min().filter(|_| !last);
    upto.map_or(translation, |upto| &translation[..upto])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_for_words_not_said_yet_is_never_final() {
        let said = offered(&["我们的航班在……", "我们的航班在……", "我们的航班在……", "我们的航班在……", "我们的航班在12:50。"]);
        assert_eq!(said, ["", "我们的航班在", "我们的航班在", "我们的航班在", "我们的航班在"]);
        let mut c = Committer::default();
        c.offer("Well…", true);
        assert_eq!(c.committed(), "Well…");
    }

    fn offered(translations: &[&str]) -> Vec<String> {
        let mut c = Committer::default();
        translations
            .iter()
            .map(|t| {
                c.offer(t, false);
                c.committed()
            })
            .collect()
    }

    #[test]
    fn what_two_in_a_row_agree_on_is_final() {
        assert_eq!(offered(&["I want", "I want to go", "I want to leave"]), ["", "I want", "I want to"]);
    }

    #[test]
    fn a_word_that_keeps_changing_is_final_in_the_third_translation() {
        assert_eq!(offered(&["He went", "She walked", "They ran off"]), ["", "", "They ran"]);
    }

    #[test]
    fn a_place_that_was_empty_in_between_starts_again() {
        assert_eq!(offered(&["He went", "She", "It is", "It is"]), ["", "", "It", "It is"]);
    }

    // whatever the translations are and wherever they are told about, the
    // same words are final after each, and what was final early stayed
    #[test]
    fn a_beginning_told_early_changes_no_word() {
        let words = [" the", " cat", " sat", " on,", " a", " mat"];
        let mut seed = 7_u64;
        let mut dice = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        let mut early = 0;
        for _ in 0..2000 {
            let (mut plain, mut told) = (Committer::default(), Committer::default());
            for step in 0..8 {
                let have = plain.committed();
                // mostly the words of a fixed line, some another
                let mut t = have.clone();
                for i in text::units(&have).len()..dice(12) {
                    t += if dice(5) == 0 { words[dice(6)] } else { words[i % 6] };
                }
                let t = t.trim_start();
                let last = step == 7;
                let mut beginnings: Vec<usize> = (0..dice(4)).map(|_| dice(t.len() + 1)).collect();
                beginnings.sort_unstable();
                for b in beginnings {
                    told.begin(&t[..b], last);
                    assert!(t.starts_with(&told.committed()));
                }
                early += usize::from(told.committed() != have);
                plain.offer(t, last);
                told.offer(t, last);
                assert_eq!(told.committed(), plain.committed());
            }
        }
        assert!(early > 1000, "{early}");
    }

    #[test]
    fn final_words_are_never_taken_back() {
        let mut c = Committer::default();
        let mut before = String::new();
        for (i, t) in ["the cat sat", "a dog ran off", "a", "", "one more thing", "the end of it all"].iter().enumerate() {
            c.offer(t, i == 5);
            assert!(c.committed().starts_with(&before));
            before = c.committed();
        }
    }
}
