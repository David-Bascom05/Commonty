//! The extras' window actions (docs/design/projects.md, Build plan, 2):
//! the Gantt chart and its scheduling, time tracking and the device's
//! timer, money in its own boundary, workload, reports and CSV, custom
//! fields, importers and the team's export. Everything is computed from
//! what this device holds; money only where it holds the Money grant
use super::*;
use crate::import::{self, Format, Found, Mapping};
use crate::reports::{self, Report};
use crate::schedule::{self, Driver, Follow, Mode};
use crate::workload;
use std::collections::BTreeMap;

/// What the extras keep on this device only
#[derive(Default)]
pub struct State {
    /// each team's money store, held only with the team's Money grant
    pub money: HashMap<String, Team>,
    /// imports read and waiting for their mapping
    pending: HashMap<String, (Found, Option<Vec<u8>>)>,
    /// CSV column maps by their header, for the next file like it
    mappings: BTreeMap<String, BTreeMap<String, String>>,
}

const MAX_HOURS: f64 = 24.0;


fn num(a: &Value, k: &str) -> Option<f64> {
    a.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))).filter(|x: &f64| x.is_finite())
}

fn date_of(a: &Value, k: &str) -> Result<Option<Date>, String> {
    match a.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(d) => Date::parse(d).map(Some).ok_or_else(|| format!("{k} is not a date")),
    }
}

impl Workspace {
    /// The team's money boundary, opened with its own access record (the
    /// Money grant); without it this device holds nothing of money
    pub fn grant_money(&mut self, team: &str, access: Arc<dyn Access>, changes: Vec<crate::store::Change>, now: i64) {
        self.open_money(team, Box::new(MemoryLog::default()), access, now);
        if let Some(m) = self.extras.money.get_mut(team) {
            m.receive(changes, now);
        }
    }

    /// The same with the log that keeps it
    pub fn open_money(&mut self, team: &str, log: Box<dyn Log>, access: Arc<dyn Access>, now: i64) {
        self.extras.money.insert(team.into(), Team::open(team, log, access, self.blocks.clone(), now));
    }

    pub fn holds_money(&self, team: &str) -> bool {
        self.extras.money.contains_key(team)
    }

    pub(crate) fn money_write(&mut self, team: &str, now: i64, w: Vec<(Key, Value)>) -> Result<(), String> {
        let (me, dev) = (self.teams[self.at(team)?].me.clone(), self.device.clone());
        let m = self.extras.money.get_mut(team).ok_or("this needs the team's Money grant")?;
        let before = m.version;
        let n = w.len();
        let was = self.undo.now.is_some().then(|| w.iter().map(|(k, _)| m.reg(k).map(|r| (r.value.clone(), r.stamp))).collect::<Vec<_>>());
        let made = m.write(&dev, &me, 0, now, w);
        if made.len() == n && m.version == before + n as u64 {
            // judged on this device as everywhere: refused writes say so
        }
        if let (Some(b), Some(held)) = (was, self.undo.now.as_mut()) {
            held.extend(made.iter().zip(b).map(|(c, before)| crate::undo::Wrote { team: team.into(), money: true, key: c.key.clone(), was: before.as_ref().map(|b| b.1), before: before.map(|b| b.0), value: c.value.clone(), stamp: c.stamp }));
        }
        Ok(())
    }

    pub(crate) fn handle_extra(&mut self, what: &str, a: &Value, now: i64) -> Result<Value, String> {
        match what {
            "gantt" => self.gantt(&s(a, "project"), now),
            "schedule" => self.schedule_set(a, now),
            "setExtras" => {
                let id = s(a, "project");
                let t = self.project_team(&id)?;
                let e: Extras = serde_json::from_value(a.get("extras").cloned().unwrap_or(Value::Null)).map_err(|_| "not a set of extras")?;
                self.write(t, now, vec![(Key::new(Entity::Project, &id, "extras"), serde_json::to_value(e).unwrap_or(Value::Null))]);
                Ok(json!({ "extras": e }))
            }
            "crossAccept" | "crossDismiss" => self.cross_answer(a, now, what == "crossAccept"),
            "logTime" => self.log_time(a, now),
            "editTime" => self.edit_time(a, now),
            "time" => self.time_view(a, now),
            "timerStart" => {
                let id = s(a, "issue");
                self.find(&id)?;
                // the same one again runs on; another one's hours are logged
                // first, and where they cannot be it runs on too
                if self.timer().is_some_and(|(issue, _)| issue == id) {
                    return Ok(self.timer_json(now));
                }
                let was = self.log_timer("", now)?;
                self.set_timer(Some(id), now)?;
                let mut out = self.timer_json(now);
                out["was"] = was;
                Ok(out)
            }
            "timerStop" => {
                if self.timer().is_none() {
                    return Err("no timer is running".into());
                }
                // `drop`: hours that cannot be logged, let go of by the person
                let drop = a.get("drop").and_then(|d| d.as_bool()) == Some(true);
                let was = if drop { json!({ "logged": false }) } else { self.log_timer(&s(a, "note"), now)? };
                self.set_timer(None, now)?;
                Ok(was)
            }
            "timer" => Ok(self.timer_json(now)),
            "money" => self.money_view(&s(a, "team"), now),
            "setRate" => self.set_rate(a, now),
            "addCost" => self.add_cost(a, now),
            "deleteCost" => {
                let team = s(a, "team");
                self.money_write(&team, now, vec![(Key::new(Entity::Cost, &s(a, "id"), "deleted"), json!(true))])?;
                self.money_view(&team, now)
            }
            "setBudget" => self.set_budget(a, now),
            "workload" => self.workload_view(a, now),
            "setCapacity" => self.set_capacity(a, now),
            "setCalendar" => self.set_calendar(a, now),
            "report" => Ok(serde_json::to_value(self.report(a, now)?).unwrap_or(Value::Null)),
            "csv" => self.csv(a, now),
            "exportTeam" => {
                let (name, bytes) = self.export_team(&s(a, "team"), now)?;
                Ok(json!({ "name": name, "base64": crate::zip::b64(&bytes), "bytes": bytes.len() }))
            }
            "addField" | "editField" => self.edit_field(a, now, what == "addField"),
            "setCustom" => self.set_custom(a, now),
            "importRead" => {
                let format = Format::parse(&s(a, "format")).ok_or("not a format this app imports")?;
                let bytes = crate::zip::unb64(&s(a, "data")).ok_or("the file did not arrive whole")?;
                self.import_bytes(&s(a, "team"), format, &bytes, a.get("columns"))
            }
            "importApply" => self.import_apply(a, now),
            other => Err(format!("no projects action {other}")),
        }
    }

