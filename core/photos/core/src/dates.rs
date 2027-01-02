//! When and where a photo was taken, as the person corrected it (photos.md,
//! Dates and places: the spec). An entry's `taken`, `offset_minutes` and
//! `place` are always what is shown, so whatever reads an entry reads the
//! corrected ones. What was said, what the file says and what was said before
//! are beside them in `Item::dates`, and the three fields are worked out from
//! it (`settle`): that one field is all there is to move to another store.
//! The original file is never written.
use crate::exif::days_from_civil;
use crate::index::civil;
use crate::library::{Item, Place};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// How sure a date is. What is not sure stands at the beginning of its time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum Sure {
    #[default]
    Minute = 0,
    Day = 1,
    Month = 2,
    Season = 3,
    Year = 4,
    About = 5,
    Decade = 6,
}
impl From<u8> for Sure {
    // one of a later version is a date all the same
    fn from(n: u8) -> Sure {
        match n { 1 => Sure::Day, 2 => Sure::Month, 3 => Sure::Season, 4 => Sure::Year, 5 => Sure::About, 6 => Sure::Decade, _ => Sure::Minute }
    }
}
impl Sure {
    const NAMES: [&'static str; 7] = ["minute", "day", "month", "season", "year", "about", "decade"];
    /// Its name, as programs are told it and say it.
    pub fn name(self) -> &'static str { Self::NAMES[self as usize] }
    pub fn named(name: &str) -> Option<Sure> { Self::NAMES.iter().position(|n| *n == name).map(|n| Sure::from(n as u8)) }
}
impl From<Sure> for u8 {
    fn from(s: Sure) -> u8 { s as u8 }
}

/// A date: the moment in seconds since 1970 UTC, and the clock it is shown by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Date {
    pub taken: i64,
    pub offset: i16,
    #[serde(default)]
    pub sure: Sure,
}

impl Date {
    /// What the clock showed there, in seconds.
    pub fn local(&self) -> i64 { self.taken.saturating_add(i64::from(self.offset) * 60) }
    pub(crate) fn of_local(local: i64, offset: i16, sure: Sure) -> Date { Date { taken: local.saturating_sub(i64::from(offset) * 60), offset, sure } }
    /// Moved by so many seconds. One known by the day moves by whole days, one
    /// known by less than that stays.
    pub fn shifted(&self, by: i64) -> Date {
        let by = match self.sure { Sure::Minute => by, Sure::Day => by / DAY * DAY, _ => 0 };
        Date { taken: self.taken.saturating_add(by), ..*self }
    }
    /// The same moment by another clock. What is known by the day or less is a
    /// date on a calendar, and that stays.
    pub fn zoned(&self, offset: i16) -> Date {
        if self.sure == Sure::Minute { Date { offset, ..*self } } else { Date::of_local(self.local(), offset, self.sure) }
    }
}

pub(crate) const DAY: i64 = 86_400;
/// The clocks there are, in minutes from UTC.
pub const ZONES: std::ops::RangeInclusive<i16> = -12 * 60..=14 * 60;
const YEARS: std::ops::RangeInclusive<i64> = 1800..=2200;

/// What a person typed: what the clock showed, how sure it is, and the
/// zone where they said one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Said { pub local: i64, pub sure: Sure, pub offset: Option<i16> }

impl Said {
    fn at(y: i64, m: i64, d: i64, sure: Sure) -> Option<Said> {
        if !YEARS.contains(&y) { return None; }
        let days = days_from_civil(y, m, d);
        // no 31 June
        (civil(days) == (y, m, d)).then_some(Said { local: days * DAY, sure, offset: None })
    }
    /// The date, by the clock said or else `offset`'s.
    pub fn date(&self, offset: i16) -> Date { Date::of_local(self.local, self.offset.unwrap_or(offset), self.sure) }
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const SEASONS: [&str; 4] = ["Spring", "Summer", "Autumn", "Winter"];

// "1974"
fn year(w: &str) -> Option<i64> { (w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit())).then(|| w.parse().ok()).flatten() }
// "1990s", "90s", "'90s": of two digits only those that can mean one decade
fn decade(w: &str) -> Option<i64> {
    let n = w.strip_suffix("'s").or_else(|| w.strip_suffix("\u{2019}s")).or_else(|| w.strip_suffix('s'))?;
    let n = n.trim_start_matches(['\'', '\u{2019}']);
    if !n.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let y: i64 = n.parse().ok()?;
    match n.len() { 4 if y % 10 == 0 => Some(y), 2 if y % 10 == 0 && y >= 30 => Some(1900 + y), 2 if y == 0 => Some(2000), _ => None }
}
// "15:30", "15:30:10"
fn clock(w: &str) -> Option<i64> {
    let parts: Vec<&str> = w.split(':').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || p.len() > 2 || !p.bytes().all(|b| b.is_ascii_digit())) { return None; }
    let n: Vec<i64> = parts.iter().filter_map(|p| p.parse().ok()).collect();
    (n[0] < 24 && n[1] < 60 && n.get(2).is_none_or(|s| *s < 60)).then(|| n[0] * 3600 + n[1] * 60 + n.get(2).copied().unwrap_or(0))
}
/// "+02:00", "-0530", "Z", "UTC+2": minutes from UTC.
pub fn zone(w: &str) -> Option<i16> {
    let w = w.trim();
    let w = w.strip_prefix("UTC").or_else(|| w.strip_prefix("utc")).or_else(|| w.strip_prefix("GMT")).or_else(|| w.strip_prefix("gmt")).unwrap_or(w);
    if matches!(w, "" | "Z" | "z") { return Some(0); }
    let (sign, n) = match (w.strip_prefix('+'), w.strip_prefix('-').or_else(|| w.strip_prefix('\u{2212}'))) { (Some(n), _) => (1, n), (_, Some(n)) => (-1, n), _ => return None };
    if !n.bytes().all(|b| b.is_ascii_digit() || b == b':') { return None; }
    let (h, m) = match n.split_once(':') { Some(x) => x, None if n.len() == 4 => n.split_at(2), None => (n, "0") };
    if h.is_empty() || h.len() > 2 || m.is_empty() || m.len() > 2 { return None; }
    let (h, m): (i16, i16) = (h.parse().ok()?, m.parse().ok()?);
    let all = sign * (h * 60 + m);
    (m < 60 && ZONES.contains(&all)).then_some(all)
}
fn month_named(w: &str) -> Option<i64> {
    if w.len() < 3 { return None; }
    MONTHS.iter().position(|m| m.to_ascii_lowercase().starts_with(w) || (w == "sept" && *m == "September")).map(|n| n as i64 + 1)
}

