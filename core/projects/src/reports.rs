//! Reports (docs/design/projects.md, Reports): computed on the device from
//! the issues and their activity logs, each a chart the page draws itself
//! (no chart library) and a table that exports as CSV. Cycle burndown and
//! burnup, project progress with a projection, a team's created and closed
//! per week and its cycle times, time, and (with the Money grant) costs
use crate::date::Date;
use crate::model::*;
use crate::rules;
use crate::store::{Activity, Team};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct Series {
    pub name: String,
    pub values: Vec<f64>,
    /// how the page draws it: line, dashed, bar
    pub style: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct Chart {
    pub x: Vec<String>,
    pub series: Vec<Series>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn csv(&self) -> String {
        let mut all = vec![self.columns.clone()];
        all.extend(self.rows.iter().cloned());
        crate::csv::write(&all)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct Report {
    pub title: String,
    pub chart: Chart,
    pub table: Table,
    /// short facts shown above the chart: (what, value)
    pub facts: Vec<(String, String)>,
}

fn end_of(d: Date) -> i64 {
    (d.0 as i64 + 1) * 86_400 - 1
}

fn n(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{x:.0}")
    } else {
        format!("{x:.2}")
    }
}

/// What an issue's register held at a moment, from its activity
pub struct History {
    lines: Vec<(i64, String, Value)>,
}

impl History {
    pub fn of(team: &Team, id: &str) -> History {
        // a status Git set carries what moved it: here the status alone
        let held = |a: Activity| if a.field == "status" { json!(crate::links::status_of(&a.to)) } else { a.to };
        History { lines: team.activity(id).into_iter().map(|a| (a.at, a.field.clone(), held(a))).collect() }
    }
    pub fn at(&self, field: &str, t: i64) -> Option<&Value> {
        self.lines.iter().rfind(|l| l.0 <= t && l.1 == field).map(|l| &l.2)
    }
    pub fn text_at(&self, field: &str, t: i64) -> Option<String> {
        self.at(field, t).and_then(|v| v.as_str()).map(String::from)
    }
    /// when the status first reached a kind
    pub fn first_kind(&self, team: &Team, kinds: &[StatusKind]) -> Option<i64> {
        self.lines.iter().find(|l| l.1 == "status" && l.2.as_str().and_then(|s| team.status_kind(s)).is_some_and(|k| kinds.contains(&k))).map(|l| l.0)
    }
}

fn kind_at(team: &Team, h: &History, i: &Issue, t: i64) -> Option<StatusKind> {
    match h.text_at("status", t) {
        Some(s) => team.status_kind(&s),
        None => team.status_kind(&i.status),
    }
}

/// A cycle's scope, started and completed per day, in issues and estimate
pub fn cycle(team: &Team, cycle_id: &str, today: Date) -> Result<Report, String> {
    let cycles = team.cycles();
    let c = cycles.iter().find(|c| c.id == cycle_id).ok_or("no such cycle")?;
    let issues = team.issues();
    let last = c.end.min(today.max(c.start));
    let days: Vec<Date> = (c.start.0..=last.0).map(Date).collect();
    let all_days: Vec<Date> = (c.start.0..=c.end.0).map(Date).collect();
    let mut scope = vec![0.0; days.len()];
    let mut started = vec![0.0; days.len()];
    let mut done = vec![0.0; days.len()];
    let mut pts = vec![0.0; days.len()];
    let mut pts_done = vec![0.0; days.len()];
    let (mut added, mut carried) = (0, 0);
    for i in &issues {
        let h = History::of(team, &i.id);
        let shown = rules::shown_cycle(team, &cycles, i, today);
        let carried_in = shown == (Some(c.id.clone()), true);
        let mut in_at_start = false;
        let mut ever = false;
        for (k, d) in days.iter().enumerate() {
            let t = end_of(*d);
            if i.created > t {
                continue;
            }
            let planned = h.text_at("cycle", t).or_else(|| i.cycle.clone());
            let here = planned.as_deref() == Some(c.id.as_str()) || (carried_in && *d >= today.min(last));
            let kind = kind_at(team, &h, i, t);
            if !here || kind == Some(StatusKind::Cancelled) {
                continue;
            }
            ever = true;
            if k == 0 {
                in_at_start = true;
            }
            let e = i.estimate.unwrap_or(0) as f64;
            scope[k] += 1.0;
            pts[k] += e;
            if matches!(kind, Some(StatusKind::Started) | Some(StatusKind::Completed)) {
                started[k] += 1.0;
            }
            if kind == Some(StatusKind::Completed) {
                done[k] += 1.0;
                pts_done[k] += e;
            }
        }
        if ever && !in_at_start {
            added += 1;
        }
        if carried_in {
            carried += 1;
        }
    }
    let first = scope.first().copied().unwrap_or(0.0);
    let span = (all_days.len().max(2) - 1) as f64;
    let mut chart = Chart { x: all_days.iter().map(|d| d.to_string()).collect(), series: vec![] };
    let pad = |v: &[f64]| v.to_vec();
    chart.series.push(Series { name: "Scope".into(), values: pad(&scope), style: "line".into() });
    chart.series.push(Series { name: "Started".into(), values: pad(&started), style: "line".into() });
    chart.series.push(Series { name: "Completed".into(), values: pad(&done), style: "line".into() });
    chart.series.push(Series { name: "Remaining".into(), values: scope.iter().zip(&done).map(|(s, d)| s - d).collect(), style: "bar".into() });
    chart.series.push(Series { name: "Ideal".into(), values: (0..all_days.len()).map(|k| (first * (1.0 - k as f64 / span)).max(0.0)).collect(), style: "dashed".into() });
    let table = Table {
        columns: ["Day", "Scope", "Started", "Completed", "Remaining", "Estimate", "Estimate done"].map(String::from).to_vec(),
        rows: days.iter().enumerate().map(|(k, d)| vec![d.to_string(), n(scope[k]), n(started[k]), n(done[k]), n(scope[k] - done[k]), n(pts[k]), n(pts_done[k])]).collect(),
    };
    // completion against the average of the three cycles before
    let rate = |cy: &Cycle| -> Option<f64> {
        let mine: Vec<&Issue> = issues.iter().filter(|i| i.cycle.as_deref() == Some(&cy.id) && team.status_kind(&i.status) != Some(StatusKind::Cancelled)).collect();
        (!mine.is_empty()).then(|| mine.iter().filter(|i| team.status_kind(&i.status) == Some(StatusKind::Completed)).count() as f64 / mine.len() as f64)
    };
    let before: Vec<f64> = cycles.iter().filter(|x| x.end < c.start).rev().take(3).filter_map(rate).collect();
    let now_rate = done.last().zip(scope.last()).filter(|(_, s)| **s > 0.0).map(|(d, s)| d / s).unwrap_or(0.0);
    let mut facts = vec![
        ("Scope".into(), n(*scope.last().unwrap_or(&0.0))),
        ("Completed".into(), format!("{:.0}%", now_rate * 100.0)),
        ("Added after the start".into(), added.to_string()),
        ("Carried over".into(), carried.to_string()),
    ];
    if !before.is_empty() {
        facts.push(("Last three cycles".into(), format!("{:.0}%", before.iter().sum::<f64>() / before.len() as f64 * 100.0)));
    }
    Ok(Report { title: format!("Cycle {}", c.number), chart, table, facts })
}

fn weeks_between(a: Date, b: Date) -> Vec<Date> {
    let monday = a.add_days(-(a.weekday() as i32));
    let mut out = vec![];
    let mut w = monday;
    while w <= b && out.len() < 104 {
        out.push(w);
        w = w.add_days(7);
    }
    out
}

/// A project: scope and completed over time, by status, assignee and
/// label, and its target against a projection from the last four weeks
pub fn project(team: &Team, project_id: &str, today: Date, name: &dyn Fn(&str) -> String) -> Result<Report, String> {
    let p = team.projects().into_iter().find(|p| p.id == project_id).ok_or("no such project")?;
    let issues: Vec<Issue> = team.issues().into_iter().filter(|i| i.project.as_deref() == Some(project_id)).collect();
    let first = p.start.or_else(|| issues.iter().map(|i| Date::from_unix(i.created)).min()).unwrap_or(today).min(today);
    let weeks = weeks_between(first.max(today.add_days(-7 * 103)), today);
    let mut scope = vec![];
    let mut done = vec![];
    let hs: Vec<History> = issues.iter().map(|i| History::of(team, &i.id)).collect();
    for w in &weeks {
        let t = end_of(w.add_days(6).min(today));
        let (mut s, mut d) = (0.0, 0.0);
        for (i, h) in issues.iter().zip(&hs) {
            if i.created > t || h.text_at("project", t).is_some_and(|x| x != project_id) {
                continue;
            }
            match kind_at(team, h, i, t) {
                Some(StatusKind::Cancelled) => {}
                Some(StatusKind::Completed) => {
                    s += 1.0;
                    d += 1.0;
                }
                _ => s += 1.0,
            }
        }
        scope.push(s);
        done.push(d);
    }
    let k = done.len();
    let pace = if k >= 2 { (done[k - 1] - done[k.saturating_sub(5)]) / (k - 1).min(4) as f64 } else { 0.0 };
    let left = scope.last().copied().unwrap_or(0.0) - done.last().copied().unwrap_or(0.0);
    let projected = if left <= 0.0 { Some(today) } else if pace > 0.0 { Some(today.add_days((left / pace * 7.0).ceil() as i32)) } else { None };
    let mut facts = vec![("Done".into(), format!("{} of {}", n(*done.last().unwrap_or(&0.0)), n(*scope.last().unwrap_or(&0.0)))), ("Pace".into(), format!("{} a week", n((pace * 10.0).round() / 10.0)))];
    facts.push(("Projected".into(), projected.map_or("no pace yet".into(), |d| d.to_string())));
    if let Some(t) = p.target {
        facts.push(("Target".into(), t.to_string()));
        if let Some(pr) = projected {
            facts.push(("Against target".into(), if pr <= t { "on time".into() } else { format!("{} days late", pr.0 - t.0) }));
        }
    }
    let mut chart = Chart { x: weeks.iter().map(|w| w.to_string()).collect(), series: vec![] };
    chart.series.push(Series { name: "Scope".into(), values: scope.clone(), style: "line".into() });
    chart.series.push(Series { name: "Completed".into(), values: done.clone(), style: "line".into() });
    // the breakdowns
    let statuses = team.statuses();
    let labels = team.labels();
    let mut rows: Vec<Vec<String>> = vec![];
    let count = |key: &dyn Fn(&Issue) -> Vec<String>| {
        let mut m: BTreeMap<String, usize> = BTreeMap::new();
        for i in &issues {
            for k in key(i) {
                *m.entry(k).or_default() += 1;
            }
        }
        m
    };
    for (by, m) in [
        ("Status", count(&|i| vec![statuses.iter().find(|s| s.id == i.status).map(|s| s.name.clone()).unwrap_or_default()])),
        ("Assignee", count(&|i| vec![i.assignee.as_deref().map(name).unwrap_or_else(|| "No assignee".into())])),
        ("Label", count(&|i| if i.labels.is_empty() { vec!["No label".into()] } else { i.labels.iter().filter_map(|l| labels.iter().find(|x| &x.id == l).map(|x| x.name.clone())).collect() })),
    ] {
        for (k, c) in m {
            rows.push(vec![by.into(), k, c.to_string()]);
        }
    }
    for (w, (s, d)) in weeks.iter().zip(scope.iter().zip(&done)) {
        rows.push(vec!["Week".into(), w.to_string(), format!("{} of {}", n(*d), n(*s))]);
    }
    Ok(Report { title: p.name, chart, table: Table { columns: vec!["By".into(), "Which".into(), "Issues".into()], rows }, facts })
}

fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let m = v.len() / 2;
    Some(if v.len() % 2 == 0 { (v[m - 1] + v[m]) / 2.0 } else { v[m] })
}

/// A team: created and closed per week over the last twelve, time from
/// created to started and started to completed, open issues by age
pub fn team(team: &Team, today: Date) -> Report {
    let issues = team.issues();
    let weeks = weeks_between(today.add_days(-7 * 11), today);
    let mut created = vec![0.0; weeks.len()];
    let mut closed = vec![0.0; weeks.len()];
    let week_of = |t: i64| {
        let d = Date::from_unix(t);
        weeks.iter().rposition(|w| *w <= d && d.0 < w.0 + 7)
    };
    let (mut to_start, mut to_done) = (vec![], vec![]);
    let mut ages = [0usize; 4];
    for i in &issues {
        if let Some(k) = week_of(i.created) {
            created[k] += 1.0;
        }
        if let Some(k) = i.closed.and_then(week_of) {
            closed[k] += 1.0;
        }
        let h = History::of(team, &i.id);
        let s = h.first_kind(team, &[StatusKind::Started]);
        let d = h.first_kind(team, &[StatusKind::Completed]);
        if let Some(s) = s {
            to_start.push((s - i.created).max(0) as f64 / 86_400.0);
            if let Some(d) = d.filter(|d| *d >= s) {
                to_done.push((d - s) as f64 / 86_400.0);
            }
        }
        if team.status_kind(&i.status).is_some_and(|k| !k.closed()) {
            let age = today.0 - Date::from_unix(i.created).0;
            ages[match age {
                0..=6 => 0,
                7..=27 => 1,
                28..=90 => 2,
                _ => 3,
            }] += 1;
        }
    }
    let days = |m: Option<f64>| m.map_or("none yet".into(), |d| format!("{:.1} days", d));
    let facts = vec![
        ("Created to started".into(), days(median(&mut to_start))),
        ("Started to completed".into(), days(median(&mut to_done))),
        ("Open under a week".into(), ages[0].to_string()),
        ("Open 1 to 4 weeks".into(), ages[1].to_string()),
        ("Open 1 to 3 months".into(), ages[2].to_string()),
        ("Open longer".into(), ages[3].to_string()),
    ];
    let chart = Chart {
        x: weeks.iter().map(|w| w.to_string()).collect(),
        series: vec![Series { name: "Created".into(), values: created.clone(), style: "bar".into() }, Series { name: "Closed".into(), values: closed.clone(), style: "bar".into() }],
    };
    let rows = weeks.iter().enumerate().map(|(k, w)| vec![w.to_string(), n(created[k]), n(closed[k])]).collect();
    Report { title: team.settings().name, chart, table: Table { columns: vec!["Week".into(), "Created".into(), "Closed".into()], rows }, facts }
}

/// Hours by person, issue, project or week (`by`), for the entries given
pub fn time(entries: &[TimeEntry], by: &str, label: &dyn Fn(&str, &TimeEntry) -> String) -> Report {
    let mut m: BTreeMap<String, f64> = BTreeMap::new();
    for e in entries {
        *m.entry(label(by, e)).or_default() += e.hours;
    }
    let total: f64 = m.values().sum();
    let what = match by {
        "issue" => "Issue",
        "project" => "Project",
        "week" => "Week",
        _ => "Person",
    };
    Report {
        title: "Time".into(),
        chart: Chart { x: m.keys().cloned().collect(), series: vec![Series { name: "Hours".into(), values: m.values().copied().collect(), style: "bar".into() }] },
        table: Table { columns: vec![what.into(), "Hours".into()], rows: m.iter().map(|(k, h)| vec![k.clone(), n((h * 100.0).round() / 100.0)]).collect() },
        facts: vec![("Hours".into(), n((total * 100.0).round() / 100.0)), ("Entries".into(), entries.len().to_string())],
    }
}

/// The rate a person had on a day: the newest that started on or before it
pub fn rate_on(rates: &[Rate], person: &str, day: Date) -> Option<f64> {
    rates.iter().filter(|r| r.person == person && r.from <= day).max_by(|a, b| a.from.cmp(&b.from).then(a.id.cmp(&b.id))).map(|r| r.per_hour)
}

/// Costs by project: hours at each day's rate, other costs, and the budget
pub fn costs(entries: &[TimeEntry], rates: &[Rate], costs: &[Cost], budgets: &BTreeMap<String, Budget>, project_of: &dyn Fn(&str) -> Option<String>, project_name: &dyn Fn(&str) -> String) -> Report {
    #[derive(Default)]
    struct Sum {
        hours: f64,
        labour: f64,
        other: f64,
        unpriced: f64,
    }
    let mut m: BTreeMap<String, Sum> = BTreeMap::new();
    for e in entries {
        let Some(p) = project_of(&e.issue) else { continue };
        let s = m.entry(p).or_default();
        s.hours += e.hours;
        match rate_on(rates, &e.person, e.date) {
            Some(r) => s.labour += e.hours * r,
            None => s.unpriced += e.hours,
        }
    }
    for c in costs {
        m.entry(c.project.clone()).or_default().other += c.amount;
    }
    for p in budgets.keys() {
        m.entry(p.clone()).or_default();
    }
    let money = |x: f64| format!("{x:.2}");
    let rows: Vec<Vec<String>> = m
        .iter()
        .map(|(p, s)| {
            let b = budgets.get(p).cloned().unwrap_or_default();
            vec![project_name(p), n((s.hours * 100.0).round() / 100.0), money(s.labour), money(s.other), money(s.labour + s.other), money(b.labour + b.other), money(b.labour + b.other - s.labour - s.other), n(s.unpriced)]
        })
        .collect();
    let spent: f64 = m.values().map(|s| s.labour + s.other).sum();
    Report {
        title: "Costs".into(),
        chart: Chart {
            x: m.keys().map(|p| project_name(p)).collect(),
            series: vec![
                Series { name: "Spent".into(), values: m.values().map(|s| s.labour + s.other).collect(), style: "bar".into() },
                Series { name: "Budget".into(), values: m.keys().map(|p| budgets.get(p).map_or(0.0, |b| b.labour + b.other)).collect(), style: "bar".into() },
            ],
        },
        table: Table { columns: ["Project", "Hours", "Labour", "Other", "Spent", "Budget", "Left", "Hours without a rate"].map(String::from).to_vec(), rows },
        facts: vec![("Spent".into(), money(spent))],
    }
}
