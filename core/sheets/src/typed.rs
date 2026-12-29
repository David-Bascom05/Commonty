//! What a person types into a cell, as Excel takes it: a number, a share, a
//! day, a time, yes or no, or words; and a cell as it is typed again
use crate::styles::Shape;
use crate::{Order, Value};

#[derive(Debug, PartialEq)]
pub(crate) struct Typed {
    pub(crate) value: Value,
    /// the number of the format a plain cell gets with it
    pub(crate) format: Option<u32>,
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
/// the day after the last one Excel knows, 31 December 9999
const DAYS: i64 = 2_958_466;

/// Days from 1 January 1970, of a day there is
pub(crate) fn civil(y: i64, m: i64, d: i64) -> Option<i64> {
    let long = match m {
        2 => 28 + i64::from((y % 4 == 0 && y % 100 != 0) || y % 400 == 0),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(1..=long).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    Some(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468)
}
/// Year, month and day of days from 1 January 1970
pub(crate) fn day(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

/// A day's number in the file: from 1900, with a 29 February it never had, or from 1904
pub(crate) fn serial(y: i64, m: i64, d: i64, from_1904: bool) -> Option<i64> {
    if from_1904 {
        return civil(y, m, d).map(|n| n + 24_107).filter(|n| (0..DAYS - 1462).contains(n));
    }
    if (y, m, d) == (1900, 2, 29) {
        return Some(60);
    }
    civil(y, m, d).map(|n| n + 25_569).map(|n| if n <= 60 { n - 1 } else { n }).filter(|n| (1..DAYS).contains(n))
}
pub(crate) fn unserial(n: i64, from_1904: bool) -> Option<(i64, i64, i64)> {
    if !(0..DAYS - if from_1904 { 1462 } else { 0 }).contains(&n) {
        return None;
    }
    Some(match (from_1904, n) {
        (true, _) => day(n - 24_107),
        (_, 0) => (1900, 1, 0),
        (_, 60) => (1900, 2, 29),
        _ => day(if n < 60 { n + 1 } else { n } - 25_569),
    })
}

/// A number as Excel keeps it, 15 digits: 0.1 + 0.2 is 0.3
pub(crate) fn digits(n: f64) -> String {
    let n = format!("{n:.14e}").parse::<f64>().unwrap_or(n);
    if n != 0.0 && !(1e-9..1e20).contains(&n.abs()) { format!("{n:E}") } else { n.to_string() }
}

// 1234, 1,234.5, .5, 1e6: only commas that part thousands
fn number(s: &str) -> Option<(f64, bool, bool)> {
    let (whole, rest) = s.split_at(s.find(['.', 'e', 'E']).unwrap_or(s.len()));
    let parted = whole.contains(',');
    if parted {
        let mut parts = whole.split(',');
        if !(1..=3).contains(&parts.next()?.len()) || parts.any(|p| p.len() != 3) {
            return None;
        }
    }
    let plain = whole.replace(',', "") + rest;
    let ok = plain.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-')) && plain.bytes().any(|c| c.is_ascii_digit());
    let n: f64 = plain.parse().ok().filter(|n: &f64| ok && n.is_finite())?;
    Some((n, parted, rest.contains('.')))
}

fn year(s: &str, now: i64) -> Option<i64> {
    let n: i64 = s.parse().ok()?;
    match s.len() {
        // as Excel reads two digits
        1 | 2 => Some(if n < 30 { 2000 + n } else { 1900 + n }),
        4 => Some(n),
        0 => Some(now),
        _ => None,
    }
}
fn date(s: &str, order: Order, now: i64, from_1904: bool) -> Option<i64> {
    let small = |s: &str| s.parse::<i64>().ok().filter(|_| (1..=2).contains(&s.len()));
    let month = |s: &str| {
        let s = s.trim_end_matches('.').to_lowercase();
        MONTHS.iter().position(|m| s.len() >= 3 && m.starts_with(&s)).map(|m| m as i64 + 1)
    };
    let parts: Vec<&str> = s.split([' ', '-', '/', ',', '.']).filter(|p| !p.is_empty()).collect();
    let (y, m, d) = match parts[..] {
        [a, b, c] if a.len() == 4 => (a.parse().ok()?, small(b).or_else(|| month(b))?, small(c)?),
        [a, b, c] if month(a).is_some() => (year(c, now)?, month(a)?, small(b)?),
        [a, b, c] if month(b).is_some() => (year(c, now)?, month(b)?, small(a)?),
        [a, b, c] => match order {
            Order::Mdy => (year(c, now)?, small(a)?, small(b)?),
            Order::Dmy => (year(c, now)?, small(b)?, small(a)?),
            Order::Ymd => (year(a, now)?, small(b)?, small(c)?),
        },
        [a, b] if month(a).is_some() => (now, month(a)?, small(b)?),
        [a, b] if month(b).is_some() => (now, month(b)?, small(a)?),
        // 1.5 is a number, 1/5 a day of this year
        [a, b] if s.contains('/') => if order == Order::Dmy { (now, small(b)?, small(a)?) } else { (now, small(a)?, small(b)?) },
        _ => return None,
    };
    serial(y, m, d, from_1904)
}
fn time(s: &str) -> Option<(f64, bool)> {
    let low = s.to_lowercase();
    let (clock, half) = match low.strip_suffix("am").map(|c| (c, 0.0)).or_else(|| low.strip_suffix("pm").map(|c| (c, 12.0))) {
        Some((c, h)) => (c.trim_end(), Some(h)),
        None => (&low[..], None),
    };
    let parts: Vec<&str> = clock.split(':').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| !(1..=2).contains(&p.len()) || !p.bytes().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let n: Vec<f64> = parts.iter().filter_map(|p| p.parse().ok()).collect();
    if n[1] >= 60.0 || n.get(2).is_some_and(|s| *s >= 60.0) {
        return None;
    }
    let hours = match half {
        Some(h) if (1.0..=12.0).contains(&n[0]) => n[0] % 12.0 + h,
        None if n[0] < 24.0 => n[0],
        _ => return None,
    };
    Some(((hours * 3600.0 + n[1] * 60.0 + n.get(2).copied().unwrap_or(0.0)) / 86_400.0, n.len() == 3))
}

/// What `s` is, typed into a cell of the shape `shape`. `now`: this year
pub(crate) fn read(s: &str, shape: Shape, order: Order, now: i64, from_1904: bool) -> Typed {
    let plain = |value| Typed { value, format: None };
    let text = |s: &str| plain(Value::Text(s.into()));
    if let Some(own) = s.strip_prefix('\'') {
        return text(own);
    }
    if shape == Shape::Text && !s.is_empty() {
        return text(s);
    }
    let t = s.trim();
    if t.is_empty() {
        return if s.is_empty() { plain(Value::Empty) } else { text(s) };
    }
    match t.to_uppercase().as_str() {
        "TRUE" => return plain(Value::Bool(true)),
        "FALSE" => return plain(Value::Bool(false)),
        e if crate::formula::ERRORS.contains(&e) => return plain(Value::Error(e.into())),
        _ => {}
    }
    let with = |n: f64, id: u32| Typed { value: Value::Number(n), format: Some(id) };
    // (12), -$5, 12%, 1,234.5
    let (inner, minus) = match t.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
        Some(x) => (x, true),
        None => t.strip_prefix('-').map_or((t.strip_prefix('+').unwrap_or(t), false), |x| (x, true)),
    };
    let (inner, money) = inner.strip_prefix('$').map_or((inner, false), |x| (x, true));
    let (inner, share) = inner.strip_suffix('%').map_or((inner, false), |x| (x.trim_end(), true));
    if let Some((n, parted, point)) = number(inner).filter(|_| !(money && share)) {
        let n = if minus && n != 0.0 { -n } else { n };
        // a cell of shares takes 12 for 12%, as Excel puts the sign there itself
        if share || shape == Shape::Percent {
            // (12.3 / 100 is 0.123 when it is read, not a little less)
            let n = format!("{n:e}").split_once('e').and_then(|(m, e)| format!("{m}e{}", e.parse::<i32>().ok()? - 2).parse().ok()).unwrap_or(n / 100.0);
            return with(n, if point { 10 } else { 9 });
        }
        return match (money, parted) {
            (true, _) => with(n, if point { 8 } else { 6 }),
            (_, true) => with(n, if point { 4 } else { 3 }),
            _ if inner.contains(['e', 'E']) => with(n, 11),
            _ => plain(Value::Number(n)),
        };
    }
    if let Some((n, seconds)) = time(t) {
        return with(n, if t.to_lowercase().ends_with('m') { if seconds { 19 } else { 18 } } else if seconds { 21 } else { 20 });
    }
    if let Some(n) = date(t, order, now, from_1904) {
        return with(n as f64, 14);
    }
    // a day and a time: "2026-12-24 18:30"
    for (at, _) in t.match_indices(' ') {
        if let (Some(d), Some((n, _))) = (date(&t[..at], order, now, from_1904), time(t[at..].trim_start())) {
            return with(d as f64 + n, 22);
        }
    }
    text(s)
}

/// A cell as it would be typed: read again, it is the same
pub(crate) fn said(v: &Value, shape: Shape, order: Order, now: i64, from_1904: bool) -> String {
    let same = |s: &String, n: f64| matches!(read(s, shape, order, now, from_1904).value, Value::Number(m) if m == n || digits(m) == digits(n));
    match v {
        Value::Empty => String::new(),
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Value::Error(e) => e.to_string(),
        Value::Text(s) => {
            let again = read(s, shape, order, now, from_1904);
            if again.value == *v && !s.starts_with('=') { s.to_string() } else { format!("'{s}") }
        }
        Value::Number(n) => {
            let n = *n;
            let shown = match shape {
                Shape::Percent => {
                    let s = digits(n * 100.0);
                    Some(format!("{s}%"))
                }
                Shape::Date | Shape::Time | Shape::Both => moment(n, shape, order, from_1904),
                _ => None,
            };
            // one that would lose something is typed as the number it is
            shown.filter(|s| same(s, n)).unwrap_or_else(|| digits(n))
        }
    }
}

fn moment(n: f64, shape: Shape, order: Order, from_1904: bool) -> Option<String> {
    let secs = (n * 86_400.0).round();
    if !(0.0..DAYS as f64 * 86_400.0).contains(&secs) {
        return None;
    }
    let (d, s) = ((secs / 86_400.0).floor() as i64, (secs % 86_400.0) as i64);
    let clock = if s % 60 == 0 { format!("{:02}:{:02}", s / 3600, s / 60 % 60) } else { format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) };
    if shape == Shape::Time && d == 0 {
        return Some(clock);
    }
    let (y, m, day) = unserial(d, from_1904)?;
    let date = match order {
        Order::Mdy => format!("{m}/{day}/{y}"),
        Order::Dmy => format!("{day}/{m}/{y}"),
        Order::Ymd => format!("{y:04}-{m:02}-{day:02}"),
    };
    Some(if s == 0 { date } else { format!("{date} {clock}") })
}
