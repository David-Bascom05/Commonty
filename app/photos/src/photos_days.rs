//! Photos by the day they were taken on (docs/design/photos-everyday.md): how
//! many each day of a month has, so that the grid is laid out whole, its days'
//! headings too, before any month is read; and the grid's order, in which a
//! day stands together whatever clocks it was taken by.
use commonty_photos_core::dates::{rank, Sure};
use commonty_photos_core::index::{civil, Entry};
use commonty_photos_core::library::{entry, Item, View, DAY};
use commonty_photos_store::{facts::First, library::Photos};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Days {
    /// its heading (`dates::heading`): 202612 for December 2026, others for
    /// dates known by less than their month
    pub month: u32,
    pub count: u32,
    /// the day of the month and its photos, the last day first. Day 0, after
    /// the others: those whose day is not known
    pub days: Vec<(u8, u32)>,
}

/// Where a photo stands in the grid: under which heading, and under which of
/// its days, 0 for one whose day is not known.
pub type Stands = (u32, u8);
pub fn stands(e: &Entry) -> Stands { (e.month(), if e.sure <= Sure::Day { civil(day(e)).2 as u8 } else { 0 }) }

/// The day a photo's date is at, where it was taken: days since 1970.
fn day(e: &Entry) -> i64 { (e.taken + i64::from(e.offset_minutes) * 60).div_euclid(86_400) }

/// The grid's order: by heading and day, newest first, then by time.
pub fn order(a: &Entry, b: &Entry) -> Ordering {
    let of = |e: &Entry| { let (heading, day) = stands(e); (rank(heading), day) };
    of(b).cmp(&of(a)).then(b.taken.cmp(&a.taken)).then(a.id.cmp(&b.id))
}

/// The headings of photos in the grid's order, each with its days.
pub fn months(stand: impl Iterator<Item = Stands>) -> Vec<Days> {
    let mut out: Vec<Days> = Vec::new();
    for (month, day) in stand {
        if out.last().is_none_or(|m| m.month != month) { out.push(Days { month, count: 0, days: Vec::new() }); }
        let Some(m) = out.last_mut() else { continue };
        m.count += 1;
        match m.days.last_mut() { Some(d) if d.0 == day => d.1 += 1, _ => m.days.push((day, 1)) }
    }
    out
}

/// A view in the grid's order, and its months with their days.
pub fn of(lib: &Photos, view: View, open: bool) -> (Vec<Entry>, Vec<Days>) {
    // what a view shows is the library's to say; here it is only put in order
    let mut all: Vec<Entry> = lib.listed(view, open).iter().filter_map(|(_, i)| lib.get(i, open)).map(entry).collect();
    all.sort_by(order);
    let months = months(all.iter().map(stands));
    (all, months)
}

/// What the first screen shows: a view's months with their days, the newest
/// month's photos, and what those and the months have under them (the store's `First`).
pub struct Opened { pub months: Vec<Days>, pub newest: Vec<Item>, pub under: BTreeMap<u32, u32>, pub shows_for: HashMap<[u8; 32], Vec<[u8; 32]>>, pub moving: BTreeSet<[u8; 32]> }
pub fn opened(lib: &Photos, view: View, open: bool) -> Result<Opened, String> {
    let First { stand, mut newest, under, shows_for, moving } = lib.first(view, open)?;
    newest.sort_by(|a, b| order(&entry(a), &entry(b)));
    Ok(Opened { months: months(stand.into_iter().flat_map(|(s, n)| std::iter::repeat_n(s, n as usize))), newest, under, shows_for, moving })
}

/// One month of a view in the grid's order.
pub fn month(lib: &Photos, view: View, month: u32, open: bool) -> Vec<Entry> {
    let mut out = lib.month(view, month, open);
    out.sort_by(order);
    out
}

