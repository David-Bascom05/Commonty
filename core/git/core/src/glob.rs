// The patterns rules match names with, as GitHub's rulesets have them
// (fnmatch): `*` any run of bytes but `/`, `**` any run at all, `?` one byte
// but `/`, anything else itself. No classes, no escapes. Worked out as a
// table, row by row, so no pattern can make it slow: at most
// pattern × name steps.

pub fn matches(pat: &[u8], s: &[u8]) -> bool {
    let n = s.len();
    // row[j]: the pattern so far matches s[..j]
    let mut row = vec![false; n + 1];
    row[0] = true;
    let mut p = 0;
    while p < pat.len() {
        let mut next = vec![false; n + 1];
        if pat[p] == b'*' {
            let double = p + 1 < pat.len() && pat[p + 1] == b'*';
            let mut j = 0;
            let mut reach = false;
            while j <= n {
                // a star takes s[..j] once some earlier j' matched and
                // nothing between is a '/' (unless double)
                if row[j] {
                    reach = true;
                }
                next[j] = reach;
                if j < n && s[j] == b'/' && !double {
                    reach = false;
                }
                j += 1;
            }
            p += if double { 2 } else { 1 };
        } else {
            let mut j = 0;
            while j < n {
                if row[j] && (pat[p] == s[j] || (pat[p] == b'?' && s[j] != b'/')) {
                    next[j + 1] = true;
                }
                j += 1;
            }
            p += 1;
        }
        row = next;
    }
    row[n]
}

// A name as rules compare it, so a file cannot slip past a rule by being
// spelled differently from how the rule spells it but read as the same by
// a person or by a case-insensitive file system: ASCII lowercased; fullwidth
// forms, and Cyrillic and Greek letters that look like Latin ones, as those;
// characters that show as nothing (zero-width, soft hyphen, bidi marks)
// dropped; slash and dot lookalikes as '/' and '.'; empty and "." segments
// dropped; each segment's trailing dots and spaces dropped (Windows does), and
// everything from a ':' in a segment (an NTFS stream) dropped.
pub fn fold(name: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(name);
    let mut flat = String::new();
    for c in text.chars() {
        let c = look_alike(c);
        if c != '\0' {
            flat.push(c.to_ascii_lowercase());
        }
    }
    let mut out: Vec<u8> = Vec::new();
    for seg in flat.split('/') {
        let seg = seg.split(':').next().unwrap_or("");
        let seg = seg.trim_end_matches(['.', ' ']);
        if seg.is_empty() || seg == "." {
            continue;
        }
        if !out.is_empty() {
            out.push(b'/');
        }
        out.extend_from_slice(seg.as_bytes());
    }
    out
}

// '\0' for a character that shows as nothing
fn look_alike(c: char) -> char {
    let u = c as u32;
    // fullwidth ASCII
    if (0xff01..=0xff5e).contains(&u) {
        return char::from_u32(u - 0xff01 + 0x21).unwrap_or(c);
    }
    match c {
        '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => '\0',
        '\u{2215}' | '\u{2044}' | '\u{29f8}' | '\u{1735}' | '\u{3033}' => '/',
        '\u{2024}' | '\u{ff0e}' | '\u{3002}' | '\u{fe52}' | '\u{0701}' | '\u{0702}' | '\u{a4f8}' => '.',
        'а' | 'А' | 'α' | 'Α' => 'a',
        'в' | 'В' | 'β' | 'Β' => 'b',
        'с' | 'С' | 'ϲ' | 'Ϲ' => 'c',
        'ԁ' => 'd',
        'е' | 'Е' | 'ε' | 'Ε' => 'e',
        'һ' | 'Н' | 'Η' => 'h',
        'і' | 'І' | 'ι' | 'Ι' | 'ӏ' => 'i',
        'ј' | 'Ј' => 'j',
        'к' | 'К' | 'κ' | 'Κ' => 'k',
        'м' | 'М' | 'Μ' => 'm',
        'п' | 'Ν' => 'n',
        'о' | 'О' | 'ο' | 'Ο' | 'σ' => 'o',
        'р' | 'Р' | 'ρ' | 'Ρ' => 'p',
        'ԛ' => 'q',
        'ѕ' | 'Ѕ' => 's',
        'т' | 'Т' | 'τ' | 'Τ' => 't',
        'υ' | 'ս' => 'u',
        'ѵ' | 'ν' => 'v',
        'ԝ' | 'ѡ' => 'w',
        'х' | 'Х' | 'χ' | 'Χ' => 'x',
        'у' | 'У' | 'γ' | 'Υ' => 'y',
        'ᴢ' | 'Ζ' => 'z',
        _ => c,
    }
}
