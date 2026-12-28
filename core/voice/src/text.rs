//! Words for comparing texts: Latin-script words, and each CJK character
//! on its own (Chinese is not written with spaces).

pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F
        | 0x3040..=0x30FF | 0xAC00..=0xD7AF)
}

pub fn is_cjk_punct(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x303F | 0xFF00..=0xFF65)
}

/// Lower-cased words without punctuation; CJK characters one by one.
pub fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if is_cjk(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(c.to_string());
        } else if c.is_alphanumeric() || c == '\'' {
            cur.extend(c.to_lowercase());
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Length of the longest common subsequence of two token lists.
pub fn lcs(a: &[String], b: &[String]) -> usize {
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let mut prev = vec![0usize; b.len() + 1];
    let mut cur = vec![0usize; b.len() + 1];
    for x in a {
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = if x == y { prev[j] + 1 } else { cur[j].max(prev[j + 1]) };
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Edit distance in characters.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// American Soundex of the ASCII letters (other characters ignored).
pub fn soundex(s: &str) -> Option<String> {
    let letters: Vec<char> = s.chars().filter(|c| c.is_ascii_alphabetic()).map(|c| c.to_ascii_lowercase()).collect();
    let first = *letters.first()?;
    let code = |c: char| match c {
        'b' | 'f' | 'p' | 'v' => '1',
        'c' | 'g' | 'j' | 'k' | 'q' | 's' | 'x' | 'z' => '2',
        'd' | 't' => '3',
        'l' => '4',
        'm' | 'n' => '5',
        'r' => '6',
        'h' | 'w' => '-',
        _ => '0',
    };
    let mut out = String::new();
    out.push(first.to_ascii_uppercase());
    let mut last = code(first);
    for &c in &letters[1..] {
        let k = code(c);
        if k == '-' {
            continue;
        }
        if k != '0' && k != last {
            out.push(k);
            if out.len() == 4 {
                break;
            }
        }
        last = k;
    }
    while out.len() < 4 {
        out.push('0');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_split_cjk_by_character() {
        assert_eq!(tokens("Review 一下 Commonty's design!"), vec!["review", "一", "下", "commonty's", "design"]);
    }

    #[test]
    fn soundex_matches_reference() {
        assert_eq!(soundex("Robert").unwrap(), "R163");
        assert_eq!(soundex("Rupert").unwrap(), "R163");
        assert_eq!(soundex("Ashcraft").unwrap(), "A261");
        assert_eq!(soundex("Tymczak").unwrap(), "T522");
        assert_eq!(soundex("commontea"), soundex("Commonty"));
    }

    #[test]
    fn lcs_and_levenshtein() {
        let t = |s: &str| tokens(s);
        assert_eq!(lcs(&t("a b c d"), &t("a c d e")), 3);
        assert_eq!(levenshtein("kitten", "sitting"), 3);
    }
}

/// Whether this is Chinese speech: the recogniser said so, or most of its letters are Han characters.
pub fn is_chinese(lang: Option<&str>, text: &str) -> bool {
    if matches!(lang, Some("zh" | "yue")) {
        return true;
    }
    let (mut han, mut letters) = (0usize, 0usize);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        letters += 1;
        if matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0xF900..=0xFAFF) {
            han += 1;
        }
    }
    letters > 0 && han * 10 >= letters * 3
}

#[cfg(test)]
mod chinese_tests {
    use super::is_chinese;

    #[test]
    fn chinese_is_told_by_the_language_or_by_the_letters() {
        assert!(is_chinese(Some("zh"), "anything"));
        assert!(is_chinese(None, "我们明天开会 嗯 那个"));
        assert!(is_chinese(None, "我们 meet 明天开会 at three"), "mixed English and Chinese with a lot of Chinese");
        assert!(!is_chinese(Some("en"), "hello there"));
        assert!(!is_chinese(None, "a single 我 in a long English sentence about nothing at all"));
        assert!(!is_chinese(None, ""));
        assert!(!is_chinese(Some("ja"), "こんにちは"), "Japanese kana are not Han");
    }
}