    /// What the issue page shows of the extras: its schedule (where its
    /// project has the Gantt on), relations set aside, cross-team
    /// warnings, its hours, and the running timer
    pub(super) fn issue_extras(&self, t: usize, id: &str, now: i64) -> Value {
        let team = &self.teams[t].team;
        let Some(i) = team.issue(id) else { return Value::Null };
        let extras = i.project.as_deref().map(|p| team.extras(p)).unwrap_or_default();
        let plan = team.plan();
        let span = plan.dates.get(id);
        let task = team.task(id);
        let aside: Vec<String> = team.relations().into_iter().filter(|r| (r.from == id || r.to == id) && plan.set_aside.contains(&r.id)).map(|r| r.id).collect();
        let warnings: Vec<&schedule::Warning> = plan.warnings.iter().filter(|w| w.issue == id).collect();
        let cross: Vec<Value> = self.cross(t, None, &plan).into_iter().filter(|w| w["issue"] == json!(id)).collect();
        let entries: Vec<Value> = team
            .time_entries()
            .into_iter()
            .filter(|e| e.issue == id)
            .map(|e| json!({ "id": e.id, "person": e.person, "name": self.name_of(&e.person), "date": e.date, "hours": e.hours, "note": e.note, "mine": e.by == self.teams[t].me }))
            .collect();
        let hours: f64 = entries.iter().filter_map(|e| e["hours"].as_f64()).sum();
        json!({
            "extras": extras, "mode": task.mode, "duration": task.duration.unwrap_or(1), "notBefore": task.not_before,
            "start": span.map(|s| s.start), "finish": span.map(|s| s.finish), "spans": span.is_some_and(|s| s.parent),
            "aside": aside, "warnings": warnings, "cross": cross, "time": entries, "hours": (hours * 100.0).round() / 100.0,
            "timer": self.timer_json(now),
        })
    }

    // ---- scheduling ----

    fn sched_row(&self, t: usize, i: &Issue, plan: &schedule::Plan, cycles: &[Cycle], day: Date, subs: &HashMap<String, (usize, usize)>) -> Value {
        let team = &self.teams[t].team;
        let mut r = self.row(t, i, cycles, day, subs);
        let task = team.task(&i.id);
        let span = plan.dates.get(&i.id);
        r["mode"] = json!(task.mode);
        r["duration"] = json!(task.duration.unwrap_or(1));
        r["notBefore"] = json!(task.not_before);
        r["start"] = json!(span.map(|s| s.start));
        r["finish"] = json!(span.map(|s| s.finish));
        r["spans"] = json!(span.is_some_and(|s| s.parent));
        r["earliest"] = json!(span.and_then(|s| s.earliest));
        r["driver"] = json!(span.map(|s| &s.driver));
        r
    }

    fn gantt(&mut self, project: &str, now: i64) -> Result<Value, String> {
        let t = self.project_team(project)?;
        let day = today(now);
        let team = &self.teams[t].team;
        let plan = team.plan();
        let all = team.issues();
        let subs = Self::sub_counts(team, &all);
        let cycles = team.cycles();
        let mut mine: Vec<&Issue> = all.iter().filter(|i| i.project.as_deref() == Some(project) && i.archived.is_none()).collect();
        views::sort(&mut mine, Order::Manual);
        let here: HashSet<&str> = mine.iter().map(|i| i.id.as_str()).collect();
        let order = views::folded(&mine);
        let by: HashMap<&str, &Issue> = mine.iter().map(|i| (i.id.as_str(), *i)).collect();
        let rows: Vec<Value> = order
            .iter()
            .filter_map(|(id, depth)| {
                let mut r = self.sched_row(t, by.get(id.as_str())?, &plan, &cycles, day, &subs);
                r["depth"] = json!(depth);
                Some(r)
            })
            .collect();
        let rels: Vec<Value> = team
            .relations()
            .into_iter()
            .filter(|r| r.kind == RelationKind::Follows && r.team.is_none() && (here.contains(r.from.as_str()) || here.contains(r.to.as_str())))
            .map(|r| json!({ "id": r.id, "from": r.from, "to": r.to, "lag": r.lag, "aside": plan.set_aside.contains(&r.id) }))
            .collect();
        let warnings: Vec<Value> = plan.warnings.iter().filter(|w| here.contains(w.issue.as_str())).map(|w| json!(w)).collect();
        let cross = self.cross(t, Some(project), &plan);
        let s = team.settings();
        Ok(json!({ "rows": rows, "relations": rels, "warnings": warnings, "cross": cross, "today": day, "week": s.calendar.week,
                   "holidays": s.calendar.holidays, "team": self.team_meta(t), "extras": team.extras(project) }))
    }

    /// Cross-team dependencies of a team's issues (P21): on a device that
    /// holds the other team, "Blocked, now late" with the issue and the
    /// working days; else "Depends on an issue you cannot see". Never a
    /// date moved
    pub fn cross(&self, t: usize, project: Option<&str>, plan: &schedule::Plan) -> Vec<Value> {
        let team = &self.teams[t].team;
        let cal = team.settings().calendar;
        let mut plans: HashMap<String, schedule::Plan> = HashMap::new();
        let mut out = vec![];
        for r in team.relations().into_iter().filter(|r| r.kind == RelationKind::Follows) {
            let Some(other) = r.team.clone() else { continue };
            let Some(me) = team.issue(&r.from) else { continue };
            if project.is_some_and(|p| me.project.as_deref() != Some(p)) {
                continue;
            }
            let Ok(o) = self.at(&other) else {
                out.push(json!({ "issue": r.from, "relation": r.id, "hidden": true, "text": "Depends on an issue you cannot see" }));
                continue;
            };
            let op = plans.entry(other.clone()).or_insert_with(|| self.teams[o].team.plan());
            let (Some(pred), Some(ps)) = (self.teams[o].team.issue(&r.to), op.dates.get(&r.to)) else { continue };
            let earliest = schedule::after(&cal, ps.finish, r.lag);
            let Some(mine) = plan.dates.get(&r.from) else { continue };
            let days = schedule::late_by(&cal, mine.start, earliest);
            if days == 0 || team.dismissed(&r.from, &r.id) == Some(ps.finish) {
                continue;
            }
            out.push(json!({ "issue": r.from, "relation": r.id, "hidden": false, "days": days, "earliest": earliest, "finish": ps.finish,
                             "by": self.key(o, &pred), "byTitle": pred.title, "text": format!("Blocked, now late by {days} working day{}", if days == 1 { "" } else { "s" }) }));
        }
        out
    }

