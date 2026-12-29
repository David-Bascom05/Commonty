//! Which days a repeating event falls on: the repeat rules of calendar files
//! (RFC 5545), at most one a day. Worked out only for the days looked at
use crate::YEARS;
use jiff::civil::{date, Date, Weekday};
use jiff::Span;
use std::fmt::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Every {
    Day,
    Week,
    Month,
    Year,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub every: Every,
    /// every second, third, ... of them
    pub step: u16,
    /// the last day it may fall on. A number of times is turned into this
    /// once, when it is set (`Rule::times`)
    pub until: Option<Date>,
    /// weekdays; with a number, that one of the month or year, from its end
    /// below zero
    pub days: Vec<(i8, Weekday)>,
    /// days of the month, from its end below zero
    pub month_days: Vec<i8>,
    pub months: Vec<i8>,
    /// which of a week's, month's or year's days found by the rest count
    pub places: Vec<i16>,
    pub week_starts: Weekday,
}

const DAYS: [(&str, Weekday); 7] =
    [("MO", Weekday::Monday), ("TU", Weekday::Tuesday), ("WE", Weekday::Wednesday), ("TH", Weekday::Thursday), ("FR", Weekday::Friday), ("SA", Weekday::Saturday), ("SU", Weekday::Sunday)];
const MOST_STEP: u16 = 1_000;
// numbers in one part of a rule
const MOST_NUMBERS: usize = 60;

impl Rule {
    pub fn every(every: Every) -> Rule {
        Rule { every, step: 1, until: None, days: Vec::new(), month_days: Vec::new(), months: Vec::new(), places: Vec::new(), week_starts: Weekday::Monday }
    }

    /// Ends with the `n`th time, the first day counted
    pub fn times(mut self, start: Date, n: u32) -> Rule {
        self.until = None;
        let (mut last, mut seen) = (start, 0);
        self.each(start, start, Date::MAX, &mut |d| {
            last = d;
            seen += 1;
            seen < n
        });
        // more than the years hold is without an end
        self.until = (seen >= n || n == 0).then_some(last);
        self
    }

    /// The days from `from` to `to`, both counted, the first `most` of them
    pub fn days(&self, start: Date, from: Date, to: Date, most: usize) -> Vec<Date> {
        let mut out = Vec::new();
        if most > 0 {
            self.each(start, from, to, &mut |d| {
                out.push(d);
                out.len() < most
            });
        }
        out
    }

    /// Each day from `from` to `to`, in order, while `go` says so
    fn each(&self, start: Date, from: Date, to: Date, go: &mut dyn FnMut(Date) -> bool) {
        let end = self.until.unwrap_or(to).min(to).min(date(*YEARS.end(), 12, 31));
        // the day it was made for counts, whether or not the rule names it
        if start >= from && start <= to && !go(start) {
            return;
        }
        let step = i64::from(self.step.max(1));
        // the periods before `from` are passed over at once
        let first = match self.every {
            Every::Day => days_between(start, from) / step,
            Every::Week => days_between(start, from) / 7 / step,
            Every::Month => (i64::from(from.year()) * 12 + i64::from(from.month()) - i64::from(start.year()) * 12 - i64::from(start.month())) / step,
            Every::Year => (i64::from(from.year()) - i64::from(start.year())) / step,
        };
        let mut n = (first - 1).max(0);
        loop {
            let Some((begins, mut found)) = self.period(start, n * step) else { return };
            if begins > end {
                return;
            }
            found.sort_unstable();
            found.dedup();
            if !self.places.is_empty() {
                let len = found.len() as i64;
                let mut at: Vec<i64> = self.places.iter().map(|&p| if p > 0 { i64::from(p) - 1 } else { len + i64::from(p) }).filter(|p| (0..len).contains(p)).collect();
                at.sort_unstable();
                at.dedup();
                found = at.into_iter().map(|i| found[i as usize]).collect();
            }
            for d in found {
                if d > end {
                    return;
                }
                if d > start && d >= from && !go(d) {
                    return;
                }
            }
            n += 1;
        }
    }

