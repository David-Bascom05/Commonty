//! Which memories there are on a day (photos.md, Memories: the spec): made
//! from the library's own entries and what a device saw in their tiles, with
//! nothing read and nothing kept here. The same library on the same day gives
//! the same ones on every device.
use crate::dates::{self, Date};
use crate::exif::days_from_civil;
use crate::index::civil;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// What a device saw in a photo's tile.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    /// how much fine detail it has: under `BLURRED`, it is not sharp
    pub sharp: f32,
    /// its rough picture in 64 bits: two that are alike differ in few
    pub hash: u64,
    /// a receipt, a page, a slip
    pub paper: bool,
    /// whether everybody's eyes are open, where that can be told
    pub eyes: Option<bool>,
}
/// Of seven openly licensed pictures (scikit-image's), the sharp ones have 380 and
/// more; blurred by half a percent of their width and more, most are under this
pub const BLURRED: f32 = 40.0;

/// One photo that may be in a memory. Never a hidden one, one in Trash, a
/// screenshot, or one that is somebody else's: the caller leaves those out.
#[derive(Clone, Debug)]
pub struct Photo {
    pub id: [u8; 32],
    /// when it was taken, in seconds on the clocks of where it was; where the
    /// date is not sure, the beginning of its time
    pub local: i64,
    /// the first and the last day that may mean (dates.rs, `span`)
    pub days: (i64, i64),
    /// whether its minute is known, and not its day alone or less
    pub timed: bool,
    pub place: Option<(f64, f64)>,
    pub favourite: bool,
    /// None until the device has looked at it: it is taken as it is
    pub seen: Option<Seen>,
}
impl Photo {
    /// One of a date, as it was corrected.
    pub fn of(id: [u8; 32], date: &Date, place: Option<(f64, f64)>, favourite: bool, seen: Option<Seen>) -> Photo {
        Photo { id, local: date.local(), days: dates::span(date), timed: date.sure == dates::Sure::Minute, place, favourite, seen }
    }
    // its day, or the first it may be of
    fn day(&self) -> i64 { self.days.0 }
    // whether its day is known: only then is it on a day, of a trip or an event
    fn dated(&self) -> bool { self.days.0 == self.days.1 }
    // whether it was taken in these days, whichever of its own it was
    fn within(&self, from: i64, to: i64) -> bool { from <= self.days.0 && self.days.1 <= to }
}

/// What the person never wants to see again. Days are counted from 1970.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Away {
    /// a day, or a stretch of days, both ends in it
    Days { from: i64, to: i64 },
    Place { lat: f64, lon: f64, km: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind { OnThisDay, Trips, Events, BestOf, ThenAndNow }
impl Kind {
    pub const ALL: [Kind; 5] = [Kind::OnThisDay, Kind::Trips, Kind::Events, Kind::BestOf, Kind::ThenAndNow];
    /// its switch (the store's switches.rs)
    pub fn key(self) -> &'static str {
        match self { Kind::OnThisDay => "onThisDay", Kind::Trips => "trips", Kind::Events => "events", Kind::BestOf => "bestOf", Kind::ThenAndNow => "thenAndNow" }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    pub kind: Kind,
    /// the same one on every device
    pub key: String,
    /// its first and last day, counted from 1970
    pub from: i64,
    pub to: i64,
    /// the middle of it, and how far from there it reaches
    pub place: Option<(f64, f64, f64)>,
    /// the ones it shows, oldest first
    pub ids: Vec<[u8; 32]>,
}

/// The most photos one shows, and the most there are on a day
pub const MOST: usize = 20;
pub const ROW: usize = 8;
// fewer than this is no memory, but for a favourite on this day
const FEWEST: usize = 3;
// a trip: this far from home, for this many days, with no more than this many
// without a photo in between; longer than the last, the person moved
const FAR: f64 = 50.0;
const TRIP_DAYS: std::ops::RangeInclusive<i64> = 2..=60;
const TRIP_GAP: i64 = 2;
const HOME_DAYS: i64 = 180;
// an event: this many photos, this long, and never so long between two
const EVENT: usize = 20;
const EVENT_LONG: i64 = 8 * 3600;
const EVENT_GAP: i64 = 90 * 60;
// what just ended is shown for so many days, and an earlier year's so long
const JUST: i64 = 7;
// then and now: this near, this long apart, the newer one this new, and not
// where the person is all the time
const SAME_KM: f64 = 0.1;
const APART: i64 = 3 * 365;
const NOW: i64 = 14;
const OFTEN: usize = 12;

/// Kilometres between two places.
pub fn km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la, lb) = (a.0.to_radians(), b.0.to_radians());
    let (dy, dx) = ((lb - la) / 2.0, (b.1 - a.1).to_radians() / 2.0);
    let h = dy.sin().powi(2) + la.cos() * lb.cos() * dx.sin().powi(2);
    12_742.0 * h.sqrt().min(1.0).asin()
}

