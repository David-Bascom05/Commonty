//! A hotkey chord and the key numbers of each system (docs/design/dictation.md,
//! The global hotkey): one reading of "Ctrl+Alt+Space", and the table of what it
//! is on Windows (virtual-key codes) and macOS (key codes and modifier masks),
//! so the layers that cannot run here are only calls with these numbers. X11
//! and the portals read the same text themselves (`commonty-voice-typex`,
//! `commonty-voice-portal`). A chord needs a modifier, so a bare key can never
//! take the keyboard; "Fn" alone is the one exception, for the Mac's Globe key.
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// the Windows key, the Mac's Command
    pub super_: bool,
}

impl Mods {
    pub fn none(&self) -> bool {
        !(self.ctrl || self.alt || self.shift || self.super_)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// a letter (lower case) or a digit
    Char(char),
    /// F1 to F12
    F(u8),
    Space,
    Return,
    Tab,
    /// the Mac's Fn or Globe key, alone
    Fn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub mods: Mods,
    pub key: Key,
}

#[derive(Debug, PartialEq, Eq)]
pub struct NotAChord;

impl fmt::Display for NotAChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a shortcut: modifiers and one key, such as Ctrl+Alt+Space")
    }
}
impl std::error::Error for NotAChord {}

pub fn parse(s: &str) -> Result<Chord, NotAChord> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("fn") || s.eq_ignore_ascii_case("globe") {
        return Ok(Chord { mods: Mods::default(), key: Key::Fn });
    }
    let parts: Vec<&str> = s.split('+').map(str::trim).collect();
    let (key, mods) = parts.split_last().ok_or(NotAChord)?;
    let mut m = Mods::default();
    for p in mods {
        match p.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => m.ctrl = true,
            "alt" | "option" => m.alt = true,
            "shift" => m.shift = true,
            "super" | "win" | "meta" | "cmd" | "command" => m.super_ = true,
            _ => return Err(NotAChord),
        }
    }
    if m.none() {
        return Err(NotAChord);
    }
    let k = key.to_ascii_lowercase();
    let key = match k.as_str() {
        "space" => Key::Space,
        "return" | "enter" => Key::Return,
        "tab" => Key::Tab,
        t if t.len() == 1 && t.as_bytes()[0].is_ascii_alphanumeric() => Key::Char(t.chars().next().unwrap()),
        t if t.starts_with('f') && t[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) => Key::F(t[1..].parse().unwrap()),
        _ => return Err(NotAChord),
    };
    Ok(Chord { mods: m, key })
}

/// Windows virtual-key codes.
pub mod windows {
    use super::{Key, Mods};

    pub const VK_SHIFT: u16 = 0x10;
    pub const VK_CONTROL: u16 = 0x11;
    pub const VK_MENU: u16 = 0x12;
    pub const VK_LWIN: u16 = 0x5B;
    pub const VK_RWIN: u16 = 0x5C;
    pub const VK_RETURN: u16 = 0x0D;
    pub const VK_V: u16 = 0x56;

    pub fn vk(k: Key) -> Option<u16> {
        Some(match k {
            Key::Char(c) if c.is_ascii_digit() => c as u16,
            Key::Char(c) if c.is_ascii_lowercase() => c.to_ascii_uppercase() as u16,
            Key::F(n) if (1..=12).contains(&n) => 0x70 + u16::from(n) - 1,
            Key::Space => 0x20,
            Key::Return => VK_RETURN,
            Key::Tab => 0x09,
            _ => return None,
        })
    }

    /// Whether the modifiers held are exactly `want` (a hook sees each key alone, and asks the system for these).
    pub fn mods_match(held: &Mods, want: &Mods) -> bool {
        held == want
    }

    /// One Unicode character as `SendInput`'s units: UTF-16, a surrogate pair for what is outside the first plane.
    pub fn units(c: char) -> Vec<u16> {
        let mut b = [0u16; 2];
        c.encode_utf16(&mut b).to_vec()
    }
}

/// macOS key codes (ANSI layout) and modifier flags.
pub mod mac {
    use super::{Key, Mods};

    pub const FLAG_SHIFT: u64 = 0x0002_0000;
    pub const FLAG_CONTROL: u64 = 0x0004_0000;
    pub const FLAG_ALT: u64 = 0x0008_0000;
    pub const FLAG_COMMAND: u64 = 0x0010_0000;
    /// `kCGEventFlagMaskSecondaryFn`: the Fn or Globe key is down
    pub const FLAG_FN: u64 = 0x0080_0000;
    pub const KEY_RETURN: u16 = 36;
    pub const KEY_V: u16 = 9;
    /// the most UTF-16 units one posted event carries (docs/design/dictation.md)
    pub const RUN: usize = 20;

    pub fn flags(m: &Mods) -> u64 {
        (if m.shift { FLAG_SHIFT } else { 0 }) | (if m.ctrl { FLAG_CONTROL } else { 0 }) | (if m.alt { FLAG_ALT } else { 0 }) | (if m.super_ { FLAG_COMMAND } else { 0 })
    }

