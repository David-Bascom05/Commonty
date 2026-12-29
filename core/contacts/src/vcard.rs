//! vCard files, our own reader and writer: 2.1, 3.0 and 4.0 as phones, Google,
//! Apple and Outlook write them, read into `Person`; 3.0 written, which all of
//! them read. The file comes from anywhere: what does not read is left out and
//! named, never guessed, and what a card points to elsewhere is never fetched
use crate::{Kind, Person, Way, MOST_FILE, MOST_GROUPS, MOST_MORE, MOST_PEOPLE, MOST_PICTURE, MOST_VALUE, MOST_WAYS, POSTAL};
use base64::Engine;
use std::fmt::Write;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Read {
    pub people: Vec<Person>,
    pub left_out: Vec<LeftOut>,
}

/// What did not come in, and whose it was
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    pub who: String,
    pub what: What,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// a card with nothing in it, or one that ends in the middle
    Card,
    /// the cards past the most the app keeps, or a file past its size
    Rest,
    /// addresses and numbers past the most of one person
    Ways,
    Groups,
    /// a text longer than is kept: its beginning came in
    Text,
    Picture,
    /// lines shown nowhere, past the room for them
    More,
}

// the notes of what was left out are bounded as well
const MOST_LEFT_OUT: usize = 1_000;
// lines of one card: real ones have some dozens
const MOST_LINES: usize = 2_000;
const STANDARD: base64::engine::GeneralPurpose = base64::engine::GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    base64::engine::GeneralPurposeConfig::new().with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true),
);

struct Line {
    group: String,
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Line {
    fn param<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.params.iter().filter(move |(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn types(&self) -> impl Iterator<Item = String> + '_ {
        self.param("TYPE").flat_map(|v| v.split(',')).map(|t| t.trim().to_ascii_lowercase()).filter(|t| !t.is_empty())
    }
}

/// Reads every card of a file
pub fn read(file: &[u8]) -> Read {
    let mut out = Read::default();
    let wide = utf16(&file[..file.len().min(MOST_FILE)]);
    let bytes = wide.as_deref().map_or(&file[..file.len().min(MOST_FILE)], str::as_bytes);
    let mut card: Option<Vec<Line>> = None;
    // a card inside a card (2.1's AGENT) is somebody else's: passed over
    let mut inside = 0usize;
    let lines = Lines { rest: bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes) };
    for raw in lines {
        let Some(line) = line(&raw) else { continue };
        let is_card = line.value.trim().eq_ignore_ascii_case("VCARD");
        match line.name.as_str() {
            "BEGIN" if is_card && inside > 0 => inside += 1,
            "BEGIN" if is_card && card.as_ref().and_then(|c| c.last()).is_some_and(|l| l.name == "AGENT") => {
                // read once: a second card after it is one of its own
                if let Some(c) = &mut card {
                    c.pop();
                }
                inside = 1;
            }
            "BEGIN" if is_card => {
                if card.is_some() {
                    // the card before had no end
                    left(&mut out, card.as_deref(), What::Card);
                }
                if out.people.len() == MOST_PEOPLE {
                    left(&mut out, None, What::Rest);
                    return out;
                }
                card = Some(Vec::new());
            }
            "END" if is_card && inside > 0 => inside -= 1,
            "END" if is_card => {
                if let Some(lines) = card.take() {
                    match person(&lines, &mut out.left_out) {
                        Some(p) => out.people.push(p),
                        None => left(&mut out, Some(&lines), What::Card),
                    }
                }
            }
            _ if inside == 0 => {
                // one more than are kept, which says that there were more
                if let Some(c) = card.as_mut().filter(|c| c.len() <= MOST_LINES) {
                    c.push(line);
                }
            }
            _ => {}
        }
    }
    if card.is_some() {
        left(&mut out, card.as_deref(), What::Card);
    }
    if file.len() > MOST_FILE {
        left(&mut out, None, What::Rest);
    }
    out
}

fn left(out: &mut Read, card: Option<&[Line]>, what: What) {
    let who = card.and_then(|c| c.iter().find(|l| l.name == "FN")).map(|l| cut(&clean(&unescape(&l.value), false), 200).0.to_string());
    say(&mut out.left_out, who.as_deref().unwrap_or(""), what);
}

fn say(to: &mut Vec<LeftOut>, who: &str, what: What) {
    if to.len() < MOST_LEFT_OUT && to.last().is_none_or(|l| l.who != who || l.what != what) {
        to.push(LeftOut { who: who.into(), what });
    }
}

// -- lines --

fn utf16(b: &[u8]) -> Option<String> {
    let little = match b.get(..2)? {
        [0xFF, 0xFE] => true,
        [0xFE, 0xFF] => false,
        _ => return None,
    };
    let units: Vec<u16> = b[2..].chunks_exact(2).map(|c| if little { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
    Some(String::from_utf16_lossy(&units))
}

/// The lines of a file, each with what was folded onto the next ones
struct Lines<'a> {
    rest: &'a [u8],
}

impl<'a> Lines<'a> {
    fn one(&mut self) -> Option<&'a [u8]> {
        if self.rest.is_empty() {
            return None;
        }
        let end = self.rest.iter().position(|&b| b == b'\n' || b == b'\r').unwrap_or(self.rest.len());
        let line = &self.rest[..end];
        let skip = if self.rest[end..].starts_with(b"\r\n") { 2 } else { 1 };
        self.rest = self.rest.get(end + skip..).unwrap_or(&[]);
        Some(line)
    }
}

impl Iterator for Lines<'_> {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Vec<u8>> {
        let mut line = self.one()?.to_vec();
        let mut told = None;
        loop {
            // how it is written stands before the colon, which may come on a
            // later line; no real one is as far as this
            if told.is_none() && line.len() < MOST_VALUE {
                told = head(&line).map(|h| (h.is("ENCODING", "QUOTED-PRINTABLE"), h.is("ENCODING", "BASE64") || h.is("ENCODING", "B")));
            }
            let (quoted, coded) = told.unwrap_or_default();
            let folded = matches!(self.rest.first(), Some(b' ' | b'\t'));
            let soft = quoted && line.ends_with(b"=");
            // some phones write a picture's lines with nothing before them
            let bare = coded && !folded && self.rest.first().is_some_and(|b| !matches!(b, b'\r' | b'\n')) && {
                let end = self.rest.iter().position(|&b| b == b'\n' || b == b'\r').unwrap_or(self.rest.len());
                self.rest[..end].iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
            };
            if !folded && !soft && !bare {
                break;
            }
            if soft {
                line.pop();
            }
            let Some(more) = self.one() else { break };
            let more = if folded && !soft { &more[1..] } else { more };
            line.extend_from_slice(more);
        }
        Some(line)
    }
}

