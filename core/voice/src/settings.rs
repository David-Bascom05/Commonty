//! Dictation's settings (dictation.md, Vocabulary and corrections): the
//! account's, synced and sealed in `o/<member>/.commonty/dictation/`, and
//! each device's own.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::claims::Auto;
use crate::history::Retention;
use crate::pipeline::Mode;
use crate::tone::Tone;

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
    /// The apps the person allowed or refused a line break (`takes_lines`)
    pub line_breaks: BTreeMap<String, bool>,
    /// How a text for another app is written: in the apps with one of their own (by `app_key`), and in all others, also where the
    /// system does not say which app it is
    pub tones: BTreeMap<String, Tone>,
    pub tone: Tone,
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

/// Mail and office programs, known to hold no terminal and to do nothing with Return but begin a line: the only ones a line break
/// is typed into unasked, named exactly as each system reports them. Not chats, where Return sends.
const TAKES_LINES: &[&str] = &[
    // Linux: window classes and desktop file names
    "thunderbird", "thunderbird_thunderbird", "org.mozilla.Thunderbird", "net.thunderbird.Thunderbird", "Evolution", "org.gnome.Evolution", "Geary",
    "org.gnome.Geary", "kmail", "org.kde.kmail2", "libreoffice", "libreoffice-writer", "libreoffice-calc", "libreoffice-impress", "libreoffice-draw", "soffice",
    "ONLYOFFICE", "org.onlyoffice.desktopeditors", "gnome-text-editor", "org.gnome.TextEditor", "gedit",
    // Windows: the program, without ".exe"
    "WINWORD", "OUTLOOK", "olk", "EXCEL", "POWERPNT", "ONENOTE", "soffice.bin", "wordpad",
    // Macs: as `mac_app` names them
    "Mail", "Microsoft Word", "Microsoft Outlook", "Microsoft Excel", "Microsoft PowerPoint", "Microsoft OneNote", "Pages", "Numbers", "Keynote", "LibreOffice", "Thunderbird",
];

/// What the lists here call a Mac's app, by its bundle id: the name the Mac shows is in the person's language, and any app may have it.
const MAC: &[(&str, &str)] = &[
    ("com.apple.Terminal", "Terminal"), ("com.googlecode.iterm2", "iTerm2"), ("net.kovidgoyal.kitty", "kitty"), ("org.alacritty", "Alacritty"),
    ("com.github.wez.wezterm", "WezTerm"), ("com.mitchellh.ghostty", "Ghostty"), ("dev.warp.Warp-Stable", "Warp"), ("co.zeit.hyper", "Hyper"), ("org.tabby", "Tabby"),
    ("com.raphaelamorim.rio", "Rio"), ("dev.commandline.waveterm", "Wave"),
    ("com.apple.keychainaccess", "Keychain Access"), ("org.keepassxc.keepassxc", "KeePassXC"), ("com.1password.1password", "1Password"),
    ("com.bitwarden.desktop", "Bitwarden"), ("in.sinew.Enpass-Desktop", "Enpass"),
    ("com.apple.mail", "Mail"), ("com.microsoft.Word", "Microsoft Word"), ("com.microsoft.Outlook", "Microsoft Outlook"), ("com.microsoft.Excel", "Microsoft Excel"),
    ("com.microsoft.Powerpoint", "Microsoft PowerPoint"), ("com.microsoft.onenote.mac", "Microsoft OneNote"), ("com.apple.iWork.Pages", "Pages"),
    ("com.apple.iWork.Numbers", "Numbers"), ("com.apple.iWork.Keynote", "Keynote"), ("org.libreoffice.script", "LibreOffice"), ("org.mozilla.thunderbird", "Thunderbird"),
];

/// A Mac's app in front, as the lists and the person's settings name it. One that only calls itself like a listed one goes by its id.
pub fn mac_app(id: Option<&str>, shown: Option<&str>) -> Option<String> {
    if let Some((_, name)) = id.and_then(|id| MAC.iter().find(|(i, _)| i.eq_ignore_ascii_case(id))) {
        return Some(name.to_string());
    }
    // an id that is a terminal's is one whatever name it shows
    if let Some(id) = id.filter(|id| is_terminal(id)) {
        return Some(id.to_string());
    }
    shown.filter(|n| !named(TAKES_LINES, n)).or(id).map(String::from)
}

/// One name for an app however it is written: what names are compared by, and what the person's word on one is kept under.
pub fn app_key(app: &str) -> String {
    let low = app.trim().to_lowercase();
    low.strip_suffix(".exe").unwrap_or(&low).trim_end().to_string()
}

fn named(list: &[&str], app: &str) -> bool {
    let key = app_key(app);
    list.iter().any(|t| app_key(t) == key)
}

