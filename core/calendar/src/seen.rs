//! What a view shows and when to remind, from the events as they are kept
use crate::when::moment;
use crate::{Event, Zone};
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use std::collections::{HashMap, HashSet};

/// Most of one event in one view
const MOST_OF_ONE: usize = 1_000;

/// One event, or one day of a repeating one, on the clock of whoever looks
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// its place in the list given
    pub event: usize,
    /// which day of a repeating event it is, in the event's own zone
    pub on: Date,
    pub start: DateTime,
    pub end: DateTime,
    pub days: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub at: Timestamp,
    pub event: usize,
    pub on: Date,
    pub start: DateTime,
}

/// What lies between two days, both counted, for someone in `here`, in order
pub fn seen(events: &[Event], from: Date, to: Date, here: &TimeZone) -> Vec<Seen> {
    let changed = changed(events);
    let mut out: Vec<Seen> = Vec::new();
    for (i, e) in events.iter().enumerate() {
        each(e, i, &changed, from, to, here, &mut |s| {
            // one with no length counts on the day it is; one that ends at
            // midnight is not on the day that begins then
            if s.start.date() <= to && (s.end > from.to_datetime(Time::midnight()) || s.start.date() >= from) {
                out.push(s);
            }
        });
    }
    out.sort_by(|a, b| (a.start, !a.days, b.end, a.event).cmp(&(b.start, !b.days, a.end, b.event)));
    out
}

/// The reminders after `after` and up to `until`, the next first
pub fn reminders(events: &[Event], after: Timestamp, until: Timestamp, here: &TimeZone, most: usize) -> Vec<Due> {
    let changed = changed(events);
    let mut out = Vec::new();
    for (i, e) in events.iter().enumerate().filter(|(_, e)| !e.remind.is_empty()) {
        // the days whose reminders can fall between the two
        let (early, late) = (e.remind.iter().copied().max().unwrap_or(0).max(0), e.remind.iter().copied().min().unwrap_or(0).min(0));
        let day = |t: Timestamp, minutes: i32| here.to_datetime(t).date().checked_add(Span::new().days(i64::from(minutes).div_euclid(1440))).unwrap_or(Date::MAX);
        each(e, i, &changed, day(after, late), day(until, early + 1439), here, &mut |s| {
            let Some(start) = moment(s.start, here) else { return };
            for minutes in &e.remind {
                // of whole days it is an hour of the clock: nine is nine on
                // the day the clocks change too
                let on_the_wall = || moment(s.start.checked_sub(Span::new().minutes(i64::from(*minutes))).ok()?, here);
                let at = match s.days {
                    true => on_the_wall().unwrap_or(start).as_second(),
                    false => start.as_second().saturating_sub(i64::from(*minutes) * 60),
                };
                if at > after.as_second() && at <= until.as_second() {
                    out.extend(Timestamp::from_second(at).ok().map(|at| Due { at, event: i, on: s.on, start: s.start }));
                }
            }
        });
    }
    out.sort_by_key(|d| (d.at, d.start, d.event));
    out.dedup();
    out.truncate(most);
    out
}

/// The days of repeating events that stand as events of their own
fn changed(events: &[Event]) -> HashMap<&str, HashSet<Date>> {
    let mut out: HashMap<&str, HashSet<Date>> = HashMap::new();
    for (uid, on) in events.iter().filter_map(|e| e.of.as_ref()) {
        out.entry(uid).or_default().insert(*on);
    }
    out
}

/// Each time of one event that may lie between two days of `here`
fn each(e: &Event, i: usize, changed: &HashMap<&str, HashSet<Date>>, from: Date, to: Date, here: &TimeZone, show: &mut dyn FnMut(Seen)) {
    let w = &e.when;
    let first = w.start.date();
    let zone = w.zone(here);
    let on_the_wall = |t: DateTime| match w.zone {
        Zone::Of(_) => moment(t, &zone).map(|m| here.to_datetime(m)),
        Zone::Days | Zone::Here => Some(t),
    };
    let mut one = |on: Date| {
        let Some((start, end)) = w.on(on) else { return };
        if let (Some(start), Some(end)) = (on_the_wall(start), on_the_wall(end)) {
            show(Seen { event: i, on: e.of.as_ref().map_or(on, |(_, on)| *on), start, end: end.max(start), days: w.zone == Zone::Days });
        }
    };
    let Some(rule) = &w.repeat else { return one(first) };
    // a clock elsewhere is at most a day away, and a long one began before
    let long = first.until(w.end.date()).map_or(0, |s| i64::from(s.get_days()));
    let from = from.checked_sub(Span::new().days(long + 2)).unwrap_or(Date::MIN);
    let to = to.checked_add(Span::new().days(2)).unwrap_or(Date::MAX);
    let skipped: HashSet<&Date> = e.skipped.iter().collect();
    let other = if e.of.is_none() { changed.get(e.uid.as_str()) } else { None };
    for on in rule.days(first, from, to, MOST_OF_ONE) {
        if !skipped.contains(&on) && !other.is_some_and(|o| o.contains(&on)) {
            one(on);
        }
    }
}