/// What stands before a line's colon, and where that is
struct Head {
    group: String,
    name: String,
    params: Vec<(String, String)>,
    colon: usize,
}

impl Head {
    fn is(&self, n: &str, what: &str) -> bool {
        self.params.iter().any(|(k, v)| k == n && v.eq_ignore_ascii_case(what))
    }
}

/// `[group.]NAME[;param[=value]]*:`
fn head(raw: &[u8]) -> Option<Head> {
    let mut quoted = false;
    let colon = raw.iter().position(|&b| {
        quoted ^= b == b'"';
        b == b':' && !quoted
    });
    // a quote nobody closed is no quote
    let colon = colon.or_else(|| raw.iter().position(|&b| b == b':'))?;
    let head = text(&raw[..colon]);
    let mut parts = split(&head, ';', true).into_iter();
    let full = parts.next()?.trim().to_string();
    let (group, name) = full.rsplit_once('.').map_or(("", full.as_str()), |(g, n)| (g, n));
    let word = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if name.is_empty() || !word(name) || !word(group) {
        return None;
    }
    let mut params: Vec<(String, String)> = Vec::new();
    for p in parts {
        let (n, v) = p.split_once('=').map_or(("", p.as_str()), |(n, v)| (n.trim(), v));
        let v = clean(&v.replace('"', ""), false);
        let n = match n.to_ascii_uppercase() {
            n if !n.is_empty() => n,
            // 2.1 says HOME and QUOTED-PRINTABLE without what they are
            _ if ["QUOTED-PRINTABLE", "BASE64", "8BIT", "7BIT"].contains(&v.to_ascii_uppercase().as_str()) => "ENCODING".into(),
            _ => "TYPE".into(),
        };
        if word(&n) {
            params.push((n, v));
        }
    }
    Some(Head { group: group.to_ascii_lowercase(), name: name.to_ascii_uppercase(), params, colon })
}

