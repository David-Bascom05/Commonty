//! Which words of a translation that keeps changing are safe to say. Speech
//! cannot be taken back, so what is committed only grows: the next
//! translation is made to continue it.

use crate::text::{self, key};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// commit what two translations in a row agree on (LocalAgreement-2):
    /// steady, one step behind
    Agree,
    /// commit all but the newest `n` units: sooner, less steady
    Hold(usize),
    /// commit at most as many units as the source has beyond `k` (wait-k)
    WaitK(usize),
    /// what two in a row agree on, and at once what the engine is sure of
    Sure,
    /// nothing until the speaker pauses: the quality ceiling
    Offline,
}

impl Policy {
    pub fn parse(s: &str) -> Option<Policy> {
        let n = |v: &str| v.parse().ok();
        match s.split_once(':') {
            None if s == "agree" => Some(Policy::Agree),
            None if s == "sure" => Some(Policy::Sure),
            None if s == "offline" => Some(Policy::Offline),
            Some(("hold", v)) => n(v).map(Policy::Hold),
            Some(("wait", v)) => n(v).map(Policy::WaitK),
            _ => None,
        }
    }
}

/// How many units two hypotheses share at the front
pub fn agreement(a: &[String], b: &[String]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| key(x) == key(y)).count()
}

/// The state of one segment's translation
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

    /// Takes a new hypothesis of the whole segment and returns what it newly
    /// commits. `source_units` is how much of the source it was made from,
    /// `sure_units` how much of the hypothesis the engine is sure of.
    pub fn offer(&mut self, policy: Policy, hypothesis: &str, source_units: usize, sure_units: usize, last: bool) -> String {
        let units = text::units(hypothesis);
        let have = self.committed.len();
        self.seen.resize(units.len().saturating_sub(have), 0);
        self.seen.iter_mut().for_each(|n| *n += 1);
        // waiting on past the third made the slowest tenth late
        let waited = have + self.seen.iter().take_while(|n| **n >= 3).count();
        let upto = if last {
            units.len()
        } else {
            match policy {
                Policy::Agree => agreement(&units, &self.previous).max(waited),
                Policy::Sure => agreement(&units, &self.previous).max(sure_units),
                Policy::Hold(n) => units.len().saturating_sub(n),
                Policy::WaitK(k) => units.len().min(source_units.saturating_sub(k)),
                Policy::Offline => 0,
            }
        };
        let new: String = units.get(have..upto).map(|u| u.concat()).unwrap_or_default();
        if upto > have && upto <= units.len() {
            self.committed.extend_from_slice(&units[have..upto]);
            self.seen.drain(..upto - have);
        }
        self.previous = units;
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agreement_commits_what_stayed() {
        let mut c = Committer::default();
        assert_eq!(c.offer(Policy::Agree, "I want", 3, 0, false), "");
        assert_eq!(c.offer(Policy::Agree, "I want to go", 5, 0, false), "I want");
        assert_eq!(c.offer(Policy::Agree, "I want to leave", 6, 0, false), " to");
        assert_eq!(c.offer(Policy::Agree, "I want to leave now.", 7, 0, true), " leave now.");
        assert_eq!(c.committed(), "I want to leave now.");
    }

    #[test]
    fn committed_words_are_never_taken_back() {
        for policy in [Policy::Agree, Policy::Hold(1), Policy::WaitK(2)] {
            let mut c = Committer::default();
            let mut said = String::new();
            for (i, h) in ["the cat sat", "a dog ran off", "a", "", "the end of it all"].iter().enumerate() {
                said += &c.offer(policy, h, 3 + i, 0, i == 4);
                assert_eq!(said, c.committed());
            }
        }
    }

    #[test]
    fn waiting_k_and_holding() {
        let mut c = Committer::default();
        assert_eq!(c.offer(Policy::WaitK(3), "我想要去北京", 5, 0, false), "我想");
        let mut c = Committer::default();
        assert_eq!(c.offer(Policy::Hold(2), "one two three four", 4, 0, false), "one two");
        let mut c = Committer::default();
        assert_eq!(c.offer(Policy::Offline, "one two", 2, 0, false), "");
        assert_eq!(c.offer(Policy::Offline, "one two", 2, 0, true), "one two");
    }

    #[test]
    fn parsed_from_the_command_line() {
        assert_eq!(Policy::parse("wait:3"), Some(Policy::WaitK(3)));
        assert_eq!(Policy::parse("hold:2"), Some(Policy::Hold(2)));
        assert_eq!(Policy::parse("agree"), Some(Policy::Agree));
        assert_eq!(Policy::parse("wait"), None);
    }
}
