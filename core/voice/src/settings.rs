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
/// Named as the systems report them: an X11 window's class or a desktop file's name, a Windows program without ".exe",
/// a Mac app's bundle id or name; and as a person writes them. Compared without case (`is_terminal`).
const TERMINALS: &[&str] = &[
    // as a person writes them, and Macs' names
    "Terminal", "iTerm2", "iTerm", "Windows Terminal", "Command Prompt", "PowerShell", "Windows PowerShell", "Konsole", "GNOME Terminal", "GNOME Console",
    "Console", "Ptyxis", "kitty", "Alacritty", "WezTerm", "foot", "xterm", "Ghostty", "Tilix", "Terminator", "Warp", "Hyper", "Tabby", "Rio", "Wave",
    // Linux: window classes and desktop file names
    "Gnome-terminal", "gnome-terminal-server", "org.gnome.Terminal", "org.gnome.Ptyxis", "org.gnome.Console", "kgx", "org.kde.konsole", "Yakuake",
    "org.kde.yakuake", "org.wezfurlong.wezterm", "com.mitchellh.ghostty", "com.gexperts.Tilix", "x-terminal-emulator", "UXTerm", "URxvt", "Rxvt", "st",
    "st-256color", "footclient", "Guake", "Tilda", "Terminology", "Sakura", "cool-retro-term", "Contour", "org.contourterminal.Contour", "dev.warp.Warp",
    "com.raggesilver.BlackBox", "io.elementary.terminal", "Xfce4-terminal", "Mate-terminal", "Lxterminal", "QTerminal", "com.system76.CosmicTerm",
    // Windows: the program, without ".exe"
    "WindowsTerminal", "WindowsTerminalPreview", "wt", "cmd", "powershell_ise", "pwsh", "conhost", "OpenConsole", "wezterm-gui", "mintty", "putty", "kitty_portable",
    "ConEmu", "ConEmu64", "ConEmuC", "ConEmuC64", "Cmder", "MobaXterm", "wsl", "bash", "ubuntu", "nu",
    // Macs: bundle ids
    "com.apple.Terminal", "com.googlecode.iterm2", "net.kovidgoyal.kitty", "org.alacritty", "com.github.wez.wezterm", "dev.warp.Warp-Stable", "co.zeit.hyper",
    "org.tabby", "com.raphaelamorim.rio", "dev.commandline.waveterm",
];

/// Editors with a terminal of their own, and windows that show another computer: their name does not say what has the keyboard.
/// Dictated into as any app, but no line break is typed.
const MAY_HOLD_ONE: &[&str] = &[
    "Code", "Code - Insiders", "code-oss", "code-url-handler", "Visual Studio Code", "com.microsoft.VSCode", "VSCodium", "com.vscodium", "Cursor", "Windsurf",
    "Zed", "dev.zed.Zed", "Sublime_text", "Emacs", "org.gnu.Emacs", "Gvim", "MacVim", "Neovide", "Eclipse", "kate", "org.kde.kate", "KDevelop", "devenv", "Xcode",
    "Remmina", "org.remmina.Remmina", "xfreerdp", "Vncviewer", "TigerVNC Viewer", "mstsc", "Virt-manager", "virt-viewer", "remote-viewer", "gnome-boxes",
    "org.gnome.Boxes", "org.gnome.Connections", "VirtualBox Machine", "VirtualBoxVM", "Vmware", "vmware-view", "qemu", "Qemu-system-x86_64",
];

fn named(list: &[&str], app: &str) -> bool {
    let app = app.trim();
    let app = app.len().checked_sub(4).filter(|n| app.is_char_boundary(*n) && app[*n..].eq_ignore_ascii_case(".exe")).map_or(app, |n| &app[..n]);
    list.iter().any(|t| t.eq_ignore_ascii_case(app))
}

/// Whether this app is a terminal, whatever the person's own list of apps says: one that no list names is known by its name's end.
pub fn is_terminal(app: &str) -> bool {
    let low = app.to_lowercase();
    named(TERMINALS, app) || low.contains("terminal") || low.ends_with("term") || low.ends_with("console")
}

/// Whether a line break may be typed as the Return key: only where the system says which app has the keyboard, and it is
/// not one where Return may run what was typed.
pub fn takes_return(app: Option<&str>) -> bool {
    app.is_some_and(|a| {
        let low = a.to_lowercase();
        !a.trim().is_empty() && !is_terminal(a) && !named(MAY_HOLD_ONE, a) && !low.starts_with("jetbrains-") && !low.starts_with("com.jetbrains.")
    })
}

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
            // also one saved with other names, or given another mode
            _ if is_terminal(app) => Some(Mode::Code),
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
        // as the systems name them, also with a list of apps saved before
        let old = Account { modes: vec![AppMode { app: "GNOME Terminal".into(), mode: Mode::Clean, never: false }], ..Account::default() };
        for t in ["Gnome-terminal", "gnome-terminal-server", "org.gnome.Terminal", "org.gnome.Ptyxis", "org.gnome.Console", "org.wezfurlong.wezterm", "com.mitchellh.ghostty",
            "kitty", "konsole", "org.kde.konsole", "XTerm", "Alacritty", "WindowsTerminal", "cmd", "CMD.EXE", "powershell", "pwsh", "conhost", "OpenConsole", "wezterm-gui",
            "mintty", "com.apple.Terminal", "com.googlecode.iterm2", "GNOME Terminal", "some-new-terminal"] {
            assert_eq!((a.mode_for(Some(t)), old.mode_for(Some(t)), takes_return(Some(t))), (Some(Mode::Code), Some(Mode::Code), false), "{t}");
        }
        for t in ["Code", "cursor", "jetbrains-idea", "Remmina"] {
            assert!(!takes_return(Some(t)) && a.mode_for(Some(t)) == Some(Mode::Clean), "{t}");
        }
        assert!(!takes_return(None) && !takes_return(Some("")));
        assert!(takes_return(Some("Firefox")) && takes_return(Some("Thunderbird")) && takes_return(Some("org.gnome.TextEditor")));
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
    fn a_macs_shortcut_is_its_fn_key() {
        assert_eq!(Device::defaults(true).hotkey, "Fn");
    }
}
