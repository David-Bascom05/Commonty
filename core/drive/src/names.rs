//! Names across systems (files-drive.md): stored names are bytes with `/`
//! between folders, and each system forbids different things. A folder's
//! names are mapped the same way on every device, clashes settled in a
//! fixed order, and mapped back through the folder's own table, so a shown
//! name always returns to the stored one. A part that would climb out of
//! the folder is refused before it is ever shown.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum System {
    Windows,
    MacOs,
    Linux,
    Android,
}

/// A character as NTFS compares it: its simple capital when that is one
/// character, else itself (NTFS's upcase table maps one unit to one)
pub fn upcase(c: char) -> char {
    // Unicode 16, UnicodeData.txt's simple capital (field 12) against
    // SpecialCasing.txt: these Greek letters with ypogegrammeni have a simple
    // capital while their full one grows (U+1FB3 to U+1FBC, not to ΑΙ)
    let n = c as u32;
    let simple = match n {
        0x1F80..=0x1F87 | 0x1F90..=0x1F97 | 0x1FA0..=0x1FA7 => char::from_u32(n + 8),
        0x1FB3 | 0x1FC3 | 0x1FF3 => char::from_u32(n + 9),
        _ => None,
    };
    if let Some(s) = simple {
        return s;
    }
    let mut u = c.to_uppercase();
    match (u.next(), u.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

pub const ALL: [System; 4] = [System::Windows, System::MacOs, System::Linux, System::Android];

// Windows' reserved names, with any extension
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];
const MOST: usize = 255;

impl System {
    pub fn here() -> System {
        if cfg!(windows) {
            System::Windows
        } else if cfg!(target_os = "macos") {
            System::MacOs
        } else if cfg!(target_os = "android") {
            System::Android
        } else {
            System::Linux
        }
    }

    /// Windows and macOS (by default) take two names differing only by case for one
    pub fn ignores_case(self) -> bool {
        matches!(self, System::Windows | System::MacOs)
    }

    /// How the system compares names in one folder
    pub fn key(self, name: &str) -> String {
        match self {
            System::Windows => name.chars().map(upcase).collect(),
            System::MacOs => name.to_lowercase(),
            System::Linux | System::Android => name.to_string(),
        }
    }

    // Windows and macOS count UTF-16 units, Linux and Android bytes
    fn length(self, name: &str) -> usize {
        match self {
            System::Windows | System::MacOs => name.encode_utf16().count(),
            System::Linux | System::Android => name.len(),
        }
    }

    /// Whether the system takes `name` as one part of a path
    pub fn allows(self, name: &str) -> bool {
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) || self.length(name) > MOST {
            return false;
        }
        if self != System::Windows {
            return true;
        }
        !name.chars().any(|c| windows_forbidden(c).is_some())
            && !name.ends_with(['.', ' '])
            && !reserved(name)
    }
}

/// A stored part the drive may show: never empty, `.` or `..`, and no
/// backslash or NUL (a hostile member of a shared space cannot plant one)
pub fn part_ok(part: &[u8]) -> bool {
    !part.is_empty() && part != b"." && part != b".." && !part.contains(&b'\\') && !part.contains(&0) && !part.contains(&b'/')
}

/// A stored path whose every part may be shown
pub fn path_ok(path: &[u8]) -> bool {
    !path.is_empty() && path.split(|b| *b == b'/').all(part_ok)
}

// a forbidden character's stand-in: its full-width form, or for a control
// character its picture
fn windows_forbidden(c: char) -> Option<char> {
    Some(match c {
        '<' => '\u{FF1C}',
        '>' => '\u{FF1E}',
        ':' => '\u{FF1A}',
        '"' => '\u{FF02}',
        '|' => '\u{FF5C}',
        '?' => '\u{FF1F}',
        '*' => '\u{FF0A}',
        '\u{1}'..='\u{1f}' => char::from_u32(0x2400 + c as u32)?,
        _ => return None,
    })
}

fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem))
}

