//! When an event is, as one value: moved on one device and made longer on
//! another, the later change stands as somebody made it
use crate::{Rule, YEARS};
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::Timestamp;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Zone {
    /// whole days, the same day everywhere; the end is the day after the last
    Days,
    /// the clock of wherever the person is
    Here,
    /// the clock of a place, by its name ("Europe/Berlin")
    Of(String),
}

/// The clock on the wall and its zone, never a moment: when a country changes
/// its rules, nine stays nine
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct When {
    pub start: DateTime,
    pub end: DateTime,
    pub zone: Zone,
    pub repeat: Option<Rule>,
}

impl When {
    /// None where it ends before it begins, is outside the years, has no such
    /// zone, or whole days that begin within one
    pub fn new(start: DateTime, end: DateTime, zone: Zone, repeat: Option<Rule>) -> Option<When> {
        let inside = YEARS.contains(&start.year()) && YEARS.contains(&end.year());
        let fits = match &zone {
            Zone::Days => end > start && start.time() == Time::midnight() && end.time() == Time::midnight(),
            Zone::Here => end >= start,
            Zone::Of(name) => end >= start && crate::known(name).as_deref() == Some(name),
        };
        (inside && fits).then_some(When { start, end, zone, repeat })
    }

    /// The end of the one that begins on `day`: as many days on, at the same
    /// time, so a night shift ends at six when the clocks change too
    pub(crate) fn on(&self, day: Date) -> Option<(DateTime, DateTime)> {
        let days = self.start.date().until(self.end.date()).ok()?.get_days();
        let last = day.checked_add(jiff::Span::new().days(days)).ok()?;
        Some((day.to_datetime(self.start.time()), last.to_datetime(self.end.time())))
    }

    /// Its zone, with `here` for what has none
    pub(crate) fn zone(&self, here: &TimeZone) -> TimeZone {
        match &self.zone {
            Zone::Of(name) => TimeZone::get(name).unwrap_or_else(|_| here.clone()),
            Zone::Days | Zone::Here => here.clone(),
        }
    }

    /// As it is stored: `start|end|zone|repeat`
    pub fn text(&self) -> String {
        let at = |t: DateTime| if self.zone == Zone::Days { t.date().to_string() } else { format!("{}T{:02}:{:02}:{:02}", t.date(), t.hour(), t.minute(), t.second()) };
        let zone = if let Zone::Of(name) = &self.zone { name } else { "" };
        format!("{}|{}|{zone}|{}", at(self.start), at(self.end), self.repeat.as_ref().map(Rule::text).unwrap_or_default())
    }

    pub fn parse(s: &str) -> Option<When> {
        let mut parts = s.split('|');
        let (start, end, zone, repeat) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        let timed = start.contains('T');
        let at = |s: &str| {
            if s.contains('T') != timed {
                return None;
            }
            if timed { s.parse::<DateTime>().ok() } else { s.parse::<Date>().ok().map(|d| d.to_datetime(Time::midnight())) }
        };
        let zone = match (timed, zone) {
            (false, "") => Zone::Days,
            (false, _) => return None,
            (true, "") => Zone::Here,
            (true, name) => Zone::Of(name.into()),
        };
        let repeat = if repeat.is_empty() { None } else { Some(Rule::parse(repeat)?) };
        When::new(at(start)?, at(end)?, zone, repeat)
    }
}

/// The moment a clock on the wall shows `at`: an hour that does not exist
/// moves on by what was left out, one that comes twice is the first
pub(crate) fn moment(at: DateTime, zone: &TimeZone) -> Option<Timestamp> {
    zone.to_ambiguous_timestamp(at).compatible().ok()
}
