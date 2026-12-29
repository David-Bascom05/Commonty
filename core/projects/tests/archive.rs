//! A team's own archive rule (docs/design/projects.md, Rules on a timer):
//! how long a closed issue stays out, and what brings one back
use commonty_projects::local::LocalAccess;
use commonty_projects::model::*;
use commonty_projects::store::{Change, Person};
use commonty_projects::Workspace;
use serde_json::{json, Value};

const NOW: i64 = 1_766_200_000; // 2025-12-20
const DAY: i64 = 86_400;

fn ws(from: u64) -> Workspace {
    let p = |a: &str, rung| (Person { account: a.into(), name: a.into(), kind: Kind::Person }, rung);
    let mut n = from;
    commonty_projects::in_memory_with("ann", "ann-d", LocalAccess::with(vec![p("ann", Rung::Owner), p("bob", Rung::Write)]), Box::new(move || {
        n += 1;
        format!("{n:0>32x}")
    }))
}

fn at(w: &mut Workspace, now: i64, a: Value) -> Value {
    w.handle(&a, now).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn id(v: Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

// issues closed 20, 150 and 300 days ago, and an open one
fn house(w: &mut Workspace) -> String {
    let team = id(at(w, NOW - 301 * DAY, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    for (days, title) in [(300, "Ten months"), (150, "Five months"), (20, "Three weeks")] {
        at(w, NOW - days * DAY, json!({ "do": "create", "team": team, "title": title, "status": "done" }));
    }
    at(w, NOW - 300 * DAY, json!({ "do": "create", "team": team, "title": "Open" }));
    team
}

fn out(w: &Workspace) -> Vec<String> {
    let mut all: Vec<String> = w.teams[0].team.issues().into_iter().filter(|i| i.archived.is_none()).map(|i| i.title).collect();
    all.sort();
    all
}

fn keep(w: &mut Workspace, now: i64, team: &str, months: u32) {
    let t = at(w, now, json!({ "do": "setTeam", "team": team, "field": "archiveMonths", "value": months }));
    assert_eq!(t["archiveMonths"], json!(months));
}

#[test]
fn a_team_says_how_long_a_closed_issue_stays_out() {
    let mut w = ws(0);
    let team = house(&mut w);
    w.tick(NOW);
    assert_eq!(out(&w), ["Open", "Three weeks"], "three months, unless the team says");
    // longer: what it would still have out comes back
    keep(&mut w, NOW + 1, &team, 6);
    assert_eq!(out(&w), ["Five months", "Open", "Three weeks"]);
    keep(&mut w, NOW + 2, &team, 12);
    assert_eq!(out(&w).len(), 4);
    keep(&mut w, NOW + 3, &team, 1);
    assert_eq!(out(&w), ["Open", "Three weeks"]);
    // a change of mind takes the issues back as well
    at(&mut w, NOW + 4, json!({ "do": "undo" }));
    w.tick(NOW + 4);
    assert_eq!(out(&w).len(), 4);
    for bad in [json!(0), json!(121), Value::Null, json!("6")] {
        assert!(w.handle(&json!({ "do": "setTeam", "team": team, "field": "archiveMonths", "value": bad }), NOW + 5).is_err(), "{bad}");
    }
}

#[test]
fn an_archived_issue_opened_again_is_in_the_lists() {
    let mut w = ws(0);
    let team = house(&mut w);
    w.tick(NOW);
    let old = w.teams[0].team.issues().into_iter().find(|i| i.title == "Ten months").unwrap().id;
    at(&mut w, NOW + 1, json!({ "do": "set", "ids": [old], "field": "status", "value": "todo" }));
    let shown = at(&mut w, NOW + 1, json!({ "do": "list", "team": team })).to_string();
    assert!(shown.contains("Ten months") && !shown.contains("Five months"), "{shown}");
    // closed again it stays out as long as any other
    at(&mut w, NOW + 2, json!({ "do": "set", "ids": [old], "field": "status", "value": "done" }));
    w.tick(NOW + 3);
    assert!(out(&w).contains(&"Ten months".to_string()));
    w.tick(NOW + 100 * DAY);
    assert!(!out(&w).contains(&"Ten months".to_string()));
}

// Two devices whose days differ: one that thinks it is a month earlier takes
// off no mark made since the setting
#[test]
fn devices_with_other_days_come_to_rest() {
    let mut w = ws(0);
    let team = house(&mut w);
    keep(&mut w, NOW, &team, 4);
    assert!(!out(&w).contains(&"Five months".to_string()));
    let before = w.teams[0].team.changes().len();
    w.tick(NOW + 60);
    w.tick(NOW - 60 * DAY);
    w.tick(NOW + 120);
    assert_eq!(w.teams[0].team.changes().len(), before);
}

// archive.json: a team by the version before this (761bdf98a), kept out for
// twelve months by this one; then that version ran its rules
#[test]
fn the_version_before_keeps_to_the_teams_rule() {
    let v: Value = serde_json::from_str(include_str!("archive.json")).unwrap();
    let changes: Vec<Change> = serde_json::from_value(v["changes"].clone()).unwrap();
    assert_eq!(v["shown"], json!(["Five months", "Open", "Ten months", "Three weeks"]), "what the version before had out");
    let mut w = ws(900);
    w.join(v["team"].as_str().unwrap(), "", changes, NOW);
    assert_eq!(json!(out(&w)), v["shown"]);
    assert_eq!(w.teams[0].team.settings().archive_months, 12);
}