    /// The first day of the period `n` after the start's, and its days
    fn period(&self, start: Date, n: i64) -> Option<(Date, Vec<Date>)> {
        let month_fits = |d: Date| self.months.is_empty() || self.months.contains(&d.month());
        let weekday_fits = |d: Date| self.days.is_empty() || self.days.iter().any(|(_, w)| *w == d.weekday());
        let day_fits = |d: Date| self.month_days.is_empty() || self.month_days.iter().any(|&m| from_end(m, d.days_in_month()) == Some(d.day()));
        match self.every {
            Every::Day => {
                let d = later(start, n)?;
                Some((d, if month_fits(d) && weekday_fits(d) && day_fits(d) { vec![d] } else { vec![] }))
            }
            Every::Week => {
                let begins = later(start, -ahead(self.week_starts, start.weekday()) + n * 7)?;
                let on = |i: i64| later(begins, i).filter(|d| if self.days.is_empty() { d.weekday() == start.weekday() } else { weekday_fits(*d) });
                Some((begins, (0..7).filter_map(on).filter(|d| month_fits(*d)).collect()))
            }
            Every::Month => {
                let all = i64::from(start.year()) * 12 + i64::from(start.month()) - 1 + n;
                let first = Date::new(i16::try_from(all.div_euclid(12)).ok()?, all.rem_euclid(12) as i8 + 1, 1).ok()?;
                Some((first, if month_fits(first) { self.month(first, start.day()) } else { vec![] }))
            }
            Every::Year => {
                let first = Date::new(i16::try_from(i64::from(start.year()) + n).ok()?, 1, 1).ok()?;
                let month = |m: i8| Date::new(first.year(), m, 1).ok();
                let found = if !self.months.is_empty() {
                    self.months.iter().filter_map(|&m| month(m)).flat_map(|m| self.month(m, start.day())).collect()
                } else if !self.month_days.is_empty() {
                    (1..=12).filter_map(month).flat_map(|m| self.month(m, start.day())).collect()
                } else if !self.days.is_empty() {
                    weekdays(&self.days, first, first.last_of_year())
                } else {
                    Date::new(first.year(), start.month(), start.day()).into_iter().collect()
                };
                Some((first, found))
            }
        }
    }

    fn month(&self, first: Date, day: i8) -> Vec<Date> {
        let last = first.last_of_month();
        let on = |d: i8| Date::new(first.year(), first.month(), d).ok();
        match (self.month_days.is_empty(), self.days.is_empty()) {
            // a month without that day has none
            (true, true) => on(day).into_iter().collect(),
            (true, false) => weekdays(&self.days, first, last),
            (false, bare) => {
                let named = if bare { Vec::new() } else { weekdays(&self.days, first, last) };
                self.month_days.iter().filter_map(|&m| from_end(m, last.day())).filter_map(on).filter(|d| bare || named.contains(d)).collect()
            }
        }
    }

    // -- as text --

    /// As calendar files write it
    pub fn text(&self) -> String {
        self.with_until(self.until.map(|d| format!("{:04}{:02}{:02}", d.year(), d.month(), d.day())))
    }

    pub(crate) fn with_until(&self, until: Option<String>) -> String {
        let mut s = String::from("FREQ=");
        s.push_str(match self.every {
            Every::Day => "DAILY",
            Every::Week => "WEEKLY",
            Every::Month => "MONTHLY",
            Every::Year => "YEARLY",
        });
        if self.step > 1 {
            let _ = write!(s, ";INTERVAL={}", self.step);
        }
        if let Some(u) = until {
            let _ = write!(s, ";UNTIL={u}");
        }
        let mut list = |name: &str, all: Vec<String>| {
            if !all.is_empty() {
                let _ = write!(s, ";{name}={}", all.join(","));
            }
        };
        let two = |w: Weekday| DAYS.iter().find(|(_, d)| *d == w).map_or("MO", |(n, _)| n);
        list("BYMONTH", self.months.iter().map(i8::to_string).collect());
        list("BYMONTHDAY", self.month_days.iter().map(i8::to_string).collect());
        list("BYDAY", self.days.iter().map(|&(n, w)| if n == 0 { two(w).to_string() } else { format!("{n}{}", two(w)) }).collect());
        list("BYSETPOS", self.places.iter().map(i16::to_string).collect());
        if self.week_starts != Weekday::Monday {
            let _ = write!(s, ";WKST={}", two(self.week_starts));
        }
        s
    }

    /// Reads what `text` writes
    pub fn parse(s: &str) -> Option<Rule> {
        match Rule::read(s)? {
            (rule, None, None) => Some(rule),
            (rule, Some(u), None) if u.len() == 8 => {
                let n = |r: std::ops::Range<usize>| u.get(r)?.parse::<i16>().ok();
                Some(Rule { until: Some(Date::new(n(0..4)?, n(4..6)? as i8, n(6..8)? as i8).ok()?), ..rule })
            }
            _ => None,
        }
    }