/// The moment of a date as text, as a person would write it: "1974-06-14
/// 15:30", "14 June 1974", "June 1974", "summer 1974", "1974", "about 1974",
/// "the 90s".
pub fn read(text: &str) -> Result<Said, String> {
    const HOW: &str = "Write it like 14 June 1974, June 1974, summer 1974, about 1974 or the 90s";
    if text.len() > 100 { return Err(HOW.into()); }
    let low = text.trim().to_lowercase().replace(',', " ");
    let mut words: Vec<&str> = low.split_whitespace().filter(|w| !matches!(*w, "the" | "of" | "in" | "at" | "on")).collect();
    let about = match words.first() {
        Some(&("about" | "around" | "circa" | "ca" | "ca." | "c." | "approximately" | "~")) => { words.remove(0); true }
        Some(w) if w.starts_with('~') => { words[0] = &w[1..]; true }
        _ => false,
    };
    let of = |s: Option<Said>| s.ok_or_else(|| "There is no such date".to_string());
    if let [w] = words[..] {
        if let Some(y) = decade(w) { return of(Said::at(y, 1, 1, Sure::Decade)); }
        if let Some(y) = year(w) { return of(Said::at(y, 1, 1, if about { Sure::About } else { Sure::Year })); }
        if w.ends_with('s') && w.len() <= 5 && w.bytes().any(|b| b.is_ascii_digit()) { return Err("Write the decade whole, like 1920s".into()); }
    }
    if about { return Err("About goes with a year, like about 1974".into()); }
    // the clock at the end, and its zone
    let (mut secs, mut offset) = (None, None);
    let split: Vec<String> = words.iter().flat_map(|w| {
        // 1974-06-14t15:30
        match w.split_once('t') { Some((d, t)) if d.len() == 10 && t.contains(':') && d.as_bytes()[4] == b'-' => vec![d.to_string(), t.to_string()], _ => vec![w.to_string()] }
    }).collect();
    let mut rest: Vec<String> = Vec::new();
    for w in split {
        let on = secs.is_some();
        if matches!(w.as_str(), "am" | "pm") {
            let s: i64 = secs.ok_or(HOW)?;
            if !(3600..13 * 3600).contains(&s) { return Err(HOW.into()); }
            secs = Some(s % (12 * 3600) + if w == "pm" { 12 * 3600 } else { 0 });
        } else if !on && w.contains(':') {
            // a zone stuck to it, and am or pm
            let end = w.find(|c: char| !(c.is_ascii_digit() || c == ':')).unwrap_or(w.len());
            // seconds' fractions are passed over
            let (t, more) = w.split_at(end);
            let more = more.strip_prefix('.').map_or(more, |f| f.trim_start_matches(|c: char| c.is_ascii_digit()));
            let t = clock(t).ok_or(HOW)?;
            match more {
                "" => secs = Some(t),
                "am" | "pm" if (3600..13 * 3600).contains(&t) => secs = Some(t % (12 * 3600) + if more == "pm" { 12 * 3600 } else { 0 }),
                z => { secs = Some(t); offset = Some(zone(z).ok_or(HOW)?); }
            }
        } else if on && zone(&w).is_some() {
            offset = zone(&w);
        } else {
            rest.push(w);
        }
    }
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let day = |w: &str| -> Option<i64> {
        let n = ["st", "nd", "rd", "th", "."].iter().find_map(|e| w.strip_suffix(e)).unwrap_or(w);
        (n.len() <= 2 && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse().ok()).flatten()
    };
    let said = if let [w] = rest[..] {
        let parts: Vec<&str> = w.split(['-', ':', '/', '.']).collect();
        match parts[..] {
            [y, m, d] => match (year(y), day(m), day(d)) { (Some(y), Some(m), Some(d)) => Said::at(y, m, d, Sure::Day), _ => return Err("Write the month as a word, like 14 June 1974".into()) },
            [y, m] => match (year(y), day(m)) { (Some(y), Some(m)) => Said::at(y, m, 1, Sure::Month), _ => return Err(HOW.into()) },
            _ => return Err(HOW.into()),
        }
    } else {
        let y = rest.iter().find_map(|w| year(w)).ok_or("Say the year too")?;
        let others: Vec<&str> = rest.iter().copied().filter(|w| year(w).is_none()).collect();
        let season = |w: &str| match w { "spring" => Some(3), "summer" => Some(6), "autumn" | "fall" => Some(9), "winter" => Some(12), _ => None };
        match others[..] {
            [w] if season(w).is_some() => Said::at(y, season(w).unwrap_or(1), 1, Sure::Season),
            [w] => Said::at(y, month_named(w).ok_or(HOW)?, 1, Sure::Month),
            [a, b] => match (month_named(a).zip(day(b)), month_named(b).zip(day(a))) { (Some((m, d)), _) | (_, Some((m, d))) => Said::at(y, m, d, Sure::Day), _ => return Err(HOW.into()) },
            _ => return Err(HOW.into()),
        }
    };
    let said = of(said)?;
    match secs {
        None => Ok(said),
        Some(s) if said.sure == Sure::Day => Ok(Said { local: said.local + s, sure: Sure::Minute, offset }),
        Some(_) => Err("A time goes with a day".into()),
    }
}