    fn cross_answer(&mut self, a: &Value, now: i64, accept: bool) -> Result<Value, String> {
        let id = s(a, "issue");
        let rel = s(a, "relation");
        let t = self.find(&id)?;
        let plan = self.teams[t].team.plan();
        let warn = self.cross(t, None, &plan).into_iter().find(|w| w["issue"] == json!(id) && w["relation"] == json!(rel) && w["hidden"] == json!(false)).ok_or("nothing to answer")?;
        let earliest = warn["earliest"].as_str().and_then(Date::parse).ok_or("nothing to answer")?;
        let team = &self.teams[t].team;
        let w = if !accept {
            vec![(Key::new(Entity::Issue, &id, &format!("dismiss:{rel}")), warn["finish"].clone())]
        } else if team.task(&id).mode == Mode::Manual {
            let cal = team.settings().calendar;
            let span = plan.dates.get(&id).ok_or("no dates")?;
            let len = cal.working_between(span.start, span.finish).max(1) as u32;
            vec![(Key::new(Entity::Issue, &id, "start"), json!(earliest)), (Key::new(Entity::Issue, &id, "finish"), json!(schedule::finish_of(&cal, earliest, len)))]
        } else {
            vec![(Key::new(Entity::Issue, &id, "notBefore"), json!(earliest))]
        };
        self.write(t, now, w);
        Ok(json!({}))
    }

    /// A follows relation: refused when it closes a loop in what this
    /// device holds; to another team's issue only when the device holds
    /// both, and then it never moves dates (P21)
    pub(super) fn relate_follows(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let (from, to) = (s(a, "from"), s(a, "to"));
        if from == to {
            return Err("an issue cannot follow itself".into());
        }
        let t = self.find(&from)?;
        let lag = a.get("lag").and_then(|l| l.as_i64()).unwrap_or(0).clamp(-(schedule::MAX_LAG as i64), schedule::MAX_LAG as i64) as i32;
        let other = self.find(&to)?;
        let mut rel = json!({ "id": "", "kind": "follows", "from": from, "to": to, "lag": lag });
        if other != t {
            rel["team"] = json!(self.teams[other].team.id);
        } else {
            let team = &self.teams[t].team;
            let tasks: Vec<schedule::Task> = team.issues().iter().map(|i| team.task(&i.id)).collect();
            if schedule::closes_loop(&tasks, &team.follows(), &team.tree(), &Follow { id: String::new(), from: from.clone(), to: to.clone(), lag }) {
                return Err("That dependency makes a loop".into());
            }
        }
        let id = self.new_id();
        self.write(t, now, vec![(Key::new(Entity::Relation, &id, "relation"), rel)]);
        Ok(json!({ "id": id }))
    }

    /// A schedule field set from the issue or a dragged bar. A bar moved
    /// before what it follows snaps back to the earliest start, with why
    fn schedule_set(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let id = s(a, "id");
        let t = self.find(&id)?;
        let team = &self.teams[t].team;
        let cal = team.settings().calendar;
        let before = team.plan();
        let mut w = vec![];
        let mut wanted: Option<Date> = None;
        if let Some(m) = a.get("mode").and_then(|v| v.as_str()) {
            let mode = Mode::parse(m);
            w.push((Key::new(Entity::Issue, &id, "mode"), json!(mode)));
            // manual keeps the dates it had
            if mode == Mode::Manual {
                if let Some(sp) = before.dates.get(&id) {
                    w.push((Key::new(Entity::Issue, &id, "start"), json!(sp.start)));
                    w.push((Key::new(Entity::Issue, &id, "finish"), json!(sp.finish)));
                }
            }
        }
        if a.get("duration").is_some() {
            let d = num(a, "duration").filter(|d| *d >= 0.0).ok_or("a duration is a number of working days")?;
            w.push((Key::new(Entity::Issue, &id, "duration"), json!((d.round() as u32).min(schedule::MAX_DURATION))));
        }
        if a.get("finishDay").is_some() {
            // a resized bar: the duration that ends on that day
            let f = date_of(a, "finishDay")?.ok_or("not a date")?;
            let start = before.dates.get(&id).map(|s| s.start).ok_or("set a start first")?;
            w.push((Key::new(Entity::Issue, &id, "duration"), json!(cal.working_between(start, f.max(start)).max(1))));
        }
        for f in ["notBefore", "start", "finish"] {
            if a.get(f).is_some() {
                let d = date_of(a, f)?;
                if f == "notBefore" {
                    wanted = d;
                }
                w.push((Key::new(Entity::Issue, &id, f), json!(d)));
            }
        }
        if w.is_empty() {
            return Err("nothing to change".into());
        }
        self.write(t, now, w);
        let team = &self.teams[t].team;
        let plan = team.plan();
        let span = plan.dates.get(&id);
        let mut out = json!({ "start": span.map(|s| s.start), "finish": span.map(|s| s.finish), "snapped": false });
        if let (Some(want), Some(sp)) = (wanted, span) {
            if sp.start > cal.next_working(want) {
                out["snapped"] = json!(true);
                out["reason"] = json!(match &sp.driver {
                    Driver::Follows(r) => {
                        let rel = team.relations().into_iter().find(|x| &x.id == r);
                        let key = rel.and_then(|x| team.issue(&x.to)).map(|o| self.key(t, &o)).unwrap_or_default();
                        format!("Starts after {key} finishes, on {}", sp.start)
                    }
                    _ => format!("Starts on {}", sp.start),
                });
            }
        }
        Ok(out)
    }

    // ---- time ----

    // this device's running timer: the issue and when it started (seconds)
    fn timer(&self) -> Option<(String, i64)> {
        let (at, issue) = self.personal.timers.get(&self.device)?;
        Some((issue.clone()?, *at))
    }

    fn set_timer(&mut self, issue: Option<String>, now: i64) -> Result<(), String> {
        // later than the one before, for the merge of two devices' files
        let at = self.personal.timers.get(&self.device).map_or(now, |t| now.max(t.0 + 1));
        self.personal.timers.insert(self.device.clone(), (at, issue));
        self.save_personal()
    }

    /// The running timer's hours as a time entry, the timer itself left as it
    /// is: cut short after this, it still runs
    fn log_timer(&mut self, note: &str, now: i64) -> Result<Value, String> {
        let Some((issue, at)) = self.timer() else { return Ok(Value::Null) };
        let ran = (((now - at).max(0) as f64 / 3600.0) * 100.0).round() / 100.0;
        if ran < 0.01 {
            return Ok(json!({ "logged": false }));
        }
        let hours = ran.min(MAX_HOURS);
        let r = self.log_time(&json!({ "issue": issue, "hours": hours, "date": today(at).to_string(), "note": note }), now)?;
        self.keep()?;
        let key = self.find(&issue).ok().and_then(|t| self.teams[t].team.issue(&issue).map(|i| self.key(t, &i)));
        Ok(json!({ "logged": true, "hours": hours, "ran": ran, "id": r["id"], "key": key }))
    }

    fn timer_json(&self, now: i64) -> Value {
        match &self.timer() {
            None => json!({ "running": false }),
            Some((issue, at)) => {
                let key = self.find(issue).ok().and_then(|t| self.teams[t].team.issue(issue).map(|i| self.key(t, &i)));
                json!({ "running": true, "issue": issue, "key": key, "since": at, "seconds": now - at })
            }
        }
    }

