//! A spoken command on the text a person has selected in another app (docs/design/dictation.md, Commands on selected text): what each
//! system reads of it, and when it may not be read or replaced at all.
use crate::pipeline::Mode;
use crate::settings::Account;

/// The longest text that is read. What a model writes over a longer one nobody would look through before it is taken.
pub const MOST: usize = 8_000;

/// Why there is no selected text to work on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    /// nothing is selected in the app that has the keyboard, or it does not give it: a password field does not
    Nothing,
    /// more than `MOST` characters
    TooLong,
    /// the app did not answer
    Silent,
    /// it cannot be read here
    Failed(String),
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unread::Nothing => write!(f, "Nothing is selected in the app you are in, or it does not give it to other apps"),
            Unread::TooLong => write!(f, "That is more than {MOST} characters. Select less of it"),
            Unread::Silent => write!(f, "The app you are in did not give the selected text"),
            Unread::Failed(e) => write!(f, "The selected text could not be read: {e}"),
        }
    }
}
impl std::error::Error for Unread {}

/// Why a text was not pasted, or may not have been
pub const LARGE: &str = "What is on your clipboard is too large to be kept meanwhile, so nothing was written";
pub const UNREAD: &str = "What is on your clipboard could not be kept meanwhile, so nothing was written";
pub const UNTAKEN: &str = "The answer was not taken there in time, so copy it instead. If something else appeared there, that is what you had copied: undo it there";

/// What some password fields show, and give, in place of the letters (GTK's do)
const COVERS: &[char] = &['●', '•', '∙', '⚫', '⬤', '*', '\u{f12f}'];

/// What was read, if a person could have meant it.
pub fn text(read: String) -> Result<String, Unread> {
    match read.chars().count() {
        _ if read.trim().is_empty() || read.chars().all(|c| COVERS.contains(&c)) => Err(Unread::Nothing),
        n if n > MOST => Err(Unread::TooLong),
        _ => Ok(read),
    }
}

/// What may be done with the text selected in an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum May {
    /// neither read nor written over
    No,
    /// The app is not known, as on Wayland: it may be one the person said never for, and the words may stand in another window than the
    /// one in front. The text is shown first, and is sent to whoever answers only after a press
    Show,
    Send,
}

/// Whether letters may be typed over the selected words: what an app says of the words, or else of their field. One that says nothing may
/// be a page that is only read, where a letter is a shortcut
pub fn takes_text(words_only_read: Option<bool>, field_only_read: Option<bool>) -> bool {
    !words_only_read.or(field_only_read).unwrap_or(true)
}

/// Whether the text selected in `app` may be read, sent and written over. Not in an app the person said never for. Not in a terminal: what is
/// selected there is what a program printed, and what is typed goes to the prompt.
pub fn allowed(account: &Account, app: Option<&str>) -> May {
    match (account.mode_for(app), app) {
        (Some(Mode::Clean | Mode::Raw), Some(_)) => May::Send,
        (Some(Mode::Clean | Mode::Raw), None) => May::Show,
        _ => May::No,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_manager_and_a_terminal_are_not_read() {
        let a = Account::default();
        assert_eq!(allowed(&a, Some("Firefox")), May::Send);
        assert_eq!(allowed(&a, None), May::Show, "it may be any of these");
        for app in ["KeePassXC", "1Password", "kitty", "org.gnome.Terminal"] {
            assert_eq!(allowed(&a, Some(app)), May::No, "{app}");
        }
    }

    #[test]
    fn the_dots_of_a_password_field_are_nothing() {
        for t in ["●●●●●●●●", "••••", "***"] {
            assert_eq!(text(t.into()), Err(Unread::Nothing), "{t}");
        }
        assert_eq!(text("• milk\n• bread".into()).unwrap(), "• milk\n• bread");
    }

    #[test]
    fn letters_are_typed_only_where_the_app_says_that_it_takes_them() {
        let cases = [((Some(false), None), true), ((None, Some(false)), true), ((Some(false), Some(true)), true), ((Some(true), Some(false)), false), ((None, Some(true)), false), ((None, None), false)];
        for ((words, field), yes) in cases {
            assert_eq!(takes_text(words, field), yes, "{words:?} {field:?}");
        }
    }

    #[test]
    fn nothing_and_too_much_are_told_apart() {
        assert_eq!(text(" \n".into()), Err(Unread::Nothing));
        assert_eq!(text("é".repeat(MOST)).unwrap().chars().count(), MOST);
        assert_eq!(text("é".repeat(MOST + 1)), Err(Unread::TooLong));
    }
}