/// The photos that are left without what was put away, oldest first. One with
/// no place goes too where it was likely taken there: on a day with one from
/// there, or next to one, a day or two before or after. One whose day is not
/// known goes where it may be of a day that was put away, or, with no place,
/// of a day there.
pub fn without(mut photos: Vec<Photo>, away: &[Away]) -> Vec<Photo> {
    photos.sort_by_key(|p| (p.local, p.id));
    let there = |p: &Photo| p.place.is_some_and(|at| away.iter().any(|a| matches!(a, Away::Place { lat, lon, km: far } if km(at, (*lat, *lon)) <= *far)));
    let days: BTreeSet<i64> = photos.iter().filter(|p| p.dated() && there(p)).map(Photo::day).collect();
    let mut goes = vec![false; photos.len()];
    // whether the last one with a place was there, and its day: from either end
    let mut pass = |order: &mut dyn Iterator<Item = (usize, &Photo)>| {
        let mut last: Option<(bool, i64)> = None;
        for (n, p) in order {
            // (it stands at the first of its days, next to nothing that tells of it)
            if !p.dated() { goes[n] |= there(p) || p.place.is_none() && days.range(p.days.0..=p.days.1).next().is_some(); continue; }
            if p.place.is_some() { last = Some((there(p), p.day())); goes[n] |= there(p); }
            else { goes[n] |= days.contains(&p.day()) || last.is_some_and(|(there, day)| there && (p.day() - day).abs() <= TRIP_GAP); }
        }
    };
    pass(&mut photos.iter().enumerate());
    pass(&mut photos.iter().enumerate().rev());
    let mut goes = goes.into_iter();
    photos.retain(|p| !goes.next().unwrap_or(false) && !away.iter().any(|a| matches!(a, Away::Days { from, to } if *from <= p.days.1 && p.days.0 <= *to)));
    photos
}

/// The memories of `today` (days from 1970), the ones to show first first.
/// Of every kind that is wanted, before a second of any.
pub fn of(photos: Vec<Photo>, away: &[Away], wanted: impl Fn(Kind) -> bool, today: i64) -> Vec<Memory> {
    // home is where the person mostly is, whatever was put away
    let homes = homes(photos.iter().filter(|p| p.dated()));
    let mut photos = without(photos, away);
    photos.retain(|p| p.day() <= today);
    // on a day, of a trip or an event is only one whose day is known; the best
    // of a month or a year, and then and now, may have the others too
    let (dated, unsure): (Vec<Photo>, Vec<Photo>) = photos.iter().cloned().partition(Photo::dated);
    let all = Days::new(&dated);
    let best = |from, to, fewest| {
        let mut of: Vec<&Photo> = all.between(from, to).iter().chain(unsure.iter().filter(|p| p.within(from, to))).collect();
        of.sort_by_key(|p| (p.local, p.id));
        made(Kind::BestOf, &of, from, to, fewest)
    };
    let trips = trips(&all, &homes);
    let events = events(&all, &trips);
    let mut by: BTreeMap<Kind, Vec<Memory>> = BTreeMap::new();
    let mut add = |kind, m: Option<Memory>| if let Some(m) = m { by.entry(kind).or_default().push(m); };
    let mut taken: Vec<(i64, i64)> = Vec::new();
    for (kind, runs) in [(Kind::Trips, &trips), (Kind::Events, &events)] {
        if !wanted(kind) { continue; }
        for &(from, to) in runs.iter().rev() {
            let ended = (1..=JUST).contains(&(today - to));
            if !ended && !years_on(from, to.min(from + JUST - 1), today) { continue; }
            let m = made(kind, &all.of(from, to), from, to, FEWEST);
            if m.is_some() { taken.push((from, to)); }
            add(kind, m);
        }
    }
    let (y, m, d) = civil(today);
    if wanted(Kind::OnThisDay) {
        for year in (civil(dated.first().map_or(today, Photo::day)).0..y).rev() {
            let Some(day) = same_day(today, year) else { continue };
            // told already, as a trip or an event
            if taken.iter().any(|(from, to)| (*from..=*to).contains(&day)) { continue; }
            // the day a shorter February has no room for, with the one before
            let to = if (m, d) == (2, 28) && !leap(y) && leap(year) { day + 1 } else { day };
            let loved = all.between(day, to).iter().any(|p| p.favourite);
            add(Kind::OnThisDay, made(Kind::OnThisDay, &all.of(day, to), day, to, if loved { 1 } else { FEWEST }));
        }
    }
    if wanted(Kind::BestOf) {
        // a year's round its end, a month's in the first days of the next
        let year = if (m, d) >= (12, 27) { Some(y) } else if (m, d) <= (1, 10) { Some(y - 1) } else { None };
        if let Some(y) = year { add(Kind::BestOf, best(days_from_civil(y, 1, 1), days_from_civil(y, 12, 31), MOST)); }
        if d <= 5 {
            let last = days_from_civil(y, m, 1) - 1;
            let (y, m, _) = civil(last);
            add(Kind::BestOf, best(days_from_civil(y, m, 1), last, MOST / 2));
        }
    }
    if wanted(Kind::ThenAndNow) { for m in then_and_now(&all, &unsure, today) { add(Kind::ThenAndNow, Some(m)); } }
    let mut out = Vec::new();
    for n in 0..ROW {
        out.extend(by.values().filter_map(|all| all.get(n)).cloned());
    }
    out.truncate(ROW);
    out
}

