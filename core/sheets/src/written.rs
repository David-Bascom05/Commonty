//! TEXT: a number by a format, as far as it is sure to come out as Excel
//! writes it: digits, thousands, percent, days and hours. None for any other
use crate::typed;

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

pub(crate) fn by(x: f64, code: &str, from_1904: bool) -> Option<String> {
    // several parts, colours, conditions, fractions, powers of ten
    if code.is_empty() || code.contains([';', '[', '?', '*', '_', '@', '\\']) || !x.is_finite() || x.abs() >= 1e15 {
        return None;
    }
    let mut bare = String::new();
    let mut quoted = false;
    for c in code.chars() {
        if c == '"' { quoted = !quoted } else if !quoted { bare.push(c.to_ascii_lowercase()) }
    }
    if quoted {
        return None;
    }
    if bare == "general" {
        return None;
    }
    if bare.contains(['y', 'm', 'd', 'h', 's']) { day(x, code, from_1904) } else { digits(x, code, &bare) }
}

fn digits(x: f64, code: &str, bare: &str) -> Option<String> {
    let of = |c: char| matches!(c, '0' | '#' | ',' | '.');
    let (from, to) = (code.find(of)?, code.rfind(of)? + 1);
    let body = &code[from..to];
    if !body.chars().all(of) || bare.contains('e') || body.ends_with(',') {
        return None;
    }
    let (before, after) = (&code[..from], &code[to..]);
    if before.chars().chain(after.chars()).any(|c| c.is_ascii_alphanumeric() && !code.contains('"')) {
        return None;
    }
    let (whole, part) = body.split_once('.').unwrap_or((body, ""));
    if part.contains(['.', ',']) || part.trim_start_matches('0').contains('0') || whole.trim_start_matches(['#', ',']).contains('#') {
        return None;
    }
    let x = x * if bare.contains('%') { 100f64.powi(bare.matches('%').count() as i32) } else { 1.0 };
    // by its 15 digits, as Excel does: 2.675 is no less than it looks
    let s = typed::digits(x.abs());
    if s.contains(['e', 'E']) {
        return None;
    }
    let (mut left, right) = s.split_once('.').map_or((s.clone(), String::new()), |(a, b)| (a.to_string(), b.to_string()));
    let places = part.len();
    let mut right = format!("{right:0<places$}");
    if right.len() > places {
        let up = right.as_bytes()[places] >= b'5';
        right.truncate(places);
        if up {
            let mut all: Vec<u8> = left.bytes().chain(right.bytes()).collect();
            let mut i = all.len();
            loop {
                if i == 0 {
                    all.insert(0, b'1');
                    break;
                }
                i -= 1;
                if all[i] == b'9' { all[i] = b'0' } else { all[i] += 1; break }
            }
            let all = String::from_utf8(all).ok()?;
            let (a, b) = all.split_at(all.len() - places);
            (left, right) = (a.into(), b.into());
        }
    }
    let must = part.matches('0').count();
    while right.len() > must && right.ends_with('0') {
        right.pop();
    }
    let left = left.trim_start_matches('0');
    let mut left = format!("{left:0>long$}", long = whole.matches('0').count());
    if whole.contains(',') {
        let n = left.len();
        left = left.chars().enumerate().flat_map(|(i, c)| (i > 0 && (n - i) % 3 == 0).then_some(',').into_iter().chain([c])).collect();
    }
    let zero = !left.contains(|c: char| c.is_ascii_digit() && c != '0') && !right.contains(|c: char| c != '0');
    let point = if part.is_empty() && !body.contains('.') { "" } else { "." };
    let plain = |s: &str| s.replace('"', "");
    Some(format!("{}{}{left}{point}{right}{}", if x < 0.0 && !zero { "-" } else { "" }, plain(before), plain(after)))
}

fn day(x: f64, code: &str, from_1904: bool) -> Option<String> {
    if !(1.0..2_958_466.0).contains(&x) && !(0.0..1.0).contains(&x) {
        return None;
    }
    let (mut d, mut s) = (x.floor() as i64, ((x - x.floor()) * 86_400.0).round() as i64);
    if s == 86_400 {
        (d, s) = (d + 1, 0);
    }
    let low = code.to_ascii_lowercase();
    let half = low.contains("am/pm");
    let (chars, mut i, mut out): (Vec<char>, usize, String) = (code.chars().collect(), 0, String::new());
    let date = || typed::unserial(d, from_1904);
    let mut hours = false;
    while i < chars.len() {
        let c = chars[i].to_ascii_lowercase();
        let n = chars[i..].iter().take_while(|k| k.to_ascii_lowercase() == c).count();
        let two = |v: i64| if n == 1 { v.to_string() } else { format!("{v:02}") };
        match c {
            '"' => {
                let end = chars[i + 1..].iter().position(|k| *k == '"')?;
                out.extend(&chars[i + 1..i + 1 + end]);
                i += end + 2;
                continue;
            }
            'a' if half && chars[i..].iter().take(5).collect::<String>().eq_ignore_ascii_case("am/pm") => {
                out.push_str(if s < 43_200 { "AM" } else { "PM" });
                i += 5;
                continue;
            }
            'y' if n == 2 || n == 4 => out.push_str(&if n == 4 { date()?.0.to_string() } else { format!("{:02}", date()?.0 % 100) }),
            'h' if n <= 2 => out.push_str(&two(if half { (s / 3600 + 11) % 12 + 1 } else { s / 3600 })),
            's' if n <= 2 && chars.get(i + n) != Some(&'.') => out.push_str(&two(s % 60)),
            // minutes after hours or before seconds, months else
            'm' if n <= 2 && (hours || chars[i + n..].iter().find(|k| k.is_ascii_alphabetic()).is_some_and(|k| k.eq_ignore_ascii_case(&'s'))) => out.push_str(&two(s / 60 % 60)),
            'm' if n <= 4 => {
                let m = date()?.1;
                let name = MONTHS[m as usize - 1];
                out.push_str(&match n { 1 | 2 => two(m), 3 => name[..3].into(), _ => name.into() });
            }
            'd' if n <= 4 => {
                let name = DAYS[(d + if from_1904 { 1462 } else { 0 } + 5).rem_euclid(7) as usize];
                out.push_str(&match n { 1 | 2 => two(date()?.2), 3 => name[..3].into(), _ => name.into() });
            }
            ' ' | '/' | '-' | ':' | ',' | '.' => out.extend(std::iter::repeat_n(c, n)),
            _ => return None,
        }
        if c.is_ascii_alphabetic() {
            hours = c == 'h';
        }
        i += n;
    }
    Some(out)
}