    fn log_time(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let issue = s(a, "issue");
        let t = self.find(&issue)?;
        let hours = num(a, "hours").filter(|h| *h > 0.0 && *h <= MAX_HOURS).ok_or("hours are more than 0 and at most 24")?;
        let date = date_of(a, "date")?.unwrap_or_else(|| today(now));
        let person = opt(a, "person").unwrap_or_else(|| self.teams[t].me.clone());
        let note = bounded(s(a, "note"), 1000, "A note")?;
        let nonce = self.new_id();
        let id = crate::store::time_id(&self.teams[t].me, &nonce);
        self.write(t, now, vec![(Key::new(Entity::Time, &id, "created"), json!({ "nonce": nonce, "person": person, "issue": issue, "date": date, "hours": (hours * 100.0).round() / 100.0, "note": note }))]);
        if !self.teams[t].team.time_entries().iter().any(|e| e.id == id) {
            return Err("your role may not log this time".into());
        }
        Ok(json!({ "id": id }))
    }

    fn entry_team(&self, id: &str) -> Result<usize, String> {
        self.teams.iter().position(|e| e.team.time_entries().iter().any(|x| x.id == id)).ok_or_else(|| "no such time entry".to_string())
    }

    fn edit_time(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let id = s(a, "id");
        let t = self.entry_team(&id)?;
        let mut w = vec![];
        if a.get("deleted").and_then(|d| d.as_bool()) == Some(true) {
            w.push((Key::new(Entity::Time, &id, "deleted"), json!(true)));
        }
        if a.get("hours").is_some() {
            let h = num(a, "hours").filter(|h| *h > 0.0 && *h <= MAX_HOURS).ok_or("hours are more than 0 and at most 24")?;
            w.push((Key::new(Entity::Time, &id, "hours"), json!((h * 100.0).round() / 100.0)));
        }
        if let Some(d) = date_of(a, "date")? {
            w.push((Key::new(Entity::Time, &id, "date"), json!(d)));
        }
        if a.get("note").is_some() {
            w.push((Key::new(Entity::Time, &id, "note"), json!(bounded(s(a, "note"), 1000, "A note")?)));
        }
        let before = self.teams[t].team.version;
        let n = w.len() as u64;
        self.write(t, now, w);
        let _ = (before, n);
        Ok(json!({}))
    }

    fn time_label(&self, t: usize, by: &str, e: &TimeEntry) -> String {
        let team = &self.teams[t].team;
        match by {
            "issue" => team.issue(&e.issue).map(|i| format!("{} {}", self.key(t, &i), i.title)).unwrap_or_else(|| "An issue".into()),
            "project" => team.issue(&e.issue).and_then(|i| i.project).and_then(|p| team.projects().into_iter().find(|x| x.id == p)).map(|p| p.name).unwrap_or_else(|| "No project".into()),
            "week" => e.date.add_days(-(e.date.weekday() as i32)).to_string(),
            _ => self.name_of(&e.person),
        }
    }

    fn entries_for(&self, t: usize, a: &Value) -> Result<Vec<TimeEntry>, String> {
        let team = &self.teams[t].team;
        let (from, to) = (date_of(a, "from")?, date_of(a, "to")?);
        let project = opt(a, "project");
        let issue = opt(a, "issue");
        Ok(team
            .time_entries()
            .into_iter()
            .filter(|e| from.is_none_or(|f| e.date >= f) && to.is_none_or(|x| e.date <= x))
            .filter(|e| issue.as_ref().is_none_or(|i| &e.issue == i))
            .filter(|e| project.as_ref().is_none_or(|p| team.issue(&e.issue).and_then(|i| i.project).as_ref() == Some(p)))
            .collect())
    }

    fn time_view(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = match opt(a, "issue") {
            Some(i) => self.find(&i)?,
            None => self.at(&s(a, "team"))?,
        };
        let entries = self.entries_for(t, a)?;
        let by = opt(a, "by").unwrap_or_else(|| "person".into());
        let report = reports::time(&entries, &by, &|b, e| self.time_label(t, b, e));
        let team = &self.teams[t].team;
        let rows: Vec<Value> = entries
            .iter()
            .take(2000)
            .map(|e| {
                let i = team.issue(&e.issue);
                json!({ "id": e.id, "person": e.person, "name": self.name_of(&e.person), "issue": e.issue, "key": i.as_ref().map(|i| self.key(t, i)),
                        "title": i.map(|i| i.title), "date": e.date, "hours": e.hours, "note": e.note, "mine": e.by == self.teams[t].me })
            })
            .collect();
        Ok(json!({ "entries": rows, "report": report, "timer": self.timer_json(now), "team": team.id }))
    }

    // ---- money (P4): only in the money store, only with the grant ----

    fn money_view(&mut self, team: &str, now: i64) -> Result<Value, String> {
        let t = self.at(team)?;
        let m = self.extras.money.get(team).ok_or("this needs the team's Money grant")?;
        let tm = &self.teams[t].team;
        let projects = tm.projects();
        let report = reports::costs(&tm.time_entries(), &m.rates(), &m.costs(), &m.budgets(), &|i| tm.issue(i).and_then(|x| x.project), &|p| projects.iter().find(|x| x.id == p).map(|x| x.name.clone()).unwrap_or_else(|| "No project".into()));
        let rates: Vec<Value> = m.rates().into_iter().map(|r| json!({ "id": r.id, "person": r.person, "name": self.name_of(&r.person), "from": r.from, "perHour": r.per_hour })).collect();
        let (rung, _) = m.rung_of(&self.teams[t].me, crate::store::NOW);
        Ok(json!({ "rates": rates, "costs": m.costs(), "budgets": m.budgets(), "report": report, "today": today(now), "manage": rung >= Rung::Manage }))
    }

    fn set_rate(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let team = s(a, "team");
        let person = s(a, "person");
        let from = date_of(a, "from")?.ok_or("a rate needs the day it starts")?;
        let per = num(a, "perHour").filter(|x| *x >= 0.0 && *x < 1e7).ok_or("a rate is an amount an hour")?;
        let id = crate::store::rate_id(&person, from);
        self.money_write(&team, now, vec![(Key::new(Entity::Rate, &id, "rate"), json!({ "person": person, "from": from, "perHour": per }))])?;
        self.money_view(&team, now)
    }

    fn add_cost(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let team = s(a, "team");
        let project = s(a, "project");
        let amount = num(a, "amount").filter(|x| x.abs() < 1e12).ok_or("a cost is an amount")?;
        let what = bounded(s(a, "what").trim().to_string(), 300, "What it was")?;
        let date = date_of(a, "date")?.unwrap_or_else(|| today(now));
        let nonce = self.new_id();
        let id = crate::store::cost_id(&self.teams[self.at(&team)?].me, &nonce);
        self.money_write(&team, now, vec![(Key::new(Entity::Cost, &id, "created"), json!({ "nonce": nonce, "project": project, "issue": opt(a, "issue"), "date": date, "amount": amount, "what": what }))])?;
        self.money_view(&team, now)
    }