fn line(raw: &[u8]) -> Option<Line> {
    let h = head(raw)?;
    let body = &raw[h.colon + 1..];
    let latin = h.params.iter().any(|(k, v)| k == "CHARSET" && !v.to_ascii_uppercase().starts_with("UTF"));
    let value = match h.is("ENCODING", "QUOTED-PRINTABLE") {
        true if latin => unquote(body).iter().map(|&b| windows(b)).collect(),
        true => text(&unquote(body)),
        false if latin && std::str::from_utf8(body).is_err() => body.iter().map(|&b| windows(b)).collect(),
        false => text(body),
    };
    let value: String = value.chars().filter(|&c| !c.is_control() || matches!(c, '\n' | '\r' | '\t')).collect();
    Some(Line { group: h.group, name: h.name, params: h.params, value })
}

fn text(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&b| windows(b)).collect(),
    }
}

// Windows-1252, what an old program writes without saying so
fn windows(b: u8) -> char {
    const HIGH: [u16; 32] = [
        0x20AC, 0xFFFD, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0xFFFD, 0x017D, 0xFFFD,
        0xFFFD, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0xFFFD, 0x017E, 0x0178,
    ];
    match b {
        0x80..=0x9F => char::from_u32(HIGH[usize::from(b - 0x80)].into()).unwrap_or('\u{FFFD}'),
        _ => b.into(),
    }
}

fn unquote(b: &[u8]) -> Vec<u8> {
    let hex = |b: Option<&u8>| b.and_then(|&b| char::from(b).to_digit(16));
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match (b[i], hex(b.get(i + 1)), hex(b.get(i + 2))) {
            (b'=', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    out
}

/// Cut at each `at` that is neither escaped nor, for a line's head, in quotes
fn split(s: &str, at: char, quotes: bool) -> Vec<String> {
    let mut out = vec![String::new()];
    let (mut escaped, mut quoted) = (false, false);
    for c in s.chars() {
        quoted ^= quotes && c == '"';
        if c == at && !escaped && !quoted {
            out.push(String::new());
            continue;
        }
        escaped = c == '\\' && !escaped && !quotes;
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
    }
    out
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(c @ (',' | ';' | ':' | '\\')) => out.push(c),
            Some(c) => out.extend(['\\', c]),
            None => out.push('\\'),
        }
    }
    out
}

/// Without control characters; a line break stays only where `lines` says so
fn clean(s: &str, lines: bool) -> String {
    let s = s.replace("\r\n", "\n");
    let out: String = s.chars().filter_map(|c| match c {
        '\n' | '\r' => Some(if lines { '\n' } else { ' ' }),
        '\t' => Some(' '),
        c if c.is_control() => None,
        c => Some(c),
    }).collect();
    out.trim().to_string()
}

/// The beginning that fits, and whether that is not all
fn cut(s: &str, most: usize) -> (&str, bool) {
    if s.len() <= most {
        return (s, false);
    }
    let end = (0..=most).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0);
    (s[..end].trim_end(), true)
}

// -- a card --

