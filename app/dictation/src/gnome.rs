//! Dictation's shortcut where the desktop lets no app set one, GNOME before 48 (docs/design/dictation.md, The global hotkey): one
//! shortcut of the person's own, in GNOME's keyboard settings beside theirs, which starts this program with `PRESS_FLAG`; that
//! tells the running app. GNOME says only that it was pressed: a press starts, and the next one, or a silence, ends. While the key is
//! held it says so again and again (`Hold`): that is held to talk, and it ends when they stop.
//!
//! It is one key without Ctrl, Alt, Shift or Super: GNOME 46 tells no app which of these is held, and with one of them down a typed
//! letter is a shortcut. For a key alone GNOME runs the command only while none of them is.
use commonty_voice_portal::Pressed;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

/// Started with this, the program is the shortcut's command and nothing else.
pub const PRESS_FLAG: &str = "--dictate";

/// The keys offered, by GNOME's names: ones few programs use, which type nothing.
pub const KEYS: &[&str] = &["F9", "F6", "F7", "F8", "F10", "F12", "Pause", "Scroll_Lock"];

const KEYS_OF: &str = "org.gnome.settings-daemon.plugins.media-keys";
const OURS: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/commonty-dictation/";
const OURS_TOO: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/commonty-selected-text/";

fn path(of: Pressed) -> &'static str {
    match of {
        Pressed::Dictate => OURS,
        Pressed::Command => OURS_TOO,
    }
}

/// The desktop's settings, by its own `gsettings`.
pub trait Settings {
    fn run(&self, args: &[&str]) -> Result<String, String>;
}

pub struct Gsettings;

impl Settings for Gsettings {
    fn run(&self, args: &[&str]) -> Result<String, String> {
        let (keep, _) = commonty_app_device::desktop_env::desktop_env(std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))));
        let out = Command::new("gsettings").args(args).env_clear().envs(keep).stdin(std::process::Stdio::null()).output().map_err(|e| format!("gsettings: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}

/// A text as gsettings reads and writes it.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The texts in what gsettings wrote: `['a', "b's"]`, `@as []`, `'a'`. None where it is not understood: then nothing is written.
fn texts(said: &str) -> Option<Vec<String>> {
    let mut rest = said.trim().strip_prefix("@as").unwrap_or(said.trim()).trim();
    if let Some(r) = rest.strip_prefix('[') {
        rest = r.strip_suffix(']')?;
    }
    let mut all = vec![];
    let mut chars = rest.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace() || *c == ',').is_some() {}
        let Some(quote) = chars.next() else { return Some(all) };
        if quote != '\'' && quote != '"' {
            return None;
        }
        let mut one = String::new();
        loop {
            match chars.next()? {
                '\\' => one.push(chars.next()?),
                c if c == quote => break,
                c => one.push(c),
            }
        }
        all.push(one);
    }
}

fn list(s: &dyn Settings) -> Result<Vec<String>, String> {
    let said = s.run(&["get", KEYS_OF, "custom-keybindings"])?;
    texts(&said).ok_or_else(|| "GNOME's list of your own shortcuts could not be read, so nothing was changed.".to_string())
}

fn write(s: &dyn Settings, all: &[String]) -> Result<(), String> {
    let all = if all.is_empty() { "@as []".to_string() } else { format!("[{}]", all.iter().map(|p| quoted(p)).collect::<Vec<_>>().join(", ")) };
    s.run(&["set", KEYS_OF, "custom-keybindings", &all]).map(drop)
}

fn at(path: &str) -> String {
    format!("{KEYS_OF}.custom-keybinding:{path}")
}

fn text(s: &dyn Settings, path: &str, key: &str) -> Result<String, String> {
    texts(&s.run(&["get", &at(path), key])?).and_then(|t| t.into_iter().next()).ok_or_else(|| "not understood".into())
}

/// Whether this desktop is one: it is GNOME and has the settings.
pub fn here(s: &dyn Settings) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d.eq_ignore_ascii_case("gnome"))) && list(s).is_ok()
}