    fn set_budget(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let team = s(a, "team");
        let b = Budget { hours: num(a, "hours").unwrap_or(0.0).max(0.0), labour: num(a, "labour").unwrap_or(0.0).max(0.0), other: num(a, "other").unwrap_or(0.0).max(0.0) };
        self.money_write(&team, now, vec![(Key::new(Entity::Budget, &s(a, "project"), "budget"), serde_json::to_value(b).unwrap_or(Value::Null))])?;
        self.money_view(&team, now)
    }

    // ---- workload ----

    fn workload_view(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let team = &self.teams[t].team;
        let s_ = team.settings();
        let plan = team.plan();
        let from = date_of(a, "from")?.unwrap_or_else(|| today(now));
        let weeks = a.get("weeks").and_then(|w| w.as_u64()).unwrap_or(6).clamp(1, 26) as usize;
        let issues = team.issues();
        let loads: Vec<workload::Load> = issues
            .iter()
            .filter(|i| i.archived.is_none() && team.status_kind(&i.status).is_some_and(|k| !k.closed()))
            .filter_map(|i| {
                let person = i.assignee.clone()?;
                let (start, finish) = match plan.dates.get(&i.id) {
                    Some(sp) if !sp.parent => (sp.start, sp.finish),
                    _ => (i.due?, i.due?),
                };
                Some(workload::Load { issue: i.id.clone(), person, start, finish, amount: i.estimate.unwrap_or(0) as f64 })
            })
            .collect();
        let people: Vec<String> = self.people(t).into_iter().filter(|p| p.kind == Kind::Person).map(|p| p.account).collect();
        let grid = workload::grid(&loads, &people, &team.capacity(), &s_.calendar, from, weeks);
        let by: HashMap<&str, &Issue> = issues.iter().map(|i| (i.id.as_str(), i)).collect();
        let issue_info: serde_json::Map<String, Value> = loads.iter().filter_map(|l| by.get(l.issue.as_str()).map(|i| (l.issue.clone(), json!({ "key": self.key(t, i), "title": i.title })))).collect();
        let names: serde_json::Map<String, Value> = people.iter().map(|p| (p.clone(), json!(self.name_of(p)))).collect();
        let unit = if s_.estimates == Estimates::Hours { "hours" } else { "points" };
        Ok(json!({ "grid": grid, "issues": issue_info, "names": names, "unit": unit, "capacity": team.capacity(), "on": s_.workload, "team": team.id }))
    }

    fn set_capacity(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let hours = num(a, "hours").filter(|h| *h >= 0.0 && *h <= 168.0).ok_or("hours a week, 0 to 168")?;
        let mut days = std::collections::BTreeSet::new();
        for d in a.get("daysOff").and_then(|d| d.as_array()).into_iter().flatten().take(400) {
            days.insert(d.as_str().and_then(Date::parse).ok_or("a day off is a date")?);
        }
        let c = Capacity { hours, days_off: days };
        self.write(t, now, vec![(Key::new(Entity::Person, &s(a, "person"), "capacity"), serde_json::to_value(c).unwrap_or(Value::Null))]);
        Ok(json!({}))
    }

    fn set_calendar(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let mut w = vec![];
        if let Some(on) = a.get("workload").and_then(|v| v.as_bool()) {
            w.push((Key::new(Entity::Team, "", "workload"), json!(on)));
        }
        if a.get("week").is_some() || a.get("holidays").is_some() {
            let mut cal = self.teams[t].team.settings().calendar;
            if let Some(wk) = a.get("week").and_then(|v| v.as_u64()) {
                cal.week = (wk & 0x7f) as u8;
            }
            if let Some(h) = a.get("holidays").and_then(|v| v.as_array()) {
                cal.holidays = h.iter().take(400).filter_map(|d| d.as_str().and_then(Date::parse)).collect();
            }
            w.push((Key::new(Entity::Team, "", "calendar"), serde_json::to_value(cal).unwrap_or(Value::Null)));
        }
        self.write(t, now, w);
        Ok(self.team_meta(t))
    }

    // ---- reports and CSV ----

    pub fn report(&self, a: &Value, now: i64) -> Result<Report, String> {
        let day = today(now);
        let kind = s(a, "kind");
        let t = match kind.as_str() {
            "project" => self.project_team(&s(a, "id"))?,
            _ => self.at(&s(a, "team"))?,
        };
        let team = &self.teams[t].team;
        match kind.as_str() {
            "cycle" => {
                let id = opt(a, "id").or_else(|| rules::current_cycle(team, day).map(|c| c.id)).ok_or("cycles are off")?;
                reports::cycle(team, &id, day)
            }
            "project" => reports::project(team, &s(a, "id"), day, &|p| self.name_of(p)),
            "team" => Ok(reports::team(team, day)),
            "time" => {
                let entries = self.entries_for(t, a)?;
                Ok(reports::time(&entries, &opt(a, "by").unwrap_or_else(|| "person".into()), &|b, e| self.time_label(t, b, e)))
            }
            "costs" => {
                let m = self.extras.money.get(&team.id).ok_or("this needs the team's Money grant")?;
                let projects = team.projects();
                Ok(reports::costs(&team.time_entries(), &m.rates(), &m.costs(), &m.budgets(), &|i| team.issue(i).and_then(|x| x.project), &|p| projects.iter().find(|x| x.id == p).map(|x| x.name.clone()).unwrap_or_else(|| "No project".into())))
            }
            _ => Err("cycle, project, team, time or costs".into()),
        }
    }

