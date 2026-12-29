//! Calendar files (iCalendar, RFC 5545), our own reader and writer. They come
//! from other programs and, as invitations, from anybody: what we would get
//! wrong is left out and named, never guessed, and nothing named is fetched
use crate::when::moment;
use crate::{known, Event, Rule, When, Zone, MOST_EVENTS, MOST_FILE, MOST_MORE, MOST_NOTES, MOST_REMIND, MOST_SKIPPED, MOST_WORDS, YEARS};
use jiff::civil::{date, Date, DateTime, Time};
use jiff::tz::{Dst, TimeZone};
use jiff::{Span, Timestamp};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Read {
    pub events: Vec<Event>,
    pub left_out: Vec<LeftOut>,
    /// what the file calls itself
    pub name: String,
    pub method: Method,
    /// the events it calls off, by their `uid`
    pub cancelled: Vec<String>,
}

/// What a file that came by mail is for
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Method {
    #[default]
    None,
    Request,
    Cancel,
    /// an answer, a wish, or one we do not know
    Other,
}

/// What did not come in, and of which event
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    pub title: String,
    pub what: What,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// an event without a time that reads, or one that stops in the middle
    Event,
    /// a time zone nobody knows: the hour would be a guess
    Zone,
    /// a repeat rule we would get wrong: only the first time came in
    Repeat,
    /// a text longer than is kept: its beginning came in
    Text,
    /// reminders that are none before or after the beginning, or too many
    Remind,
    /// more days taken out than are kept
    Skipped,
    /// lines shown nowhere, past the room for them
    More,
    /// a task, a journal or another thing that is no event
    Other,
    /// the events past the most the app keeps, or a file past its size
    Rest,
}

const MOST_LEFT_OUT: usize = 1_000;
// lines of one event: a meeting with some hundred people
const MOST_LINES: usize = 5_000;
/// How long before and after a reminder may be: four weeks, and a day
const REMIND: std::ops::RangeInclusive<i64> = -1440..=40320;

