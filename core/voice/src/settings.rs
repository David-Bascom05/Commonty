//! Dictation's settings (dictation.md, Vocabulary and corrections): the
//! account's, synced and sealed in `o/<member>/.commonty/dictation/`, and
//! each device's own.

use serde::{Deserialize, Serialize};

use crate::claims::Auto;
use crate::history::Retention;
use crate::pipeline::Mode;

/// The one folder Dictation keeps anything in, in the member's own space: Files does
/// not show it, and a folder the person calls `dictation` is theirs (docs/design/dictation.md,
/// What is kept, and where).
pub const FOLDER: &str = ".commonty/dictation/";
/// The account's settings and vocabulary, and each device's own settings.
pub const DIR: &str = ".commonty/dictation/settings";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppMode {
    /// The app's name as the system reports it ("Thunderbird").
    pub app: String,
    pub mode: Mode,
    /// Never dictate into this app (password managers).
    #[serde(default)]
    pub never: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub clean_up: bool,
    /// Clean up Chinese too. Off by default: the clean-up model does not do Chinese well (it translated or
    /// looped in the test) and its answer is waited for, so Chinese is typed as heard.
    pub clean_up_chinese: bool,
    pub history: Retention,
    pub recordings: Auto,
    pub subtitles_for_movies: bool,
    pub modes: Vec<AppMode>,
    /// Seconds since the epoch of the last change; the later file wins.
    pub edited: u64,
}

/// Terminals: as heard, never a line break, never the clean-up model, so
/// nothing a model writes can run there (dictation.md, Threats).
const TERMINALS: &[&str] = &[
    "Terminal", "iTerm2", "Windows Terminal", "Command Prompt", "PowerShell", "Konsole", "GNOME Terminal", "Ptyxis",
    "kitty", "Alacritty", "WezTerm", "foot", "xterm", "Ghostty", "Tilix", "Terminator", "Warp",
];

const NEVER: &[&str] = &["KeePassXC", "1Password", "Bitwarden", "KeePass", "Enpass", "Keychain Access"];

impl Default for Account {
    fn default() -> Self {
        Account {
            clean_up: true,
            clean_up_chinese: false,
            history: Retention::Month,
            recordings: Auto::Off,
            subtitles_for_movies: false,
            modes: NEVER
                .iter()
                .map(|a| AppMode { app: a.to_string(), mode: Mode::Raw, never: true })
                .chain(TERMINALS.iter().map(|a| AppMode { app: a.to_string(), mode: Mode::Code, never: false }))
                .collect(),
            edited: 0,
        }
    }
}

impl Account {
    /// The mode for an app, and whether to dictate there at all.
    pub fn mode_for(&self, app: Option<&str>) -> Option<Mode> {
        let default = if self.clean_up { Mode::Clean } else { Mode::Raw };
        let Some(app) = app else { return Some(default) };
        match self.modes.iter().find(|m| m.app.eq_ignore_ascii_case(app)) {
            Some(m) if m.never => None,
            Some(m) => Some(m.mode),
            None => Some(default),
        }
    }

    /// The later of two conflicting copies.
    pub fn merge(self, other: Account) -> Account {
        if other.edited > self.edited {
            other
        } else {
            self
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Script {
    #[default]
    Simplified,
    Traditional,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    /// Empty: detect. One: forced. Several: detection narrowed to them.
    pub languages: Vec<String>,
    pub chinese: Script,
    pub hotkey: String,
    pub command_hotkey: String,
    /// Let the member's other devices use this one: off until the person turns it on.
    pub helper: bool,
    /// Whether what this device hears may go to another of the member's when it has no speech model itself; none: not asked yet
    pub others: Option<bool>,
    /// the microphone's name; none: the system's own
    pub microphone: Option<String>,
}

impl Device {
    pub fn defaults(mac: bool) -> Device {
        Device {
            languages: Vec::new(),
            chinese: Script::Simplified,
            hotkey: if mac { "Fn".into() } else { "Ctrl+Alt+Space".into() },
            command_hotkey: if mac { "Fn+Shift".into() } else { "Ctrl+Alt+Shift+Space".into() },
            helper: false,
            others: None,
            microphone: None,
        }
    }
}

impl Default for Device {
    fn default() -> Self {
        Device::defaults(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_managers_are_never_dictated_into() {
        let a = Account::default();
        assert_eq!(a.mode_for(Some("keepassxc")), None);
        assert_eq!(a.mode_for(Some("Firefox")), Some(Mode::Clean));
        assert_eq!(a.mode_for(Some("konsole")), Some(Mode::Code), "terminals are Code by default");
        assert_eq!(a.mode_for(Some("Windows Terminal")), Some(Mode::Code));
        assert_eq!(a.mode_for(None), Some(Mode::Clean));
        let raw = Account { clean_up: false, ..Account::default() };
        assert_eq!(raw.mode_for(Some("Firefox")), Some(Mode::Raw));
    }

    #[test]
    fn later_settings_win_and_old_files_still_read() {
        let a = Account { edited: 5, history: Retention::Week, ..Account::default() };
        let b = Account { edited: 9, history: Retention::Year, ..Account::default() };
        assert_eq!(a.clone().merge(b.clone()).history, Retention::Year);
        assert_eq!(b.merge(a).history, Retention::Year);
        let partial: Account = serde_json::from_str(r#"{"clean_up":false}"#).unwrap();
        assert_eq!(partial.history, Retention::Month);
        assert!(!partial.clean_up);
    }

    #[test]
    fn no_device_helps_or_sends_before_the_person_says_so() {
        for mac in [true, false] {
            let d = Device::defaults(mac);
            assert_eq!((d.helper, d.others), (false, None));
        }
        assert_eq!(Device::defaults(true).hotkey, "Fn");
    }
}
