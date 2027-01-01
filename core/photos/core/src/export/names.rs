//! Names every system can write (Windows' rules are the strictest), and none
//! that leaves the folder a zip is unpacked in.
use std::collections::{HashMap, HashSet};

// of a name's bytes: with its folders and ".xmp" it stays inside what
// Windows' programs take of a path (260), unpacked in a folder of some depth
const MOST: usize = 120;

/// One file's or folder's name from any text; `else_` where nothing is left.
pub fn safe(name: &str, else_: &str) -> String {
    // its own name alone, of one that came with folders
    let last = name.rsplit(['/', '\\']).find(|p| !p.trim_matches(['.', ' ']).is_empty()).unwrap_or_default();
    let mut s: String = last.chars().filter(|c| !unseen(*c)).map(|c| if "<>:\"|?*".contains(c) { '-' } else { c }).collect();
    s = s.trim_start().trim_end_matches(['.', ' ']).to_string();
    if s.trim_matches(['.', ' ', '-']).is_empty() { s = else_.to_string(); }
    if s.len() > MOST {
        let (stem, end) = ending(&s);
        let end = if end.len() <= 16 { end } else { "" };
        s = format!("{}{end}", cut(stem, MOST - end.len()).trim_end_matches(['.', ' ']));
    }
    if reserved(&s) { s.insert(0, '_'); }
    s
}

/// An album's name as one folder's: a "/" in it is no folder of its own.
pub fn folder(name: &str, else_: &str) -> String { safe(&name.replace(['/', '\\'], "_"), else_) }

/// At most so many bytes of it, no letter cut in two.
pub fn cut(s: &str, most: usize) -> &str {
    let mut n = most.min(s.len());
    while !s.is_char_boundary(n) { n -= 1; }
    &s[..n]
}

/// "lake" and ".jpg"; a name that begins with its only dot has no ending.
pub fn ending(name: &str) -> (&str, &str) {
    match name.rfind('.') { Some(n) if n > 0 && !name[n..].contains('/') && !name[..n].ends_with('/') => name.split_at(n), _ => (name, "") }
}

// control characters, and those that turn the direction a name is read in or
// do not show: "gpj.exe" is not to look like "exe.jpg"
fn unseen(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

// a device's name to Windows, whatever follows its first dot
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|d| stem.strip_prefix(d).is_some_and(|n| matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")))
}

/// Names told apart as the strictest of the systems does: whatever the case
/// (Windows, macOS), and a letter with its accent in one piece or in two
/// (macOS), or one file would be written over another.
#[derive(Default)]
pub struct Names {
    taken: HashSet<String>,
    // the same with accents left out, and whether one there is in two pieces
    loose: HashMap<String, bool>,
    next: HashMap<String, u32>,
}

impl Names {
    /// The name, or the first free "name (2).jpg".
    pub fn apart(&mut self, name: &str) -> String {
        if self.free(name) { return self.take(name); }
        let (stem, end) = ending(name);
        let mut n = self.next.get(&name.to_lowercase()).copied().unwrap_or(2);
        let found = loop {
            let other = format!("{stem} ({n}){end}");
            n += 1;
            if self.free(&other) { break other; }
        };
        self.next.insert(name.to_lowercase(), n);
        self.take(&found)
    }
    pub fn free(&self, name: &str) -> bool {
        let (loose, pieces) = loose(name);
        !self.taken.contains(&name.to_lowercase()) && !self.loose.get(&loose).is_some_and(|had| *had || pieces)
    }
    pub fn take(&mut self, name: &str) -> String {
        self.taken.insert(name.to_lowercase());
        let (loose, pieces) = loose(name);
        *self.loose.entry(loose).or_default() |= pieces;
        name.to_string()
    }
}

// Every letter that is not plain ASCII, or that an accent follows, as one
// sign. Two names alike in this are the same only where one has a letter in
// pieces: told apart then, it may be once too often and never too seldom
fn loose(name: &str) -> (String, bool) {
    let mark = |c: char| matches!(c, '\u{300}'..='\u{36f}' | '\u{483}'..='\u{487}' | '\u{591}'..='\u{5c7}' | '\u{610}'..='\u{61a}' | '\u{64b}'..='\u{65f}' | '\u{93c}' | '\u{94d}' | '\u{e48}'..='\u{e4b}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{3099}' | '\u{309a}');
    // Korean's vowels and last consonants, which follow a first one
    let follows = |c: char| matches!(c, '\u{1160}'..='\u{11ff}');
    let (mut out, mut pieces) = (String::new(), false);
    for c in name.to_lowercase().chars() {
        if mark(c) || follows(c) { pieces = true; out.pop(); out.push('*'); } else { out.push(if c.is_ascii() { c } else { '*' }); }
    }
    (out, pieces)
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// The folder of a heading of the timeline (dates.rs), as Files shows it too:
/// "2026/12 December", and for a date known by less "1974" or "1970s".
pub fn month(heading: u32) -> String {
    match (heading / 100, heading % 100) {
        (y, 50) => format!("{y:04}s"),
        (y, m @ 1..=12) => format!("{y:04}/{m:02} {}", MONTHS[m as usize - 1]),
        (y, _) => format!("{y:04}"),
    }
}

/// The names of a photo, its edited copy and its XMP file, all free. A raw's
/// XMP is "lake.xmp", the one name Lightroom reads; any other's is
/// "lake.jpg.xmp", which a raw of the same name never takes from it.
pub fn bundle(told: &mut Names, folder: &str, name: &str, raw: bool) -> (String, String, String) {
    let (stem, end) = ending(name);
    let mut n = 1;
    loop {
        let stem = if n == 1 { format!("{folder}/{stem}") } else { format!("{folder}/{stem} ({n})") };
        let all = (format!("{stem}{end}"), format!("{stem}-edited.jpg"), if raw { format!("{stem}.xmp") } else { format!("{stem}{end}.xmp") });
        if told.free(&all.0) && told.free(&all.1) && told.free(&all.2) {
            for a in [&all.0, &all.1, &all.2] { told.take(a); }
            return all;
        }
        n += 1;
    }
}