/// The best of some days, whatever day it is: what a person or a program asks
/// for by its dates. As in a search, one whose day is not known is among them
/// where all the days it may mean are.
pub fn between(photos: Vec<Photo>, away: &[Away], from: i64, to: i64, most: usize) -> Vec<[u8; 32]> {
    let mut photos = without(photos, away);
    photos.retain(|p| p.within(from, to));
    pick(&photos.iter().collect::<Vec<_>>(), most).iter().map(|p| p.id).collect()
}

fn leap(y: i64) -> bool { y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) }
// the same day of another year, if it has one
fn same_day(day: i64, year: i64) -> Option<i64> {
    let (_, m, d) = civil(day);
    (m != 2 || d != 29 || leap(year)).then(|| days_from_civil(year, m, d))
}
// whether today is one of these days, years later
fn years_on(from: i64, to: i64, today: i64) -> bool {
    let (y, ..) = civil(today);
    // over the turn of a year, it is one of the year before's
    (civil(from).0..=civil(to).0).any(|year| year < y && same_day(today, year).is_some_and(|d| (from..=to).contains(&d)))
}

// the photos, oldest first, found by their day
struct Days<'a> { all: &'a [Photo] }
impl<'a> Days<'a> {
    fn new(all: &'a [Photo]) -> Days<'a> { Days { all } }
    fn between(&self, from: i64, to: i64) -> &'a [Photo] {
        let at = |day: i64| self.all.partition_point(|p| p.day() < day);
        &self.all[at(from)..at(to + 1).max(at(from))]
    }
    fn of(&self, from: i64, to: i64) -> Vec<&'a Photo> { self.between(from, to).iter().collect() }
    fn each(&self) -> impl Iterator<Item = &'a [Photo]> { self.all.chunk_by(|a, b| a.day() == b.day()) }
}

fn named(kind: Kind, from: i64) -> String {
    let (y, m, d) = civil(from);
    format!("{}:{y:04}-{m:02}-{d:02}", kind.key())
}

fn made(kind: Kind, of: &[&Photo], from: i64, to: i64, fewest: usize) -> Option<Memory> {
    let best = pick(of, MOST);
    if best.len() < fewest { return None; }
    // a year's first day is a month's too
    let key = named(kind, from) + if kind == Kind::BestOf && to - from > 31 { ":year" } else { "" };
    Some(Memory { kind, key, from, to, place: middle(of), ids: best.iter().map(|p| p.id).collect() })
}

// the one that most of the others are nearest to, and how far that reaches
fn middle(of: &[&Photo]) -> Option<(f64, f64, f64)> {
    let at: Vec<(f64, f64)> = of.iter().filter_map(|p| p.place).collect();
    let mut cells: BTreeMap<(i64, i64), Vec<(f64, f64)>> = BTreeMap::new();
    for p in &at { cells.entry(cell(*p)).or_default().push(*p); }
    let most = cells.values().max_by_key(|v| v.len())?;
    let n = most.len() as f64;
    let c = (most.iter().map(|p| p.0).sum::<f64>() / n, most.iter().map(|p| p.1).sum::<f64>() / n);
    Some((c.0, c.1, at.iter().map(|p| km(c, *p)).fold(0.5, f64::max).min(FAR)))
}

// about 20 km each way
fn cell(p: (f64, f64)) -> (i64, i64) { ((p.0 * 5.0).floor() as i64, (p.1 * 5.0).floor() as i64) }

// where the person mostly was, by month: the cell they were in on most days of
// the half year before and after
fn homes<'a>(photos: impl Iterator<Item = &'a Photo>) -> BTreeMap<(i64, i64), (f64, f64)> {
    type Cell = ((i64, i64), (f64, f64));
    let mut days: BTreeMap<i64, Vec<Cell>> = BTreeMap::new();
    for p in photos {
        let Some(at) = p.place else { continue };
        let day = days.entry(p.day()).or_default();
        if !day.iter().any(|(c, _)| *c == cell(at)) { day.push((cell(at), at)); }
    }
    let months: BTreeSet<(i64, i64)> = days.keys().map(|d| { let (y, m, _) = civil(*d); (y, m) }).collect();
    months.into_iter().filter_map(|(y, m)| {
        let mid = days_from_civil(y, m, 15);
        let mut count: BTreeMap<(i64, i64), (usize, (f64, f64))> = BTreeMap::new();
        for (c, at) in days.range(mid - HOME_DAYS..=mid + HOME_DAYS).flat_map(|(_, c)| c) { count.entry(*c).or_insert((0, *at)).0 += 1; }
        count.into_values().max_by_key(|(n, _)| *n).map(|(_, at)| ((y, m), at))
    }).collect()
}

