//! The tone a dictation is written in, per app (docs/design/dictation.md, A tone per app): how much of the recogniser's capitals and
//! full stops stands in the text. By rule and at once: no model is asked, no text goes anywhere, and no word is changed.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::learn::everyday;
use crate::vocab::Vocabulary;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    /// "See you at five": no full stop at the end
    Relaxed,
    /// "see you at five": nor capitals at the beginning of sentences, in English
    Small,
    /// "See you at five.", and what a newer version may call by a name not known here
    #[default]
    #[serde(other)]
    Full,
}

/// Everyday words that are names too: at the beginning of a sentence nothing says which
const NAMES: &[&str] = &["will", "may", "bill", "mark", "rich", "hope", "summer", "star"];
/// Words that begin a name of more than one ("New York", "Good Friday")
const BEGIN_NAMES: &[&str] = &["new", "good", "great", "north", "south", "west", "big", "white", "red", "green", "grey", "old", "high", "long", "united", "saint", "first", "black", "hot"];
/// Common at the beginning of a sentence, and not among learn.rs' everyday words
const BEGIN: &[&str] = &["hey", "hiya", "yeah", "yep", "nope", "sounds", "looks", "maybe", "okay", "bye", "congratulations", "anyway", "actually", "also", "both", "hopefully", "perhaps", "probably",
    "definitely", "exactly", "unfortunately", "otherwise", "however", "alright", "cool", "perfect", "awesome", "lovely", "wow", "oops", "ah", "well", "why", "than", "as", "at", "if", "to", "has", "had"];
/// Their dot is their own
const DOTTED: &[&str] = &["etc", "inc", "ltd", "co", "corp", "jr", "sr", "st", "mr", "mrs", "ms", "dr", "prof", "vs", "approx", "dept", "est"];

/// `lang`: what the recogniser heard; capitals stay in any language but English, where they may mean something else (German's nouns)
pub fn apply(text: &str, tone: Tone, lang: Option<&str>, vocab: &Vocabulary) -> String {
    let small = if tone == Tone::Small && lang == Some("en") { Cow::Owned(small(text, vocab)) } else { Cow::Borrowed(text) };
    if tone == Tone::Full { text.to_string() } else { without_stop(&small).to_string() }
}

/// Whether a sentence ends with this text's last character: the dot of "Mr." ends none
pub(crate) fn ends(text: &str) -> bool {
    text.ends_with(['?', '!', '。', '？', '！']) || (text.ends_with('.') && without_stop(text) != text)
}

fn without_stop(text: &str) -> &str {
    let Some(rest) = text.strip_suffix(['.', '。']) else { return text };
    let last = rest.rsplit(char::is_whitespace).next().unwrap_or("");
    let own = text.ends_with('.') && (last.contains('.') || DOTTED.contains(&last.to_lowercase().as_str()));
    // "..." is no full stop, and one that stands alone was asked for
    if own || !rest.ends_with(|c: char| c.is_alphanumeric() || matches!(c, ')' | '"' | '”' | '’' | '\'' | '%')) { text } else { rest }
}

fn small(text: &str, vocab: &Vocabulary) -> String {
    let own: Vec<String> = vocab.live_words().chain(vocab.corrections.iter().filter(|c| !c.deleted).map(|c| c.written.as_str())).map(str::to_lowercase).collect();
    let mut out = String::with_capacity(text.len());
    let mut begins = true;
    let mut words = text.split_inclusive(char::is_whitespace).peekable();
    while let Some(w) = words.next() {
        let bare = w.trim();
        if bare.is_empty() {
            begins |= w.contains('\n');
            out.push_str(w);
            continue;
        }
        let word = bare.trim_matches(|c: char| !c.is_alphanumeric());
        let next_is_capital = words.peek().is_some_and(|n| n.starts_with(char::is_uppercase));
        if begins && lowers(word, next_is_capital, &own) {
            // an everyday word is ASCII
            let at = w.find(word).unwrap_or(0);
            out.push_str(&w[..at]);
            out.push_str(&w[at..=at].to_ascii_lowercase());
            out.push_str(&w[at + 1..]);
        } else {
            out.push_str(w);
        }
        let end = bare.trim_end_matches(['"', '”', '’', ')', '\'']);
        begins = w.contains('\n') || (end.ends_with(['.', '?', '!', '…']) && without_stop(end) != end) || end.ends_with(['?', '!', '…']);
    }
    out
}

