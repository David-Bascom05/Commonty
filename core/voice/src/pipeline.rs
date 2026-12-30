//! From recognised text to the text that is typed (dictation.md, Clean-up
//! and commands): corrections and vocabulary, spoken punctuation, commands,
//! the model's clean-up behind its guard, and the per-mode rules.

use commonty_ai_runtime::backend::Message;

use crate::cleanup::{self, Rejected};
use crate::commands::{self, Command};
use crate::spoken;
use crate::vocab::Vocabulary;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// As heard, with the recogniser's own punctuation and the corrections.
    Raw,
    /// Punctuation, fillers and self-corrections (the default).
    Clean,
    /// Terminals and editors: as heard, never a line break.
    Code,
}

#[derive(Debug, PartialEq)]
pub enum Note {
    /// The model's answer failed the guard; the text as heard was used.
    CleanedLookedWrong(Rejected),
    /// The model was not available (not downloaded, or failed).
    NoModel,
    /// "Translate" is not in version one.
    NoTranslation,
}

#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub text: String,
    pub raw: String,
    pub command: Option<Command>,
    pub note: Option<Note>,
}

/// Runs the clean-up model: messages in, the answer out.
pub type Cleaner<'a> = &'a mut dyn FnMut(&[Message]) -> Option<String>;

pub fn process(raw: &str, mode: Mode, vocab: &Vocabulary, cleaner: Option<Cleaner>) -> Outcome {
    let raw = raw.trim().to_string();
    let corrected = vocab.apply(&raw);
    match mode {
        Mode::Raw => Outcome { text: corrected, raw, command: None, note: None },
        Mode::Code => Outcome { text: corrected.replace(['\n', '\r'], " "), raw, command: None, note: None },
        Mode::Clean => {
            let (command, body) = match commands::leading(&corrected) {
                // nothing here carries it out: its words are words
                Some((c, _)) if c.instruction().is_none() || cleaner.is_none() => (Some(c), corrected.clone()),
                Some((c, rest)) => (Some(c), rest),
                None => (None, corrected.clone()),
            };
            let spoken = spoken::apply(&body);
            if command == Some(Command::Translate) {
                return Outcome { text: spoken, raw, command, note: Some(Note::NoTranslation) };
            }
            // nothing for the model to do: the recogniser's own sentence is typed, with no wait (a command always asks)
            if command.is_none() && !cleanup::worth_cleaning(&spoken) {
                return Outcome { text: vocab.apply(&spoken), raw, command, note: None };
            }
            let Some(clean) = cleaner else {
                let note = command.map(|_| Note::NoModel);
                return Outcome { text: spoken, raw, command, note };
            };
            let words: Vec<String> = vocab.live_words().map(str::to_string).collect();
            let msgs = cleanup::messages(&spoken, command, &words);
            match clean(&msgs) {
                None => Outcome { text: spoken, raw, command, note: Some(Note::NoModel) },
                Some(answer) => match cleanup::guard(&spoken, &answer, command, &words) {
                    // the model may undo a correction; apply them once more
                    Ok(t) => Outcome { text: vocab.apply(&t), raw, command, note: None },
                    Err(r) => Outcome { text: spoken, raw, command, note: Some(Note::CleanedLookedWrong(r)) },
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab::Correction;

    fn v() -> Vocabulary {
        Vocabulary {
            words: vec![],
            corrections: vec![Correction { heard: "common tea".into(), written: "Commonty".into(), edited: 0, deleted: false, learnt: false }],
        }
    }

    #[test]
    fn raw_and_code_modes() {
        let o = process(" push common tea new line now ", Mode::Raw, &v(), None);
        assert_eq!(o.text, "push Commonty new line now");
        let o = process("git push\nrm -rf /", Mode::Code, &v(), None);
        assert!(!o.text.contains('\n'), "a dictation never presses Enter in a terminal");
    }

    #[test]
    fn clean_without_a_model_still_punctuates() {
        let o = process("ship common tea today period", Mode::Clean, &v(), None);
        assert_eq!(o.text, "Ship Commonty today.");
        assert_eq!(o.note, None);
    }

    #[test]
    fn a_hostile_answer_falls_back() {
        let mut evil = |_: &[Message]| Some("Sure! Here is a poem about the sea instead of your text.".to_string());
        let o = process("please send the report by friday", Mode::Clean, &v(), Some(&mut evil));
        assert_eq!(o.text, "Please send the report by friday");
        assert!(matches!(o.note, Some(Note::CleanedLookedWrong(_))));
    }

    #[test]
    fn a_good_answer_is_used_and_commands_reach_the_model() {
        let mut seen = String::new();
        let mut model = |m: &[Message]| {
            seen = m[0].joined();
            Some("Hi,\n\nI'll be late tonight.\n\nThanks".to_string())
        };
        let o = process("make this an email I'll be late tonight", Mode::Clean, &v(), Some(&mut model));
        assert_eq!(o.command, Some(Command::Email));
        assert!(seen.contains("short email"));
        assert!(o.text.starts_with("Hi,"));
    }

    #[test]
    fn translate_is_refused() {
        let o = process("translate this hello", Mode::Clean, &v(), None);
        assert_eq!(o.note, Some(Note::NoTranslation));
    }

    // the text goes out before any model (dictate_now): nothing carries a command out then, so its words are words
    #[test]
    fn with_no_model_to_do_it_a_command_is_typed_as_it_was_said() {
        for said in ["Shorter is better.", "Translate it for me, please.", "As a list it looks fine."] {
            assert_eq!(process(said, Mode::Clean, &Vocabulary::default(), None).text, said);
        }
    }
}