struct Line {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Line {
    fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

#[derive(Default)]
struct Raw {
    lines: Vec<Line>,
    /// each alarm's lines
    alarms: Vec<Vec<Line>>,
}

pub fn read(file: &[u8]) -> Read {
    let mut out = Read::default();
    let bytes = &file[..file.len().min(MOST_FILE)];
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    // a zone's name in the file, and one we know
    let mut zones: HashMap<String, String> = HashMap::new();
    let mut raws: Vec<Raw> = Vec::new();
    // what is open, from the outside in; deeper than this there is nothing of ours
    let mut open: Vec<String> = Vec::new();
    let mut deeper = 0usize;
    let mut tzid = String::new();
    let mut now = Raw::default();
    let mut lines = Lines { rest: bytes };
    while let Some(raw) = lines.next() {
        let Some(l) = line(&raw) else { continue };
        let within = open.last().map(String::as_str).unwrap_or("");
        match l.name.as_str() {
            "BEGIN" => {
                let what = l.value.trim().to_ascii_uppercase();
                if open.len() >= 8 {
                    deeper += 1;
                    continue;
                }
                match (what.as_str(), within) {
                    ("VEVENT", _) => {
                        if within == "VEVENT" {
                            // the one before had no end
                            say(&mut out.left_out, &title(&now.lines), What::Event);
                            open.pop();
                        }
                        if raws.len() == MOST_EVENTS {
                            say(&mut out.left_out, "", What::Rest);
                            break;
                        }
                        now = Raw::default();
                    }
                    ("VALARM", "VEVENT") => now.alarms.push(Vec::new()),
                    ("VTIMEZONE", _) => tzid.clear(),
                    ("VTODO" | "VJOURNAL", _) => say(&mut out.left_out, "", What::Other),
                    _ => {}
                }
                open.push(what);
            }
            "END" if deeper > 0 => deeper -= 1,
            "END" => {
                let what = l.value.trim().to_ascii_uppercase();
                // what was open inside it ends with it
                let Some(at) = open.iter().rposition(|o| *o == what) else { continue };
                if open[at..].iter().any(|o| o == "VEVENT") {
                    let done = std::mem::take(&mut now);
                    if what == "VEVENT" {
                        raws.push(done);
                    } else {
                        say(&mut out.left_out, &title(&done.lines), What::Event);
                    }
                }
                open.truncate(at);
            }
            _ if deeper > 0 => {}
            _ => match within {
                "VEVENT" if now.lines.len() <= MOST_LINES => now.lines.push(l),
                "VALARM" if open.iter().any(|o| o == "VEVENT") => {
                    if let Some(a) = now.alarms.last_mut().filter(|a| a.len() < 50) {
                        a.push(l);
                    }
                }
                "VTIMEZONE" => match l.name.as_str() {
                    "TZID" => tzid = unescape(&l.value),
                    // the usual name, where the file's own is another
                    "X-LIC-LOCATION" | "TZID-ALIAS-OF" if !tzid.is_empty() && zones.len() < 1_000 => {
                        if let Some(zone) = known(&l.value) {
                            zones.insert(tzid.clone(), zone);
                        }
                    }
                    _ => {}
                },
                "VCALENDAR" => match l.name.as_str() {
                    "METHOD" => {
                        out.method = match l.value.trim().to_ascii_uppercase().as_str() {
                            "REQUEST" => Method::Request,
                            "CANCEL" => Method::Cancel,
                            "PUBLISH" => Method::None,
                            _ => Method::Other,
                        }
                    }
                    "X-WR-CALNAME" | "NAME" if out.name.is_empty() => out.name = cut(&clean(&unescape(&l.value), false), MOST_WORDS).0.into(),
                    _ => {}
                },
                _ => {}
            },
        }
    }
    if open.iter().any(|o| o == "VEVENT") {
        say(&mut out.left_out, &title(&now.lines), What::Event);
    }
    if file.len() > MOST_FILE {
        say(&mut out.left_out, "", What::Rest);
    }
    let mut called_off: Vec<(String, Date)> = Vec::new();
    // one day of a repeating event is named on that event's clock, which its
    // own may not be
    let mut clocks: HashMap<String, Zone> = HashMap::new();
    for raw in raws.iter().filter(|r| r.lines.iter().all(|l| l.name != "RECURRENCE-ID")) {
        let get = |name: &str| raw.lines.iter().find(|l| l.name == name);
        if let (Some(uid), Some(Ok(start))) = (get("UID"), get("DTSTART").map(|l| at(&l.value, l.param("TZID"), &zones))) {
            clocks.insert(uid_of(uid), start.zone);
        }
    }
    for raw in &raws {
        let title = title(&raw.lines);
        let mut missing = Vec::new();
        match event(raw, &zones, &clocks, &mut missing) {
            Ok(e) => {
                let off = out.method == Method::Cancel || raw.lines.iter().any(|l| l.name == "STATUS" && l.value.trim().eq_ignore_ascii_case("CANCELLED"));
                match (off, &e.of) {
                    (false, _) => out.events.push(e),
                    // one day of a repeating event called off is a day taken out
                    (true, Some(of)) => called_off.push(of.clone()),
                    (true, None) => out.cancelled.push(e.uid),
                }
            }
            Err(what) => missing = vec![what],
        }
        for what in missing {
            say(&mut out.left_out, &title, what);
        }
    }
    if !called_off.is_empty() {
        let at: HashMap<String, usize> = out.events.iter().enumerate().filter(|(_, e)| e.of.is_none()).map(|(i, e)| (e.uid.clone(), i)).collect();
        for (uid, on) in called_off {
            match at.get(&uid) {
                Some(&i) if out.events[i].skipped.len() < MOST_SKIPPED => out.events[i].skipped.push(on),
                Some(&i) => {
                    let title = out.events[i].title.clone();
                    say(&mut out.left_out, &title, What::Skipped);
                }
                // its repeating event is not in this file: said by its name
                None => out.cancelled.push(uid),
            }
        }
    }
    for e in &mut out.events {
        e.skipped.sort_unstable();
        e.skipped.dedup();
    }
    out
}

fn say(to: &mut Vec<LeftOut>, title: &str, what: What) {
    if to.len() < MOST_LEFT_OUT && to.last().is_none_or(|l| l.title != title || l.what != what) {
        to.push(LeftOut { title: title.into(), what });
    }
}

fn title(lines: &[Line]) -> String {
    lines.iter().find(|l| l.name == "SUMMARY").map(|l| cut(&clean(&unescape(&l.value), false), 200).0.to_string()).unwrap_or_default()
}

// -- lines --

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