/// How many days Trash still has a photo, a day begun counted whole. It only
/// says it: when one goes is the store's to decide.
pub fn left(trashed: i64, keeps: u32, now: i64) -> i64 {
    let ends = trashed.saturating_add(i64::from(keeps) * DAY);
    ends.saturating_sub(now).max(0).saturating_add(DAY - 1) / DAY
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::index::Media;

    #[test]
    fn trash_says_the_days_that_are_left() {
        let day = 86_400;
        for (now, days) in [(0, 30), (1, 30), (day, 29), (30 * day - 1, 1), (30 * day, 0), (90 * day, 0)] { assert_eq!(left(0, 30, now), days, "{now}"); }
        assert_eq!(left(i64::MAX, 30, 0), i64::MAX / day, "a clock that was wrong");
    }

    #[test]
    fn days_are_counted_newest_first_within_their_months() {
        let all = months([(202701, 3), (202701, 1), (202701, 1), (202612, 31)].into_iter());
        assert_eq!(all, [Days { month: 202701, count: 3, days: vec![(3, 1), (1, 2)] }, Days { month: 202612, count: 1, days: vec![(31, 1)] }]);
        assert!(months(std::iter::empty()).is_empty());
    }

    // one taken in Tokyo on the 2nd came before one taken in New York on the
    // 1st by the clock, and still stands above it
    #[test]
    fn a_day_stands_together_whatever_clock_it_was_taken_by() {
        let at = |n: u8, taken: i64, offset_minutes: i16| Entry { id: [n; 32], taken, offset_minutes, bytes: 1, width: 4, height: 3, media: Media::Photo, flags: 0, sure: Sure::Minute, duration_ms: 0 };
        let mut all = [at(1, 86_400 + 3_000, -300), at(2, 86_400 - 3_000, 540), at(3, 86_400 - 9_000, 540)];
        all.sort_by(order);
        assert_eq!(all.map(|e| e.id[0]), [2, 3, 1]);
    }

    // a date known by less than its day stands under none: after its month's
    // days, or under its season, year or decade
    #[test]
    fn a_photo_whose_day_is_not_known_stands_under_no_day() {
        use commonty_photos_core::dates::read;
        let said = ["about 1974", "June 1974", "1 June 1974", "20 June 1974", "summer 1974", "1974", "the 70s", "1 January 1974", "31 December 1973"];
        let mut all: Vec<Entry> = (0..).zip(said).map(|(n, t)| { let d = read(t).unwrap().date(0); Entry { id: [n; 32], taken: d.taken, offset_minutes: 0, bytes: 1, width: 4, height: 3, media: Media::Photo, flags: 0, sure: d.sure, duration_ms: 0 } }).collect();
        all.sort_by(order);
        assert_eq!(all.iter().map(|e| said[e.id[0] as usize]).collect::<Vec<_>>(), ["20 June 1974", "1 June 1974", "June 1974", "summer 1974", "1 January 1974", "about 1974", "1974", "31 December 1973", "the 70s"]);
        let under: Vec<_> = months(all.iter().map(stands)).into_iter().map(|m| (m.month, m.days)).collect();
        assert_eq!(under, [(197406, vec![(20, 1), (1, 1), (0, 1)]), (197422, vec![(0, 1)]), (197401, vec![(1, 1)]), (197400, vec![(0, 2)]), (197312, vec![(31, 1)]), (197050, vec![(0, 1)])]);
    }

    // what opening asks more of the device than before days were counted:
    //   cargo test -p commonty-app-photos --lib how_long_days_take -- --ignored --nocapture
    #[test]
    #[ignore]
    fn how_long_days_take() {
        let all: Vec<Entry> = (0..20_000u32).map(|n| { let mut id = [0; 32]; id[..4].copy_from_slice(&n.to_be_bytes()); Entry { id, taken: 1_798_000_000 - i64::from(n) * 9_000, offset_minutes: (n % 3) as i16 * 60, bytes: 1, width: 4, height: 3, media: Media::Photo, flags: 0, sure: Sure::Minute, duration_ms: 0 } }).collect();
        let t = std::time::Instant::now();
        let mut shown = all.clone();
        shown.sort_by(order);
        let months = months(shown.iter().map(stands));
        eprintln!("20,000 photos in {} months: {:?}", months.len(), t.elapsed());
        assert_eq!(months.iter().map(|m| m.count).sum::<u32>(), 20_000);
    }
}