// first and last day of each
fn trips(all: &Days, homes: &BTreeMap<(i64, i64), (f64, f64)>) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = Vec::new();
    let mut open: Option<(i64, i64)> = None;
    for day in all.each() {
        let d = day[0].day();
        let (y, m, _) = civil(d);
        let placed: Vec<(f64, f64)> = day.iter().filter_map(|p| p.place).collect();
        // nothing tells where it was: it neither begins a trip nor ends one
        let Some(home) = homes.get(&(y, m)).filter(|_| !placed.is_empty()) else { continue };
        let far = placed.iter().filter(|p| km(**p, *home) > FAR).count() * 2 > placed.len();
        match &mut open {
            Some((_, to)) if far && d - *to <= TRIP_GAP + 1 => *to = d,
            _ => { out.extend(open.take()); open = far.then_some((d, d)); }
        }
    }
    out.extend(open);
    out.retain(|(from, to)| TRIP_DAYS.contains(&(to - from + 1)));
    out
}

fn events(all: &Days, trips: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut each: Vec<usize> = all.each().map(<[Photo]>::len).collect();
    each.sort_unstable();
    // for one who takes this many every day, that is no event
    let many = EVENT.max(each.get(each.len() / 2).map_or(0, |n| n * 2));
    all.all.chunk_by(|a, b| b.local - a.local <= EVENT_GAP).filter_map(|run| {
        let (first, last) = (run.first()?, run.last()?);
        // many of one moment are a burst
        let moments = run.iter().map(|p| p.local / 300).collect::<BTreeSet<_>>().len();
        let on_trip = trips.iter().any(|(from, to)| (*from..=*to).contains(&first.day()));
        (run.len() >= many && moments >= 6 && last.local - first.local <= EVENT_LONG && !on_trip).then(|| (first.day(), last.day()))
    }).collect()
}

fn then_and_now(all: &Days, unsure: &[Photo], today: i64) -> Vec<Memory> {
    let mut out: Vec<Memory> = Vec::new();
    let good = |p: &&Photo| p.place.is_some() && fit(p);
    // one of which the year at least is known
    let a_year = |p: &&Photo| civil(p.days.0).0 == civil(p.days.1).0;
    for now in all.between(today - NOW, today).iter().rev().filter(good) {
        let Some(at) = now.place else { continue };
        if out.iter().any(|m| m.place.is_some_and(|(lat, lon, _)| km(at, (lat, lon)) < 1.0)) { continue; }
        let here: Vec<&Photo> = all.all.iter().chain(unsure.iter().filter(a_year)).filter(good).filter(|p| p.place.is_some_and(|q| (q.0 - at.0).abs() < 0.01 && km(at, q) <= SAME_KM)).collect();
        if here.iter().map(|p| p.day()).collect::<BTreeSet<_>>().len() > OFTEN { continue; }
        // one of each year, the last of them now
        let mut years: BTreeMap<i64, &Photo> = BTreeMap::new();
        for p in here.iter().filter(|p| now.day() - p.days.1 >= APART) {
            let best = years.entry(civil(p.day()).0).or_insert(p);
            if score(p) > score(best) { *best = p; }
        }
        let Some(first) = years.values().next().map(|p| p.day()) else { continue };
        let ids = years.values().map(|p| p.id).chain([now.id]).collect();
        out.push(Memory { kind: Kind::ThenAndNow, key: format!("{}:{}", named(Kind::ThenAndNow, first), civil(now.day()).0), from: first, to: now.day(), place: Some((at.0, at.1, 0.5)), ids });
    }
    out
}

// may be shown at all: a favourite whatever it looks like, but for a receipt
fn fit(p: &Photo) -> bool {
    p.seen.is_none_or(|s| !s.paper && (p.favourite || s.sharp >= BLURRED && s.eyes != Some(false)))
}
fn score(p: &Photo) -> f32 {
    // past a point, more detail is no better picture
    let s = p.seen.map_or(1.0, |s| (s.sharp / BLURRED).clamp(0.0, 8.0).sqrt() + if s.eyes == Some(true) { 1.0 } else { 0.0 });
    s + if p.favourite { 10.0 } else { 0.0 }
}
fn alike(a: &Photo, b: &Photo) -> bool {
    // two of one day, or of one year, are not of one moment for that
    let apart = if a.timed && b.timed { (a.local - b.local).abs() } else { i64::MAX };
    let bits = a.seen.zip(b.seen).map(|(a, b)| (a.hash ^ b.hash).count_ones());
    apart <= 3 || bits.is_some_and(|n| n <= 4 || n <= 12 && apart <= 3600)
}

