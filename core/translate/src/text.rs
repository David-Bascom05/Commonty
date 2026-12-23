//! Translation is committed and measured in units: a word in Latin script,
//! a character in Chinese. Punctuation stays with the unit before it.

use crate::Lang;

pub fn is_han(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
}

/// CJK punctuation and fullwidth forms, which need no spaces around them
fn is_wide_punct(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x303F | 0xFF00..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65)
}

fn is_punct(c: char) -> bool {
    is_wide_punct(c) || matches!(c, '.' | ',' | '!' | '?' | ';' | ':' | '"' | ')' | ']' | '}' | '%' | '…')
}

/// The units of `s`. Joined in order they are `s` again, apart from leading
/// white space: each unit carries the white space before it.
pub fn units(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut space = String::new();
    let mut in_word = false;
    for c in s.chars() {
        if c.is_whitespace() {
            space.push(c);
            in_word = false;
        } else if is_han(c) {
            out.push(std::mem::take(&mut space) + &c.to_string());
            in_word = false;
        } else if in_word || (is_punct(c) && space.is_empty() && !out.is_empty()) {
            // the rest of a word, or punctuation on the unit before
            if let Some(last) = out.last_mut() {
                last.push(c);
            }
        } else {
            out.push(std::mem::take(&mut space) + &c.to_string());
            in_word = true;
        }
    }
    if out.first().is_some_and(|u| u.starts_with(char::is_whitespace)) {
        out[0] = out[0].trim_start().to_string();
    }
    out
}

/// A unit as compared between two hypotheses: case and punctuation may
/// change as more is heard without the word changing
pub fn key(unit: &str) -> String {
    unit.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub fn ends_sentence(s: &str) -> bool {
    s.trim_end().ends_with(['.', '!', '?', '。', '！', '？'])
}

pub fn ends_clause(s: &str) -> bool {
    ends_sentence(s) || s.trim_end().ends_with([',', ';', ':', '，', '、', '；', '：'])
}

/// The language of a piece of text, between the two of step one
pub fn detect(s: &str) -> Lang {
    let han = s.chars().filter(|&c| is_han(c)).count();
    let latin_words = s.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty()).count();
    if han > latin_words {
        Lang::Zh
    } else {
        Lang::En
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_characters() {
        assert_eq!(units("Hello, world. 25%"), ["Hello,", " world.", " 25%"]);
        assert_eq!(units("我们在 Commonty 见。"), ["我", "们", "在", " Commonty", " 见。"]);
    }

    #[test]
    fn units_join_back() {
        for s in ["It's 9 o'clock — fine.", "他说：“好的”。OK?", "a  b\nc", ""] {
            assert_eq!(units(s).concat(), s);
        }
    }

    #[test]
    fn a_name_does_not_change_the_language() {
        assert_eq!(detect("我们在 Commonty 见"), Lang::Zh);
        assert_eq!(detect("Meet me at 王府井 tomorrow morning"), Lang::En);
    }
}
