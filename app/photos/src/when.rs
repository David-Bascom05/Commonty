//! Dates in words: "yesterday", "last summer", "last Friday", "summer 2025"
//! (docs/design/photos.md, Dates in words). Pure: words, today and which half
//! of the earth in, days out. Years, months and "24 december" are the
//! search's own (photos_search.rs), which asks this for the rest.
use commonty_photos_core::dates::{read, Sure};
use commonty_photos_core::index::civil;

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const WEEK: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

/// What a date in words is measured from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// today where the person is: days since 1970
    pub day: i64,
    /// south of the equator, where summer is in January
    pub south: bool,
}

/// The days some words mean.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Days {
    /// from one day to another, both with it
    From(i64, i64),
    /// one day of every week, Monday 0
    Weekday(i64),
    /// three months of every year, from this one on
    Season(i64),
}

impl Days {
    /// Whether every day from the first to the last is one of them.
    pub fn hold(&self, (first, last): (i64, i64)) -> bool {
        match *self {
            Days::From(a, b) => a <= first && last <= b,
            // (no more than a year need be looked at)
            _ => (first..=last.min(first + 366)).all(|d| self.holds(d)),
        }
    }
    pub fn holds(&self, day: i64) -> bool {
        match *self {
            Days::From(a, b) => (a..=b).contains(&day),
            Days::Weekday(w) => weekday(day) == w,
            Days::Season(first) => (civil(day).1 - first).rem_euclid(12) < 3,
        }
    }
}

// 1970-01-01 was a Thursday
fn weekday(day: i64) -> i64 { (day + 3).rem_euclid(7) }

