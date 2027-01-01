//! Photos by the day they were taken on (docs/design/photos-everyday.md): how
//! many each day of a month has, so that the grid is laid out whole, its days'
//! headings too, before any month is read; and the grid's order, in which a
//! day stands together whatever clocks it was taken by.
use commonty_photos_core::index::{civil, Entry};
use commonty_photos_core::library::{entry, View, DAY};
use commonty_photos_store::library::Photos;
use std::cmp::Ordering;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Days {
    /// 202612 for December 2026
    pub month: u32,
    pub count: u32,
    /// the day of the month and its photos, the last day first
    pub days: Vec<(u8, u32)>,
}

/// The day a photo shows under, where it was taken: days since 1970.
pub fn day(e: &Entry) -> i64 { (e.taken + i64::from(e.offset_minutes) * 60).div_euclid(86_400) }

/// The month a day is in: 202612 for one in December 2026.
pub fn month_of(day: i64) -> u32 {
    let (y, m, _) = civil(day);
    (y * 100 + m) as u32
}

/// The grid's order: by day, newest first, then by time.
pub fn order(a: &Entry, b: &Entry) -> Ordering { day(b).cmp(&day(a)).then(b.taken.cmp(&a.taken)).then(a.id.cmp(&b.id)) }

/// Photos by the days they were taken on, as months, newest first.
pub fn months(taken: impl Iterator<Item = i64>) -> Vec<Days> {
    let mut by: BTreeMap<i64, u32> = BTreeMap::new();
    for d in taken { *by.entry(d).or_default() += 1; }
    let mut out: Vec<Days> = Vec::new();
    for (day, n) in by.into_iter().rev() {
        let month = month_of(day);
        if out.last().is_none_or(|m| m.month != month) { out.push(Days { month, count: 0, days: Vec::new() }); }
        if let Some(m) = out.last_mut() {
            m.count += n;
            m.days.push((civil(day).2 as u8, n));
        }
    }
    out
}

/// A view in the grid's order, and its months with their days.
pub fn of(lib: &Photos, view: View, open: bool) -> (Vec<Entry>, Vec<Days>) {
    // what a view shows is the library's to say; here it is only put in order
    let mut all: Vec<Entry> = lib.listed(view, open).iter().filter_map(|(_, i)| lib.get(i, open)).map(entry).collect();
    all.sort_by(order);
    let months = months(all.iter().map(day));
    (all, months)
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
    (ends.saturating_sub(now).max(0) + DAY - 1) / DAY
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
        // 2026-12-31, 2027-01-01 twice, 2027-01-03
        let all = months([20_818, 20_819, 20_821, 20_819].into_iter());
        assert_eq!(all, [Days { month: 202701, count: 3, days: vec![(3, 1), (1, 2)] }, Days { month: 202612, count: 1, days: vec![(31, 1)] }]);
        assert!(months(std::iter::empty()).is_empty());
    }

    // one taken in Tokyo on the 2nd came before one taken in New York on the
    // 1st by the clock, and still stands above it
    #[test]
    fn a_day_stands_together_whatever_clock_it_was_taken_by() {
        let at = |n: u8, taken: i64, offset_minutes: i16| Entry { id: [n; 32], taken, offset_minutes, bytes: 1, width: 4, height: 3, media: Media::Photo, flags: 0, duration_ms: 0 };
        let mut all = [at(1, 86_400 + 3_000, -300), at(2, 86_400 - 3_000, 540), at(3, 86_400 - 9_000, 540)];
        all.sort_by(order);
        assert_eq!(all.map(|e| e.id[0]), [2, 3, 1]);
    }

    // what opening asks more of the device than before days were counted:
    //   cargo test -p commonty-app-photos --lib how_long_days_take -- --ignored --nocapture
    #[test]
    #[ignore]
    fn how_long_days_take() {
        let all: Vec<Entry> = (0..20_000u32).map(|n| { let mut id = [0; 32]; id[..4].copy_from_slice(&n.to_be_bytes()); Entry { id, taken: 1_798_000_000 - i64::from(n) * 9_000, offset_minutes: (n % 3) as i16 * 60, bytes: 1, width: 4, height: 3, media: Media::Photo, flags: 0, duration_ms: 0 } }).collect();
        let t = std::time::Instant::now();
        let mut shown = all.clone();
        shown.sort_by(order);
        let months = months(shown.iter().map(day));
        eprintln!("20,000 photos in {} months: {:?}", months.len(), t.elapsed());
        assert_eq!(months.iter().map(|m| m.count).sum::<u32>(), 20_000);
    }
}
