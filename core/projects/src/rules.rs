//! Rules on a timer (docs/design/projects.md, Rules on a timer). No server
//! runs anything, so each rule is computed when read (cycle rollover) or
//! written by whichever device notices first, in a way two devices doing it
//! at once write the same thing (P14): cycles and recurring issues have ids
//! made from what they are, an archived issue is marked with its quarter
use crate::date::{days_in_month, Date};
use crate::model::*;
use crate::store::{Entity, Key, Team};
use serde_json::{json, Value};

pub fn made_id(label: &str, parts: &[&str]) -> String {
    let mut h = blake3::Hasher::new_derive_key(label);
    for p in parts {
        h.update(&(p.len() as u32).to_le_bytes());
        h.update(p.as_bytes());
    }
    h.finalize().to_hex()[..32].to_string()
}

pub fn cycle_id(team: &str, start: Date) -> String {
    made_id("commonty projects cycle v1", &[team, &start.to_string()])
}

/// An issue's id: made from its creator and a random nonce, so no other
/// account's create can claim it
pub fn issue_id(creator: &str, nonce: &str) -> String {
    made_id("commonty projects issue v1", &[creator, nonce])
}

/// A shared team's id, made as an issue's is: only the account it is made
/// from is its founder
pub fn team_id(founder: &str, nonce: &str) -> String {
    made_id("commonty projects team v1", &[founder, nonce])
}

pub fn template_id(author: &str, nonce: &str) -> String {
    made_id("commonty projects template v1", &[author, nonce])
}

pub fn comment_id(author: &str, nonce: &str) -> String {
    made_id("commonty projects comment v1", &[author, nonce])
}

/// A project update's, so that nobody else's says who posted it. One posted by
/// an app before this has an id of nobody's
pub fn update_id(author: &str, nonce: &str) -> String {
    made_id("commonty projects update v1", &[author, nonce])
}

/// An account's emoji on a comment or a project update, in the field `react:<account>`
pub const REACT: &str = "react:";
/// How many one account gives one of them
pub const MOST_REACTIONS: usize = 20;

/// One emoji, whatever it is made of: short, and no words
pub fn emoji(s: &str) -> bool {
    (1..=48).contains(&s.len()) && !s.is_ascii() && !s.chars().any(|c| c.is_control() || c.is_whitespace() || (c.is_alphabetic() && !matches!(c, 'ℹ' | 'Ⓜ' | '\u{1f100}'..='\u{1faff}')))
}

/// Those of a `react:` value that are emoji, each once
pub fn emojis(v: &serde_json::Value) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for e in v.as_array().into_iter().flatten().filter_map(|e| e.as_str()).filter(|e| emoji(e)) {
        if out.len() < MOST_REACTIONS && !out.iter().any(|o| o == e) {
            out.push(e.into());
        }
    }
    out
}

pub fn occurrence_id(template: &str, day: Date) -> String {
    made_id("commonty projects occurrence v1", &[template, &day.to_string()])
}

fn cycle_at(s: &Settings, i: i32) -> Option<(Date, Date)> {
    let start = s.cycle_start?;
    let len = s.cycle_weeks as i32 * 7;
    if len == 0 || i < 0 {
        return None;
    }
    let a = start.add_days(i * len);
    Some((a, a.add_days(len - 1)))
}

fn cycle_index(s: &Settings, today: Date) -> Option<i32> {
    let start = s.cycle_start?;
    let len = s.cycle_weeks as i32 * 7;
    (len > 0).then(|| (today.0 - start.0).div_euclid(len))
}

/// The cycle records a device should write: the current one and the next
/// three, where missing. Two devices write the same records
pub fn wanted_cycles(team: &Team, today: Date) -> Vec<(Key, Value)> {
    let s = team.settings();
    let Some(k) = cycle_index(&s, today) else {
        return vec![];
    };
    let have: Vec<String> = team.cycles().into_iter().map(|c| c.id).collect();
    (k.max(0)..=k.max(0) + 3)
        .filter_map(|i| {
            let (a, b) = cycle_at(&s, i)?;
            let id = cycle_id(&team.id, a);
            (!have.contains(&id)).then(|| (Key::new(Entity::Cycle, &id, "cycle"), json!({ "id": "", "number": i + 1, "start": a, "end": b })))
        })
        .collect()
}

pub fn current_cycle(team: &Team, today: Date) -> Option<Cycle> {
    team.cycles().into_iter().find(|c| c.start <= today && today <= c.end)
}

/// Rollover: an unfinished issue planned in a cycle that has ended shows in
/// the current one, computed, never written; the issue keeps its plan so
/// reports count carry-over. The answer, and whether it was carried
pub fn shown_cycle(team: &Team, cycles: &[Cycle], issue: &Issue, today: Date) -> (Option<String>, bool) {
    let Some(c) = issue.cycle.as_ref().and_then(|id| cycles.iter().find(|c| &c.id == id)) else {
        return (issue.cycle.clone(), false);
    };
    let closed = team.status_kind(&issue.status).is_some_and(|k| k.closed());
    if c.end >= today || closed {
        return (Some(c.id.clone()), false);
    }
    match cycles.iter().find(|x| x.start <= today && today <= x.end) {
        Some(now) => (Some(now.id.clone()), true),
        None => (Some(c.id.clone()), false),
    }
}