    /// The modifier part of an event's flags, as a `Mods`.
    pub fn mods_of(flags: u64) -> Mods {
        Mods { shift: flags & FLAG_SHIFT != 0, ctrl: flags & FLAG_CONTROL != 0, alt: flags & FLAG_ALT != 0, super_: flags & FLAG_COMMAND != 0 }
    }

    pub fn keycode(k: Key) -> Option<u16> {
        Some(match k {
            Key::Char(c) => match c {
                'a' => 0, 's' => 1, 'd' => 2, 'f' => 3, 'h' => 4, 'g' => 5, 'z' => 6, 'x' => 7, 'c' => 8, 'v' => 9,
                'b' => 11, 'q' => 12, 'w' => 13, 'e' => 14, 'r' => 15, 'y' => 16, 't' => 17,
                '1' => 18, '2' => 19, '3' => 20, '4' => 21, '6' => 22, '5' => 23, '9' => 25, '7' => 26, '8' => 28, '0' => 29,
                'o' => 31, 'u' => 32, 'i' => 34, 'p' => 35, 'l' => 37, 'j' => 38, 'k' => 40, 'n' => 45, 'm' => 46,
                _ => return None,
            },
            Key::F(n) => match n {
                1 => 122, 2 => 120, 3 => 99, 4 => 118, 5 => 96, 6 => 97, 7 => 98, 8 => 100, 9 => 101, 10 => 109, 11 => 103, 12 => 111,
                _ => return None,
            },
            Key::Space => 49,
            Key::Return => KEY_RETURN,
            Key::Tab => 48,
            Key::Fn => return None,
        })
    }

    /// Text cut into runs of at most `RUN` UTF-16 units, never between the halves of a surrogate pair.
    pub fn runs(text: &str) -> Vec<Vec<u16>> {
        let mut out: Vec<Vec<u16>> = Vec::new();
        let mut cur: Vec<u16> = Vec::new();
        for c in text.chars() {
            let mut b = [0u16; 2];
            let u = c.encode_utf16(&mut b);
            if cur.len() + u.len() > RUN {
                out.push(std::mem::take(&mut cur));
            }
            cur.extend_from_slice(u);
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_parse_and_a_bare_key_never_does() {
        let c = parse("Ctrl+Alt+Space").unwrap();
        assert_eq!((c.mods, c.key), (Mods { ctrl: true, alt: true, ..Mods::default() }, Key::Space));
        assert_eq!(parse("Cmd+Shift+d").unwrap().key, Key::Char('d'));
        assert!(parse("Command+F9").unwrap().mods.super_);
        assert_eq!(parse("Fn").unwrap().key, Key::Fn);
        assert_eq!(parse(" globe ").unwrap().key, Key::Fn);
        for bad in ["", "a", "Space", "F9", "Ctrl", "Ctrl+", "Ctrl+Alt", "Hyper+a", "Ctrl+F13", "Ctrl+Space+a", "Ctrl+é", "Fn+a", "Ctrl+Fn"] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn windows_codes_are_the_systems() {
        assert_eq!(windows::vk(Key::Char('a')), Some(0x41));
        assert_eq!(windows::vk(Key::Char('7')), Some(0x37));
        assert_eq!(windows::vk(Key::F(1)), Some(0x70));
        assert_eq!(windows::vk(Key::F(12)), Some(0x7B));
        assert_eq!(windows::vk(Key::Space), Some(0x20));
        assert_eq!(windows::vk(Key::Fn), None);
        assert_eq!(windows::units('a'), [0x61]);
        assert_eq!(windows::units('😀'), [0xD83D, 0xDE00]);
        assert_eq!(windows::units('你'), [0x4F60]);
    }

    #[test]
    fn mac_codes_flags_and_runs_are_the_systems() {
        assert_eq!(mac::keycode(Key::Char('a')), Some(0));
        assert_eq!(mac::keycode(Key::Char('v')), Some(mac::KEY_V));
        assert_eq!(mac::keycode(Key::Space), Some(49));
        assert_eq!(mac::keycode(Key::F(5)), Some(96));
        assert_eq!(mac::keycode(Key::Fn), None);
        // every letter and digit has a key, and no two share one
        let mut seen = std::collections::BTreeSet::new();
        for c in ('a'..='z').chain('0'..='9') {
            let k = mac::keycode(Key::Char(c)).unwrap_or_else(|| panic!("{c}"));
            assert!(seen.insert(k), "{c} repeats {k}");
        }
        let m = Mods { ctrl: true, shift: true, ..Mods::default() };
        assert_eq!(mac::flags(&m), mac::FLAG_CONTROL | mac::FLAG_SHIFT);
        assert_eq!(mac::mods_of(mac::flags(&m) | mac::FLAG_FN | 0x100), m, "other flags are not modifiers of the chord");
        let long = "a".repeat(45);
        let r = mac::runs(&long);
        assert_eq!(r.iter().map(Vec::len).collect::<Vec<_>>(), [20, 20, 5]);
        // an emoji (two units) is never cut: 19 units then the pair goes to the next run
        let text = format!("{}😀", "a".repeat(19));
        let r = mac::runs(&text);
        assert_eq!(r.iter().map(Vec::len).collect::<Vec<_>>(), [19, 2]);
        assert!(mac::runs("").is_empty());
    }
}