fn person(lines: &[Line], left_out: &mut Vec<LeftOut>) -> Option<Person> {
    let mut p = Person::default();
    let mut missing: Vec<What> = Vec::new();
    let too_long = std::cell::Cell::new(false);
    if lines.len() > MOST_LINES {
        missing.push(What::More);
    }
    let keep = |s: &str, broken: bool| {
        let s = clean(s, broken);
        let (kept, short) = cut(&s, MOST_VALUE);
        too_long.set(too_long.get() || short);
        kept.to_string()
    };
    let part = |l: &Line, n: usize| split(&l.value, ';', false).get(n).map(|s| unescape(s)).unwrap_or_default();
    let mut ways: Vec<(bool, Way)> = Vec::new();
    let mut rest: Vec<&Line> = Vec::new();
    // Apple's own labels stand on a line of their own, tied by the group
    let named = |l: &Line| (!l.group.is_empty()).then(|| lines.iter().find(|o| o.name == "X-ABLABEL" && o.group == l.group)).flatten();
    let mut told: Vec<&str> = Vec::new();
    for l in lines {
        match l.name.as_str() {
            "VERSION" | "PRODID" | "REV" | "BEGIN" | "END" | "AGENT" | "X-ABLABEL" => {}
            "FN" if p.name.is_empty() => p.name = keep(&unescape(&l.value), false),
            "N" if p.given.is_empty() && p.family.is_empty() => {
                p.family = keep(&part(l, 0), false);
                p.given = keep(&format!("{} {}", part(l, 1), part(l, 2)), false);
            }
            "ORG" if p.org.is_empty() => {
                let all: Vec<String> = split(&l.value, ';', false).iter().map(|s| unescape(s).trim().to_string()).filter(|s| !s.is_empty()).collect();
                p.org = keep(&all.join(", "), false);
            }
            "TITLE" if p.role.is_empty() => p.role = keep(&unescape(&l.value), false),
            "NOTE" if p.note.is_empty() => p.note = keep(&unescape(&l.value), true),
            "NOTE" => p.note = keep(&format!("{}\n\n{}", p.note, unescape(&l.value)), true),
            "UID" if p.uid.is_empty() => p.uid = keep(&unescape(&l.value), false),
            "BDAY" if p.birthday.is_empty() => match birthday(l) {
                Some(day) => p.birthday = day,
                None => rest.push(l),
            },
            "CATEGORIES" => {
                for g in split(&l.value, ',', false) {
                    if p.groups.len() > MOST_GROUPS {
                        break;
                    }
                    let g = keep(&unescape(&g), false);
                    if !g.is_empty() && !p.groups.contains(&g) {
                        p.groups.push(g);
                    }
                }
            }
            "PHOTO" if p.picture.is_empty() => match picture(l) {
                Some(b) => p.picture = b,
                // one that is only pointed to is not fetched, and stays as it is
                None if l.value.len() <= MOST_VALUE => rest.push(l),
                None => missing.push(What::Picture),
            },
            "EMAIL" | "TEL" | "ADR" | "URL" => {
                let (kind, value) = match l.name.as_str() {
                    "EMAIL" => (Kind::Email, keep(strip(&clean(&unescape(&l.value), false), "mailto:"), false)),
                    "TEL" => (Kind::Phone, keep(strip(&clean(&unescape(&l.value), false), "tel:"), false)),
                    "URL" => (Kind::Link, keep(&unescape(&l.value), false)),
                    _ => {
                        let lines: Vec<String> = (0..POSTAL).map(|n| keep(&part(l, n), false)).collect();
                        let whole = if lines.iter().all(String::is_empty) { String::new() } else { lines.join("\n") };
                        // each line was cut to fit; all seven are not cut again,
                        // for the country would go
                        (Kind::Postal, if whole.len() <= MOST_VALUE {
                            whole
                        } else {
                            too_long.set(true);
                            String::new()
                        })
                    }
                };
                if value.is_empty() {
                    continue;
                }
                if named(l).is_some() {
                    told.push(&l.group);
                }
                let label = keep(&named(l).map_or_else(|| label(l), |n| apple(&unescape(&n.value))), false);
                let first = l.types().any(|t| t == "pref") || l.param("PREF").any(|v| v.trim() == "1");
                if !ways.iter().any(|(_, w)| w.kind == kind && w.value == value) {
                    ways.push((first, Way { kind, label, value }));
                }
            }
            // a card has one name and one id: which a second would be, nobody could say
            "FN" | "N" | "UID" if !l.value.trim().is_empty() => missing.push(What::More),
            "FN" | "N" | "UID" => {}
            _ => rest.push(l),
        }
    }
    // the one it asks to be reached by stands first
    ways.sort_by_key(|(first, _)| !first);
    if ways.len() > MOST_WAYS {
        missing.push(What::Ways);
        ways.truncate(MOST_WAYS);
    }
    p.ways = ways.into_iter().map(|(_, w)| w).collect();
    if p.groups.len() > MOST_GROUPS {
        missing.push(What::Groups);
        p.groups.truncate(MOST_GROUPS);
    }
    let theirs: Vec<&Line> = lines.iter().filter(|l| l.name == "X-ABLABEL" && !told.contains(&l.group.as_str()) && rest.iter().any(|r| r.group == l.group)).collect();
    rest.extend(theirs);
    for l in rest {
        let Some(as_was) = again(l) else {
            missing.push(What::More);
            continue;
        };
        if p.more.len() + as_was.len() + 1 > MOST_MORE {
            missing.push(What::More);
            continue;
        }
        if !p.more.is_empty() {
            p.more.push('\n');
        }
        p.more.push_str(&as_was);
    }
    if p.name.is_empty() {
        p.name = [&p.given, &p.family].iter().filter(|s| !s.is_empty()).map(|s| s.as_str()).collect::<Vec<_>>().join(" ");
    }
    // every card must say a name: one that only repeats the firm or the address
    // is none (`write` does the same)
    if p.given.is_empty() && p.family.is_empty() && p.name == stand_in(&p) {
        p.name.clear();
    }
    if p.name.is_empty() && p.org.is_empty() && p.ways.is_empty() {
        return None;
    }
    let who = if p.name.is_empty() { stand_in(&p) } else { p.name.clone() };
    if too_long.get() {
        missing.push(What::Text);
    }
    for what in missing {
        say(left_out, cut(&who, 200).0, what);
    }
    Some(p)
}

