//! Spoken punctuation and editing words, applied by code before any model
//! (dictation.md, Clean-up and commands): "comma", "new paragraph",
//! "scratch that", "句号", "换行".

use crate::text::is_cjk;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Piece {
    Mark(&'static str),
    Break(&'static str),
    Scratch,
}

const EN: &[(&[&str], Piece)] = &[
    (&["new", "paragraph"], Piece::Break("\n\n")),
    (&["new", "line"], Piece::Break("\n")),
    (&["question", "mark"], Piece::Mark("?")),
    (&["exclamation", "mark"], Piece::Mark("!")),
    (&["exclamation", "point"], Piece::Mark("!")),
    (&["full", "stop"], Piece::Mark(".")),
    (&["scratch", "that"], Piece::Scratch),
    (&["delete", "that"], Piece::Scratch),
    // as the recogniser writes a "scratch" it did not hear well: no words
    (&["cratch", "that"], Piece::Scratch),
    (&["gratch", "that"], Piece::Scratch),
    (&["gretch", "that"], Piece::Scratch),
    (&["comma"], Piece::Mark(",")),
    (&["period"], Piece::Mark(".")),
    (&["colon"], Piece::Mark(":")),
    (&["semicolon"], Piece::Mark(";")),
];

const ZH: &[(&str, Piece)] = &[
    ("新段落", Piece::Break("\n\n")),
    ("换行", Piece::Break("\n")),
    ("逗号", Piece::Mark("，")),
    ("句号", Piece::Mark("。")),
    ("问号", Piece::Mark("？")),
    ("感叹号", Piece::Mark("！")),
    ("冒号", Piece::Mark("：")),
    ("删掉这句", Piece::Scratch),
];

#[derive(Debug)]
enum Tok {
    Word(String),
    Piece(Piece),
}

fn lex(s: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut rest = s;
    'outer: while !rest.is_empty() {
        for (w, p) in ZH {
            if let Some(r) = rest.strip_prefix(w) {
                out.push(Tok::Piece(*p));
                rest = r;
                continue 'outer;
            }
        }
        let c = rest.chars().next().unwrap();
        if c.is_whitespace() {
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if is_cjk(c) {
            out.push(Tok::Word(c.to_string()));
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let end = rest.find(|ch: char| ch.is_whitespace() || is_cjk(ch)).unwrap_or(rest.len());
        let word = &rest[..end];
        // a ZH command may follow directly after a Latin word
        out.push(Tok::Word(word.to_string()));
        rest = &rest[end..];
    }
    // English commands span words; the recogniser may have added its own
    // punctuation to them ("comma," "Period.")
    let bare = |t: &Tok| match t {
        Tok::Word(w) => Some(w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()),
        _ => None,
    };
    let mut merged = Vec::new();
    let mut i = 0;
    'words: while i < out.len() {
        for (words, p) in EN {
            if i + words.len() <= out.len() && (0..words.len()).all(|k| bare(&out[i + k]).as_deref() == Some(words[k])) {
                merged.push(Tok::Piece(*p));
                i += words.len();
                continue 'words;
            }
        }
        merged.push(std::mem::replace(&mut out[i], Tok::Word(String::new())));
        i += 1;
    }
    merged
}

/// Whether nothing was said but "scratch that": the dictation before is meant.
pub fn only_scratches(s: &str) -> bool {
    let toks = lex(s);
    toks.iter().any(|t| matches!(t, Tok::Piece(Piece::Scratch))) && toks.iter().all(|t| match t {
        Tok::Piece(p) => matches!(p, Piece::Scratch),
        Tok::Word(w) => !w.chars().any(char::is_alphanumeric),
    })
}

fn ends_sentence(s: &str) -> bool {
    s.trim_end_matches([' ', '"', '\'']).ends_with(['.', '?', '!', '。', '？', '！', '\n'])
}

/// Applies spoken punctuation, line breaks and "scratch that" to one
/// dictation's text.
pub fn apply(s: &str) -> String {
    let mut out = String::new();
    for t in lex(s) {
        match t {
            Tok::Word(w) => {
                let starts_cjk = w.chars().next().is_some_and(is_cjk);
                let last = out.chars().last();
                let after_cjk = last.is_some_and(is_cjk);
                let after_cjk_punct = last.is_some_and(crate::text::is_cjk_punct);
                if last.is_some() && last != Some('\n') && !after_cjk_punct && !(starts_cjk && after_cjk) {
                    out.push(' ');
                }
                let capital = (out.trim_end().is_empty() || ends_sentence(&out)) && w.chars().next().is_some_and(|c| c.is_lowercase());
                if capital {
                    let mut cs = w.chars();
                    let first = cs.next().unwrap();
                    out.extend(first.to_uppercase());
                    out.push_str(cs.as_str());
                } else {
                    out.push_str(&w);
                }
            }
            Tok::Piece(Piece::Mark(m)) => {
                // the recogniser's own mark before a spoken one goes
                while out.ends_with([' ', ',', '.', '，', '。']) {
                    out.pop();
                }
                out.push_str(m);
            }
            Tok::Piece(Piece::Break(b)) => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push_str(b);
            }
            Tok::Piece(Piece::Scratch) => {
                let trimmed = out.trim_end().trim_end_matches(['.', '?', '!', '。', '？', '！', ',', '，']);
                // back to where the sentence before ends, not to the dot of "Mr."
                let cut = trimmed.char_indices().rev().map(|(i, c)| i + c.len_utf8()).find(|&i| trimmed[..i].ends_with('\n') || crate::tone::ends(&trimmed[..i])).unwrap_or(0);
                out.truncate(cut);
            }
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::{apply, only_scratches};

    #[test]
    fn scratch_that_takes_the_whole_sentence_with_its_mister() {
        assert_eq!(apply("It is late. Please send it to Mr. Quilter, Cratch that. Please send it to Anna."), "It is late. Please send it to Anna.");
    }

    #[test]
    fn scratch_that_alone_means_the_dictation_before() {
        assert!(only_scratches("Scratch that.") && only_scratches("delete that") && only_scratches("删掉这句。"));
        assert!(!only_scratches("") && !only_scratches(".") && !only_scratches("Hello, scratch that.") && !only_scratches("Scratch that itch."));
    }

    #[test]
    fn english_marks_and_breaks() {
        assert_eq!(apply("hello comma world period"), "Hello, world.");
        assert_eq!(apply("is it done question mark new paragraph yes"), "Is it done?\n\nYes");
        assert_eq!(apply("dear team, comma thanks."), "Dear team, thanks.");
        assert_eq!(apply("first line new line second line"), "First line\nSecond line");
    }

    #[test]
    fn scratch_that_removes_the_last_sentence() {
        assert_eq!(apply("meet at three. no make it four scratch that see you then"), "Meet at three. See you then");
        assert_eq!(apply("all of this delete that"), "");
    }

    #[test]
    fn chinese_marks() {
        assert_eq!(apply("我们明天见逗号好吗问号"), "我们明天见，好吗？");
        assert_eq!(apply("第一行换行第二行"), "第一行\n第二行");
        assert_eq!(apply("今天很好。删掉这句明天见句号"), "明天见。");
    }

    #[test]
    fn mixed_scripts_keep_spacing() {
        assert_eq!(apply("我们 review 一下 storage design 句号"), "我们 review 一下 storage design。");
    }

    #[test]
    fn plain_text_is_unchanged_but_capitalised() {
        assert_eq!(apply("the comma splice is a mistake"), "The, splice is a mistake");
    }
}
