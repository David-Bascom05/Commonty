//! The words in Git and in comments (docs/design/projects.md, Integrations,
//! Git): issue keys named in a branch, commit or pull request, with Linear's
//! closing words (`fixes`, `closes`, `resolves`, `completes` and their short
//! forms) and linking words (`part of`, `refs`, `related to`); and `@account`
//! mentions in plain text descriptions and comments, until Pages' mention
//! atoms replace them. Bounded: a text is read up to `MAX_INPUT` bytes and
//! gives at most `MAX_KEYS` keys
use std::collections::BTreeMap;

pub const MAX_INPUT: usize = 64 * 1024;
pub const MAX_KEYS: usize = 50;
pub const MAX_MENTIONS: usize = 50;

/// An issue key named in a text: `ENG-42`, in any case
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Named {
    /// upper case
    pub prefix: String,
    pub number: u64,
    /// a closing word stood before it
    pub closes: bool,
}

const CLOSING: [&str; 7] = ["fixes", "fix", "closes", "close", "resolves", "resolve", "completes"];
const LINKING: [&[&str]; 3] = [&["part", "of"], &["refs"], &["related", "to"]];

fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[derive(Debug, PartialEq)]
enum Tok<'a> {
    Word(&'a str),
    Key(String, u64),
    /// anything else that ends a closing phrase: a full stop, a line
    Stop,
}

// a key: 1-6 ASCII letters or digits starting with a letter, `-`, 1-9
// digits, and no letter or digit straight after
fn key_at(b: &[u8], i: usize) -> Option<(String, u64, usize)> {
    let start = i;
    let mut j = i;
    while j < b.len() && b[j].is_ascii_alphanumeric() && j - start < 7 {
        j += 1;
    }
    let plen = j - start;
    if plen == 0 || plen > 6 || !b[start].is_ascii_alphabetic() || j >= b.len() || b[j] != b'-' {
        return None;
    }
    let ds = j + 1;
    let mut k = ds;
    while k < b.len() && b[k].is_ascii_digit() && k - ds < 10 {
        k += 1;
    }
    let dlen = k - ds;
    if dlen == 0 || dlen > 9 || (k < b.len() && b[k].is_ascii_alphanumeric()) {
        return None;
    }
    let prefix = std::str::from_utf8(&b[start..j]).ok()?.to_ascii_uppercase();
    let n: u64 = std::str::from_utf8(&b[ds..k]).ok()?.parse().ok()?;
    (n > 0).then_some((prefix, n, k))
}

fn tokens(text: &str) -> Vec<Tok<'_>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphanumeric() {
            let boundary = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
            if boundary {
                if let Some((p, n, end)) = key_at(b, i) {
                    out.push(Tok::Key(p, n));
                    i = end;
                    continue;
                }
            }
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(Tok::Word(&text[s..i]));
            continue;
        }
        if matches!(c, b'.' | b'\n' | b';' | b'!' | b'?' | b'(' | b')') {
            out.push(Tok::Stop);
        }
        // a multi-byte character, a space, a comma, a colon or `#`: nothing
        i += 1;
    }
    out
}

/// Every issue key a text names, once each, in the order first named; a key
/// named after a closing word anywhere closes
pub fn named(text: &str) -> Vec<Named> {
    let toks = tokens(cut(text, MAX_INPUT));
    let mut seen: BTreeMap<(String, u64), usize> = BTreeMap::new();
    let mut out: Vec<Named> = Vec::new();
    // while a closing or linking phrase is open: keys after it, separated by
    // commas, `and` or spaces, take its sense
    let mut closing: Option<bool> = None;
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Word(w) => {
                let lw = w.to_ascii_lowercase();
                if CLOSING.contains(&lw.as_str()) {
                    closing = Some(true);
                } else if let Some(p) = LINKING.iter().find(|p| {
                    p.iter().enumerate().all(|(k, part)| matches!(toks.get(i + k), Some(Tok::Word(x)) if x.eq_ignore_ascii_case(part)))
                }) {
                    closing = Some(false);
                    i += p.len();
                    continue;
                } else if lw != "and" && lw != "issue" && lw != "issues" {
                    closing = None;
                }
            }
            Tok::Key(p, n) => {
                let closes = closing == Some(true);
                match seen.get(&(p.clone(), *n)) {
                    Some(&at) => out[at].closes |= closes,
                    None => {
                        if out.len() >= MAX_KEYS {
                            break;
                        }
                        seen.insert((p.clone(), *n), out.len());
                        out.push(Named { prefix: p.clone(), number: *n, closes });
                    }
                }
            }
            Tok::Stop => closing = None,
        }
        i += 1;
    }
    out
}

/// The accounts a plain text mentions as `@account` (letters, digits, `.`,
/// `_` and `-`, up to 64), once each, lower case; an `@` inside a word (an
/// email address) is not a mention
pub fn mentions(text: &str) -> Vec<String> {
    let text = cut(text, crate::workspace::MAX_TEXT);
    let b = text.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < b.len() && out.len() < MAX_MENTIONS {
        if b[i] == b'@' && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'.')) {
            let s = i + 1;
            let mut j = s;
            while j < b.len() && j - s < 65 && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'.' | b'_' | b'-')) {
                j += 1;
            }
            // a trailing full stop or dash ends the sentence, not the name
            let mut e = j;
            while e > s && matches!(b[e - 1], b'.' | b'-') {
                e -= 1;
            }
            if e > s && e - s <= 64 {
                let name = text[s..e].to_ascii_lowercase();
                if !out.contains(&name) {
                    out.push(name);
                }
            }
            i = j.max(i + 1);
            continue;
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(t: &str) -> Vec<(String, u64, bool)> {
        named(t).into_iter().map(|n| (n.prefix, n.number, n.closes)).collect()
    }

    #[test]
    fn closing_and_linking_words() {
        assert_eq!(keys("Fixes ENG-42"), vec![("ENG".into(), 42, true)]);
        assert_eq!(keys("closes: eng-7, ENG-8 and ENG-9. Refs ENG-10"), vec![
            ("ENG".into(), 7, true), ("ENG".into(), 8, true), ("ENG".into(), 9, true), ("ENG".into(), 10, false)
        ]);
        assert_eq!(keys("part of HOME-3"), vec![("HOME".into(), 3, false)]);
        assert_eq!(keys("Related to ENG-1; resolve ENG-2"), vec![("ENG".into(), 1, false), ("ENG".into(), 2, true)]);
        assert_eq!(keys("Speed up the gate for ENG-5"), vec![("ENG".into(), 5, false)]);
        assert_eq!(keys("completes ENG-5 and later fixes nothing"), vec![("ENG".into(), 5, true)]);
    }

    #[test]
    fn branch_names_and_lookalikes() {
        assert_eq!(keys("eng-42-fix-the-gate"), vec![("ENG".into(), 42, false)]);
        assert!(keys("XENG42 ENG-42a ENG- -42 ENG-0 TOOLONGX-1 a_ENG-3").is_empty());
        assert_eq!(keys("ENG-1 eng-1 Eng-1"), vec![("ENG".into(), 1, false)]);
    }

    #[test]
    fn mentions_in_plain_text() {
        assert_eq!(mentions("@ann, can you and @Bob.Smith look? mail ann@x.org @ann."), vec!["ann".to_string(), "bob.smith".to_string()]);
        assert!(mentions("@ @. @-").is_empty());
    }
}