fn lowers(word: &str, next_is_capital: bool, own: &[String]) -> bool {
    // "NASA", "iPhone": as they are; "A" and "I" are told apart below
    if !word.starts_with(|c: char| c.is_ascii_uppercase()) || word.chars().skip(1).any(char::is_uppercase) {
        return false;
    }
    let low = word.to_lowercase().replace('’', "'");
    let base = low.split('\'').next().unwrap_or("");
    if base == "i" || NAMES.contains(&base) || (next_is_capital && BEGIN_NAMES.contains(&base)) {
        return false;
    }
    // a word of the person's own, or the first of several
    if own.iter().any(|o| o == &low || o.split_whitespace().next() == Some(&low)) {
        return false;
    }
    everyday(&low) || everyday(base) || BEGIN.contains(&base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab::{Correction, Word};

    fn en(text: &str, tone: Tone) -> String {
        apply(text, tone, Some("en"), &Vocabulary::default())
    }

    #[test]
    fn the_three_tones() {
        let said = "Hey, are you free? Let's do five. See you there.";
        assert_eq!(en(said, Tone::Full), said);
        assert_eq!(en(said, Tone::Relaxed), "Hey, are you free? Let's do five. See you there");
        assert_eq!(en(said, Tone::Small), "hey, are you free? let's do five. see you there");
    }

    #[test]
    fn only_a_full_stop_at_the_end_is_left_out() {
        for stays in ["Really?", "Wait...", "Wait…", "Great!", "At 5 p.m.", "Pens, paper, etc.", "Ask Dr.", ".", "", "The U.S.", "One.\n"] {
            assert_eq!(en(stays, Tone::Relaxed), stays);
        }
        assert_eq!(en("It is version 2.5.", Tone::Relaxed), "It is version 2.5.", "in doubt as heard");
        assert_eq!(en("He said \"yes\".", Tone::Relaxed), "He said \"yes\"");
        assert_eq!(apply("我们明天开会。", Tone::Relaxed, Some("zh"), &Vocabulary::default()), "我们明天开会");
    }

    #[test]
    fn a_name_keeps_its_capital() {
        for (said, small) in [
            ("I think so. I'm late.", "I think so. I'm late"),
            ("Anna is here. She is late.", "Anna is here. she is late"),
            ("Will is here. May I?", "Will is here. May I?"),
            ("New York is far. New shoes are not.", "New York is far. new shoes are not"),
            ("NASA called. A man answered.", "NASA called. a man answered"),
            ("Meet Dr. Good at five.", "meet Dr. Good at five"),
            ("At 5 p.m. The door opens.", "at 5 p.m. The door opens"),
            ("One.\nTwo. No.", "one.\ntwo. no"),
            ("Don’t go. It's Anna's.", "don’t go. it's Anna's"),
            ("\"Thanks,\" he said.", "\"thanks,\" he said"),
        ] {
            assert_eq!(en(said, Tone::Small), small);
        }
        let own = Vocabulary {
            words: vec![Word { text: "Open House".into(), edited: 0, deleted: false }],
            corrections: vec![Correction { heard: "a pull".into(), written: "Apple".into(), edited: 0, deleted: false, learnt: false }],
        };
        assert_eq!(apply("Open House is on. Apple too.", Tone::Small, Some("en"), &own), "Open House is on. Apple too");
    }

    #[test]
    fn capitals_stay_in_other_languages() {
        for lang in [Some("de"), None] {
            assert_eq!(apply("Das ist gut. In Bonn.", Tone::Small, lang, &Vocabulary::default()), "Das ist gut. In Bonn");
        }
    }

    #[test]
    fn a_tone_that_is_not_known_here_is_the_full_one() {
        assert_eq!(serde_json::from_str::<Tone>("\"shouted\"").unwrap(), Tone::Full);
        assert_eq!(serde_json::to_string(&Tone::Small).unwrap(), "\"small\"");
    }
}
