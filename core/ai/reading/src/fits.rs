//! What a part of a text is, so that what fits it can be offered: a phone number to call, a link to open, a date for the
//! calendar. Nothing here opens anything. Guesses, made by form alone: a person decides each time

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Phone,
    Mail,
    Link,
    Address,
    Date,
    Code,
    /// a card's, an account's or another long number: to cover, not to call
    Number,
    /// of a person, as far as the words beside it say so
    Name,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fit {
    pub kind: Kind,
    /// in characters of the line
    pub from: usize,
    pub to: usize,
    /// what to call, open, write to: a number without its spaces, a link whole with its https, a date as 2026-03-14 or
    /// 2026-03-14T18:30, --03-14 where no year is said
    pub value: String,
    /// the other way to read a date such as 03/04/2026
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub or: Option<String>,
}

const ENDINGS: &str = "com org net edu gov int io app dev ai co me info biz eu uk de fr es it nl be at ch se no dk fi pl cz pt ie us ca au nz jp cn hk tw sg kr in br mx ru ua tr za shop online site store tech cloud tv fm";
const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const STREETS: &str = "street st road rd avenue ave lane ln drive dr boulevard blvd square sq court ct way place terrace highway hwy parkway close crescent quay";
const STREET_ENDS: [&str; 9] = ["straße", "strasse", "str.", "gasse", "platz", "weg", "allee", "straat", "laan"];
const CODES: [&str; 14] = ["code", "pin", "otp", "password", "passcode", "booking", "reference", "ref", "confirmation", "tracking", "验证码", "密码", "取件码", "校验码"];
const TITLES: [&str; 7] = ["mr", "mrs", "ms", "miss", "dr", "prof", "dear"];
const NAMES: [&str; 9] = ["name", "passenger", "patient", "customer", "guest", "signed", "姓名", "收件人", "联系人"];

/// What stands in one line, from its beginning to its end, none over another
pub fn fits(line: &str) -> Vec<Fit> {
    let c: Vec<char> = line.chars().collect();
    let mut out: Vec<Fit> = Vec::new();
    // what is surest first: a date is no phone number, and the number in an address is not one either
    for found in [links(&c), dates(&c), addresses(&c), codes(&c), numbers(&c), names(&c)] {
        for f in found {
            if f.from < f.to && out.iter().all(|o| f.to <= o.from || f.from >= o.to) {
                out.push(f);
            }
        }
    }
    out.sort_by_key(|f| f.from);
    out
}

fn fit(kind: Kind, from: usize, to: usize, value: impl Into<String>) -> Fit {
    Fit { kind, from, to, value: value.into(), or: None }
}

fn text(c: &[char]) -> String {
    c.iter().collect()
}

/// Runs of characters that `of` takes
fn runs(c: &[char], of: impl Fn(char) -> bool) -> Vec<(usize, usize)> {
    let (mut out, mut from) = (Vec::new(), None);
    for (i, k) in c.iter().map(|k| of(*k)).chain([false]).enumerate() {
        match (k, from) {
            (true, None) => from = Some(i),
            (false, Some(f)) => {
                out.push((f, i));
                from = None;
            }
            _ => {}
        }
    }
    out
}