/// The key that is set up, as GNOME has it now: the person may have changed it there, or taken it out.
pub fn key(s: &dyn Settings, of: Pressed) -> Option<String> {
    list(s).ok()?.iter().any(|p| p == path(of)).then(|| text(s, path(of), "binding").ok()).flatten().filter(|k| !k.is_empty())
}

/// Whether letters may be typed after a press of `key`: one with Ctrl, Alt, Shift or Super (`<Control>F9`) is held then.
pub fn alone(key: &str) -> bool {
    !key.contains('<')
}

/// How long a key is held until GNOME repeats it, as the person set it.
pub fn repeats_after(s: &dyn Settings) -> Duration {
    let said = s.run(&["get", "org.gnome.desktop.peripherals.keyboard", "delay"]).ok();
    Duration::from_millis(said.and_then(|d| d.trim_start_matches("uint32").trim().parse().ok()).unwrap_or(500))
}

/// Presses this near to each other are one held key repeating: no finger is as fast.
const REPEAT: Duration = Duration::from_millis(250);
/// How long a repeat may be late, for each is a program started.
const LATE: Duration = Duration::from_millis(400);

/// Which presses are the same key, still held.
pub struct Hold {
    delay: Duration,
    last: Option<Instant>,
    down: bool,
    /// the last one may have been a finger's: only after such a one a first repeat comes
    pressed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Came {
    Press,
    /// the key is still held
    Again,
    /// as long after the last one as a first repeat: it is one if another follows within `Hold::NEXT`, and a press if not
    Unsure,
}

impl Hold {
    pub const NEXT: Duration = Duration::from_millis(150);

    pub fn new(delay: Duration) -> Hold {
        Hold { delay, last: None, down: false, pressed: false }
    }

    pub fn came(&mut self, at: Instant) -> Came {
        let gap = self.last.replace(at).map(|l| at.saturating_duration_since(l));
        if gap.is_some_and(|g| g < REPEAT) {
            self.down = true;
            self.pressed = false;
            return Came::Again;
        }
        let first = self.pressed && gap.is_some_and(|g| g + Duration::from_millis(50) >= self.delay && g < self.delay + REPEAT);
        self.down = false;
        self.pressed = true;
        if first { Came::Unsure } else { Came::Press }
    }

    pub fn held(&self) -> bool {
        self.down
    }