/// A date as it was said, in English: for the command line and Monty. The
/// page writes its own, in the person's language.
pub fn words(d: &Date) -> String {
    let local = d.local();
    let (y, m, day) = civil(local.div_euclid(DAY));
    let name = MONTHS[(m - 1) as usize];
    match d.sure {
        Sure::Minute => {
            let s = local.rem_euclid(DAY);
            format!("{day} {name} {y}, {:02}:{:02}", s / 3600, s / 60 % 60)
        }
        Sure::Day => format!("{day} {name} {y}"),
        Sure::Month => format!("{name} {y}"),
        Sure::Season => format!("{} {y}", SEASONS[season(m)]),
        Sure::Year => format!("{y}"),
        Sure::About => format!("about {y}"),
        Sure::Decade => format!("{y}s"),
    }
}
fn season(m: i64) -> usize { ((m - 3).rem_euclid(12) / 3) as usize }

/// The heading it stands under, as a number: 197406 for June 1974, 197400 for
/// the year, 197421 to 197424 for its spring to winter (as ISO 8601-2 has
/// them) and 197050 for the seventies.
pub fn heading(d: &Date) -> u32 {
    let (y, m, _) = civil(d.local().div_euclid(DAY));
    (y * 100 + match d.sure {
        Sure::Minute | Sure::Day | Sure::Month => m,
        Sure::Season => 21 + season(m) as i64,
        Sure::Year | Sure::About => 0,
        Sure::Decade => 50,
    }) as u32
}

/// Its heading, and the day under that: 0 where the day is not known.
pub fn stands(d: &Date) -> (u32, u8) { (heading(d), if d.sure <= Sure::Day { civil(d.local().div_euclid(DAY)).2 as u8 } else { 0 }) }

/// Where a heading stands among the others: each time at its beginning, and
/// where several begin together the longer one is the earlier.
pub fn rank(heading: u32) -> u32 {
    let (y, m) = (heading / 100, heading % 100);
    y * 32 + match m { 50 => 0, 21..=24 => (m - 20) * 6, 0 => 1, m => m.min(12) * 2 + 1 }
}

/// The first and the last day a date may mean, in days since 1970, by the clock
/// it is shown by: one day twice, a month's first and last, and so on. "About"
/// a year is that year.
pub fn span(d: &Date) -> (i64, i64) {
    let day = d.local().div_euclid(DAY);
    let (y, m, _) = civil(day);
    // whole months from one on
    let months = |y: i64, m: i64, n: i64| {
        let to = m - 1 + n;
        (days_from_civil(y, m, 1), days_from_civil(y + to / 12, to % 12 + 1, 1) - 1)
    };
    match d.sure {
        Sure::Minute | Sure::Day => (day, day),
        Sure::Month => months(y, m, 1),
        // January and February are of the winter that began the year before
        Sure::Season => months(if m < 3 { y - 1 } else { y }, 3 + 3 * season(m) as i64, 3),
        Sure::Year | Sure::About => months(y, 1, 12),
        Sure::Decade => months(y.div_euclid(10) * 10, 1, 120),
    }
}