/// Whether this app is a terminal, whatever the person's own list of apps says. One that is not known here is no danger: it gets no
/// line break either (`Account::takes_lines`).
pub fn is_terminal(app: &str) -> bool {
    let low = app.to_lowercase();
    named(TERMINALS, app) || low.contains("terminal") || low.ends_with("term") || low.ends_with("console")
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
            line_breaks: BTreeMap::new(),
            tones: BTreeMap::new(),
            tone: Tone::Full,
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

    /// The tone of a text for this app; in a terminal always as heard.
    pub fn tone_for(&self, app: Option<&str>) -> Tone {
        match app {
            Some(a) if self.mode_for(app) == Some(Mode::Code) || is_terminal(a) => Tone::Full,
            Some(a) => self.tones.get(&app_key(a)).copied().unwrap_or(self.tone),
            None => self.tone,
        }
    }

    /// Whether a spoken line break goes into this app as one: into the few known to be safe, and where the person allowed it. In any
    /// other, in a terminal always, and where the system does not say which app it is, a space stands for it.
    pub fn takes_lines(&self, app: Option<&str>) -> bool {
        let Some(app) = app.map(str::trim).filter(|a| !a.is_empty() && !is_terminal(a)) else { return false };
        // a file from elsewhere may have a name twice: one refusal is enough
        let key = app_key(app);
        let mut said = self.line_breaks.iter().filter(|(a, _)| app_key(a) == key).map(|(_, allowed)| *allowed).peekable();
        if said.peek().is_none() { named(TAKES_LINES, app) } else { said.all(|allowed| allowed) }
    }

    /// Each app once in `line_breaks`, by its key: where it was there twice, a refusal wins.
    pub fn join_line_breaks(&mut self) {
        let mut joined = BTreeMap::new();
        for (app, allowed) in std::mem::take(&mut self.line_breaks) {
            let all = joined.entry(app_key(&app)).or_insert(true);
            *all = *all && allowed;
        }
        self.line_breaks = joined;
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
            assert_eq!((a.mode_for(Some(t)), old.mode_for(Some(t)), a.takes_lines(Some(t))), (Some(Mode::Code), Some(Mode::Code), false), "{t}");
        }
        let raw = Account { clean_up: false, ..Account::default() };
        assert_eq!(raw.mode_for(Some("Firefox")), Some(Mode::Raw));
    }

    #[test]
    fn a_line_break_goes_only_into_the_apps_known_to_be_safe_and_those_the_person_allowed() {
        let mut a = Account::default();
        // as each system reports them
        for app in ["thunderbird", "Thunderbird", "org.mozilla.Thunderbird", "org.gnome.Evolution", "libreoffice-writer", "WINWORD", "WINWORD.EXE", "OUTLOOK", "olk", "soffice.bin"] {
            assert!(a.takes_lines(Some(app)), "{app}");
        }
        for app in ["jetbrains-idea", "idea64", "pycharm64", "webstorm64", "clion64", "goland64", "rider64", "rustrover64", "phpstorm64", "rubymine64", "datagrip64", "studio64",
            "com.jetbrains.intellij", "com.jetbrains.pycharm", "com.google.android.studio", "IntelliJ IDEA", "Code", "com.microsoft.VSCode", "Cursor", "dev.zed.Zed", "Emacs", "devenv",
            "Firefox", "firefox", "chrome", "Google-chrome", "Slack", "discord", "Remmina", "mstsc", "VirtualBoxVM", "an app nobody knows", "", " ",
            "Gnome-terminal", "org.gnome.Ptyxis", "WindowsTerminal", "cmd", "powershell", "conhost", "kitty"] {
            assert!(!a.takes_lines(Some(app)), "{app}");
        }
        assert!(!a.takes_lines(None));
        // the person's word, for that very program; never for a terminal
        for (app, on) in [("Slack", true), ("Thunderbird", false), ("Gnome-terminal", true)] {
            a.line_breaks.insert(app.into(), on);
        }
        assert!(a.takes_lines(Some("slack")) && !a.takes_lines(Some("Slack2")) && !a.takes_lines(Some("thunderbird")) && !a.takes_lines(Some("Gnome-terminal")));
        // the same program twice: one refusal is enough, whichever comes first, and so once they are joined
        for (yes, no) in [("Foo", "foo"), ("foo", "FOO"), ("foo ", "Foo.exe")] {
            let mut twice = Account { line_breaks: BTreeMap::from([(yes.to_string(), true), (no.to_string(), false)]), ..Account::default() };
            assert!(!twice.takes_lines(Some("Foo")) && !twice.takes_lines(Some("foo")), "{yes:?} {no:?}");
            twice.join_line_breaks();
            assert_eq!(twice.line_breaks, BTreeMap::from([("foo".to_string(), false)]));
        }
        // settings written before there was such a list
        assert!(serde_json::from_str::<Account>(r#"{"clean_up":false}"#).unwrap().line_breaks.is_empty());
    }

    #[test]
    fn a_macs_app_goes_by_its_id_not_by_the_name_it_shows() {
        let a = Account::default();
        let app = |id: &str, shown: &str| mac_app(Some(id), Some(shown));
        assert_eq!(app("com.apple.Terminal", "终端").as_deref(), Some("Terminal"));
        assert_eq!(app("com.apple.keychainaccess", "Schlüsselbundverwaltung").and_then(|n| a.mode_for(Some(&n))), None, "a password manager in any language");
        assert!(a.takes_lines(app("com.apple.mail", "邮件").as_deref()) && a.takes_lines(app("com.microsoft.Word", "Word").as_deref()));
        assert!(!a.takes_lines(app("org.example.notmail", "Mail").as_deref()), "any app may call itself Mail");
        let hidden = app("com.vendor.footerm", "Foo").unwrap();
        assert!(is_terminal(&hidden) && a.mode_for(Some(&hidden)) == Some(Mode::Code), "a terminal under another name: {hidden}");
        assert_eq!(app("com.tinyspeck.slackmacgap", "Slack").as_deref(), Some("Slack"));
        assert_eq!((mac_app(None, Some("Slack")).as_deref(), mac_app(None, Some("Mail")), mac_app(None, None)), (Some("Slack"), None, None));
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