    /// A line with what was folded onto the next ones
    fn next(&mut self) -> Option<Vec<u8>> {
        let mut line = self.one()?.to_vec();
        while matches!(self.rest.first(), Some(b' ' | b'\t')) {
            line.extend_from_slice(self.one().and_then(|l| l.get(1..)).unwrap_or(&[]));
        }
        Some(line)
    }
}

/// `NAME[;param=value]*:value`
fn line(raw: &[u8]) -> Option<Line> {
    let mut quoted = false;
    let colon = raw.iter().position(|&b| {
        quoted ^= b == b'"';
        b == b':' && !quoted
    });
    let colon = colon.or_else(|| raw.iter().position(|&b| b == b':'))?;
    let head = String::from_utf8_lossy(&raw[..colon]);
    let mut quoted = false;
    let mut parts = head.split(|c| {
        quoted ^= c == '"';
        c == ';' && !quoted
    });
    let word = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let name = parts.next().map(str::trim).filter(|n| word(n))?.to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(n, v)| (n.trim().to_ascii_uppercase(), clean(&v.replace('"', ""), false)))
        .filter(|(n, _)| word(n))
        .collect();
    let value = String::from_utf8_lossy(&raw[colon + 1..]).chars().filter(|&c| !c.is_control() || c == '\t').collect();
    Some(Line { name, params, value })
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
            Some(c @ (',' | ';' | ':' | '\\' | '"')) => out.push(c),
            Some(c) => out.extend(['\\', c]),
            None => out.push('\\'),
        }
    }
    out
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

