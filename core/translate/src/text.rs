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

/// The most bytes of a piece: with the longest answer to it, what the
/// translator's memory holds
const BYTES: usize = 600;
/// The most units of a piece, as of a spoken line
const UNITS: usize = 48;
/// A sentence's end after so many ends the piece: a change while typing waits
/// for the piece in work, and shorter ones ("Dr.") are kept with the next
const FEW: usize = 12;

/// Written text in the pieces it is translated in: whole sentences, where they
/// fit, of one line of it. Each with the white space before it
pub fn pieces(s: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = s;
    loop {
        let text = rest.trim_start();
        if text.is_empty() {
            return out;
        }
        let gap = &rest[..rest.len() - text.len()];
        let line = text.lines().next().unwrap_or_default().trim_end();
        let end = piece(line);
        out.push((gap, &text[..end]));
        rest = &text[end..];
    }
}

/// How much of a line, which begins with a word, is its first piece
fn piece(line: &str) -> usize {
    let (mut sentence, mut clause, mut word) = (0, 0, 0);
    let (mut size, mut in_word, mut over) = (0, false, false);
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        // counted as a talk's: a word, or a character where words have no spaces
        if unspaced(c) {
            size += 1;
            in_word = false;
        } else if c.is_whitespace() {
            in_word = false;
        } else if !in_word {
            size += 1;
            in_word = true;
        }
        let end = at + c.len_utf8();
        if size > UNITS || end > BYTES {
            let cut = [sentence, clause, word, at].into_iter().find(|&n| n > 0);
            return cut.unwrap_or(end);
        }
        let stop = matches!(c, '\u{0964}' | '\u{104B}' | '\u{17D4}' | '\u{06D4}' | '\u{061F}'); // other scripts' full stops
        over = stop || ends_sentence(&line[at..end]) || (over && closes(c));
        // a mark in a number, a name or an address ends nothing
        if stop || is_wide_punct(c) || chars.peek().is_none_or(|(_, next)| next.is_whitespace()) {
            word = end;
            if over {
                sentence = end;
                if size >= FEW && !chars.peek().is_some_and(|(_, next)| closes(*next)) {
                    return end;
                }
            }
            if ends_clause(&line[at..end]) {
                clause = end;
            }
        }
    }
    line.len()
}

/// Scripts written without spaces between words
fn unspaced(c: char) -> bool {
    is_han(c) || matches!(c as u32, 0x3040..=0x30FF | 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF)
}

/// Belongs to the sentence before it
fn closes(c: char) -> bool {
    matches!(c, '”' | '’' | '」' | '』' | '）' | '"' | ')' | '»' | '！' | '？' | '。' | '!' | '?' | '.')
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
    fn written_text_is_cut_between_sentences_and_nothing_is_left_out() {
        assert_eq!(pieces("  Hello. How are you?\n\n 你好。 "), [("  ", "Hello. How are you?"), ("\n\n ", "你好。")]);
        assert_eq!(pieces("Dr. Smith can see your mother on Thursday, at half past ten. Is that good?").len(), 2);
        let long = "The train leaves at nine, and we have to be there before it does. ".repeat(9);
        let cut = pieces(&long);
        assert!(cut.len() > 2 && cut.iter().all(|(_, p)| p.ends_with("does.")), "{cut:?}");
        assert_eq!(pieces("今日はとても暑いです。これから海に行きますか？はい。").iter().map(|p| p.1).collect::<Vec<_>>(), ["今日はとても暑いです。これから海に行きますか？", "はい。"]);
        assert_eq!(pieces("He said to me: “I will be there on Friday at 3.30 in the afternoon.” Then he left.")[1].1, "Then he left.");
        assert_eq!(pieces("मैं कल सुबह दस बजे तक अपने घर पर ही रहूँगा और इंतज़ार करूँगा। आप आइए।").len(), 2);
        for s in [&"ขอบคุณมากครับ".repeat(90), long.as_str(), &"word ".repeat(500), &"字".repeat(3000), &"x".repeat(5000), &"é, 🙂".repeat(700), "\r\na\r\n\r\nb\r", ""] {
            let cut = pieces(s);
            assert!(cut.iter().all(|(_, p)| !p.is_empty() && p.len() <= BYTES && units(p).len() <= UNITS));
            assert_eq!(cut.iter().map(|(gap, p)| format!("{gap}{p}")).collect::<String>(), s.trim_end());
        }
    }

    #[test]
    fn a_name_does_not_change_the_language() {
        assert_eq!(detect("我们在 Commonty 见"), Lang::Zh);
        assert_eq!(detect("Meet me at 王府井 tomorrow morning"), Lang::En);
    }
}
