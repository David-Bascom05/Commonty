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

    /// Takes a new translation of the whole line. `last`: nothing follows, so
    /// all of it is final.
    pub fn offer(&mut self, translation: &str, last: bool) {
        let units = text::units(translation);
        let have = self.committed.len();
        self.seen.resize(units.len().saturating_sub(have), 0);
        self.seen.iter_mut().for_each(|n| *n += 1);
        let agreed = units.iter().zip(&self.previous).take_while(|(a, b)| key(a) == key(b)).count();
        let waited = have + self.seen.iter().take_while(|n| **n >= TRANSLATIONS).count();
        let upto = if last { units.len() } else { agreed.max(waited) };
        if let Some(new) = units.get(have..upto) {
            self.committed.extend_from_slice(new);
            self.seen.drain(..new.len());
        }
        self.previous = units;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