/// The best of them, oldest first: spread over their days, none twice.
fn pick<'a>(of: &[&'a Photo], most: usize) -> Vec<&'a Photo> {
    let fit: Vec<&Photo> = of.iter().copied().filter(|p| fit(p)).collect();
    // a day with a hundred does not crowd out one with five
    let mut days: BTreeMap<i64, f64> = BTreeMap::new();
    for p in &fit { *days.entry(p.day()).or_default() += 1.0; }
    let total: f64 = days.values().map(|n| n.sqrt()).sum();
    let mut parts: Vec<Vec<&Photo>> = vec![Vec::new(); most];
    let mut at = 0.0;
    for p in &fit {
        parts[((at / total * most as f64) as usize).min(most - 1)].push(p);
        at += 1.0 / days[&p.day()].sqrt();
    }
    let better = |a: &&Photo, b: &&Photo| score(b).total_cmp(&score(a)).then(a.id.cmp(&b.id));
    for p in &mut parts { p.sort_by(better); }
    let mut out: Vec<&Photo> = Vec::new();
    // the best of each part, then the second of each, until there are enough
    for n in 0..parts.iter().map(Vec::len).max().unwrap_or(0) {
        for p in parts.iter().filter_map(|p| p.get(n)) {
            match out.iter().position(|o| alike(o, p)) {
                // the better of the two
                Some(at) => if score(p) > score(out[at]) { out[at] = p; },
                None => if out.len() < most { out.push(p); },
            }
        }
        if out.len() >= most { break; }
    }
    out.sort_by_key(|p| (p.local, p.id));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: (f64, f64) = (52.52, 13.40);
    const ROME: (f64, f64) = (41.89, 12.49);
    fn day(y: i64, m: i64, d: i64) -> i64 { days_from_civil(y, m, d) }
    fn id(n: usize) -> [u8; 32] { let mut b = [0; 32]; b[..8].copy_from_slice(&(n as u64).to_be_bytes()); b }

    #[derive(Default)]
    struct Lib(Vec<Photo>);
    impl Lib {
        // some photos of a day, minutes apart, each a picture of its own
        fn on(&mut self, day: i64, many: usize, place: Option<(f64, f64)>) -> &mut Lib {
            for n in 0..many {
                let i = self.0.len();
                let hash = (i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let date = Date { taken: day * 86_400 + 36_000 + n as i64 * 420, ..Date::default() };
                self.0.push(Photo::of(id(i), &date, place, false, Some(Seen { sharp: 400.0, hash, paper: false, eyes: None })));
            }
            self
        }
        // some of one date as a person says it, each a picture of its own
        fn said(&mut self, words: &str, many: usize, place: Option<(f64, f64)>) -> &mut Lib {
            let date = dates::read(words).unwrap().date(0);
            for _ in 0..many {
                self.on(0, 1, place);
                let p = self.0.last_mut().unwrap();
                *p = Photo::of(p.id, &date, place, false, p.seen);
            }
            self
        }
        // a year at home, a photo a week
        fn home(&mut self, year: i64) -> &mut Lib {
            for w in 0..52 { self.on(day(year, 1, 4) + w * 7, 1, Some(HOME)); }
            self
        }
        fn of(&self, today: i64, away: &[Away]) -> Vec<Memory> { of(self.0.clone(), away, |_| true, today) }
        fn kinds(&self, today: i64) -> Vec<(Kind, i64, i64)> { self.of(today, &[]).iter().map(|m| (m.kind, m.from, m.to)).collect() }
    }

    #[test]
    fn a_day_with_nothing_worth_seeing_has_none() {
        assert!(Lib::default().of(day(2026, 6, 1), &[]).is_empty());
        let mut l = Lib::default();
        // two photos are no memory, and one with a favourite is
        l.on(day(2024, 6, 20), 2, None);
        assert!(l.of(day(2026, 6, 20), &[]).is_empty());
        l.0[1].favourite = true;
        assert_eq!(l.kinds(day(2026, 6, 20)), [(Kind::OnThisDay, day(2024, 6, 20), day(2024, 6, 20))]);
        assert!(l.of(day(2026, 6, 21), &[]).is_empty());
    }

    #[test]
    fn on_this_day_is_one_a_year_the_latest_first() {
        let mut l = Lib::default();
        l.on(day(2020, 6, 20), 5, None).on(day(2023, 6, 20), 5, None).on(day(2026, 6, 20), 9, None);
        let m = l.of(day(2026, 6, 20), &[]);
        assert_eq!(m.iter().map(|m| civil(m.from).0).collect::<Vec<_>>(), [2023, 2020], "this year's is none");
        assert!(m[0].ids.len() == 5 && m[0].key == "onThisDay:2023-06-20");
    }

    #[test]
    fn the_29th_of_february_is_told_on_the_28th_where_there_is_none() {
        let mut l = Lib::default();
        l.on(day(2024, 2, 29), 4, None);
        assert_eq!(l.kinds(day(2027, 2, 28)), [(Kind::OnThisDay, day(2024, 2, 28), day(2024, 2, 29))]);
        assert!(l.kinds(day(2028, 2, 28)).is_empty());
        assert_eq!(l.kinds(day(2028, 2, 29)).len(), 1);
        // and today being the 29th, other years have no such day
        l.on(day(2025, 3, 1), 4, None);
        assert_eq!(l.kinds(day(2028, 2, 29)).len(), 1);
    }

    #[test]
    fn a_trip_is_told_when_it_ended_and_a_year_later_with_its_best_twenty() {
        let mut l = Lib::default();
        l.home(2025);
        for d in 9..=16 { if d != 12 { l.on(day(2025, 8, d), if d == 10 { 300 } else { 14 }, Some(ROME)); } }
        let trip = (Kind::Trips, day(2025, 8, 9), day(2025, 8, 16));
        assert!(!l.kinds(day(2025, 8, 15)).iter().any(|k| k.0 == Kind::Trips), "not over");
        assert_eq!(l.kinds(day(2025, 8, 18))[0], trip);
        assert!(!l.kinds(day(2025, 8, 30)).contains(&trip));
        let m = l.of(day(2026, 8, 11), &[]);
        assert_eq!((m.len(), m[0].kind, m[0].ids.len()), (1, Kind::Trips, MOST), "and not on this day too");
        let (lat, lon, _) = m[0].place.unwrap();
        assert!(km((lat, lon), ROME) < 1.0);
        // the day with three hundred left room for the others
        let days: BTreeSet<i64> = m[0].ids.iter().map(|i| l.0.iter().find(|p| p.id == *i).unwrap().day()).collect();
        assert_eq!(days.len(), 7);
    }

    #[test]
    fn a_day_out_near_home_and_a_new_home_are_no_trips() {
        let mut l = Lib::default();
        l.home(2024).on(day(2024, 7, 1), 9, Some((52.4, 13.0))).on(day(2024, 7, 2), 9, Some((52.4, 13.0)));
        for w in 0..52 { l.on(day(2025, 1, 4) + w * 7, 1, Some(ROME)); }
        for d in 0..90 { l.on(day(2025, 9, 1) + d, 1, Some(ROME)); }
        for today in [day(2024, 7, 4), day(2025, 7, 1), day(2025, 12, 2), day(2026, 9, 2)] {
            assert!(!l.kinds(today).iter().any(|k| k.0 == Kind::Trips), "{today}");
        }
    }

    #[test]
    fn many_photos_in_a_few_hours_are_an_event_and_a_burst_is_not() {
        let mut l = Lib::default();
        l.home(2025).on(day(2025, 5, 3), 30, Some(HOME));
        assert_eq!(l.kinds(day(2025, 5, 4)), [(Kind::Events, day(2025, 5, 3), day(2025, 5, 3))]);
        assert_eq!(l.kinds(day(2026, 5, 3))[0].0, Kind::Events, "and not on this day too");
        let mut b = Lib::default();
        b.home(2025).on(day(2025, 5, 3), 30, Some(HOME));
        for (n, p) in b.0.iter_mut().skip(52).enumerate() { p.local = day(2025, 5, 3) * 86_400 + 36_000 + n as i64; }
        assert!(!b.kinds(day(2025, 5, 4)).iter().any(|k| k.0 == Kind::Events));
    }

    #[test]
    fn the_best_of_a_month_and_of_a_year() {
        let mut l = Lib::default();
        for d in 0..365 { l.on(day(2025, 1, 1) + d, 2, None); }
        let keys = |today| l.of(today, &[]).into_iter().filter(|m| m.kind == Kind::BestOf).map(|m| (m.key, m.ids.len())).collect::<Vec<_>>();
        assert_eq!(keys(day(2025, 12, 28)), [("bestOf:2025-01-01:year".to_string(), MOST)]);
        assert_eq!(keys(day(2026, 1, 2)), [("bestOf:2025-01-01:year".into(), MOST), ("bestOf:2025-12-01".into(), MOST)]);
        assert_eq!(keys(day(2025, 6, 3)), [("bestOf:2025-05-01".into(), MOST)]);
        assert!(keys(day(2025, 6, 9)).is_empty());
    }

    #[test]
    fn one_place_years_apart_is_then_and_now_and_home_is_not() {
        let mut l = Lib::default();
        l.home(2019).home(2025).on(day(2019, 7, 1), 1, Some(ROME)).on(day(2021, 7, 1), 1, Some(ROME)).on(day(2025, 12, 1), 1, Some(ROME));
        let m: Vec<Memory> = l.of(day(2025, 12, 9), &[]).into_iter().filter(|m| m.kind == Kind::ThenAndNow).collect();
        assert_eq!((m.len(), m[0].from, m[0].to, m[0].ids.len()), (1, day(2019, 7, 1), day(2025, 12, 1), 3));
        assert!(!l.kinds(day(2026, 2, 1)).iter().any(|k| k.0 == Kind::ThenAndNow), "nothing new there");
    }

    #[test]
    fn what_is_put_away_comes_back_in_no_kind() {
        // a library with one of each kind, all of them of Rome or of its days
        let mut l = Lib::default();
        l.home(2019).home(2025);
        l.on(day(2019, 8, 10), 30, Some(ROME)).on(day(2019, 8, 11), 5, None).on(day(2019, 8, 12), 9, Some(ROME));
        for d in 1..=9 { l.on(day(2025, 8, d), 30, if d % 2 == 0 { None } else { Some(ROME) }); }
        let every: Vec<i64> = (day(2025, 8, 1)..day(2027, 2, 1)).collect();
        let kinds: BTreeSet<Kind> = every.iter().flat_map(|d| l.kinds(*d)).map(|k| k.0).collect();
        assert_eq!(kinds.len(), 4, "{kinds:?}");
        let on = |d: &[u8; 32]| l.0.iter().find(|p| p.id == *d).unwrap();
        let place = [Away::Place { lat: ROME.0, lon: ROME.1, km: 5.0 }];
        let days = [Away::Days { from: day(2019, 8, 10), to: day(2019, 8, 12) }, Away::Days { from: day(2025, 8, 4), to: day(2025, 8, 4) }];
        for d in every {
            for i in l.of(d, &place).iter().flat_map(|m| &m.ids) {
                assert!(on(i).place == Some(HOME), "one of that place, or of its days with no place");
            }
            for i in l.of(d, &days).iter().flat_map(|m| &m.ids) {
                let day_of = on(i).day();
                assert!(!(day(2019, 8, 10)..=day(2019, 8, 12)).contains(&day_of) && day_of != day(2025, 8, 4));
            }
        }
        assert!(between(l.0.clone(), &days, day(2019, 8, 1), day(2019, 8, 31), 50).len() < 6, "nor when asked for by its dates");
        assert!(!between(l.0.clone(), &[], day(2019, 8, 10), day(2019, 8, 12), 50).is_empty());
    }

    #[test]
    fn the_best_are_sharp_different_and_no_receipts() {
        let mut l = Lib::default();
        l.on(day(2024, 6, 20), 9, None);
        let seen = |l: &mut Lib, n: usize, f: fn(&mut Seen)| f(l.0[n].seen.as_mut().unwrap());
        seen(&mut l, 0, |s| s.sharp = 2.0);
        seen(&mut l, 1, |s| s.paper = true);
        seen(&mut l, 2, |s| s.eyes = Some(false));
        // the same picture again, sharper the second time
        let hash = l.0[3].seen.unwrap().hash;
        seen(&mut l, 3, |s| s.sharp = 60.0);
        l.0[4].seen = Some(Seen { sharp: 900.0, hash: hash ^ 0b111, paper: false, eyes: None });
        // a favourite stays, soft as it is; a receipt does not
        seen(&mut l, 5, |s| s.sharp = 2.0);
        l.0[5].favourite = true;
        l.0[1].favourite = true;
        // one the device has not looked at is taken as it is
        l.0[6].seen = None;
        let m = l.of(day(2026, 6, 20), &[]);
        assert_eq!(m[0].ids, [4, 5, 6, 7, 8].map(id));
    }

    #[test]
    fn only_the_kinds_that_are_on_and_never_more_than_a_row() {
        let mut l = Lib::default();
        for y in 2000..2026 { l.home(y).on(day(y, 5, 3), 30, Some(HOME)); }
        let today = day(2026, 5, 3);
        assert_eq!(l.of(today, &[]).len(), ROW);
        let only = of(l.0.clone(), &[], |k| k == Kind::OnThisDay, today);
        assert!(!only.is_empty() && only.iter().all(|m| m.kind == Kind::OnThisDay));
        assert!(of(l.0.clone(), &[], |_| false, today).is_empty());
    }

    // 1 January is where the scans of a year stand, and 1 June those of a month
    #[test]
    fn on_this_day_events_trips_and_homes_are_of_photos_whose_day_is_known() {
        let mut l = Lib::default();
        l.home(2025).said("1974", 40, Some(ROME)).said("about 1975", 40, Some(ROME)).said("the 80s", 40, None).said("June 1974", 40, Some(ROME)).said("summer 1976", 40, Some(ROME));
        for today in [day(2026, 1, 1), day(2026, 6, 1), day(1974, 1, 2), day(1974, 6, 3), day(1976, 6, 2)] {
            assert!(l.kinds(today).iter().all(|k| !matches!(k.0, Kind::OnThisDay | Kind::Events | Kind::Trips)), "{today}: {:?}", l.kinds(today));
        }
        // a day that is known is one, though no time is
        l.said("14 June 1974", 5, None);
        let m = l.of(day(2026, 6, 14), &[]);
        assert_eq!((m.len(), m[0].kind, m[0].ids.len()), (1, Kind::OnThisDay, 5), "scans of one day are not one picture");
        // scans of Rome from each month do not make it the home
        let mut h = Lib::default();
        for n in 0..12 { h.on(day(2025, 1, 20) + n * 30, 1, Some(HOME)).said(&format!("{} 2025", ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"][n as usize]), 9, Some(ROME)); }
        for d in 9..=12 { h.on(day(2025, 8, d), 9, Some(ROME)); }
        assert_eq!(h.kinds(day(2025, 8, 14))[0], (Kind::Trips, day(2025, 8, 9), day(2025, 8, 12)));
    }

    #[test]
    fn the_best_of_a_month_and_a_year_are_of_photos_that_are_surely_of_it() {
        let best = |l: &Lib, today| l.of(today, &[]).into_iter().filter(|m| m.kind == Kind::BestOf).map(|m| (m.key, m.ids.len())).collect::<Vec<_>>();
        let (june, year) = (("bestOf:1974-06-01".to_string(), 12), ("bestOf:1974-01-01:year".to_string(), MOST));
        for (said, in_month, in_year) in [("14 June 1974", true, true), ("June 1974", true, true), ("summer 1974", false, true), ("1974", false, true), ("about 1974", false, true), ("winter 1974", false, false), ("the 70s", false, false)] {
            let mut l = Lib::default();
            l.said(said, 12, None);
            assert_eq!(best(&l, day(1974, 7, 3)), if in_month { vec![june.clone()] } else { vec![] }, "{said}");
            l.said(said, 20, None);
            assert_eq!(best(&l, day(1974, 12, 29)), if in_year { vec![year.clone()] } else { vec![] }, "{said}");
        }
    }

    #[test]
    fn then_and_now_has_photos_of_which_the_year_is_known() {
        for (said, there) in [("1974", true), ("June 1974", true), ("about 1974", true), ("the 70s", false), ("winter 1974", false)] {
            let mut l = Lib::default();
            l.home(2025).said(said, 1, Some(ROME)).on(day(2025, 12, 1), 1, Some(ROME));
            let m: Vec<Memory> = l.of(day(2025, 12, 9), &[]).into_iter().filter(|m| m.kind == Kind::ThenAndNow).collect();
            assert_eq!(m.len(), usize::from(there), "{said}");
            assert!(m.iter().all(|m| m.ids.len() == 2 && civil(m.from).0 == 1974));
        }
    }

    #[test]
    fn asked_for_by_days_is_what_was_surely_taken_in_them() {
        let mut l = Lib::default();
        l.said("14 June 1974", 1, None).said("June 1974", 1, None).said("1974", 1, None).said("the 70s", 1, None);
        let of = |a, b| between(l.0.clone(), &[], a, b, MOST).len();
        assert_eq!(of(day(1974, 6, 14), day(1974, 6, 14)), 1);
        assert_eq!(of(day(1974, 6, 1), day(1974, 6, 29)), 1, "June is longer");
        assert_eq!(of(day(1974, 6, 1), day(1974, 6, 30)), 2);
        assert_eq!(of(day(1974, 1, 1), day(1974, 1, 1)), 0, "where the year stands");
        assert_eq!(of(day(1974, 1, 1), day(1974, 12, 31)), 3);
        assert_eq!(of(day(1970, 1, 1), day(1979, 12, 31)), 4);
    }

    #[test]
    fn one_that_may_be_of_a_day_put_away_is_in_none() {
        let mut l = Lib::default();
        l.said("June 1974", 1, None).said("1974", 1, Some(HOME)).said("1975", 1, None).on(day(1974, 6, 14), 1, Some(ROME));
        let left = |away| without(l.0.clone(), &[away]).iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(left(Away::Days { from: day(1974, 6, 14), to: day(1974, 6, 14) }), [id(2)]);
        // with no place it may be of that place's day; with another it is not
        assert_eq!(left(Away::Place { lat: ROME.0, lon: ROME.1, km: 5.0 }), [id(1), id(2)]);
        assert_eq!(left(Away::Days { from: day(1976, 1, 1), to: day(1976, 1, 1) }).len(), 4);
    }

    #[test]
    fn a_large_library_takes_no_time_worth_a_word() {
        let mut l = Lib::default();
        for d in 0..7300 { l.on(day(2006, 1, 1) + d, 14, Some(if d % 40 < 4 { ROME } else { HOME })); }
        let began = std::time::Instant::now();
        l.of(day(2026, 1, 2), &[]);
        assert!(began.elapsed() < std::time::Duration::from_secs(3), "{:?} for {}", began.elapsed(), l.0.len());
    }
}