/// A short, fixed hash of a stored name, for names that must be told apart
pub fn short_hash(bytes: &[u8], hex_len: usize) -> String {
    hex::encode(&blake3::hash(bytes).as_bytes()[..hex_len.div_ceil(2)])[..hex_len].to_string()
}

// the name split before its extension: "a.tar.gz" is "a.tar" and ".gz";
// a name starting with its only dot has none
pub(crate) fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= 16 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

// `extra` put between the stem and the extension, the stem shortened until
// the whole fits the system
fn with_suffix(name: &str, extra: &str, sys: System) -> String {
    let (stem, ext) = split_ext(name);
    let mut stem = stem.to_string();
    loop {
        let n = format!("{stem}{extra}{ext}");
        if sys.length(&n) <= MOST || stem.is_empty() {
            return n;
        }
        stem.pop();
    }
}

/// One stored part as `sys` shows it, before clashes in its folder are
/// settled, and whether it stays read only (not UTF-8: until renamed)
pub fn shown(part: &[u8], sys: System) -> (String, bool) {
    let (mut name, read_only) = match std::str::from_utf8(part) {
        Ok(s) => (s.to_string(), false),
        Err(_) => (with_suffix(&String::from_utf8_lossy(part), &format!(" ({})", short_hash(part, 6)), sys), true),
    };
    if sys == System::Windows {
        name = name.chars().map(|c| windows_forbidden(c).unwrap_or(c)).collect();
        if name.ends_with(['.', ' ']) {
            name.push('_');
        }
        if reserved(&name) {
            let cut = name.find('.').unwrap_or(name.len());
            name.insert(cut, '_');
        }
    }
    if sys.length(&name) > MOST {
        name = with_suffix(&name, &format!(" ~{}", short_hash(part, 8)), sys);
    }
    (name, read_only)
}

/// A folder's children as `sys` shows them, in the order given: each part
/// shown, and two that the system would take for one told apart with
/// " (2)", " (3)"... The part first in stored order keeps its name, so a
/// folder settles the same on every device. `fixed` are names already
/// taken in the folder (a space's folder), which nothing else may use.
pub fn settle(shown: &[String], fixed: &[String], sys: System) -> Vec<String> {
    use std::collections::{HashMap, HashSet};
    let mut taken: HashSet<String> = fixed.iter().map(|n| sys.key(n)).collect();
    let mut first: HashMap<String, usize> = HashMap::new();
    for (i, n) in shown.iter().enumerate() {
        first.entry(sys.key(n)).or_insert(i);
    }
    // a name a fixed one holds goes to no part; the others are reserved
    // first, so a suffix never takes one
    first.retain(|k, _| !taken.contains(k));
    taken.extend(first.keys().cloned());
    let mut out = Vec::with_capacity(shown.len());
    for (i, n) in shown.iter().enumerate() {
        if first.get(&sys.key(n)) == Some(&i) {
            out.push(n.clone());
            continue;
        }
        let mut k = 2;
        let name = loop {
            let c = with_suffix(n, &format!(" ({k})"), sys);
            if taken.insert(sys.key(&c)) {
                break c;
            }
            k += 1;
        };
        out.push(name);
    }
    out
}