    /// Whether it was held and has been let go: said once.
    pub fn let_go(&mut self, now: Instant) -> bool {
        let gone = self.down && self.last.is_none_or(|l| now.saturating_duration_since(l) >= LATE);
        self.down &= !gone;
        gone
    }
}

/// What of GNOME's own `key` does already ("toggle fullscreen"): the person may have put it there. None: nothing.
pub fn taken(s: &dyn Settings, key: &str) -> Option<String> {
    // each line a schema, a name and a value
    s.run(&["list-recursively"]).ok()?.lines().find_map(|l| {
        let (schema, rest) = l.split_once(' ')?;
        if !["keybindings", "media-keys", "shell.extensions"].iter().any(|k| schema.contains(k)) {
            return None;
        }
        let (name, value) = rest.split_once(' ')?;
        texts(value)?.iter().any(|b| b.eq_ignore_ascii_case(key)).then(|| format!("\u{201c}{}\u{201d}", name.trim_end_matches("-static").replace('-', " ")))
    })
}

/// What GNOME starts: this program, as the shell would read it.
/// It calls the running app itself: a press must be heard at once, and an AppImage first makes its folder at each start. Only where
/// none answers is the program started, which tells the person.
fn command(program: &str, of: Pressed) -> String {
    let (name, path, method) = (commonty_voice_portal::DICTATION, commonty_voice_portal::DICTATION_PATH, of.method());
    format!("sh -c 'gdbus call --session -d {name} -o {path} -m {name}.{method} >/dev/null 2>&1 || exec \"$0\" {PRESS_FLAG}' '{}'", program.replace('\'', "'\\''"))
}

pub(crate) fn program() -> Result<String, String> {
    let set = |k: &str| std::env::var_os(k).map(PathBuf::from);
    program_of(std::env::current_exe().map_err(|e| e.to_string())?, set("APPIMAGE"), set("APPDIR")).into_os_string().into_string().map_err(|_| "the program's path is not text".into())
}

/// An AppImage's program stands in a folder that is gone when it ends (`folder`): the AppImage itself is started. Only if this
/// program lies in there: one that was started out of another AppImage is given the same two names, and they are the other's.
fn program_of(this: PathBuf, image: Option<PathBuf>, folder: Option<PathBuf>) -> PathBuf {
    let folder = folder.filter(|f| f.is_absolute()).and_then(|f| f.canonicalize().ok()).filter(|f| f.parent().is_some());
    match (image, folder) {
        (Some(image), Some(folder)) if image.is_absolute() && this.starts_with(&folder) => image,
        _ => this,
    }
}

/// Adds the shortcut beside the person's own, or changes its key.
pub fn set_up(s: &dyn Settings, of: Pressed, key: &str) -> Result<(), String> {
    set_up_for(s, of, key, &program()?)
}

fn set_up_for(s: &dyn Settings, of: Pressed, key: &str, program: &str) -> Result<(), String> {
    if !KEYS.contains(&key) {
        return Err("not one of the keys".into());
    }
    let mut all = list(s)?;
    for other in all.iter().filter(|p| *p != path(of)) {
        if text(s, other, "binding").is_ok_and(|b| b.eq_ignore_ascii_case(key)) {
            let name = text(s, other, "name").unwrap_or_default();
            return Err(format!("{key} is your shortcut for \u{201c}{name}\u{201d} already. Choose another key."));
        }
    }
    if let Some(what) = taken(s, key) {
        return Err(format!("{key} is GNOME's own shortcut for {what} already. Choose another key."));
    }
    // whole before it is in the list
    s.run(&["set", &at(path(of)), "name", &quoted(match of {
        Pressed::Dictate => "Commonty Dictation",
        Pressed::Command => "Commonty selected text",
    })])?;
    s.run(&["set", &at(path(of)), "command", &quoted(&command(program, of))])?;
    s.run(&["set", &at(path(of)), "binding", &quoted(key)])?;
    if !all.iter().any(|p| p == path(of)) {
        all.push(path(of).into());
        write(s, &all)?;
    }
    // gsettings says yes too where nothing keeps it (no dconf)
    if self::key(s, of).as_deref() != Some(key) {
        return Err("GNOME did not keep the shortcut.".into());
    }
    Ok(())
}

/// The program stands somewhere else than when the shortcut was set up (a new version): what GNOME starts is changed with it.
pub fn refresh(s: &dyn Settings) {
    let Ok(program) = program() else { return };
    for of in [Pressed::Dictate, Pressed::Command].into_iter().filter(|of| key(s, *of).is_some()) {
        let new = command(&program, of);
        if text(s, path(of), "command").is_ok_and(|c| c != new) {
            let _ = s.run(&["set", &at(path(of)), "command", &quoted(&new)]);
        }
    }
}

/// Takes it out again, and nothing else.
pub fn remove(s: &dyn Settings, of: Pressed) -> Result<(), String> {
    let mut all = list(s)?;
    let before = all.len();
    all.retain(|p| p != path(of));
    if all.len() != before {
        write(s, &all)?;
    }
    s.run(&["reset-recursively", &at(path(of))]).map(drop)
}

/// Which of the keyboard map's groups is in use now: the place of the person's current input source among those they have. None where
/// it cannot be told; an input method (Pinyin) turns typed letters into something else, and is an error.
pub fn group(s: &dyn Settings) -> Result<Option<i32>, String> {
    const SOURCES: &str = "org.gnome.desktop.input-sources";
    let read = |key: &str| -> Option<Vec<(String, String)>> {
        let said = s.run(&["get", SOURCES, key]).ok()?;
        let flat = said.trim().strip_prefix("@a(ss)").unwrap_or(&said).replace(['(', ')'], "");
        let t = texts(&flat)?;
        Some(t.chunks(2).filter_map(|c| Some((c.first()?.clone(), c.get(1)?.clone()))).collect())
    };
    let Some(sources) = read("sources") else { return Ok(None) };
    if sources.is_empty() {
        return Ok(Some(0));
    }
    if s.run(&["get", SOURCES, "per-window"]).is_ok_and(|p| p == "true") {
        return Ok(None);
    }
    let now = read("mru-sources").unwrap_or_default().into_iter().find(|m| sources.contains(m)).unwrap_or_else(|| sources[0].clone());
    if now.0 != "xkb" {
        return Err("Your keyboard is set to an input method, which would change what is typed.".into());
    }
    // GNOME gives the map three of them at a time
    Ok(sources.iter().position(|x| *x == now).map(|i| (i % 3) as i32))
}

/// A key press for a character: the keysym, the map's group it is in, how many groups its key has, the key and how far shifted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sym {
    pub keysym: i32,
    pub group: i32,
    pub of: i32,
    pub keycode: u32,
    pub level: i32,
}