    /// A rule with its UNTIL and COUNT as written. None for one we would get
    /// wrong: oftener than daily, or by the week's or the year's numbers
    pub(crate) fn read(s: &str) -> Option<(Rule, Option<String>, Option<u32>)> {
        let mut rule = Rule::every(Every::Day);
        let (mut every, mut until, mut count) = (None, None, None);
        for part in s.trim().trim_end_matches(';').split(';') {
            let (name, value) = part.split_once('=')?;
            let value = value.trim().to_ascii_uppercase();
            match name.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    every = Some(match value.as_str() {
                        "DAILY" => Every::Day,
                        "WEEKLY" => Every::Week,
                        "MONTHLY" => Every::Month,
                        "YEARLY" => Every::Year,
                        _ => return None,
                    });
                }
                "INTERVAL" => rule.step = value.parse().ok().filter(|n| (1..=MOST_STEP).contains(n))?,
                "UNTIL" => until = Some(value),
                "COUNT" => count = Some(value.parse().ok().filter(|&n| n > 0)?),
                "BYMONTH" => rule.months = numbers(&value, 1..=12, false)?.into_iter().map(|n| n as i8).collect(),
                "BYMONTHDAY" => rule.month_days = numbers(&value, 1..=31, true)?.into_iter().map(|n| n as i8).collect(),
                "BYSETPOS" => rule.places = numbers(&value, 1..=366, true)?,
                "BYDAY" => rule.days = value.split(',').take(MOST_NUMBERS).map(|d| weekday(d.trim())).collect::<Option<_>>()?,
                "WKST" => rule.week_starts = weekday(&value).filter(|w| w.0 == 0)?.1,
                _ => return None,
            }
        }
        rule.every = every?;
        let numbered = rule.days.iter().any(|(n, _)| *n != 0);
        let wrong = match rule.every {
            Every::Day => numbered || !rule.places.is_empty(),
            Every::Week => numbered || !rule.month_days.is_empty(),
            Every::Month => rule.days.iter().any(|(n, _)| n.abs() > 5),
            Every::Year => false,
        };
        (!wrong).then_some((rule, until, count))
    }
}

fn weekday(s: &str) -> Option<(i8, Weekday)> {
    let at = s.len().checked_sub(2)?;
    let day = DAYS.iter().find(|(n, _)| s.get(at..) == Some(n))?.1;
    let n = match s.get(..at)? {
        "" => 0,
        n => n.parse::<i8>().ok().filter(|n| (1..=53).contains(&n.abs()))?,
    };
    Some((n, day))
}

fn numbers(s: &str, fits: std::ops::RangeInclusive<i16>, below: bool) -> Option<Vec<i16>> {
    let all: Vec<&str> = s.split(',').collect();
    if all.len() > MOST_NUMBERS {
        return None;
    }
    all.into_iter().map(|n| n.trim().parse::<i16>().ok().filter(|n| fits.contains(&if below { n.saturating_abs() } else { *n }))).collect()
}

/// Days from one weekday to the next that is `to`
fn ahead(from: Weekday, to: Weekday) -> i64 {
    i64::from((to.to_monday_zero_offset() - from.to_monday_zero_offset()).rem_euclid(7))
}

fn later(d: Date, days: i64) -> Option<Date> {
    d.checked_add(Span::new().try_days(days).ok()?).ok()
}

fn days_between(a: Date, b: Date) -> i64 {
    a.until(b).map_or(0, |s| i64::from(s.get_days()))
}

/// The day of the month `n` names, from its end below zero
fn from_end(n: i8, len: i8) -> Option<i8> {
    let d = if n < 0 { len + 1 + n } else { n };
    (1..=len).contains(&d).then_some(d)
}

/// The weekdays named between two days: every one, or the one its number says
fn weekdays(named: &[(i8, Weekday)], first: Date, last: Date) -> Vec<Date> {
    let mut out = Vec::new();
    for &(n, w) in named {
        let begins = later(first, ahead(first.weekday(), w));
        let all: Vec<Date> = std::iter::successors(begins, |d| later(*d, 7)).take_while(|d| *d <= last).collect();
        match n {
            0 => out.extend(all),
            n if n > 0 => out.extend(all.get(n as usize - 1)),
            n => out.extend(all.len().checked_sub(n.unsigned_abs().into()).and_then(|i| all.get(i))),
        }
    }
    out
}