    /// Any view (a list's action) or report as CSV
    fn csv(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        if s(a, "of") == "report" {
            let r = self.report(a, now)?;
            return Ok(json!({ "name": format!("{}.csv", file_name(&r.title)), "text": r.table.csv() }));
        }
        let mut list = a.clone();
        list["do"] = json!("list");
        list["layout"] = json!("list");
        let ans = self.list(&list, now)?;
        let mut rows = vec![["Key", "Title", "Status", "Assignee", "Priority", "Labels", "Estimate", "Due", "Project", "Cycle", "Created"].map(String::from).to_vec()];
        let fields: Vec<(String, FieldDef)> = self.teams.iter().flat_map(|e| e.team.field_defs().into_iter().map(|f| (e.team.id.clone(), f))).collect();
        let mut names: Vec<String> = fields.iter().map(|f| f.1.name.clone()).collect();
        names.dedup();
        rows[0].extend(names.iter().cloned());
        for g in ans["groups"].as_array().into_iter().flatten() {
            for r in g["rows"].as_array().into_iter().flatten() {
                let Some(id) = r[0].as_str() else { continue };
                let row = &ans["rows"][id];
                let Ok(t) = self.find(id) else { continue };
                let team = &self.teams[t].team;
                let Some(i) = team.issue(id) else { continue };
                let label_names: Vec<String> = i.labels.iter().filter_map(|l| team.labels().into_iter().find(|x| &x.id == l).map(|x| x.name)).collect();
                let mut line = vec![
                    self.key(t, &i),
                    i.title.clone(),
                    team.statuses().into_iter().find(|x| x.id == i.status).map(|x| x.name).unwrap_or_default(),
                    i.assignee.as_deref().map(|p| self.name_of(p)).unwrap_or_default(),
                    i.priority.name().to_string(),
                    label_names.join(", "),
                    i.estimate.map(|e| e.to_string()).unwrap_or_default(),
                    i.due.map(|d| d.to_string()).unwrap_or_default(),
                    i.project.as_ref().and_then(|p| team.projects().into_iter().find(|x| &x.id == p)).map(|p| p.name).unwrap_or_default(),
                    row["cycle"].as_str().and_then(|c| team.cycles().into_iter().find(|x| x.id == c)).map(|c| format!("Cycle {}", c.number)).unwrap_or_default(),
                    Date::from_unix(i.created).to_string(),
                ];
                for n in &names {
                    let v = fields.iter().find(|(tid, f)| tid == &team.id && &f.name == n).and_then(|(_, f)| i.custom.get(&f.id).map(|v| crate::fields::text(f, v, &|p| self.name_of(p))));
                    line.push(v.unwrap_or_default());
                }
                rows.push(line);
            }
        }
        Ok(json!({ "name": "issues.csv", "text": crate::csv::write(&rows), "rows": rows.len() - 1 }))
    }

    /// The team as a zip of CSV and Markdown (descriptions and threads), so
    /// leaving is easy. Costs go in only on a device holding the Money grant
    pub fn export_team(&self, team: &str, now: i64) -> Result<(String, Vec<u8>), String> {
        let t = self.at(team)?;
        let tm = &self.teams[t].team;
        let s_ = tm.settings();
        let dir = file_name(&s_.name);
        let mut files: Vec<(String, Vec<u8>)> = vec![];
        let issues = {
            let mut v = tm.issues();
            v.sort_by(|a, b| a.number.cmp(&b.number).then(a.id.cmp(&b.id)));
            v
        };
        let defs = tm.field_defs();
        let mut rows = vec![["Key", "Title", "Status", "Assignee", "Priority", "Labels", "Estimate", "Due", "Project", "Parent", "Created", "Closed", "Archived"].map(String::from).to_vec()];
        rows[0].extend(defs.iter().map(|f| f.name.clone()));
        let keys: HashMap<String, String> = issues.iter().map(|i| (i.id.clone(), self.key(t, i))).collect();
        for i in &issues {
            let mut line = vec![
                keys[&i.id].clone(),
                i.title.clone(),
                tm.statuses().into_iter().find(|x| x.id == i.status).map(|x| x.name).unwrap_or_default(),
                i.assignee.as_deref().map(|p| self.name_of(p)).unwrap_or_default(),
                i.priority.name().into(),
                i.labels.iter().filter_map(|l| tm.labels().into_iter().find(|x| &x.id == l).map(|x| x.name)).collect::<Vec<_>>().join(", "),
                i.estimate.map(|e| e.to_string()).unwrap_or_default(),
                i.due.map(|d| d.to_string()).unwrap_or_default(),
                i.project.as_ref().and_then(|p| tm.projects().into_iter().find(|x| &x.id == p)).map(|p| p.name).unwrap_or_default(),
                i.parent.as_ref().and_then(|p| keys.get(p)).cloned().unwrap_or_default(),
                Date::from_unix(i.created).to_string(),
                i.closed.map(|c| Date::from_unix(c).to_string()).unwrap_or_default(),
                i.archived.clone().unwrap_or_default(),
            ];
            line.extend(defs.iter().map(|f| i.custom.get(&f.id).map(|v| crate::fields::text(f, v, &|p| self.name_of(p))).unwrap_or_default()));
            rows.push(line);
            let mut md = format!("# {} {}\n\n", keys[&i.id], i.title);
            if !i.description.is_empty() {
                md.push_str(&i.description);
                md.push_str("\n\n");
            }
            let comments = tm.comments(&i.id);
            if !comments.is_empty() {
                md.push_str("## Comments\n\n");
                for c in comments.iter().filter(|c| !c.deleted) {
                    md.push_str(&format!("**{}**, {}:\n\n{}\n\n", self.name_of(&c.by), Date::from_unix(c.at), c.text));
                }
            }
            files.push((format!("{dir}/issues/{}.md", file_name(&keys[&i.id])), md.into_bytes()));
        }
        files.insert(0, (format!("{dir}/issues.csv"), crate::csv::write(&rows).into_bytes()));
        let mut prows = vec![["Name", "State", "Lead", "Start", "Target", "Description"].map(String::from).to_vec()];
        for p in tm.projects() {
            prows.push(vec![p.name.clone(), format!("{:?}", p.state).to_lowercase(), p.lead.as_deref().map(|l| self.name_of(l)).unwrap_or_default(), p.start.map(|d| d.to_string()).unwrap_or_default(), p.target.map(|d| d.to_string()).unwrap_or_default(), p.description.clone()]);
        }
        files.insert(1, (format!("{dir}/projects.csv"), crate::csv::write(&prows).into_bytes()));
        let mut trows = vec![["Person", "Issue", "Date", "Hours", "Note"].map(String::from).to_vec()];
        for e in tm.time_entries() {
            trows.push(vec![self.name_of(&e.person), keys.get(&e.issue).cloned().unwrap_or_default(), e.date.to_string(), format!("{}", e.hours), e.note]);
        }
        files.insert(2, (format!("{dir}/time.csv"), crate::csv::write(&trows).into_bytes()));
        if let Some(m) = self.extras.money.get(team) {
            let mut crows = vec![["Project", "Date", "Amount", "What"].map(String::from).to_vec()];
            for c in m.costs() {
                crows.push(vec![tm.projects().into_iter().find(|p| p.id == c.project).map(|p| p.name).unwrap_or_default(), c.date.to_string(), format!("{:.2}", c.amount), c.what]);
            }
            files.push((format!("{dir}/money/costs.csv"), crate::csv::write(&crows).into_bytes()));
            let mut rrows = vec![["Person", "From", "Per hour"].map(String::from).to_vec()];
            for r in m.rates() {
                rrows.push(vec![self.name_of(&r.person), r.from.to_string(), format!("{:.2}", r.per_hour)]);
            }
            files.push((format!("{dir}/money/rates.csv"), crate::csv::write(&rrows).into_bytes()));
        }
        let zip = crate::zip::stored(&files)?;
        Ok((format!("{dir}-{}.zip", today(now)), zip))
    }

    // ---- custom fields ----