/// Without control characters; a line break stays only where `lines` says so
fn clean(s: &str, lines: bool) -> String {
    let out: String = s.chars().filter_map(|c| match c {
        '\n' => Some(if lines { '\n' } else { ' ' }),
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

// -- an event --

/// A time as a file writes it
#[derive(Clone)]
struct At {
    time: DateTime,
    zone: Zone,
}

fn digits(s: &str) -> Option<i16> {
    s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse().ok())?
}

fn day(s: &str) -> Option<Date> {
    let (y, m, d) = (digits(s.get(..4)?)?, digits(s.get(4..6)?)?, digits(s.get(6..8)?)?);
    (s.len() == 8 && YEARS.contains(&y)).then(|| Date::new(y, m as i8, d as i8).ok())?
}

/// `20260309`, `20260309T090000` or, in universal time, with a `Z`
fn at(value: &str, tzid: Option<&str>, zones: &HashMap<String, String>) -> Result<At, What> {
    let v = value.trim();
    let Some((d, t)) = v.split_once(['T', 't']) else {
        return day(v).map(|d| At { time: d.to_datetime(Time::midnight()), zone: Zone::Days }).ok_or(What::Event);
    };
    let (t, universal) = t.strip_suffix(['Z', 'z']).map_or((t, false), |t| (t, true));
    let two = |i: usize| t.get(i..i + 2).and_then(digits).map(|n| n as i8);
    // a leap second is the last one before it
    let time = (t.len() == 6).then(|| Time::new(two(0)?, two(2)?, two(4)?.min(59), 0).ok()).flatten().ok_or(What::Event)?;
    let time = day(d).ok_or(What::Event)?.to_datetime(time);
    let zone = match (universal, tzid) {
        (true, _) => Zone::Of("Etc/UTC".into()),
        (false, Some(name)) => Zone::Of(known(name).or_else(|| zones.get(name).cloned()).ok_or(What::Zone)?),
        (false, None) => Zone::Here,
    };
    Ok(At { time, zone })
}

/// The same moment on another zone's clock
fn moved(a: &At, to: &Zone) -> Option<DateTime> {
    match (&a.zone, to) {
        (Zone::Of(from), Zone::Of(to)) if from != to => Some(TimeZone::get(to).ok()?.to_datetime(moment(a.time, &TimeZone::get(from).ok()?)?)),
        (_, Zone::Days) => Some(a.time.date().to_datetime(Time::midnight())),
        _ => Some(a.time),
    }
}

/// `P1DT2H`, `-PT15M`: the days, and the seconds beside them
fn duration(s: &str) -> Option<(i64, i64)> {
    let s = s.trim();
    let (sign, s) = match s.strip_prefix('-') {
        Some(s) => (-1, s),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let (mut days, mut secs, mut n, mut clock, mut any) = (0i64, 0i64, None::<i64>, false, false);
    for c in s.strip_prefix(['P', 'p'])?.chars() {
        if let Some(d) = c.to_digit(10) {
            n = Some(n.unwrap_or(0).checked_mul(10)?.checked_add(d.into()).filter(|n| *n < 1_000_000_000)?);
            continue;
        }
        if matches!(c, 'T' | 't') && n.is_none() && !clock {
            clock = true;
            continue;
        }
        let v = n.take()?;
        any = true;
        match (c.to_ascii_uppercase(), clock) {
            ('W', false) => days += v * 7,
            ('D', false) => days += v,
            ('H', true) => secs += v * 3600,
            ('M', true) => secs += v * 60,
            ('S', true) => secs += v,
            _ => return None,
        }
    }
    (any && n.is_none()).then_some((sign * days, sign * secs))
}

fn uid_of(l: &Line) -> String {
    cut(&clean(&unescape(&l.value), false), 1_000).0.to_string()
}

fn event(raw: &Raw, zones: &HashMap<String, String>, clocks: &HashMap<String, Zone>, missing: &mut Vec<What>) -> Result<Event, What> {
    let get = |name: &str| raw.lines.iter().find(|l| l.name == name);
    let time = |l: &Line| at(&l.value, l.param("TZID"), zones);
    let mut keep = |l: Option<&Line>, most: usize, lines: bool| {
        let s = l.map(|l| clean(&unescape(&l.value), lines)).unwrap_or_default();
        let (kept, short) = cut(&s, most);
        if short {
            missing.push(What::Text);
        }
        kept.to_string()
    };
    let (title, place, notes) = (keep(get("SUMMARY"), MOST_WORDS, false), keep(get("LOCATION"), MOST_WORDS, false), keep(get("DESCRIPTION"), MOST_NOTES, true));
    let uid = get("UID").map(uid_of).unwrap_or_default();
    let from = get("ORGANIZER").map(|l| clean(&l.value, false)).unwrap_or_default();
    let from = from.get(..7).filter(|s| s.eq_ignore_ascii_case("mailto:")).map_or(String::new(), |_| cut(&from[7..], 320).0.to_string());

    let start = time(get("DTSTART").ok_or(What::Event)?)?;
    let end = match (get("DTEND"), get("DURATION").and_then(|l| duration(&l.value))) {
        (Some(l), _) => moved(&time(l)?, &start.zone),
        // days are days on the wall, hours are hours
        (None, Some((days, secs))) => {
            let whole = Span::new().try_days(days).ok().and_then(|s| start.time.checked_add(s).ok());
            whole.and_then(|t| if start.zone == Zone::Days { Some(t) } else { t.checked_add(Span::new().try_seconds(secs).ok()?).ok() })
        }
        (None, None) => Some(start.time),
    };
    let least = if start.zone == Zone::Days { start.time.checked_add(Span::new().days(1)).map_err(|_| What::Event)? } else { start.time };
    // some write an end before the beginning: it is as short as it can be
    let end = end.ok_or(What::Event)?.max(least);

    let mut rest: Vec<&Line> = Vec::new();
    let mut repeat = None;
    let rules: Vec<&Line> = raw.lines.iter().filter(|l| matches!(l.name.as_str(), "RRULE" | "RDATE" | "EXRULE")).collect();
    if let [one] = rules[..] {
        repeat = (one.name == "RRULE").then(|| rule(&one.value, &start)).flatten();
    }
    if repeat.is_none() && !rules.is_empty() {
        missing.push(What::Repeat);
        rest.extend(rules);
    }
    let when = When::new(start.time, end, start.zone.clone(), repeat).ok_or(What::Event)?;

    let mut skipped = BTreeSet::new();
    for l in raw.lines.iter().filter(|l| l.name == "EXDATE") {
        for one in l.value.split(',') {
            match at(one, l.param("TZID"), zones).ok().and_then(|a| moved(&a, &start.zone)) {
                Some(_) if skipped.len() == MOST_SKIPPED => {
                    missing.push(What::Skipped);
                    break;
                }
                Some(t) => {
                    skipped.insert(t.date());
                }
                None => missing.push(What::Skipped),
            }
        }
    }
    let of = match get("RECURRENCE-ID") {
        // a day without its event's name stands for nothing: it is an event
        Some(l) if !uid.is_empty() => Some((uid.clone(), moved(&time(l)?, clocks.get(&uid).unwrap_or(&start.zone)).ok_or(What::Event)?.date())),
        _ => None,
    };

    let mut remind = BTreeSet::new();
    for a in &raw.alarms {
        let t = a.iter().find(|l| l.name == "TRIGGER");
        let before = t.filter(|t| t.param("RELATED").is_none_or(|r| r.eq_ignore_ascii_case("START"))).and_then(|t| duration(&t.value)).map(|(days, secs)| -(days * 1440 + secs / 60));
        match before.filter(|m| REMIND.contains(m)) {
            Some(m) if remind.len() < MOST_REMIND => {
                remind.insert(m as i32);
            }
            _ => missing.push(What::Remind),
        }
    }

    const READ: &[&str] = &[
        "SUMMARY", "LOCATION", "DESCRIPTION", "UID", "ORGANIZER", "DTSTART", "DTEND", "DURATION", "RRULE", "RDATE", "EXRULE", "EXDATE", "RECURRENCE-ID", "SEQUENCE", "STATUS", "DTSTAMP", "CREATED",
        "LAST-MODIFIED",
    ];
    rest.extend(raw.lines.iter().filter(|l| !READ.contains(&l.name.as_str())));
    let mut more = String::new();
    for l in rest {
        let l = again(l);
        if more.len() + l.len() + 1 > MOST_MORE {
            missing.push(What::More);
            continue;
        }
        if !more.is_empty() {
            more.push('\n');
        }
        more.push_str(&l);
    }
    if raw.lines.len() > MOST_LINES {
        missing.push(What::More);
    }
    let seq = get("SEQUENCE").and_then(|l| l.value.trim().parse().ok()).unwrap_or(0);
    Ok(Event { uid, title, place, notes, when, skipped: skipped.into_iter().collect(), of, remind: remind.into_iter().rev().collect(), seq, from, more })
}

/// A rule with its end as a day of the event's own zone
fn rule(value: &str, start: &At) -> Option<Rule> {
    let (rule, until, count) = Rule::read(value)?;
    let first = start.time.date();
    match (until, count) {
        (None, None) => Some(rule),
        (None, Some(n)) => Some(rule.times(first, n)),
        (Some(u), None) => {
            let end = at(&u, None, &HashMap::new()).ok()?;
            // an end on a clock is the last day whose time is not past it
            let last = match (&end.zone, &start.zone) {
                (Zone::Days, _) | (_, Zone::Days) => end.time.date(),
                _ => {
                    let t = moved(&end, &start.zone)?;
                    if start.time.time() <= t.time() { t.date() } else { t.date().yesterday().ok()? }
                }
            };
            Some(Rule { until: Some(last.max(first)), ..rule })
        }
        (Some(_), Some(_)) => None,
    }
}

// -- written --

fn again(l: &Line) -> String {
    let mut out = l.name.clone();
    for (n, v) in &l.params {
        let _ = if v.contains([':', ';', ',']) { write!(out, ";{n}=\"{v}\"") } else { write!(out, ";{n}={v}") };
    }
    let _ = write!(out, ":{}", l.value.replace('\t', " ").trim());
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

fn compact(t: DateTime) -> String {
    format!("{:04}{:02}{:02}T{:02}{:02}{:02}", t.year(), t.month(), t.day(), t.hour(), t.minute(), t.second())
}

fn compact_day(d: Date) -> String {
    format!("{:04}{:02}{:02}", d.year(), d.month(), d.day())
}

/// `;TZID=...:20260309T090000` and its like, what follows a name
fn stamp(t: DateTime, zone: &Zone) -> String {
    match zone {
        Zone::Days => format!(";VALUE=DATE:{}", compact_day(t.date())),
        Zone::Here => format!(":{}", compact(t)),
        Zone::Of(z) if z == "Etc/UTC" => format!(":{}Z", compact(t)),
        Zone::Of(z) => format!(";TZID={z}:{}", compact(t)),
    }
}

/// The events as one file, made at `now`
pub fn write(events: &[Event], name: &str, now: Timestamp) -> String {
    let mut out = String::new();
    put(&mut out, "BEGIN:VCALENDAR");
    put(&mut out, "VERSION:2.0");
    put(&mut out, "PRODID:-//Commonty//Calendar//EN");
    if !name.is_empty() {
        put(&mut out, &format!("X-WR-CALNAME:{}", escape(name)));
    }
    let mut zones: HashMap<&str, (i16, i16)> = HashMap::new();
    for e in events {
        if let Zone::Of(z) = &e.when.zone {
            let (from, to) = zones.entry(z).or_insert((i16::MAX, i16::MIN));
            *from = (*from).min(e.when.start.year());
            *to = (*to).max(e.when.end.year());
        }
    }
    let mut zones: Vec<_> = zones.into_iter().filter(|(z, _)| *z != "Etc/UTC").collect();
    zones.sort_unstable();
    for (z, (from, to)) in zones {
        zone(&mut out, z, from, to);
    }
    let made = format!("DTSTAMP:{}Z", compact(TimeZone::UTC.to_datetime(now)));
    let whole: HashMap<&str, &When> = events.iter().filter(|e| e.of.is_none()).map(|e| (e.uid.as_str(), &e.when)).collect();
    for e in events {
        let w = &e.when;
        put(&mut out, "BEGIN:VEVENT");
        if !e.uid.is_empty() {
            put(&mut out, &format!("UID:{}", escape(&e.uid)));
        }
        put(&mut out, &made);
        put(&mut out, &format!("DTSTART{}", stamp(w.start, &w.zone)));
        put(&mut out, &format!("DTEND{}", stamp(w.end, &w.zone)));
        if let Some(r) = &w.repeat {
            // the end is written as the last time itself
            let until = r.until.map(|d| match &w.zone {
                Zone::Days => compact_day(d),
                Zone::Here => compact(d.to_datetime(w.start.time())),
                Zone::Of(z) => {
                    let t = d.to_datetime(w.start.time());
                    let utc = TimeZone::get(z).ok().and_then(|z| moment(t, &z)).map_or(t, |m| TimeZone::UTC.to_datetime(m));
                    format!("{}Z", compact(utc))
                }
            });
            put(&mut out, &format!("RRULE:{}", r.with_until(until)));
        }
        for d in &e.skipped {
            put(&mut out, &format!("EXDATE{}", stamp(d.to_datetime(w.start.time()), &w.zone)));
        }
        if let Some((uid, on)) = &e.of {
            // the day as its repeating event says it, on this one's own clock
            // where that event is not here
            let of = whole.get(uid.as_str()).copied().unwrap_or(w);
            put(&mut out, &format!("RECURRENCE-ID{}", stamp(on.to_datetime(of.start.time()), &of.zone)));
        }
        for (n, v) in [("SUMMARY", &e.title), ("LOCATION", &e.place), ("DESCRIPTION", &e.notes)] {
            if !v.is_empty() {
                put(&mut out, &format!("{n}:{}", escape(v)));
            }
        }
        if e.seq > 0 {
            put(&mut out, &format!("SEQUENCE:{}", e.seq));
        }
        if !e.from.is_empty() {
            put(&mut out, &format!("ORGANIZER:mailto:{}", clean(&e.from, false)));
        }
        for l in e.more.lines().filter(|l| line(l.as_bytes()).is_some_and(|l| !["BEGIN", "END"].contains(&l.name.as_str()))) {
            put(&mut out, l);
        }
        for m in &e.remind {
            put(&mut out, "BEGIN:VALARM");
            put(&mut out, "ACTION:DISPLAY");
            put(&mut out, "DESCRIPTION:Reminder");
            put(&mut out, &format!("TRIGGER:{}PT{}M", if *m > 0 { "-" } else { "" }, m.unsigned_abs()));
            put(&mut out, "END:VALARM");
        }
        put(&mut out, "END:VEVENT");
    }
    put(&mut out, "END:VCALENDAR");
    out
}

/// A zone's changes over the years the events are in and ten more, for the
/// programs that do not know it by its name
fn zone(out: &mut String, name: &str, from: i16, to: i16) {
    let Ok(tz) = TimeZone::get(name) else { return };
    let begins = date(from.saturating_sub(1).max(1970), 1, 1).to_datetime(Time::midnight());
    let ends = to.max(from).saturating_add(10).max(begins.year() + 1);
    let Some(start) = moment(begins, &TimeZone::UTC) else { return };
    let offset = |secs: i32| {
        let (s, a) = (if secs < 0 { '-' } else { '+' }, secs.unsigned_abs());
        let mut o = format!("{s}{:02}{:02}", a / 3600, a / 60 % 60);
        if a % 60 != 0 {
            let _ = write!(o, "{:02}", a % 60);
        }
        o
    };
    put(out, "BEGIN:VTIMEZONE");
    put(out, &format!("TZID:{name}"));
    let mut before = tz.to_offset(start).seconds();
    let mut part = |dst: bool, at: DateTime, before: i32, after: i32| {
        let kind = if dst { "DAYLIGHT" } else { "STANDARD" };
        put(out, &format!("BEGIN:{kind}"));
        put(out, &format!("DTSTART:{}", compact(at)));
        put(out, &format!("TZOFFSETFROM:{}", offset(before)));
        put(out, &format!("TZOFFSETTO:{}", offset(after)));
        put(out, &format!("END:{kind}"));
    };
    part(tz.to_offset_info(start).dst() == Dst::Yes, begins, before, before);
    for t in tz.following(start).take(500) {
        // the clock as it was read just before
        let Ok(on_the_wall) = TimeZone::UTC.to_datetime(t.timestamp()).checked_add(Span::new().seconds(before)) else { break };
        if on_the_wall.year() > ends {
            break;
        }
        let after = t.offset().seconds();
        part(t.dst() == Dst::Yes, on_the_wall, before, after);
        before = after;
    }
    put(out, "END:VTIMEZONE");
}