/// What is said for a person without a name: the firm, or the first address
fn stand_in(p: &Person) -> String {
    match p.ways.first() {
        Some(w) if p.org.is_empty() => {
            let all: Vec<&str> = w.value.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect();
            cut(&all.join(", "), MOST_VALUE).0.to_string()
        }
        _ => p.org.clone(),
    }
}

/// Without the scheme before it, however often it was written
fn strip<'a>(s: &'a str, scheme: &str) -> &'a str {
    let mut s = s.trim();
    while let Some(rest) = s.get(..scheme.len()).filter(|head| head.eq_ignore_ascii_case(scheme)).map(|_| s[scheme.len()..].trim()) {
        s = rest;
    }
    s
}

fn label(l: &Line) -> String {
    let types: Vec<String> = l.types().collect();
    let has = |t: &str| types.iter().any(|x| x == t);
    // what it is before where it is: a mobile of work is a mobile
    for (says, label) in [("cell", "mobile"), ("mobile", "mobile"), ("fax", "fax"), ("pager", "pager"), ("work", "work"), ("home", "home"), ("main", "main"), ("other", "other")] {
        if has(says) {
            return label.into();
        }
    }
    const NOTHING: &[&str] = &["pref", "voice", "internet", "text", "video", "msg", "x400", "postal", "parcel", "dom", "intl", "uri"];
    types.iter().find(|t| !NOTHING.contains(&t.as_str())).map(|t| t.strip_prefix("x-").unwrap_or(t).to_string()).unwrap_or_default()
}

// `_$!<Home>!$_` is a word Apple translates; any other is the person's own
fn apple(s: &str) -> String {
    match s.trim().strip_prefix("_$!<").and_then(|s| s.strip_suffix(">!$_")) {
        Some(known) => known.to_lowercase(),
        None => s.trim().to_string(),
    }
}

fn birthday(l: &Line) -> Option<String> {
    let v = l.value.trim();
    // a time of day after it says nothing; anything else makes it no date
    let (day, time) = v.split_once(['T', ' ']).unwrap_or((v, ""));
    if time.chars().any(|c| !c.is_ascii_digit() && !":-+.Z".contains(c)) {
        return None;
    }
    let digits: String = day.chars().filter(char::is_ascii_digit).collect();
    if day.chars().any(|c| !c.is_ascii_digit() && c != '-') || !digits.is_ascii() {
        return None;
    }
    let (year, rest) = match (day.starts_with("--"), digits.len()) {
        (true, 4) => (None, &digits[..]),
        (false, 8) => (Some(&digits[..4]), &digits[4..]),
        _ => return None,
    };
    let (month, of) = (rest[..2].parse::<u32>().ok()?, rest[2..].parse::<u32>().ok()?);
    // Apple writes a year that stands for none
    let year = year.filter(|y| !l.param("X-APPLE-OMIT-YEAR").any(|v| v == *y));
    let leap = year.and_then(|y| y.parse::<u32>().ok()).is_none_or(|y| (y % 4 == 0 && y % 100 != 0) || y % 400 == 0);
    let most = match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(1..=most).contains(&of) || year == Some("0000") {
        return None;
    }
    Some(format!("{}-{month:02}-{of:02}", year.unwrap_or("-")))
}

fn picture(l: &Line) -> Option<Vec<u8>> {
    let v = l.value.trim();
    let coded = l.param("ENCODING").any(|e| e.eq_ignore_ascii_case("b") || e.eq_ignore_ascii_case("base64"));
    let data = match v.get(..5) {
        Some(head) if head.eq_ignore_ascii_case("data:") => v.split_once(";base64,")?.1,
        _ if coded => v,
        _ => return None,
    };
    let data: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if data.len() / 4 * 3 > MOST_PICTURE {
        return None;
    }
    STANDARD.decode(data).ok().filter(|b| !b.is_empty() && b.len() <= MOST_PICTURE)
}

