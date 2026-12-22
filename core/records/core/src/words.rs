//! Words for one index over every script. Spaced scripts give their words,
//! lowercased. Chinese, Japanese and Korean have no spaces and get no
//! dictionary: every pair of neighbouring characters, and the last one alone,
//! so any run of characters is found.

fn unspaced(c: char) -> bool {
    matches!(u32::from(c),
        0x3040..=0x30ff   // kana
        | 0x3400..=0x4dbf // Han, extension A
        | 0x4e00..=0x9fff // Han
        | 0xac00..=0xd7af // Hangul syllables
        | 0xf900..=0xfaff
        | 0x20000..=0x3ffff)
}

/// Calls `run` with each run of letters and digits of one script kind
fn runs(text: &str, mut run: impl FnMut(&str, bool)) {
    let mut start = None;
    for (i, c) in text.char_indices() {
        let kind = (c.is_alphanumeric()).then(|| unspaced(c));
        if let Some((from, was)) = start {
            if kind != Some(was) {
                run(&text[from..i], was);
                start = None;
            }
        }
        if start.is_none() {
            start = kind.map(|k| (i, k));
        }
    }
    if let Some((from, was)) = start {
        run(&text[from..], was);
    }
}

/// The words to file `text` under
pub fn index(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    runs(text, |run, unspaced| {
        if !unspaced {
            out.push(run.to_lowercase());
            return;
        }
        let chars: Vec<char> = run.chars().collect();
        out.extend(chars.windows(2).map(|w| w.iter().collect::<String>()));
        out.extend(chars.last().map(char::to_string));
    });
    out.sort_unstable();
    out.dedup();
    out
}

/// What a search looks for: each must begin a filed word
pub fn query(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    runs(text, |run, unspaced| {
        let chars: Vec<char> = run.chars().collect();
        if !unspaced {
            out.push(run.to_lowercase());
        } else if chars.len() == 1 {
            out.push(run.to_string());
        } else {
            out.extend(chars.windows(2).map(|w| w.iter().collect::<String>()));
        }
    });
    out
}