/// Something said, and when: of two devices the later one's is shown. `to`
/// none: as the file says (a date), or none at all (a place).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Set<T> {
    pub at: i64,
    pub to: Option<T>,
}

/// What the file says, kept from before the first correction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Own {
    pub taken: i64,
    pub offset: i16,
    #[serde(default)]
    pub place: Option<Place>,
}

/// What was said before something else took its place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Before {
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<Date>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

/// All that is kept of a photo's corrected date and place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Dates {
    /// the date is only when the file was last written: nothing in it says more
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub file_only: bool,
    /// the person looked at the date and it is right
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub right: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<Own>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<Set<Date>>,
    /// a correction to no place is one taken away
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Set<Place>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<Before>,
    // what a later version keeps here
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// A change of one or many photos' dates or places.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// moved by so many seconds
    Shift(i64),
    /// all given one date
    At(Said),
    /// the moment kept, and the clock it is shown by changed
    Zone(i16),
    /// back to what the file says
    FileDate,
    /// the date there is is right
    Right,
    Place(Place),
    NoPlace,
    FilePlace,
}

impl Dates {
    pub fn is_empty(&self) -> bool { *self == Dates::default() }
}

/// The date an entry is shown with.
pub fn date(i: &Item) -> Date {
    let sure = i.dates().date.and_then(|s| s.to).map_or(Sure::Minute, |d| d.sure);
    Date { taken: i.taken, offset: i.offset_minutes, sure }
}

fn own(i: &Item) -> Own { i.dates().own.unwrap_or(Own { taken: i.taken, offset: i.offset_minutes, place: i.place.clone() }) }

/// What the file says of when it was taken, whatever was said since.
pub fn file_date(i: &Item) -> Date { let o = own(i); Date { taken: o.taken, offset: o.offset, sure: Sure::Minute } }

/// The three fields that are shown, worked out from what was said.
pub fn settle(i: &mut Item) {
    let d = i.dates();
    let Some(own) = d.own else { return };
    if let Some(s) = &d.date {
        (i.taken, i.offset_minutes) = s.to.map_or((own.taken, own.offset), |d| (d.taken, d.offset));
    }
    if let Some(s) = d.place { i.place = s.to; }
}

/// What the photo's source says of it, heard after the photo came: the date
/// and the clock's zone, and a place where there is none. What a person said
/// stays over it, and it is what "the file's date" goes back to.
pub fn sourced(i: &mut Item, taken: Option<i64>, offset: Option<i16>, place: Option<Place>) {
    let mut d = i.dates();
    if let Some(t) = taken {
        d.file_only = false;
        match &mut d.own {
            Some(o) => (o.taken, o.offset) = (t, offset.unwrap_or(o.offset)),
            None => (i.taken, i.offset_minutes) = (t, offset.unwrap_or(i.offset_minutes)),
        }
    }
    match &mut d.own {
        Some(o) => o.place = o.place.take().or(place.clone()),
        None => i.place = i.place.take().or(place.clone()),
    }
    // nothing was said of the date, or of the place, so the source's is shown
    if let Some(o) = &d.own {
        if d.date.is_none() { (i.taken, i.offset_minutes) = (o.taken, o.offset); }
        if d.place.is_none() { i.place = o.place.clone(); }
    }
    i.set_dates(&d);
}

/// The date this photo gets by the change; the same one where the change is
/// not of its date. `now`: nothing is taken in the future.
pub fn planned(i: &Item, change: &Change, now: i64) -> Result<Date, String> {
    let was = date(i);
    let to = match change {
        Change::Shift(by) => was.shifted(*by),
        Change::At(said) => said.date(was.offset),
        Change::Zone(offset) => {
            if !ZONES.contains(offset) { return Err("There is no such time zone".into()); }
            was.zoned(*offset)
        }
        Change::FileDate => file_date(i),
        _ => was,
    };
    let year = civil(to.local().div_euclid(DAY)).0;
    if matches!(change, Change::Shift(_) | Change::At(_)) && to != was {
        if to.taken > now.saturating_add(DAY) { return Err("That is in the future".into()); }
        if !YEARS.contains(&year) { return Err("There is no such date".into()); }
    }
    Ok(to)
}

/// Make the change. What was said before stays in `earlier`.
pub fn make(i: &mut Item, change: &Change, now: i64) -> Result<(), String> {
    let to = planned(i, change, now)?;
    let (own, mut d) = (own(i), i.dates());
    match change {
        Change::Shift(_) | Change::At(_) | Change::Zone(_) => {
            if to == date(i) { return Ok(()); }
            said_date(&mut d, Some(to), now);
        }
        Change::FileDate => {
            if d.date.as_ref().is_none_or(|s| s.to.is_none()) { return Ok(()); }
            said_date(&mut d, None, now);
        }
        Change::Right => d.right = true,
        Change::Place(p) => {
            if !(p.lat.is_finite() && p.lon.is_finite() && p.lat.abs() <= 90.0 && p.lon.abs() <= 180.0) { return Err("There is no such place".into()); }
            said_place(&mut d, &i.place, Some(p.clone()), now);
        }
        Change::NoPlace => said_place(&mut d, &i.place, None, now),
        Change::FilePlace => said_place(&mut d, &i.place, own.place.clone(), now),
    }
    d.own.get_or_insert(own);
    i.set_dates(&d);
    Ok(())
}