/// A name the system gave a new file or folder, as it is stored: taken as
/// typed, refused when it is not a part the drive may show
pub fn stored_from_new(local: &str) -> Result<String, String> {
    if part_ok(local.as_bytes()) {
        Ok(local.to_string())
    } else {
        Err(format!("not a usable name: {local:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // NTFS compares names by one capital per character (its upcase table,
    // Unicode's simple mappings): never a mapping that grows
    #[test]
    fn threat_hostile_names_windows_compares_as_ntfs() {
        let w = |a: &str, b: &str| System::Windows.key(a) == System::Windows.key(b);
        assert!(w("\u{1C5}", "\u{1C4}"), "Dž and DŽ are one name");
        assert!(w("\u{3C3}", "\u{3A3}") && w("\u{3C2}", "\u{3A3}") && w("\u{3C3}", "\u{3C2}"), "σ, ς and Σ are one name");
        assert!(!w("\u{DF}", "\u{1E9E}") && !w("\u{DF}", "SS"), "ß has no simple capital: it stays itself");
        assert!(!w("\u{FB01}", "FI") && !w("\u{149}", "\u{2BC}N") && !w("\u{1F0}", "J\u{30C}"), "no mapping that grows");
        assert!(!w("\u{130}", "i\u{307}") && !w("\u{130}", "I") && w("\u{130}", "\u{130}"));
        assert!(w("Report.PDF", "report.pdf"));
        assert!(w("\u{1FB3}", "\u{1FBC}") && w("\u{1F80}", "\u{1F88}") && w("\u{1FF3}", "\u{1FFC}"), "ᾳ and ᾼ are one name");
        assert!(!w("\u{1FB3}", "\u{391}\u{399}"));
    }

    #[test]
    fn windows_forbidden_and_reserved() {
        let w = |s: &str| shown(s.as_bytes(), System::Windows).0;
        assert_eq!(w("a<b>c:d"), "a\u{FF1C}b\u{FF1E}c\u{FF1A}d");
        assert_eq!(w("what?.txt"), "what\u{FF1F}.txt");
        assert_eq!(w("report."), "report._");
        assert_eq!(w("trail "), "trail _");
        assert_eq!(w("CON"), "CON_");
        assert_eq!(w("con.txt"), "con_.txt");
        assert_eq!(w("lpt9.tar.gz"), "lpt9_.tar.gz");
        assert_eq!(w("CONSOLE"), "CONSOLE");
        assert_eq!(w("tab\there"), "tab\u{2409}here");
        assert_eq!(shown(b"a:b", System::Linux).0, "a:b");
        for s in ["a<b", "report.", "CON", "con.txt", "x\u{1}"] {
            assert!(System::Windows.allows(&w(s)), "{s}");
            assert!(!System::Windows.allows(s), "{s}");
        }
    }

    #[test]
    fn long_names_shortened_with_a_hash() {
        let long = format!("{}.pdf", "é".repeat(200));
        let w = shown(long.as_bytes(), System::Windows).0;
        assert_eq!(w, long, "200 UTF-16 units fit Windows");
        let l = shown(long.as_bytes(), System::Linux).0;
        assert!(l.len() <= 255 && l.ends_with(".pdf") && l.contains(" ~"), "{l}");
        let other = format!("{}x.pdf", "é".repeat(200));
        assert_ne!(shown(other.as_bytes(), System::Linux).0, l);
    }

    #[test]
    fn not_utf8_is_marked_and_read_only() {
        let (n, ro) = shown(b"caf\xe9.txt", System::Linux);
        assert!(ro && n.contains('\u{FFFD}') && n.ends_with(".txt"), "{n}");
        assert_ne!(shown(b"caf\xe8.txt", System::Linux).0, n);
    }

    #[test]
    fn case_clashes_settle_in_stored_order() {
        let names: Vec<String> = ["Report.pdf", "report.pdf", "report (2).pdf"].map(String::from).to_vec();
        let w = settle(&names, &[], System::Windows);
        assert_eq!(w, ["Report.pdf", "report (3).pdf", "report (2).pdf"]);
        assert_eq!(settle(&names, &[], System::Linux), names);
        let fixed = vec!["Acme".to_string()];
        assert_eq!(settle(&["acme".into()], &fixed, System::MacOs), ["acme (2)"]);
    }

    #[test]
    fn climbing_parts_refused() {
        for bad in [&b""[..], b".", b"..", b"a\\b", b"a\0", b"a/b"] {
            assert!(!part_ok(bad), "{bad:?}");
        }
        for bad in [&b"../x"[..], b"a//b", b"/a", b"a/", b"a/./b", b"a\\..\\b"] {
            assert!(!path_ok(bad), "{bad:?}");
        }
        assert!(path_ok(b"a/b c/d.txt"));
        assert!(stored_from_new("..").is_err() && stored_from_new("a\\b").is_err());
        assert_eq!(stored_from_new("x.txt").unwrap(), "x.txt");
    }
}