// the day a month begins, months counted from year 0 (the inverse of civil)
fn begins(month: i64) -> i64 {
    let (y, m) = (month.div_euclid(12), month.rem_euclid(12) + 1);
    let y = y - i64::from(m <= 2);
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

// a season's first month
fn season(word: &str, south: bool) -> Option<i64> {
    let north = match word { "spring" => 3, "summer" => 6, "autumn" | "fall" => 9, "winter" => 12, _ => return None };
    Some(if south { (north + 5) % 12 + 1 } else { north })
}

// a word for a day of the week, whole or its first three letters or more
fn day_of_week(word: &str) -> Option<i64> {
    WEEK.iter().position(|d| word == *d || (word.len() >= 3 && word.len() < 6 && d.starts_with(word))).map(|i| i as i64)
}

fn year(word: &str) -> Option<i64> { (word.len() == 4 && word.bytes().all(|b| b.is_ascii_digit())).then(|| word.parse().ok()).flatten() }

// the times `len` months long that begin every `every` months, `first` among
// them: the one now, or the latest begun; with `last`, the latest that ended
fn latest(now: i64, first: i64, every: i64, len: i64, last: bool) -> Days {
    let (y, m, _) = civil(now);
    let this = y * 12 + m - 1;
    let mut from = first + (this - first).div_euclid(every) * every;
    if last && begins(from + len) > now { from -= every; }
    Days::From(begins(from), begins(from + len) - 1)
}

// what "last" or "this" says with the word after it
fn relative(last: bool, of: &str, now: Now) -> Option<Days> {
    let monday = now.day - weekday(now.day);
    Some(match of {
        "week" => { let from = monday - if last { 7 } else { 0 }; Days::From(from, from + 6) }
        "weekend" => { let sat = monday + 5; let from = if last && now.day <= sat + 1 { sat - 7 } else { sat }; Days::From(from, from + 1) }
        "month" => latest(now.day, 0, 1, 1, last),
        "year" => latest(now.day, 0, 12, 12, last),
        _ => {
            if let Some(w) = day_of_week(of) {
                let back = (weekday(now.day) - w).rem_euclid(7);
                let day = now.day - if last && back == 0 { 7 } else { back };
                return Some(Days::From(day, day));
            }
            if let Some(first) = season(of, now.south) { return Some(latest(now.day, first - 1, 12, 3, last)); }
            let m = MONTHS.iter().position(|m| of == *m || (of.len() >= 3 && m.starts_with(of)))? as i64;
            latest(now.day, m, 12, 1, last)
        }
    })
}

/// The days the words at `at` begin to say, and how many words say them.
/// None where they say none.
pub fn when(words: &[String], at: usize, now: Now) -> Option<(usize, Days)> {
    let word = words.get(at)?.as_str();
    let next = words.get(at + 1).map(String::as_str);
    match word {
        "today" => return Some((1, Days::From(now.day, now.day))),
        "yesterday" => return Some((1, Days::From(now.day - 1, now.day - 1))),
        "last" | "this" => return relative(word == "last", next?, now).map(|d| (2, d)),
        _ => {}
    }
    // "1990s", "the 90s", as a date that is no surer is written
    let decade = |w: &str| (w.ends_with('s') && w.contains(|c: char| c.is_ascii_digit())).then(|| read(w).ok()).flatten().filter(|d| d.sure == Sure::Decade)
        .map(|d| { let from = d.local.div_euclid(86_400); Days::From(from, begins((civil(from).0 + 10) * 12) - 1) });
    if let Some(days) = decade(word) { return Some((1, days)); }
    if word == "the" { return next.and_then(decade).map(|d| (2, d)); }
    if let Some(first) = season(word, now.south) {
        // one over the new year is the year's it begins in
        return Some(match next.and_then(year) {
            Some(y) => (2, Days::From(begins(y * 12 + first - 1), begins(y * 12 + first + 2) - 1)),
            None => (1, Days::Season(first)),
        });
    }
    day_of_week(word).map(|w| (1, Days::Weekday(w)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(y: i64, m: i64, d: i64) -> i64 { begins(y * 12 + m - 1) + d - 1 }
    fn said(text: &str, day: i64, south: bool) -> Option<(usize, Days)> {
        when(&text.split(' ').map(String::from).collect::<Vec<_>>(), 0, Now { day, south })
    }
    fn span(text: &str, today: (i64, i64, i64), south: bool) -> String {
        match said(text, on(today.0, today.1, today.2), south) {
            Some((n, Days::From(a, b))) => { assert_eq!(n, text.split(' ').count(), "{text}"); let f = |d| { let (y, m, d) = civil(d); format!("{y}-{m:02}-{d:02}") }; format!("{} {}", f(a), f(b)) }
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn a_month_begins_where_the_calendar_has_it() {
        for day in (-800_000..800_000).step_by(13) { let (y, m, d) = civil(day); assert_eq!(on(y, m, d), day); }
        assert_eq!(weekday(on(2027, 1, 1)), 4, "a Friday");
    }

    #[test]
    fn last_is_the_latest_that_ended_and_this_the_one_now() {
        // 2027-01-01, a Friday
        let d = (2027, 1, 1);
        for (text, want) in [
            ("today", "2027-01-01 2027-01-01"), ("yesterday", "2026-12-31 2026-12-31"),
            ("this week", "2026-12-28 2027-01-03"), ("last week", "2026-12-21 2026-12-27"),
            ("last weekend", "2026-12-26 2026-12-27"), ("this weekend", "2027-01-02 2027-01-03"),
            ("this month", "2027-01-01 2027-01-31"), ("last month", "2026-12-01 2026-12-31"),
            ("this year", "2027-01-01 2027-12-31"), ("last year", "2026-01-01 2026-12-31"),
            ("last friday", "2026-12-25 2026-12-25"), ("this friday", "2027-01-01 2027-01-01"), ("last thu", "2026-12-31 2026-12-31"),
            ("last may", "2026-05-01 2026-05-31"), ("last january", "2026-01-01 2026-01-31"), ("this january", "2027-01-01 2027-01-31"),
            ("last summer", "2026-06-01 2026-08-31"), ("last autumn", "2026-09-01 2026-11-30"), ("last fall", "2026-09-01 2026-11-30"),
            ("last winter", "2025-12-01 2026-02-28"), ("this winter", "2026-12-01 2027-02-28"), ("this summer", "2026-06-01 2026-08-31"),
            ("summer 2025", "2025-06-01 2025-08-31"), ("winter 2023", "2023-12-01 2024-02-29"),
        ] { assert_eq!(span(text, d, false), want, "{text}"); }
        // in the middle of one, and the day after it
        assert_eq!(span("last summer", (2026, 7, 10), false), "2025-06-01 2025-08-31");
        assert_eq!(span("last summer", (2026, 9, 1), false), "2026-06-01 2026-08-31");
        assert_eq!(span("last weekend", (2026, 12, 28), false), "2026-12-26 2026-12-27");
    }

    #[test]
    fn summer_is_in_january_south_of_the_equator() {
        assert_eq!(span("last summer", (2027, 1, 1), true), "2025-12-01 2026-02-28");
        assert_eq!(span("summer 2025", (2027, 1, 1), true), "2025-12-01 2026-02-28");
        assert_eq!(span("last winter", (2027, 1, 1), true), "2026-06-01 2026-08-31");
        assert_eq!(span("last spring", (2027, 1, 1), true), "2026-09-01 2026-11-30");
        assert_eq!(span("last autumn", (2027, 1, 1), true), "2026-03-01 2026-05-31");
    }

    #[test]
    fn a_season_or_a_weekday_alone_is_of_every_year() {
        let (_, summer) = said("summer", 0, false).unwrap();
        assert!(summer.holds(on(2019, 7, 4)) && summer.holds(on(2020, 8, 31)) && !summer.holds(on(2020, 9, 1)));
        let (_, winter) = said("winter", 0, false).unwrap();
        assert!(winter.holds(on(2020, 1, 1)) && winter.holds(on(2020, 12, 1)) && !winter.holds(on(2020, 3, 1)));
        let (_, friday) = said("friday", 0, false).unwrap();
        assert!(friday.holds(on(2027, 1, 1)) && friday.holds(on(2026, 12, 25)) && !friday.holds(on(2027, 1, 2)));
    }

    #[test]
    fn a_decade_is_its_ten_years() {
        for t in ["1990s", "the 90s", "90s", "the 1990s"] { assert_eq!(span(t, (2027, 1, 1), false), "1990-01-01 1999-12-31", "{t}"); }
        for t in ["the", "the house", "iphone 4s", "x100s"] { assert_eq!(said(t, 0, false), None, "{t}"); }
    }

    #[test]
    fn other_words_say_no_day() {
        for text in ["", "last", "this", "last boat", "mo", "summers", "fridays", "2025", "may", "last 2025", "sundae"] { assert_eq!(said(text, 20_819, false), None, "{text}"); }
        // a year no calendar has is only looked for
        assert!(said("summer 0000", 0, false).is_some() && said("summer 99999", 0, false).unwrap().0 == 1);
    }
}