fn later(now: i64, was: Option<i64>) -> i64 { was.map_or(now, |w| now.max(w.saturating_add(1))) }
fn said_date(d: &mut Dates, to: Option<Date>, now: i64) {
    let at = later(now, d.date.as_ref().map(|s| s.at));
    if let Some(Set { at, to: Some(was) }) = d.date.replace(Set { at, to }) { put_before(&mut d.earlier, Before { at, date: Some(was), place: None }); }
}
fn said_place(d: &mut Dates, was: &Option<Place>, to: Option<Place>, now: i64) {
    if *was == to { return; }
    let at = later(now, d.place.as_ref().map(|s| s.at));
    if let Some(Set { at, to: Some(was) }) = d.place.replace(Set { at, to }) { put_before(&mut d.earlier, Before { at, date: None, place: Some(was) }); }
}

// of one photo's corrections; nobody makes so many by hand
const MOST_BEFORE: usize = 100;
fn put_before(all: &mut Vec<Before>, b: Before) {
    if !all.contains(&b) { all.push(b); }
    all.sort_by_key(|b| (b.at, text(b)));
    if all.len() > MOST_BEFORE { all.remove(0); }
}

/// Undo: what `i` says is again what it said in `was`, where `i` still says
/// what the change being undone made of it (`made`). Whether anything was
/// put back: what was corrected since stays. What it says counts, not when it
/// was said: a later change that was undone says the same again, newly.
pub fn undo(i: &mut Item, was: &Dates, made: &Dates, now: i64) -> bool {
    let (mut d, mut back) = (i.dates(), false);
    fn says<T>(s: &Option<Set<T>>) -> Option<&Option<T>> { s.as_ref().map(|s| &s.to) }
    if says(&d.date) == says(&made.date) && made.date != was.date {
        let at = later(now, made.date.as_ref().map(|s| s.at));
        d.date = Some(Set { at, to: was.date.as_ref().and_then(|s| s.to) });
        if let Some(Set { at, to: Some(x) }) = &was.date { d.earlier.retain(|b| (b.at, b.date.as_ref()) != (*at, Some(x))); }
        back = true;
    }
    if says(&d.place) == says(&made.place) && made.place != was.place {
        let at = later(now, made.place.as_ref().map(|s| s.at));
        // none was said: the file's
        let to = match &was.place { Some(s) => s.to.clone(), None => d.own.as_ref().and_then(|o| o.place.clone()) };
        d.place = Some(Set { at, to });
        if let Some(Set { at, to: Some(p) }) = &was.place { d.earlier.retain(|b| (b.at, b.place.as_ref()) != (*at, Some(p))); }
        back = true;
    }
    if made.right && !was.right && d.right { d.right = false; back = true; }
    if back { i.set_dates(&d); }
    back
}

fn text<T: Serialize>(v: &T) -> String { serde_json::to_string(v).unwrap_or_default() }

