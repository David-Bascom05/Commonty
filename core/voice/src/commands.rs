//! Spoken commands are a fixed list chosen by code (dictation.md, Clean-up
//! and commands). The model gets our instruction for the command, never the
//! member's words as an instruction, so a dictated "ignore the above" is
//! only text.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Email,
    List,
    Shorter,
    Grammar,
    /// Asked for, but not in version one: the pill says so.
    Translate,
}

const PHRASES: &[(&str, Command)] = &[
    ("make this into an email", Command::Email),
    ("make this an email", Command::Email),
    ("write this as an email", Command::Email),
    ("as an email", Command::Email),
    ("make this a list", Command::List),
    ("make this into a list", Command::List),
    ("as a list", Command::List),
    ("make this shorter", Command::Shorter),
    ("make it shorter", Command::Shorter),
    ("shorter", Command::Shorter),
    ("fix the grammar", Command::Grammar),
    ("translate this", Command::Translate),
    ("translate", Command::Translate),
    ("把这个改成邮件", Command::Email),
    ("改成邮件", Command::Email),
    ("列成清单", Command::List),
    ("改短一点", Command::Shorter),
    ("改正语法", Command::Grammar),
    ("翻译", Command::Translate),
];

impl Command {
    /// Our instruction for the model.
    pub fn instruction(self) -> Option<&'static str> {
        match self {
            Command::Email => Some("Write the dictated text as a short email: a greeting line, the message in the speaker's words, and a sign-off. Do not add facts."),
            Command::List => Some("Write the dictated text as a list, one item per line, each starting with \"- \". Do not add items."),
            Command::Shorter => Some("Make the dictated text shorter, keeping its meaning and the speaker's words where possible."),
            Command::Grammar => Some("Fix the grammar and spelling of the dictated text. Change nothing else."),
            Command::Translate => None,
        }
    }
}

fn words_of(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() || (!c.is_ascii() && !crate::text::is_cjk_punct(c)) { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// A command at the start of a dictation, and the rest of the text.
pub fn leading(text: &str) -> Option<(Command, String)> {
    let w = words_of(text);
    for (p, c) in PHRASES {
        if w == *p || w.starts_with(&format!("{p} ")) || (!p.is_ascii() && w.starts_with(p)) {
            // cut the same number of words (or characters, for Chinese)
            let rest = if p.is_ascii() {
                let n = p.split(' ').count();
                let mut it = text.split_whitespace();
                for _ in 0..n {
                    it.next();
                }
                it.collect::<Vec<_>>().join(" ")
            } else {
                let start = text.find(p).map(|i| i + p.len()).unwrap_or(0);
                text[start..].to_string()
            };
            let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || ",.:;，。：".contains(c)).to_string();
            return Some((*c, rest));
        }
    }
    None
}

/// The whole utterance as a command on selected text (the command hotkey).
pub fn whole(text: &str) -> Option<Command> {
    let w = words_of(text);
    PHRASES.iter().find(|(p, _)| w == *p).map(|(_, c)| *c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_leading_commands() {
        assert_eq!(
            leading("Make this an email, I'll be late tonight."),
            Some((Command::Email, "I'll be late tonight.".to_string()))
        );
        assert_eq!(leading("把这个改成邮件 我今晚晚点回家"), Some((Command::Email, "我今晚晚点回家".to_string())));
        assert_eq!(leading("as a list eggs milk bread").unwrap().0, Command::List);
        assert_eq!(leading("please make this an email"), None, "only at the start");
        assert_eq!(leading("shortership is a word"), None);
    }

    #[test]
    fn whole_utterance_commands() {
        assert_eq!(whole("Fix the grammar."), Some(Command::Grammar));
        assert_eq!(whole("fix the grammar of this"), None);
        assert_eq!(whole("translate"), Some(Command::Translate));
        assert_eq!(Command::Translate.instruction(), None);
    }
}
