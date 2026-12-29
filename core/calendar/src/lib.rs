//! Calendar (docs/design/calendar.md), as far as it needs no storage and no
//! window: when an event is, which days a repeating one falls on, what a
//! calendar file holds, and when to remind. Files and invitations come from
//! anywhere, so everything is bounded and nothing is ever fetched
mod files;
mod repeat;
mod seen;
mod when;
mod zones;

pub use files::{read, write, LeftOut, Method, Read, What};
pub use repeat::{Every, Rule};
pub use seen::{reminders, seen, Due, Seen};
pub use when::{When, Zone};
pub use zones::known;

use jiff::civil::Date;

/// Most events in a file
pub const MOST_EVENTS: usize = 50_000;
/// Most bytes of a title or a place
pub const MOST_WORDS: usize = 4 * 1024;
/// Most bytes of an event's notes
pub const MOST_NOTES: usize = 32 * 1024;
/// Most bytes of the lines kept for an event without being shown
pub const MOST_MORE: usize = 8 * 1024;
/// Most days taken out of one repeating event
pub const MOST_SKIPPED: usize = 1_000;
/// Most reminders of one event
pub const MOST_REMIND: usize = 10;
/// Most bytes of a file
pub const MOST_FILE: usize = 64 * 1024 * 1024;
/// The years an event may be in
pub const YEARS: std::ops::RangeInclusive<i16> = 1600..=2199;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// its own name, the same in a file and in the app
    pub uid: String,
    pub title: String,
    pub place: String,
    pub notes: String,
    pub when: When,
    /// the days of a repeating event that were taken out, in its zone
    pub skipped: Vec<Date>,
    /// stands for one day of a repeating event: which event, and which day
    pub of: Option<(String, Date)>,
    /// minutes before it begins; below zero, after
    pub remind: Vec<i32>,
    /// of an invitation: its version, and the address it says it is from
    pub seq: u32,
    pub from: String,
    /// lines of a file shown nowhere, one each, so that they go out again
    pub more: String,
}