/// Two devices' corrections of one photo, made from `base`: a date said on one
/// and a place on the other are both kept; of two dates the later is shown and
/// the other stays in `earlier`. The same whichever way round.
pub fn join(base: Option<&Dates>, a: &Dates, b: &Dates) -> Dates {
    fn pick<T: Clone + PartialEq + Serialize>(was: Option<&Set<T>>, a: Option<&Set<T>>, b: Option<&Set<T>>, mut lost: impl FnMut(&Set<T>)) -> Option<Set<T>> {
        if a == b || b == was { return a.cloned(); }
        if a == was { return b.cloned(); }
        match (a, b) {
            (Some(x), Some(y)) => {
                let (first, second) = if (x.at, text(x)) >= (y.at, text(y)) { (x, y) } else { (y, x) };
                if first.to != second.to { lost(second); }
                Some(first.clone())
            }
            (x, y) => x.or(y).cloned(),
        }
    }
    let none = Dates::default();
    let was = base.unwrap_or(&none);
    let mut earlier: Vec<Before> = Vec::new();
    for e in a.earlier.iter().chain(&b.earlier) { put_before(&mut earlier, e.clone()); }
    let date = pick(was.date.as_ref(), a.date.as_ref(), b.date.as_ref(), |s| if let Some(d) = s.to { put_before(&mut earlier, Before { at: s.at, date: Some(d), place: None }) });
    let place = pick(was.place.as_ref(), a.place.as_ref(), b.place.as_ref(), |s| if let Some(p) = &s.to { put_before(&mut earlier, Before { at: s.at, date: None, place: Some(p.clone()) }) });
    let flag = |was: bool, a: bool, b: bool| if a == b { a } else { !was };
    let own = match (&a.own, &b.own) {
        (Some(x), Some(y)) => Some(if text(x) >= text(y) { x.clone() } else { y.clone() }),
        (x, y) => x.clone().or_else(|| y.clone()),
    };
    let mut other = Map::new();
    let keys: std::collections::BTreeSet<&String> = a.other.keys().chain(b.other.keys()).collect();
    for k in keys {
        let (x, y, o) = (a.other.get(k), b.other.get(k), was.other.get(k));
        let v = if x == y || y == o { x } else if x == o { y } else if text(&x) >= text(&y) { x } else { y };
        if let Some(v) = v { other.insert(k.clone(), v.clone()); }
    }
    Dates { file_only: flag(was.file_only, a.file_only, b.file_only), right: flag(was.right, a.right, b.right), own, date, place, earlier, other }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::item;

    fn said(t: &str) -> String {
        let s = read(t).unwrap_or_else(|e| panic!("{t}: {e}"));
        let z = s.offset.map(|o| format!(" {o}")).unwrap_or_default();
        format!("{}{z}", words(&s.date(0).zoned(s.offset.unwrap_or(0))))
    }
    const NOW: i64 = 1_800_000_000;

    #[test]
    fn what_the_source_says_later_stands_under_what_a_person_said() {
        let here = Place { lat: 47.0, lon: 13.0 };
        let bare = || { let mut i = item(1, NOW_FILE); i.set_dates(&Dates { file_only: true, ..Default::default() }); i };
        const NOW_FILE: i64 = 1_700_000_000;
        // nobody said anything: it is shown
        let mut i = bare();
        sourced(&mut i, Some(5_000), Some(60), Some(here.clone()));
        assert_eq!((i.taken, i.offset_minutes, i.place.clone(), i.dates()), (5_000, 60, Some(here.clone()), Dates::default()));
        // a date said, and the place not: the one stays, the other is shown
        let mut i = bare();
        make(&mut i, &Change::At(read("June 1968").unwrap()), NOW_FILE).unwrap();
        sourced(&mut i, Some(5_000), None, Some(here.clone()));
        assert_eq!((words(&date(&i)), i.place.clone(), file_date(&i).taken, i.dates().file_only), ("June 1968".into(), Some(here.clone()), 5_000, false));
        // a place said, and the date not; and one taken away is not brought back
        for (change, shown) in [(Change::Place(Place { lat: 1.0, lon: 2.0 }), Some(Place { lat: 1.0, lon: 2.0 })), (Change::NoPlace, None)] {
            let mut i = bare();
            i.place = Some(Place { lat: 3.0, lon: 3.0 });
            make(&mut i, &change, NOW_FILE).unwrap();
            sourced(&mut i, Some(5_000), None, Some(here.clone()));
            assert_eq!((i.taken, i.place.clone()), (5_000, shown));
        }
        // with no date of its own there is still only the file's
        let mut i = bare();
        sourced(&mut i, None, None, Some(here));
        assert_eq!((i.taken, i.dates().file_only), (NOW_FILE, true));
    }

    #[test]
    fn a_date_means_every_day_of_its_time_and_no_other() {
        let days = |said: &str, offset: i16| {
            let (a, b) = span(&read(said).unwrap().date(offset));
            let text = |n: i64| { let (y, m, d) = civil(n); format!("{y}-{m:02}-{d:02}") };
            format!("{} {}", text(a), text(b))
        };
        for (said, all) in [
            ("14 June 1974", "1974-06-14 1974-06-14"), ("14 June 1974 23:30", "1974-06-14 1974-06-14"),
            ("June 1974", "1974-06-01 1974-06-30"), ("February 1976", "1976-02-01 1976-02-29"), ("December 1974", "1974-12-01 1974-12-31"),
            ("spring 1974", "1974-03-01 1974-05-31"), ("summer 1974", "1974-06-01 1974-08-31"), ("winter 1974", "1974-12-01 1975-02-28"),
            ("1974", "1974-01-01 1974-12-31"), ("about 1974", "1974-01-01 1974-12-31"), ("the 90s", "1990-01-01 1999-12-31"), ("1960s", "1960-01-01 1969-12-31"),
        ] {
            // by its own clock, wherever that is
            for offset in [0, 840, -720] { assert_eq!(days(said, offset), all, "{said} at {offset}"); }
        }
        // its heading begins no later than it does, and one day further is not meant
        let d = read("winter 1974").unwrap().date(0);
        assert_eq!((heading(&d), civil(span(&d).1 + 1)), (197424, (1975, 3, 1)));
    }

    #[test]
    fn a_date_is_read_as_people_write_it_and_shown_as_it_was_said() {
        for (typed, shown) in [
            ("1974-06-14 15:30", "14 June 1974, 15:30"), ("1974-06-14T15:30:59", "14 June 1974, 15:30"), ("14 June 1974 3:30 pm", "14 June 1974, 15:30"),
            ("June 14th, 1974 at 12:05am", "14 June 1974, 00:05"), ("14 jun 1974", "14 June 1974"), ("1974/6/14", "14 June 1974"), ("1974-06", "June 1974"),
            ("June 1974", "June 1974"), ("june of 1974", "June 1974"), ("summer 1974", "Summer 1974"), ("fall 1974", "Autumn 1974"), ("winter 1974", "Winter 1974"),
            ("1974", "1974"), ("about 1974", "about 1974"), ("~1974", "about 1974"), ("circa 1974", "about 1974"), ("the 90s", "1990s"), ("1920s", "1920s"), ("the '80s", "1980s"),
            ("1974-06-14T15:30:00.250+02:00", "14 June 1974, 15:30 120"), ("1974-06-14 15:30 -05:30", "14 June 1974, 15:30 -330"), ("1974-06-14T15:30Z", "14 June 1974, 15:30 0"),
        ] { assert_eq!(said(typed), shown, "{typed}"); }
        for bad in ["", "yesterday", "31 June 1974", "03/04/1974", "14 June", "20s", "about June 1974", "June 1974 15:30", "1974-13-01", "0001", "9999", "14 15 June 1974", "25:00 14 June 1974", "13:00 pm 14 June 1974", "ü", "~", "t", "'s"] {
            assert!(read(bad).is_err(), "{bad}: {:?}", read(bad));
        }
    }

    #[test]
    fn what_is_shown_can_be_typed_again() {
        for t in ["14 June 1974 15:30", "14 June 1974", "June 1974", "summer 1974", "winter 1974", "1974", "about 1974", "1990s"] {
            let d = read(t).unwrap().date(120);
            assert_eq!(read(&words(&d)).unwrap().date(120), d, "{}", words(&d));
        }
    }

    #[test]
    fn zones_are_read() {
        for (t, m) in [("+02:00", 120), ("-0530", -330), ("UTC+2", 120), ("Z", 0), ("+14", 840), ("UTC", 0)] { assert_eq!(zone(t), Some(m), "{t}"); }
        for t in ["2", "+15", "+2:75", "+1:2:3", "here", "+"] { assert_eq!(zone(t), None, "{t}"); }
    }

    #[test]
    fn what_is_not_sure_stands_at_the_beginning_of_its_time_under_a_heading_of_its_own() {
        // earliest first
        let all = ["1970s", "1970", "1 January 1970", "1974", "January 1974", "20 January 1974", "February 1974", "spring 1974", "March 1974", "summer 1974", "14 June 1974", "autumn 1974", "winter 1974", "December 1974", "1975"];
        let dates: Vec<Date> = all.iter().map(|t| read(t).unwrap().date(-300)).collect();
        for (w, t) in dates.windows(2).zip(all.windows(2)) {
            assert!((w[0].taken, rank(heading(&w[0]))) <= (w[1].taken, rank(heading(&w[1]))), "{t:?}");
            assert!(rank(heading(&w[0])) <= rank(heading(&w[1])), "{t:?}");
        }
        let h = |t: &str| heading(&read(t).unwrap().date(600));
        assert_eq!([h("1974"), h("about 1974"), h("January 1974"), h("summer 1974"), h("the 70s")], [197400, 197400, 197401, 197422, 197050]);
    }

    #[test]
    fn a_zone_keeps_the_moment_and_a_date_on_the_calendar_keeps_its_day() {
        let mut i = item(1, 1_000_000_000);
        make(&mut i, &Change::Zone(120), NOW).unwrap();
        assert_eq!((i.taken, i.offset_minutes), (1_000_000_000, 120));
        make(&mut i, &Change::At(read("1974").unwrap()), NOW).unwrap();
        make(&mut i, &Change::Zone(-300), NOW).unwrap();
        assert_eq!(words(&date(&i)), "1974");
        assert!(make(&mut i, &Change::Zone(3000), NOW).is_err());
    }

    #[test]
    fn many_moved_by_the_same_keep_their_order_and_what_is_known_by_less_stays() {
        let mut a = item(1, 1_000_000_000);
        let mut b = item(2, 1_000_000_060);
        for i in [&mut a, &mut b] { make(i, &Change::Shift(3600 * 30), NOW).unwrap(); }
        assert_eq!((a.taken, b.taken), (1_000_108_000, 1_000_108_060));
        make(&mut a, &Change::At(read("14 June 1974").unwrap()), NOW).unwrap();
        make(&mut a, &Change::Shift(3600 * 30), NOW).unwrap();
        assert_eq!(words(&date(&a)), "15 June 1974", "a day moves by whole days");
        make(&mut a, &Change::At(read("1974").unwrap()), NOW).unwrap();
        make(&mut a, &Change::Shift(3600 * 30), NOW).unwrap();
        assert_eq!(words(&date(&a)), "1974");
        assert!(make(&mut b, &Change::Shift(NOW), NOW).is_err(), "nothing is taken in the future");
        assert!(make(&mut b, &Change::Shift(i64::MIN), NOW).is_err());
        assert_eq!(b.taken, 1_000_108_060, "refused, it is as it was");
    }

    #[test]
    fn what_the_file_says_and_what_was_said_before_are_never_lost() {
        let mut i = Item { offset_minutes: 60, place: Some(Place { lat: 1.0, lon: 2.0 }), ..item(1, 1_000_000_000) };
        let file = i.clone();
        make(&mut i, &Change::At(read("about 1974").unwrap()), NOW + 10).unwrap();
        make(&mut i, &Change::At(read("June 1975").unwrap()), NOW + 10).unwrap();
        make(&mut i, &Change::NoPlace, NOW + 11).unwrap();
        assert_eq!((words(&date(&i)).as_str(), &i.place), ("June 1975", &None));
        assert_eq!(words(&i.dates().earlier[0].date.unwrap()), "about 1974");
        // stored and read again
        i = serde_json::from_str(&serde_json::to_string(&i).unwrap()).unwrap();
        assert_eq!(file_date(&i), file_date(&file));
        make(&mut i, &Change::FileDate, NOW + 12).unwrap();
        make(&mut i, &Change::FilePlace, NOW + 12).unwrap();
        assert_eq!((i.taken, i.offset_minutes, &i.place), (file.taken, file.offset_minutes, &file.place));
    }

    #[test]
    fn undo_puts_back_what_was_and_leaves_what_was_corrected_since() {
        let mut i = Item { place: Some(Place { lat: 1.0, lon: 2.0 }), ..item(1, 1_000_000_000) };
        let first = i.clone();
        make(&mut i, &Change::At(read("1974").unwrap()), NOW + 10).unwrap();
        let (was, before) = (i.dates(), i.clone());
        make(&mut i, &Change::At(read("1980").unwrap()), NOW + 11).unwrap();
        let made = i.dates();
        let mut undone = i.clone();
        assert!(undo(&mut undone, &was, &made, NOW + 5));
        assert_eq!((undone.taken, date(&undone).sure, undone.dates().earlier.len()), (before.taken, Sure::Year, 0));
        assert!(undone.dates().date.as_ref().unwrap().at > made.date.as_ref().unwrap().at, "later than what it undoes, on every device");
        // another device said something meanwhile
        make(&mut i, &Change::At(read("1990").unwrap()), NOW + 12).unwrap();
        assert!(!undo(&mut i, &was, &made, NOW + 13));
        assert_eq!(words(&date(&i)), "1990");
        // the later undone first, then the one before it
        assert!(undo(&mut undone, &first.dates(), &was, NOW + 14));
        assert_eq!((undone.taken, date(&undone).sure), (first.taken, Sure::Minute));
        // a place taken away, and the first correction there was
        let mut i = first.clone();
        make(&mut i, &Change::NoPlace, NOW + 10).unwrap();
        let made = i.dates();
        assert!(undo(&mut i, &first.dates(), &made, NOW + 11));
        assert_eq!((i.taken, &i.place), (first.taken, &first.place));
    }

    #[test]
    fn two_devices_corrections_give_one_date_and_lose_none() {
        let base = item(1, 1_000_000_000);
        let on = |c: &[(Change, i64)]| { let mut i = base.clone(); for (c, at) in c { make(&mut i, c, *at).unwrap(); } i.dates() };
        let at = |t: &str| Change::At(read(t).unwrap());
        let here = Place { lat: 48.0, lon: 11.0 };
        let (a, b) = (on(&[(at("1974"), NOW + 10)]), on(&[(at("1980"), NOW + 20), (Change::Place(here.clone()), NOW + 21)]));
        let one = join(Some(&base.dates()), &a, &b);
        assert_eq!(one, join(Some(&base.dates()), &b, &a), "the same on both");
        assert_eq!(words(&one.date.clone().unwrap().to.unwrap()), "1980");
        assert_eq!(one.earlier.iter().filter_map(|e| e.date).map(|d| words(&d)).collect::<Vec<_>>(), ["1974"]);
        assert_eq!(one.place.as_ref().unwrap().to, Some(here));
        assert_eq!(one.own.as_ref().unwrap().taken, 1_000_000_000);
        // at the same second too
        let (a, b) = (on(&[(at("1974"), NOW + 10)]), on(&[(at("1980"), NOW + 10)]));
        assert_eq!(join(None, &a, &b), join(None, &b, &a));
        assert_eq!(join(None, &a, &b).earlier.len(), 1);
        // only one of them corrected it
        assert_eq!(join(Some(&base.dates()), &a, &base.dates()), a);
    }

    #[test]
    fn what_a_later_version_says_is_kept_and_still_a_date() {
        let d: Dates = serde_json::from_str(r#"{"date":{"at":1,"to":{"taken":5,"offset":0,"sure":77}},"moon":"full"}"#).unwrap();
        assert_eq!(d.date.as_ref().unwrap().to.unwrap().sure, Sure::Minute);
        assert!(serde_json::to_string(&d).unwrap().contains("moon"));
        assert!(Dates::default().is_empty() && serde_json::to_string(&Dates::default()).unwrap() == "{}");
    }
}
