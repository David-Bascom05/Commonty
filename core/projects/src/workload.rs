//! Workload (docs/design/projects.md, Workload): per person, per week, the
//! estimates (or hours, where the team estimates in hours) of the issues
//! assigned to them with dates in that week, spread over their working
//! days, against their capacity less their days off. Computed on the
//! device from what it holds
use crate::date::{Calendar, Date};
use crate::model::Capacity;
use serde::Serialize;
use std::collections::BTreeMap;

/// One issue's load: who, its days (first and last), and how much
#[derive(Debug, Clone, PartialEq)]
pub struct Load {
    pub issue: String,
    pub person: String,
    pub start: Date,
    pub finish: Date,
    pub amount: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cell {
    pub load: f64,
    pub capacity: f64,
    pub over: bool,
    /// the issues in it, with their share
    pub issues: Vec<(String, f64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Workload {
    pub weeks: Vec<Date>,
    /// person -> one cell per week
    pub people: BTreeMap<String, Vec<Cell>>,
}

/// Weeks from the Monday on or before `from`, `count` of them
pub fn grid(loads: &[Load], people: &[String], capacity: &BTreeMap<String, Capacity>, cal: &Calendar, from: Date, count: usize) -> Workload {
    let monday = from.add_days(-(from.weekday() as i32));
    let weeks: Vec<Date> = (0..count.min(52)).map(|w| monday.add_days(7 * w as i32)).collect();
    let end = monday.add_days(7 * weeks.len() as i32);
    let team_days = (cal.week & 0x7f).count_ones().max(1) as f64;
    let mut out: BTreeMap<String, Vec<Cell>> = BTreeMap::new();
    for p in people {
        let cap = capacity.get(p);
        let cells = weeks
            .iter()
            .map(|w| {
                let worked = (0..7).map(|d| w.add_days(d)).filter(|d| cal.works(*d) && !cap.is_some_and(|c| c.days_off.contains(d))).count() as f64;
                Cell { load: 0.0, capacity: cap.map_or(0.0, |c| c.hours * worked / team_days), over: false, issues: vec![] }
            })
            .collect();
        out.insert(p.clone(), cells);
    }
    for l in loads {
        let Some(cells) = out.get_mut(&l.person) else { continue };
        let days: Vec<Date> = (l.start.0..=l.finish.0.min(l.start.0 + 3660)).map(Date).filter(|d| cal.works(*d)).collect();
        let days = if days.is_empty() { vec![l.start] } else { days };
        let per = l.amount / days.len() as f64;
        let mut by_week: BTreeMap<usize, f64> = BTreeMap::new();
        for d in days {
            if d < monday || d >= end {
                continue;
            }
            *by_week.entry(((d.0 - monday.0) / 7) as usize).or_default() += per;
        }
        for (w, amt) in by_week {
            let c = &mut cells[w];
            c.load += amt;
            c.issues.push((l.issue.clone(), (amt * 100.0).round() / 100.0));
        }
    }
    for cells in out.values_mut() {
        for c in cells {
            c.load = (c.load * 100.0).round() / 100.0;
            c.capacity = (c.capacity * 100.0).round() / 100.0;
            c.over = c.load > c.capacity + 1e-9;
        }
    }
    Workload { weeks, people: out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_over_working_days_against_capacity() {
        let cal = Calendar::default();
        let d = |s: &str| Date::parse(s).unwrap();
        let mut cap = BTreeMap::new();
        cap.insert("ann".to_string(), Capacity { hours: 40.0, days_off: [d("2026-01-09")].into() });
        // ten hours over Thursday to the next Wednesday: five working days, two each
        let loads = vec![Load { issue: "a".into(), person: "ann".into(), start: d("2026-01-08"), finish: d("2026-01-14"), amount: 10.0 }, Load { issue: "b".into(), person: "ann".into(), start: d("2026-01-05"), finish: d("2026-01-05"), amount: 30.0 }];
        let w = grid(&loads, &["ann".into(), "bob".into()], &cap, &cal, d("2026-01-07"), 2);
        assert_eq!(w.weeks, vec![d("2026-01-05"), d("2026-01-12")]);
        let ann = &w.people["ann"];
        assert_eq!((ann[0].load, ann[0].capacity, ann[0].over), (34.0, 32.0, true));
        assert_eq!((ann[1].load, ann[1].over), (6.0, false));
        assert_eq!(w.people["bob"][0].capacity, 0.0);
    }
}