    fn edit_field(&mut self, a: &Value, now: i64, add: bool) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let id = if add { self.new_id() } else { s(a, "id") };
        if !add && a.get("deleted").and_then(|d| d.as_bool()) == Some(true) {
            self.write(t, now, vec![(Key::new(Entity::Field, &id, "deleted"), json!(true))]);
            return Ok(json!({ "id": id }));
        }
        let old = self.teams[t].team.field_defs().into_iter().find(|f| f.id == id);
        if !add && old.is_none() {
            return Err("no such field".into());
        }
        let name = bounded(s(a, "name").trim().to_string(), MAX_NAME, "A name")?;
        if name.is_empty() || name.contains(':') {
            return Err("A field needs a name, without a colon".into());
        }
        let kind: FieldKind = match a.get("kind") {
            Some(k) if add => serde_json::from_value(k.clone()).map_err(|_| "not a kind of field")?,
            _ => old.as_ref().map_or(FieldKind::Text, |o| o.kind),
        };
        let mut options = old.map(|o| o.options).unwrap_or_default();
        if let Some(list) = a.get("options").and_then(|o| o.as_array()) {
            let mut next = vec![];
            for o in list.iter().take(200) {
                let n = o.get("name").and_then(|x| x.as_str()).or(o.as_str()).unwrap_or("").trim().chars().take(100).collect::<String>();
                if n.is_empty() {
                    continue;
                }
                let oid = o.get("id").and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(String::from).unwrap_or_else(|| self.new_id());
                next.push(FieldOption { id: oid, name: n, color: o.get("color").and_then(|c| c.as_str()).unwrap_or("").chars().take(9).collect() });
            }
            options = next;
        }
        let def = FieldDef { id: String::new(), name, kind, options, order: s(a, "order") };
        self.write(t, now, vec![(Key::new(Entity::Field, &id, "def"), serde_json::to_value(def).unwrap_or(Value::Null))]);
        Ok(json!({ "id": id }))
    }

    pub(super) fn set_custom(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let field = s(a, "field");
        let ids = Self::ids(a)?;
        let raw = a.get("value").cloned().unwrap_or(Value::Null);
        for id in &ids {
            let t = self.find(id)?;
            let def = self.teams[t].team.field_defs().into_iter().find(|f| f.id == field).ok_or("not a field of this team")?;
            let v = crate::fields::value(&def, &raw, &self.people(t))?;
            self.write(t, now, vec![(Key::new(Entity::Issue, id, &format!("custom:{field}")), v)]);
        }
        self.rows_of(&ids, now)
    }

    // ---- importers ----

    /// A file read by an importer: what it found, a mapping to start from,
    /// kept on the device until applied
    pub fn import_bytes(&mut self, team: &str, format: Format, bytes: &[u8], columns: Option<&Value>) -> Result<Value, String> {
        let t = self.at(team)?;
        let mut cols: Option<BTreeMap<String, String>> = columns.and_then(|c| serde_json::from_value(c.clone()).ok());
        // a CSV like one mapped before is read with that map
        if format == Format::Csv && cols.is_none() {
            let head = import::read(Format::Csv, bytes, None)?;
            cols = self.extras.mappings.get(&head.columns.join("\u{1f}")).cloned().or_else(|| Some(import::guess_columns(&head.columns)));
        }
        let found = import::read(format, bytes, cols.as_ref())?;
        // a CSV keeps its bytes to read again with the columns as finally mapped
        let keep = (format == Format::Csv).then(|| bytes.to_vec());
        Ok(self.import_found(t, format, found, cols, keep))
    }

    /// What an API importer read (`import::read_pages`), to map as a file's
    pub fn import_pages(&mut self, team: &str, format: Format, found: Found) -> Result<Value, String> {
        let t = self.at(team)?;
        Ok(self.import_found(t, format, found, None, None))
    }

    fn import_found(&mut self, t: usize, format: Format, found: Found, cols: Option<BTreeMap<String, String>>, keep: Option<Vec<u8>>) -> Value {
        let mapping = self.suggest(t, &found, cols.unwrap_or_default());
        let token = self.new_id();
        let shown = json!({ "pending": token, "format": format, "issues": found.issues.len(), "people": found.people, "statuses": found.statuses,
            "labels": found.labels, "projects": found.projects, "cycles": found.cycles, "fields": found.fields, "columns": found.columns,
            "left": found.skipped.len(), "more": found.more, "skipped": found.skipped.iter().take(50).collect::<Vec<_>>(), "sample": found.issues.iter().take(8).map(|i| json!({ "key": i.key, "title": i.title, "status": i.status, "assignee": i.assignee })).collect::<Vec<_>>(),
            "mapping": mapping, "targets": import::CSV_TARGETS });
        // one import waits at a time
        self.extras.pending.clear();
        self.extras.pending.insert(token, (found, keep));
        shown
    }

    /// Their names matched to ours where the words agree
    fn suggest(&self, t: usize, f: &Found, columns: BTreeMap<String, String>) -> Mapping {
        let team = &self.teams[t].team;
        let statuses = team.statuses();
        let lower = |s: &str| s.trim().to_lowercase();
        let mut m = Mapping { columns, ..Mapping::default() };
        for st in &f.statuses {
            let w = lower(st);
            let pick = statuses.iter().find(|s| lower(&s.name) == w).or_else(|| {
                let kind = match w.as_str() {
                    "done" | "closed" | "complete" | "completed" | "resolved" => Some(StatusKind::Completed),
                    "in progress" | "doing" | "started" | "active" => Some(StatusKind::Started),
                    "backlog" | "icebox" => Some(StatusKind::Backlog),
                    "cancelled" | "canceled" | "won't do" | "declined" => Some(StatusKind::Cancelled),
                    "open" | "opened" | "to do" | "todo" | "new" | "next" => Some(StatusKind::Unstarted),
                    _ => None,
                };
                kind.and_then(|k| statuses.iter().find(|s| s.kind == k))
            });
            m.statuses.insert(st.clone(), pick.map(|s| s.id.clone()).unwrap_or_default());
        }
        let people = self.people(t);
        for p in &f.people {
            let w = lower(p);
            let hit = people.iter().find(|x| x.kind == Kind::Person && (lower(&x.name) == w || lower(&x.account) == w));
            m.people.insert(p.clone(), hit.map(|x| x.account.clone()).unwrap_or_default());
        }
        for l in &f.labels {
            let hit = team.labels().into_iter().find(|x| lower(&x.name) == lower(l));
            m.labels.insert(l.clone(), hit.map(|x| x.id).unwrap_or_else(|| "new".into()));
        }
        for p in &f.projects {
            let hit = team.projects().into_iter().find(|x| lower(&x.name) == lower(p));
            m.projects.insert(p.clone(), hit.map(|x| x.id).unwrap_or_else(|| "new".into()));
        }
        for c in &f.cycles {
            m.cycles.insert(c.clone(), String::new());
        }
        for fld in &f.fields {
            let hit = team.field_defs().into_iter().find(|x| lower(&x.name) == lower(fld));
            m.fields.insert(fld.clone(), hit.map(|x| x.id).unwrap_or_default());
        }
        m
    }

    /// The import written in one batch: new labels and projects, then each
    /// issue (numbered from this device's blocks), its comments and its
    /// place under a parent
    fn import_apply(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let token = s(a, "pending");
        let mapping: Mapping = serde_json::from_value(a.get("mapping").cloned().unwrap_or(Value::Null)).map_err(|e| format!("not a mapping: {e}"))?;
        let (mut found, bytes) = self.extras.pending.remove(&token).ok_or("read the file again")?;
        // a CSV is read again with its columns as mapped, and the map kept
        if let Some(b) = bytes {
            found = import::read(Format::Csv, &b, Some(&mapping.columns))?;
            self.extras.mappings.insert(found.columns.join("\u{1f}"), mapping.columns.clone());
        }
        found.issues.truncate(import::MAX_ISSUES);
        let team = &self.teams[t].team;
        let statuses = team.statuses();
        let fallback = statuses.iter().find(|s| s.kind == StatusKind::Unstarted).or(statuses.first()).map(|s| s.id.clone()).unwrap_or_default();
        let done = statuses.iter().find(|s| s.kind == StatusKind::Completed).map(|s| s.id.clone());
        let defs = team.field_defs();
        let mut w: Vec<(Key, Value)> = vec![];
        let mut labels: HashMap<String, String> = HashMap::new();
        for (theirs, ours) in &mapping.labels {
            if ours == "new" {
                let id = self.new_id();
                w.push((Key::new(Entity::Label, &id, "name"), json!(theirs.chars().take(100).collect::<String>())));
                w.push((Key::new(Entity::Label, &id, "color"), json!("#5B6B7F")));
                labels.insert(theirs.clone(), id);
            } else if !ours.is_empty() {
                labels.insert(theirs.clone(), ours.clone());
            }
        }
        let mut projects: HashMap<String, String> = HashMap::new();
        for (theirs, ours) in &mapping.projects {
            if ours == "new" {
                let id = self.new_id();
                w.push((Key::new(Entity::Project, &id, "name"), json!(theirs.chars().take(100).collect::<String>())));
                w.push((Key::new(Entity::Project, &id, "state"), json!("planned")));
                projects.insert(theirs.clone(), id);
            } else if !ours.is_empty() {
                projects.insert(theirs.clone(), ours.clone());
            }
        }
        let mut order = self.teams[t].team.last_order();
        let mut ids: HashMap<String, String> = HashMap::new();
        let mut made = 0usize;
        let mut parents: Vec<(String, String)> = vec![];
        let source = found.format.map(|f| format!("{f:?}")).unwrap_or_default();
        for inc in &found.issues {
            let nonce = self.new_id();
            let id = rules::issue_id(&self.teams[t].me, &nonce);
            let mut desc = inc.description.clone();
            let mut notes: Vec<String> = vec![];
            if !inc.key.is_empty() {
                notes.push(format!("{source} {}", inc.key));
            }
            let who = mapping.people.get(&inc.assignee).filter(|a| !a.is_empty()).cloned();
            if who.is_none() && !inc.assignee.is_empty() {
                notes.push(format!("Assignee: {}", inc.assignee));
            }
            let status = mapping.statuses.get(&inc.status).filter(|s| !s.is_empty()).cloned().or_else(|| if inc.closed { done.clone() } else { None }).unwrap_or_else(|| fallback.clone());
            let mut fw = vec![(Key::new(Entity::Issue, &id, "created"), json!({ "nonce": nonce })), (Key::new(Entity::Issue, &id, "title"), json!(inc.title)), (Key::new(Entity::Issue, &id, "status"), json!(status))];
            let o = crate::order::between(order.as_deref(), None);
            fw.push((Key::new(Entity::Issue, &id, "order"), json!(o)));
            order = Some(o);
            if let Some(a) = who {
                fw.push((Key::new(Entity::Issue, &id, "assignee"), json!(a)));
            }
            if let Some(p) = inc.priority.filter(|p| *p > 0) {
                fw.push((Key::new(Entity::Issue, &id, "priority"), json!(p.min(4))));
            }
            if let Some(e) = inc.estimate {
                fw.push((Key::new(Entity::Issue, &id, "estimate"), json!(e)));
            }
            if let Some(d) = inc.due {
                fw.push((Key::new(Entity::Issue, &id, "due"), json!(d)));
            }
            if let Some(p) = projects.get(&inc.project) {
                fw.push((Key::new(Entity::Issue, &id, "project"), json!(p)));
            }
            if let Some(c) = mapping.cycles.get(&inc.cycle).filter(|c| !c.is_empty()) {
                fw.push((Key::new(Entity::Issue, &id, "cycle"), json!(c)));
            }
            for l in &inc.labels {
                if let Some(lid) = labels.get(l) {
                    fw.push((Key::new(Entity::Issue, &id, &format!("label:{lid}")), json!(true)));
                }
            }
            for (k, v) in &inc.custom {
                match mapping.fields.get(k).filter(|f| !f.is_empty()).and_then(|f| defs.iter().find(|d| &d.id == f)) {
                    Some(def) => {
                        if let Ok(val) = crate::fields::value(def, &json!(v), &self.people(t)) {
                            fw.push((Key::new(Entity::Issue, &id, &format!("custom:{}", def.id)), val));
                        }
                    }
                    None => notes.push(format!("{k}: {v}")),
                }
            }
            if !notes.is_empty() {
                desc = format!("{desc}{}{}", if desc.is_empty() { "" } else { "\n\n" }, notes.join("\n"));
            }
            if !desc.is_empty() {
                fw.push((Key::new(Entity::Issue, &id, "description"), json!(desc.chars().take(MAX_TEXT).collect::<String>())));
            }
            for (who, text) in &inc.comments {
                if text.trim().is_empty() {
                    continue;
                }
                let cn = self.new_id();
                let cid = rules::comment_id(&self.teams[t].me, &cn);
                let by = if who.is_empty() { String::new() } else { format!("{who}, in {source}:\n\n") };
                fw.push((Key::new(Entity::Comment, &cid, "created"), json!({ "issue": id, "text": format!("{by}{text}"), "nonce": cn })));
            }
            fw.extend(self.number_for(t, &id));
            if !inc.parent.is_empty() {
                parents.push((id.clone(), inc.parent.clone()));
            }
            if !inc.key.is_empty() {
                ids.insert(inc.key.clone(), id.clone());
            }
            w.extend(fw);
            made += 1;
        }
        for (child, parent) in parents {
            if let Some(p) = ids.get(&parent) {
                w.push((Key::new(Entity::Issue, &child, "parent"), json!(p)));
            }
        }
        self.write(t, now, w);
        Ok(json!({ "made": made, "skipped": found.skipped.len() }))
    }
}

fn file_name(s: &str) -> String {
    let out: String = s.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect::<String>().trim_matches('-').chars().take(60).collect();
    if out.is_empty() {
        "projects".into()
    } else {
        out
    }
}