// -- written --

/// A line we do not show, as one line that reads the same again
fn again(l: &Line) -> Option<String> {
    let mut out = String::new();
    if !l.group.is_empty() {
        out.push_str(&l.group);
        out.push('.');
    }
    out.push_str(&l.name);
    for (n, v) in &l.params {
        // the value is text now, whatever it was written in
        if n == "CHARSET" || (n == "ENCODING" && !v.eq_ignore_ascii_case("b") && !v.eq_ignore_ascii_case("base64")) {
            continue;
        }
        let v = clean(v, false);
        let _ = if v.contains([':', ';', ',']) { write!(out, ";{n}=\"{v}\"") } else { write!(out, ";{n}={v}") };
    }
    out.push(':');
    // a line break came from another way of writing: it is escaped here
    out.push_str(&clean(&l.value, true).replace('\n', "\\n"));
    (out.len() <= MOST_MORE).then_some(out)
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | ',' | ';' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// One line, folded to 75 bytes between characters
fn put(out: &mut String, line: &str) {
    let mut room = 75;
    for c in line.chars() {
        if c.len_utf8() > room {
            out.push_str("\r\n ");
            room = 74;
        }
        out.push(c);
        room -= c.len_utf8();
    }
    out.push_str("\r\n");
}

/// The people as one file. A Commonty username is not in it, and none is read
/// from one: a card from somebody else must not tie a person to an account
pub fn write(people: &[Person]) -> String {
    let mut out = String::new();
    for p in people {
        put(&mut out, "BEGIN:VCARD");
        put(&mut out, "VERSION:3.0");
        let name = if p.name.is_empty() { stand_in(p) } else { p.name.clone() };
        put(&mut out, &format!("FN:{}", escape(&name)));
        put(&mut out, &format!("N:{};{};;;", escape(&p.family), escape(&p.given)));
        for (n, v) in [("ORG", &p.org), ("TITLE", &p.role), ("NOTE", &p.note), ("BDAY", &p.birthday), ("UID", &p.uid)] {
            if !v.is_empty() {
                put(&mut out, &format!("{n}:{}", escape(v)));
            }
        }
        if !p.groups.is_empty() {
            put(&mut out, &format!("CATEGORIES:{}", p.groups.iter().map(|g| escape(g)).collect::<Vec<_>>().join(",")));
        }
        // a name none of the kept lines goes by
        let mut ours = String::from("way");
        while p.more.lines().any(|l| l.starts_with(&ours)) {
            ours.push('x');
        }
        for (i, w) in p.ways.iter().enumerate() {
            let (name, value) = match w.kind {
                Kind::Email => ("EMAIL", escape(&w.value)),
                Kind::Phone => ("TEL", escape(&w.value)),
                Kind::Link => ("URL", escape(&w.value)),
                Kind::Postal => ("ADR", w.value.split('\n').take(POSTAL).map(escape).collect::<Vec<_>>().join(";")),
            };
            let typed = match w.label.as_str() {
                "mobile" => Some(";TYPE=CELL"),
                "fax" => Some(";TYPE=FAX"),
                "pager" => Some(";TYPE=PAGER"),
                "work" => Some(";TYPE=WORK"),
                "home" => Some(";TYPE=HOME"),
                "" => Some(""),
                _ => None,
            };
            match typed {
                Some(t) => put(&mut out, &format!("{name}{t}:{value}")),
                None => {
                    put(&mut out, &format!("{ours}{i}.{name}:{value}"));
                    put(&mut out, &format!("{ours}{i}.X-ABLabel:{}", escape(&w.label)));
                }
            }
        }
        if !p.picture.is_empty() {
            put(&mut out, &format!("PHOTO;ENCODING=b;TYPE=JPEG:{}", STANDARD.encode(&p.picture)));
        }
        for l in p.more.lines().filter(|l| ours_to_write(l)) {
            put(&mut out, l);
        }
        put(&mut out, "END:VCARD");
    }
    out
}

/// A kept line goes out only if it reads as one, and says nothing about where
/// a card begins or ends
fn ours_to_write(l: &str) -> bool {
    !l.chars().any(char::is_control)
        && line(l.as_bytes()).is_some_and(|l| !["BEGIN", "END", "VERSION", "FN", "N", "UID"].contains(&l.name.as_str()) )
}
