//! Text as tags carry it, and the plain form names are compared in
//! (grouping, matching). Nothing here panics on any bytes.

/// The longest text value kept from a tag, in bytes; longer is cut at a
/// character boundary.
pub const MAX_TEXT: usize = 4096;

pub fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

pub fn utf8(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// UTF-16 with a byte-order mark (big-endian without one, as ID3 says).
pub fn utf16_bom(b: &[u8]) -> String {
    match b {
        [0xff, 0xfe, rest @ ..] => utf16(rest, false),
        [0xfe, 0xff, rest @ ..] => utf16(rest, true),
        _ => utf16(b, true),
    }
}

pub fn utf16(b: &[u8], big: bool) -> String {
    let units = b.chunks_exact(2).map(|p| if big { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) });
    char::decode_utf16(units).map(|r| r.unwrap_or('\u{fffd}')).collect()
}

/// Cut to `max` bytes at a character boundary, without control characters
/// other than tab and newline.
pub fn cap(s: &str, max: usize) -> String {
    let s: String = s.chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').collect();
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// The value with surrounding space and NULs taken off, cut to
/// `MAX_TEXT`; empty is none.
pub fn clean(s: &str) -> Option<String> {
    clean_to(s, MAX_TEXT)
}

/// As `clean`, cut to `max` bytes (lyrics).
pub fn clean_to(s: &str, max: usize) -> Option<String> {
    let t = cap(s.trim_matches(|c: char| c == '\0' || c.is_whitespace()), max);
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// A Latin letter with its accent taken off, for comparing names typed
/// with and without them ("Björk", "Bjork"). Other scripts stay as they are.
fn fold(c: char) -> &'static str {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ğ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
        'ł' | 'ľ' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'œ' => "oe",
        'ř' => "r",
        'ś' | 'š' | 'ş' => "s",
        'ß' => "ss",
        'ť' | 'ţ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'þ' => "th",
        _ => "",
    }
}

/// The plain form two names are compared in: lower case, accents off,
/// "&" as "and", every run of punctuation and space one space.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = true;
    for c in s.chars().flat_map(char::to_lowercase) {
        let f = fold(c);
        if !f.is_empty() {
            out.push_str(f);
            space = false;
        } else if c == '&' || c == '+' {
            if !space {
                out.push(' ');
            }
            out.push_str("and ");
            space = true;
        } else if c.is_alphanumeric() {
            out.push(c);
            space = false;
        } else if c == '\'' || c == '’' {
            // "Don't" and "Dont" are one name
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim_end().to_string()
}

/// A title without what versions add to it: "(Remastered 2011)",
/// "- Live", "[Deluxe Edition]", "feat. Someone". For matching only; the
/// title kept is never changed.
pub fn bare_title(s: &str) -> String {
    const VERSION: [&str; 8] = ["remaster", "live", "mono", "stereo", "version", "edit", "deluxe", "bonus"];
    let mut t = String::new();
    let mut depth = 0usize;
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => t.push(c),
            _ => {}
        }
    }
    if let Some(i) = t.find(" - ") {
        let tail = t[i..].to_lowercase();
        if i > 0 && VERSION.iter().any(|w| tail.contains(w)) {
            t.truncate(i);
        }
    }
    let p = plain(&t);
    let mut words: Vec<&str> = Vec::new();
    for w in p.split(' ') {
        if matches!(w, "feat" | "ft" | "featuring") && !words.is_empty() {
            break;
        }
        words.push(w);
    }
    words.join(" ")
}

/// Standard base64 (with or without padding); none if anything else is in it.
pub fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The edit distance between two strings, by characters, each cut to 256
/// characters so a long pair stays cheap.
pub fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().take(256).collect();
    let b: Vec<char> = b.chars().take(256).collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// How alike two plain strings are, 0 to 1000.
pub fn likeness(a: &str, b: &str) -> u32 {
    let n = a.chars().count().max(b.chars().count()).min(256);
    if n == 0 {
        return 1000;
    }
    let d = distance(a, b).min(n);
    ((n - d) * 1000 / n) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_names() {
        assert_eq!(plain("Björk"), "bjork");
        assert_eq!(plain("  Simon & Garfunkel "), "simon and garfunkel");
        assert_eq!(plain("AC/DC"), "ac dc");
        assert_eq!(plain("Don't Stop Me Now"), "dont stop me now");
        assert_eq!(plain("Sigur Rós"), "sigur ros");
        assert_eq!(plain("坂本龍一"), "坂本龍一");
    }

    #[test]
    fn bare_titles() {
        assert_eq!(bare_title("Here Comes the Sun (Remastered 2009)"), "here comes the sun");
        assert_eq!(bare_title("Song - Live"), "song");
        assert_eq!(bare_title("Song feat. Someone"), "song");
        assert_eq!(bare_title("Song [Deluxe Edition] - Remastered 2011"), "song");
        assert_eq!(bare_title("Live and Let Die"), "live and let die");
    }

    #[test]
    fn base64_decodes() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVsbG8").unwrap(), b"hello");
        assert!(base64("a*b").is_none());
    }

    #[test]
    fn utf16_both_orders() {
        assert_eq!(utf16_bom(&[0xff, 0xfe, b'h', 0, b'i', 0]), "hi");
        assert_eq!(utf16_bom(&[0xfe, 0xff, 0, b'h', 0, b'i']), "hi");
        assert_eq!(utf16_bom(&[0xfe]), "");
    }

    #[test]
    fn likeness_bounds() {
        assert_eq!(likeness("abc", "abc"), 1000);
        assert_eq!(likeness("", ""), 1000);
        assert_eq!(likeness("abc", "xyz"), 0);
        assert!(likeness("yesterday", "yesterdy") > 850);
    }
}
