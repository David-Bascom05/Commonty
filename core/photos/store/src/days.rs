//! A view's months with their days (docs/design/photos.md, Everyday use): how
//! many photos each day has, so that the grid is laid out whole, its days'
//! headings too, before any month is read.
use crate::library::Photos;
use commonty_photos_core::library::View;
use commonty_photos_core::index::{civil, month_of};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Days {
    /// 202612 for December 2026
    pub month: u32,
    pub count: u32,
    /// the day of the month and its photos, the last day first
    pub days: Vec<(u8, u32)>,
}

/// Photos by the days they were taken on (days since 1970), as months, newest
/// first.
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

impl Photos {
    /// The view's months with their days, as `month` has their photos.
    pub fn days(&self, view: View, open: bool) -> Vec<Days> { months(self.visible(view, open).iter().map(|e| e.day())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_newest_first_within_their_months() {
        // 2026-12-31, 2027-01-01 twice, 2027-01-03
        let all = months([20_818, 20_819, 20_821, 20_819].into_iter());
        assert_eq!(all, [Days { month: 202701, count: 3, days: vec![(3, 1), (1, 2)] }, Days { month: 202612, count: 1, days: vec![(31, 1)] }]);
        assert!(months(std::iter::empty()).is_empty());
    }
}