/// Every way the keyboard map has to type each of these characters, in their order; none where the map cannot be read. Put in by the
/// window, whose toolkit knows the map (`layout_with`).
pub type Layout = fn(&[char]) -> Option<Vec<Vec<Sym>>>;

/// The keysym for `c` in `group` (every group, where that is not known). GNOME drops, without a word, one the group has not; and it
/// takes a key with fewer groups than the map (the space's has one) again from its first; and the first key that has it, which it cannot shift further than twice.
fn typed_as(ways: &[Sym], group: Option<i32>, groups: i32) -> Option<i32> {
    let in_group = |g: i32| {
        let first = ways.iter().filter(|w| w.group == g % w.of.max(1)).min_by_key(|w| (w.keycode, w.level))?;
        (first.level < 3).then_some(first.keysym)
    };
    match group {
        Some(g) => in_group(g),
        // the same in each group there is
        None => {
            let first = in_group(0)?;
            (1..=groups).all(|g| in_group(g) == Some(first)).then_some(first)
        }
    }
}

/// What a keyboard without them writes for the signs that a book has.
fn plainer(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{02bc}' => "'",
        '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{ab}' | '\u{bb}' => "\"",
        '\u{2013}' | '\u{2014}' | '\u{2011}' | '\u{2212}' => "-",
        '\u{2026}' => "...",
        '\u{a0}' | '\u{202f}' => " ",
        _ => return None,
    })
}

/// The keysyms that type `text`, all of it, or the first character this keyboard has no key for.
pub fn keysyms(text: &str, group: Option<i32>, layout: impl Fn(&[char]) -> Option<Vec<Vec<Sym>>>) -> Result<Vec<i32>, Missing> {
    let mut chars: Vec<char> = text.chars().chain("'\"-. ".chars()).collect();
    chars.sort_unstable();
    chars.dedup();
    let ways = layout(&chars).ok_or(Missing::Map)?;
    // a full stop is in each
    let groups = ways.iter().flatten().map(|w| w.group).max().unwrap_or(0);
    let sym = |c: char| chars.binary_search(&c).ok().and_then(|i| typed_as(ways.get(i)?, group, groups));
    let mut all = vec![];
    for c in text.chars() {
        match sym(c) {
            Some(k) => all.push(k),
            None => for p in plainer(c).ok_or(Missing::Key(c))?.chars() {
                all.push(sym(p).ok_or(Missing::Key(c))?);
            }
        }
    }
    Ok(all)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Missing {
    Map,
    Key(char),
}

#[cfg(test)]
#[path = "gnome_tests.rs"]
mod tests;