/// Issues closed longer ago than the team keeps them out: marked archived
/// with the quarter they closed in. The mark is the same from any device.
/// Once the team keeps them longer, those it would still have out come back:
/// only a mark older than the setting is taken off, so two devices whose days
/// differ do not go on answering each other
pub fn to_archive(team: &Team, today: Date) -> Vec<(Key, Value)> {
    let months = team.settings().archive_months as i32;
    let set = team.reg(&Key::new(Entity::Team, "", "archiveMonths")).map(|r| r.at);
    team.issues()
        .into_iter()
        .filter_map(|i| {
            let closed = Date::from_unix(i.closed?);
            let key = Key::new(Entity::Issue, &i.id, "archived");
            let over = closed.add_months(months) < today;
            match i.archived {
                None => over.then(|| (key, json!(closed.quarter()))),
                Some(_) => (!over && team.reg(&key).map(|r| r.at) < set).then_some((key, Value::Null)),
            }
        })
        .collect()
}

/// The nth weekday of a month (nth 5: the last)
fn nth_weekday(y: i32, m: u32, nth: u32, weekday: u32) -> Option<Date> {
    let first = Date::from_ymd(y, m, 1)?;
    let off = (weekday as i32 - first.weekday() as i32).rem_euclid(7);
    let d = first.add_days(off);
    if nth >= 5 {
        let mut last = d;
        while last.add_days(7).ymd().1 == m {
            last = last.add_days(7);
        }
        return Some(last);
    }
    let x = d.add_days(7 * (nth.max(1) as i32 - 1));
    (x.ymd().1 == m).then_some(x)
}

/// Whether a template comes on a day: the same computation as the
/// occurrences due
pub fn on_schedule(t: &Template, day: Date) -> bool {
    latest_occurrence(t, day) == Some(day)
}

/// The latest day a template comes on that is not after `today`
pub fn latest_occurrence(t: &Template, today: Date) -> Option<Date> {
    if t.stopped || today < t.from {
        return None;
    }
    let out = match &t.repeat {
        Repeat::Weeks { weeks, weekday } => {
            let step = (*weeks).clamp(1, 52) as i32 * 7;
            let first = t.from.add_days((*weekday as i32 % 7 - t.from.weekday() as i32).rem_euclid(7));
            if first > today {
                return None;
            }
            first.add_days((today.0 - first.0) / step * step)
        }
        Repeat::MonthWeekday { nth, weekday } => {
            let (y, m, _) = today.ymd();
            let this = nth_weekday(y, m, *nth, weekday % 7)?;
            if this <= today {
                this
            } else {
                let p = today.add_months(-1).ymd();
                nth_weekday(p.0, p.1, *nth, weekday % 7)?
            }
        }
        Repeat::MonthDay { day } => {
            let (y, m, _) = today.ymd();
            let this = Date::from_ymd(y, m, (*day).clamp(1, 31).min(days_in_month(y, m)))?;
            if this <= today {
                this
            } else {
                let (py, pm, _) = today.add_months(-1).ymd();
                Date::from_ymd(py, pm, (*day).clamp(1, 31).min(days_in_month(py, pm)))?
            }
        }
    };
    (out >= t.from).then_some(out)
}

/// The recurring issues due and not yet made: each an id made from its
/// template and day, so two devices make one issue
pub fn due_occurrences(team: &Team, today: Date) -> Vec<(String, Template, Date, crate::store::Stamp)> {
    team.templates()
        .into_iter()
        .filter_map(|t| {
            let d = latest_occurrence(&t, today)?;
            let id = occurrence_id(&t.id, d);
            let version = team.reg(&Key::new(Entity::Template, &t.id, "template"))?.stamp;
            team.reg(&Key::new(Entity::Issue, &id, "created")).is_none().then_some((id, t, d, version))
        })
        .collect()
}

/// The template's fields an occurrence copies
pub fn occurrence_copy(t: &Template) -> Value {
    json!({ "title": t.title, "status": t.status, "assignee": t.assignee, "labels": t.labels })
}

/// The write that makes one occurrence: its template version, its day and
/// a copy of that version's fields, judged as the template author's, so the
/// device that notices lends it nothing of its own rung or role
pub fn occurrence_writes(id: &str, t: &Template, day: Date, version: crate::store::Stamp) -> Vec<(Key, Value)> {
    let mut v = occurrence_copy(t);
    v["template"] = json!(t.id);
    v["day"] = json!(day);
    v["version"] = json!(version);
    vec![(Key::new(Entity::Issue, id, "created"), v)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    #[test]
    fn occurrences() {
        let t = |repeat| Template { id: "t".into(), title: "x".into(), repeat, from: d("2026-01-01"), status: None, assignee: None, labels: vec![], stopped: false, author: String::new(), nonce: String::new() };
        // every first Monday
        let first_monday = t(Repeat::MonthWeekday { nth: 1, weekday: 0 });
        assert_eq!(latest_occurrence(&first_monday, d("2026-12-20")), Some(d("2026-12-07")));
        assert_eq!(latest_occurrence(&first_monday, d("2026-12-06")), Some(d("2026-11-02")));
        let last_friday = t(Repeat::MonthWeekday { nth: 5, weekday: 4 });
        assert_eq!(latest_occurrence(&last_friday, d("2026-12-31")), Some(d("2026-12-25")));
        let fortnightly = t(Repeat::Weeks { weeks: 2, weekday: 2 });
        // 2026-01-07 is the first Wednesday
        assert_eq!(latest_occurrence(&fortnightly, d("2026-01-20")), Some(d("2026-01-07")));
        assert_eq!(latest_occurrence(&fortnightly, d("2026-01-21")), Some(d("2026-01-21")));
        let the_31st = t(Repeat::MonthDay { day: 31 });
        assert_eq!(latest_occurrence(&the_31st, d("2026-02-28")), Some(d("2026-02-28")));
        assert_eq!(latest_occurrence(&the_31st, d("2025-12-31")), None);
        assert_ne!(occurrence_id("t", d("2026-02-28")), occurrence_id("t", d("2026-03-31")));
    }
}