fn is_host(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() > 1
        && parts.iter().all(|p| !p.is_empty() && p.len() < 64 && !p.starts_with('-') && !p.ends_with('-') && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        && parts.last().is_some_and(|e| e.len() > 1 && e.chars().all(|c| c.is_ascii_alphabetic()))
}

fn links(c: &[char]) -> Vec<Fit> {
    let mut out = Vec::new();
    // an address is written in these alone: one with other letters, which can look like another, is not offered
    for (from, mut to) in runs(c, |k| k.is_ascii_graphic() && !matches!(k, '<' | '>' | '"' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\' | '^' | '`')) {
        if [from.wrapping_sub(1), to].iter().any(|i| c.get(*i).is_some_and(|k| k.is_alphabetic() && !is_wide(*k))) {
            continue;
        }
        while to > from && matches!(c[to - 1], '.' | ',' | ';' | ':' | '!' | '?' | '\'') {
            to -= 1;
        }
        let (word, mut from) = (text(&c[from..to]), from);
        // "E-Mail:me@example.com"
        let word = match word.rsplit_once(':') {
            Some((before, after)) if after.contains('@') => {
                from += before.chars().count() + 1;
                after.to_string()
            }
            _ => word,
        };
        let low = word.to_ascii_lowercase();
        if let Some((who, host)) = low.split_once('@').filter(|_| !low.contains('/')) {
            if is_host(host) && !who.is_empty() && who.chars().all(|k| k.is_ascii_alphanumeric() || "._%+-".contains(k)) {
                out.push(fit(Kind::Mail, from, to, word.clone()));
            }
            continue;
        }
        let (scheme, rest) = match ["https://", "http://"].iter().find(|s| low.starts_with(**s)) {
            Some(s) => (*s, &word[s.len()..]),
            None => ("", &word[..]),
        };
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let name = host.split_once(':').filter(|(_, port)| !port.is_empty() && port.chars().all(|k| k.is_ascii_digit())).map_or(host, |(h, _)| h);
        let known = name.to_ascii_lowercase().rsplit('.').next().is_some_and(|e| ENDINGS.split(' ').any(|x| x == e));
        if is_host(name) && (!scheme.is_empty() || known) && name.chars().any(|k| k.is_ascii_alphabetic()) {
            out.push(fit(Kind::Link, from, to, format!("{}{rest}", if scheme.is_empty() { "https://" } else { scheme })));
        }
    }
    out
}

/// Written without spaces between words
fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// A line as numbers, words and single marks, each with where it stands
#[derive(Debug, Clone, PartialEq)]
enum Bit {
    Number(u32, usize),
    Word(String),
    Mark(char),
}

fn bits(c: &[char]) -> Vec<(Bit, usize, usize)> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i < c.len() {
        let from = i;
        let run = |i: &mut usize, of: &dyn Fn(char) -> bool| {
            while *i < c.len() && of(c[*i]) {
                *i += 1;
            }
        };
        if c[i].is_ascii_digit() {
            run(&mut i, &|k| k.is_ascii_digit());
            out.push((Bit::Number(text(&c[from..i]).parse().unwrap_or(u32::MAX), i - from), from, i));
        } else if c[i].is_alphabetic() && !is_wide(c[i]) {
            run(&mut i, &|k| k.is_alphabetic() && !is_wide(k));
            out.push((Bit::Word(text(&c[from..i]).to_lowercase()), from, i));
        } else {
            i += 1;
            if !c[from].is_whitespace() {
                out.push((Bit::Mark(c[from]), from, i));
            }
        }
    }
    out
}

fn day(y: Option<u32>, m: u32, d: u32) -> Option<String> {
    let most = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if y.is_none_or(|y| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400))) => 29,
        2 => 28,
        _ => return None,
    };
    let fits = (1..=most).contains(&d) && y.is_none_or(|y| (1800..2200).contains(&y));
    fits.then(|| y.map_or_else(|| format!("--{m:02}-{d:02}"), |y| format!("{y}-{m:02}-{d:02}")))
}

fn month(w: &str) -> Option<u32> {
    let whole = |m: &str| m == w || ((w.len() == 3 || w == "sept") && m.starts_with(w));
    MONTHS.iter().position(|m| whole(m)).map(|m| m as u32 + 1)
}

fn year(n: u32, digits: usize) -> Option<u32> {
    match digits {
        4 => Some(n),
        2 => Some(if n < 70 { 2000 + n } else { 1900 + n }),
        _ => None,
    }
}

fn dates(c: &[char]) -> Vec<Fit> {
    use Bit::{Mark, Number, Word};
    let b = bits(c);
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let kinds: Vec<&Bit> = b[i..].iter().take(6).map(|x| &x.0).collect();
        // joined to a longer number before it, this is a part of that
        let apart = i == 0 || b[i - 1].2 < b[i].1 || !matches!(b[i - 1].0, Number(..) | Mark('/' | '-' | '.' | '+') | Word(_));
        // how many bits, the date, and the other way to read it
        let found: Option<(usize, String, Option<String>)> = if !apart { None } else {
            match kinds[..] {
                [Number(y, 4), Mark(p @ ('-' | '/' | '.')), Number(m, 1 | 2), Mark(q), Number(d, 1 | 2), ..] if p == q => day(Some(*y), *m, *d).map(|d| (5, d, None)),
                [Number(y, 4), Mark('年'), Number(m, _), Mark('月'), Number(d, _), Mark('日' | '号')] => day(Some(*y), *m, *d).map(|d| (6, d, None)),
                [Number(m, _), Mark('月'), Number(d, _), Mark('日' | '号'), ..] => day(None, *m, *d).map(|d| (4, d, None)),
                [Number(a, 1 | 2), Mark(p @ ('-' | '/' | '.')), Number(s, 1 | 2), Mark(q), Number(y, n @ (2 | 4)), ..] if p == q => {
                    let y = year(*y, *n);
                    // day first; the other way where that is no date, and both said where either may be
                    let (first, other) = (day(y, *s, *a), day(y, *a, *s));
                    match (first, other) {
                        (Some(f), o) => Some((5, f.clone(), o.filter(|o| *o != f && *p == '/'))),
                        (None, Some(o)) => Some((5, o, None)),
                        _ => None,
                    }
                }
                _ => written(&kinds),
            }
        };
        let Some((n, mut value, mut or)) = found else {
            i += 1;
            continue;
        };
        let (from, mut to) = (b[i].1, b[i + n - 1].2);
        // more digits or letters right after it: no date
        if matches!(b.get(i + n), Some((Number(..) | Word(_), at, _)) if *at == to) {
            i += 1;
            continue;
        }
        i += n;
        if let Some((used, time)) = time(&b[i..]).filter(|_| b[i].1 - to <= 4) {
            to = b[i + used - 1].2;
            value = format!("{value}T{time}");
            or = or.map(|o| format!("{o}T{time}"));
            i += used;
        }
        out.push(Fit { or, ..fit(Kind::Date, from, to, value) });
    }
    out
}

/// "14 March 2026", "14th of March", "March 14, 2026"
fn written(kinds: &[&Bit]) -> Option<(usize, String, Option<String>)> {
    use Bit::{Mark, Number, Word};
    let (mut d, mut m, mut y, mut n) = (None, None, None, 0);
    for (i, b) in kinds.iter().enumerate() {
        match b {
            Number(v, 1 | 2) if d.is_none() => (d, n) = (Some(*v), i + 1),
            Number(v, 4) if d.is_some() && m.is_some() => {
                (y, n) = (Some(*v), i + 1);
                break;
            }
            Word(w) if m.is_none() && month(w).is_some() => (m, n) = (month(w), i + 1),
            Word(w) if d.is_some() && matches!(w.as_str(), "st" | "nd" | "rd" | "th" | "of") => {
                if m.is_some() {
                    n = i + 1;
                }
            }
            Mark('.' | ',') if d.is_some() || m.is_some() => {}
            _ => break,
        }
    }
    day(y.filter(|y| (1800..2200).contains(y)), m?, d?).map(|d| (n, d, None))
}

/// "18:30", "at 6.30 pm", "um 18:30"
fn time(b: &[(Bit, usize, usize)]) -> Option<(usize, String)> {
    use Bit::{Mark, Number, Word};
    let skip = b.iter().take_while(|x| matches!(&x.0, Mark(',' | '|') ) || matches!(&x.0, Word(w) if matches!(w.as_str(), "at" | "um" | "t"))).count();
    let at = &b[skip..];
    let (h, m, n) = match at.iter().take(3).map(|x| &x.0).collect::<Vec<_>>()[..] {
        [Number(h, 1 | 2), Mark(':' | '：'), Number(m, 2)] => (*h, *m, 3),
        [Number(h, 1 | 2), Word(w), ..] if w == "am" || w == "pm" => (*h, 0, 1),
        _ => return None,
    };
    let (h, n) = match at.get(n).map(|x| &x.0) {
        Some(Word(w)) if w == "pm" && (1..=12).contains(&h) => (h % 12 + 12, n + 1),
        Some(Word(w)) if w == "am" && (1..=12).contains(&h) => (h % 12, n + 1),
        _ => (h, n),
    };
    (h < 24 && m < 60).then(|| (skip + n, format!("{h:02}:{m:02}")))
}

fn words(c: &[char]) -> Vec<(String, usize, usize)> {
    runs(c, |k| k.is_alphanumeric() || matches!(k, '-' | '\'' | '.' | '’')).into_iter().map(|(a, b)| (text(&c[a..b]), a, b)).collect()
}

fn addresses(c: &[char]) -> Vec<Fit> {
    let w = words(c);
    let number = |s: &str| s.chars().next().is_some_and(|k| k.is_ascii_digit()) && s.chars().count() <= 6 && s.chars().filter(|k| k.is_alphabetic()).count() < 2;
    let whole = |from: usize, mut to: usize| {
        while to > from && matches!(c[to - 1], ' ' | ',' | '.' | ';') {
            to -= 1;
        }
        vec![fit(Kind::Address, from, to, text(&c[from..to]))]
    };
    for (i, (word, from, _)) in w.iter().enumerate() {
        let low = word.trim_end_matches('.').to_lowercase();
        // "221B Baker Street, London": a number, one to four words, and a kind of street
        if STREETS.split(' ').any(|s| s == low) {
            if let Some(k) = (i.saturating_sub(5)..i.saturating_sub(1)).rev().find(|k| number(&w[*k].0)) {
                if w[k + 1..i].iter().all(|x| x.0.chars().next().is_some_and(char::is_uppercase) || number(&x.0)) {
                    return whole(w[k].1, c.len());
                }
            }
        }
        // "Hauptstraße 12, 10115 Berlin"
        let named = STREET_ENDS.iter().any(|e| word.to_lowercase().ends_with(e));
        if named && w.get(i + 1).is_some_and(|n| number(&n.0)) {
            let first = if word.chars().next().is_some_and(char::is_lowercase) || STREET_ENDS.contains(&word.to_lowercase().as_str()) { i.saturating_sub(1) } else { i };
            return whole(w[first].1.min(*from), c.len());
        }
    }
    // 北京市朝阳区建国路93号
    for (from, to) in runs(c, |k| is_wide(k) && !matches!(k, '，' | '。' | '：' | '；' | '！' | '？') || k.is_ascii_alphanumeric() || k == '-') {
        let part = &c[from..to];
        let road = part.iter().position(|k| matches!(k, '路' | '街' | '道' | '巷' | '弄'));
        if road.is_some_and(|r| r > 1 && part[r..].iter().any(|k| matches!(k, '号' | '號')) && part[r..].iter().any(char::is_ascii_digit)) {
            return vec![fit(Kind::Address, from, to, text(part))];
        }
    }
    Vec::new()
}

fn codes(c: &[char]) -> Vec<Fit> {
    let low: Vec<char> = c.iter().map(|k| k.to_lowercase().next().unwrap_or(*k)).collect();
    let mut out = Vec::new();
    for (from, to) in runs(c, |k| k.is_ascii_alphanumeric() || k == '-') {
        let code = text(&c[from..to]);
        let digits = code.chars().filter(char::is_ascii_digit).count();
        if !(4..=24).contains(&code.len()) || digits < 2 {
            continue;
        }
        // one of the words that say so, at most three words before it
        let before = text(&low[from.saturating_sub(40)..from]);
        let near: Vec<&str> = before.split(|k: char| !k.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        if near.iter().rev().take(3).any(|w| CODES.iter().any(|k| if k.is_ascii() { w == k } else { w.contains(k) })) {
            out.push(fit(Kind::Code, from, to, code));
        }
    }
    out
}

/// A card's own check (ISO/IEC 7812)
fn is_card(d: &[u32]) -> bool {
    (13..=19).contains(&d.len()) && d.iter().rev().enumerate().map(|(i, n)| if i % 2 == 1 { (n * 2) / 10 + (n * 2) % 10 } else { *n }).sum::<u32>().is_multiple_of(10)
}

fn numbers(c: &[char]) -> Vec<Fit> {
    let mut out = Vec::new();
    // an account (IBAN): two letters, two digits, and groups of letters and digits
    for (from, to) in runs(c, |k| k.is_ascii_uppercase() || k.is_ascii_digit() || k == ' ') {
        // a word in capitals before it ("IBAN") is not part of it: it begins with the first group of two letters and two digits
        let start = (from..to.saturating_sub(4)).find(|i| (*i == from || c[i - 1] == ' ') && c[*i..i + 2].iter().all(char::is_ascii_uppercase) && c[i + 2..i + 4].iter().all(char::is_ascii_digit));
        let (from, to) = (start.unwrap_or(to), to - c[from..to].iter().rev().take_while(|k| **k == ' ').count());
        let all: Vec<char> = c[from.min(to)..to].iter().copied().filter(|k| *k != ' ').collect();
        if (15..=34).contains(&all.len()) && all[..2].iter().all(char::is_ascii_uppercase) && all[2..4].iter().all(char::is_ascii_digit) {
            let turned = all[4..].iter().chain(&all[..4]);
            let rest = turned.fold(0u64, |n, k| k.to_digit(36).map_or(n, |d| (if d > 9 { n * 100 } else { n * 10 } + u64::from(d)) % 97));
            if rest == 1 {
                out.push(fit(Kind::Number, from, to, text(&all)));
            }
        }
    }
    for (mut from, mut to) in runs(c, |k| k.is_ascii_digit() || matches!(k, '+' | '(' | ')' | '-' | ' ' | '.' | '/' | '–' | '\u{a0}')) {
        while from < to && !(c[from].is_ascii_digit() || matches!(c[from], '+' | '(')) {
            from += 1;
        }
        while to > from && !c[to - 1].is_ascii_digit() {
            to -= 1;
        }
        let letter = |i: usize| c.get(i).is_some_and(|k| k.is_alphabetic() && !is_wide(*k));
        if from == to || letter(to) || (from > 0 && letter(from - 1)) {
            continue;
        }
        let part = &c[from..to];
        let d: Vec<u32> = part.iter().filter_map(|k| k.to_digit(10)).collect();
        let digits = text(&part.iter().copied().filter(char::is_ascii_digit).collect::<Vec<_>>());
        let plus = part[0] == '+';
        let groups = runs(part, |k| k.is_ascii_digit());
        // "1.299" and "12 500.00" are amounts
        let amount = from > 0 && matches!(c[from - 1], '$' | '€' | '£' | '¥' | '￥') || c.get(to).is_some_and(|k| matches!(k, '%' | '€' | '元')) || (!plus && digits.len() < 7);
        let chinese = d.len() == 11 && digits.starts_with('1') && d[1] > 2;
        let parted = groups.len() > 1 && groups.iter().all(|(a, b)| b - a <= 8);
        let phone = (8..=15).contains(&d.len()) && plus || (7..=13).contains(&d.len()) && (chinese || parted && (d[0] == 0 || part[0] == '(' || groups.iter().map(|(a, b)| b - a).eq([3, 3, 4]))) || (9..=11).contains(&d.len()) && d[0] == 0;
        if is_card(&d) && !plus {
            out.push(fit(Kind::Number, from, to, digits));
        } else if phone && !amount {
            out.push(fit(Kind::Phone, from, to, if plus { format!("+{digits}") } else { digits }));
        } else {
            // each long number by itself
            out.extend(groups.iter().filter(|(a, b)| b - a >= 6).map(|(a, b)| fit(Kind::Number, from + a, from + b, text(&part[*a..*b]))));
        }
    }
    out
}

fn names(c: &[char]) -> Vec<Fit> {
    let w = words(c);
    let mut out = Vec::new();
    for (i, (word, _, end)) in w.iter().enumerate() {
        let low = word.trim_end_matches('.').to_lowercase();
        let said = NAMES.contains(&low.as_str()) && c[*end..].iter().find(|k| **k != ' ').is_some_and(|k| matches!(k, ':' | '：'));
        if !said && !TITLES.contains(&low.as_str()) {
            continue;
        }
        let like = |x: &&(String, usize, usize)| x.0.chars().next().is_some_and(|k| k.is_uppercase() || (said && is_wide(k))) && !x.0.chars().any(|k| k.is_ascii_digit());
        let named: Vec<_> = w[i + 1..].iter().take_while(like).filter(|x| !TITLES.contains(&x.0.trim_end_matches('.').to_lowercase().as_str())).take(4).collect();
        if let (Some(a), Some(b)) = (named.first(), named.last()) {
            out.push(fit(Kind::Name, a.1, b.2, text(&c[a.1..b.2])));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::*;

    fn said(line: &str) -> Vec<(Kind, String)> {
        let c: Vec<char> = line.chars().collect();
        fits(line).into_iter().map(|f| { assert!(f.from < f.to && f.to <= c.len()); (f.kind, f.value) }).collect()
    }

    fn one(line: &str, kind: Kind, value: &str) {
        assert_eq!(said(line), [(kind, value.to_string())], "{line}");
    }

    #[test]
    fn numbers_to_call() {
        one("Tel. +44 20 7946 0958", Phone, "+442079460958");
        one("Call (555) 010-4477 now", Phone, "5550104477");
        one("555-010-4477", Phone, "5550104477");
        one("030 / 901820", Phone, "030901820");
        one("电话：13800138000", Phone, "13800138000");
        for none in ["Total 12 500.00", "$1,299.00", "1/2 cup", "10:30 - 18:00", "Room 204", "25 % off"] {
            assert!(said(none).iter().all(|f| f.0 != Phone), "{none}: {:?}", said(none));
        }
    }

    #[test]
    fn links_and_mail_addresses_are_whole_and_never_one_that_looks_like_another() {
        one("See www.example.org/menu?x=1.", Link, "https://www.example.org/menu?x=1");
        one("http://example.com:8080/a", Link, "http://example.com:8080/a");
        one("(example.com)", Link, "https://example.com");
        one("E-Mail:kim@example.com", Mail, "kim@example.com");
        one("write to kim.lee+shop@mail.example.co.uk, please", Mail, "kim.lee+shop@mail.example.co.uk");
        // a Cyrillic а, a name before the host, another scheme, a file's name
        for none in ["ex\u{430}mple.com", "https://example.com@evil.example", "javascript:alert(1)", "file:///etc/passwd", "photo.jpg", "e.g. this", "3.14"] {
            assert!(said(none).iter().all(|f| f.0 != Link), "{none}: {:?}", said(none));
        }
    }

    #[test]
    fn dates_with_and_without_a_time() {
        one("2026-03-14", Date, "2026-03-14");
        one("14.03.2026 18:30", Date, "2026-03-14T18:30");
        one("Saturday, 14 March 2026 at 6:30 pm", Date, "2026-03-14T18:30");
        one("March 14, 2026", Date, "2026-03-14");
        one("14th of March", Date, "--03-14");
        one("2026年3月14日", Date, "2026-03-14");
        one("3月14日 18:30", Date, "--03-14T18:30");
        one("03/14/26", Date, "2026-03-14");
        let both = &fits("03/04/2026")[0];
        assert_eq!((both.value.as_str(), both.or.as_deref()), ("2026-04-03", Some("2026-03-04")));
        for none in ["31.02.2026", "1.2.3.4", "version 10.12.2", "may 5x"] {
            assert!(said(none).iter().all(|f| f.0 != Date), "{none}: {:?}", said(none));
        }
    }

    #[test]
    fn addresses_codes_cards_accounts_and_names() {
        one("221B Baker Street, London NW1 6XE", Address, "221B Baker Street, London NW1 6XE");
        one("Hauptstraße 12, 10115 Berlin", Address, "Hauptstraße 12, 10115 Berlin");
        one("地址：北京市朝阳区建国路93号", Address, "北京市朝阳区建国路93号");
        one("Your code is 482913", Code, "482913");
        one("验证码 482913", Code, "482913");
        one("Booking reference: X7K29P", Code, "X7K29P");
        one("4111 1111 1111 1111", Number, "4111111111111111");
        one("IBAN DE89 3704 0044 0532 0130 00", Number, "DE89370400440532013000");
        one("Invoice 20260314007", Number, "20260314007");
        one("Name: Anna Example", Name, "Anna Example");
        one("Dear Mr. Lee,", Name, "Lee");
        one("姓名：王小明", Name, "王小明");
        assert!(said("Fresh bread every day").is_empty() && said("").is_empty());
    }

    #[test]
    fn a_line_with_several_gives_each_its_place() {
        let line = "Kim 联系 555-010-4477 or kim@example.com";
        let c: Vec<char> = line.chars().collect();
        let f = fits(line);
        assert_eq!(f.iter().map(|f| c[f.from..f.to].iter().collect::<String>()).collect::<Vec<_>>(), ["555-010-4477", "kim@example.com"]);
    }

    #[test]
    fn any_text_ends() {
        let some = ['0', '9', '+', '(', ' ', '.', '/', '-', ':', '@', 'a', 'A', '月', '年', '日', '号', '路', '\u{202e}', 'ß', '，'];
        let mut n = 7u64;
        for length in 0..400 {
            let line: String = (0..length % 60).map(|_| { n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); some[(n >> 33) as usize % some.len()] }).collect();
            said(&line);
        }
        said(&"1".repeat(5000));
    }
}
