//! Names in order. The window has the rules of each language; this order is for
//! a list read a part at a time: accents and case do not count, numbers and
//! signs come last, and the same names stand in the same order on every device
use crate::{Kind, Person};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Given,
    Family,
}

// a letter of the Latin script with marks, and what it is filed under
const LATIN: &[(&str, &str)] = &[
    ("a", "àáâãäåāăąǎạảấầẩẫậắằẳẵặ"),
    ("ae", "æ"),
    ("c", "çćĉċč"),
    ("d", "ďđð"),
    ("e", "èéêëēĕėęěẹẻẽếềểễệ"),
    ("g", "ĝğġģǧ"),
    ("h", "ĥħ"),
    ("i", "ìíîïĩīĭįıǐỉị"),
    ("j", "ĵ"),
    ("k", "ķ"),
    ("l", "ĺļľŀł"),
    ("n", "ñńņňŋ"),
    ("o", "òóôõöøōŏőơǒọỏốồổỗộớờởỡợ"),
    ("oe", "œ"),
    ("r", "ŕŗř"),
    ("s", "śŝşšș"),
    ("ss", "ß"),
    ("t", "ţťŧț"),
    ("th", "þ"),
    ("u", "ùúûüũūŭůűųưǔụủứừửữự"),
    ("w", "ŵẁẃẅ"),
    ("y", "ýÿŷỳỵỷỹ"),
    ("z", "źżž"),
];

/// Lowercase words without accents, one space between them
pub(crate) fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' | '\'' | '\u{2019}' => {}
            c if c.is_ascii_alphanumeric() => out.push(c),
            c if !c.is_alphanumeric() => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => match LATIN.iter().find(|(_, marked)| marked.contains(c)) {
                Some((plain, _)) => out.push_str(plain),
                None => out.push(c),
            },
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// What a list is ordered by, compared as text
pub fn sort_key(p: &Person, by: By) -> String {
    let (first, then) = match by {
        By::Given => (&p.given, &p.family),
        By::Family => (&p.family, &p.given),
    };
    let mut key = fold(&format!("{first} {then}"));
    if key.is_empty() {
        key = fold(&p.name);
    }
    if key.is_empty() {
        key = fold(&p.org);
    }
    if key.is_empty() {
        key = fold(p.ways.iter().find(|w| w.kind == Kind::Email).or(p.ways.first()).map_or("", |w| &w.value));
    }
    // letters first, then what begins with a number, then what has neither
    let rank = match key.chars().next() {
        Some(c) if c.is_numeric() => '1',
        Some(_) => '0',
        None => '2',
    };
    format!("{rank}{key}")
}

/// The places of `people` in order
pub fn sorted(people: &[Person], by: By) -> Vec<usize> {
    let mut keys: Vec<(String, &str, usize)> = people.iter().enumerate().map(|(i, p)| (sort_key(p, by), p.name.as_str(), i)).collect();
    keys.sort_unstable();
    keys.into_iter().map(|(_, _, i)| i).collect()
}
