//! The window's actions end to end on one device: teams, issues, lists and
//! boards, triage, search, projects, cycles and the timing the screens need
use commonty_projects::Workspace;
use serde_json::{json, Value};

const NOW: i64 = 1_766_200_000; // 2025-12-20, a Saturday
const STATUSES: [&str; 3] = ["todo", "doing", "done"];

fn ws() -> Workspace {
    let mut n = 0u64;
    commonty_projects::in_memory("dana", "Dana", "dana-phone", Box::new(move || {
        n += 1;
        format!("{n:032x}")
    }))
}

fn ask(w: &mut Workspace, a: Value) -> Value {
    w.handle(&a, NOW).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn team(w: &mut Workspace) -> String {
    ask(w, json!({ "do": "newTeam", "name": "Home", "prefix": "home" }))["id"].as_str().unwrap().to_string()
}

#[test]
fn issues_numbered_listed_and_changed() {
    let mut w = ws();
    let t = team(&mut w);
    assert!(w.handle(&json!({ "do": "newTeam", "name": "Again", "prefix": "HOME" }), NOW).is_err(), "a prefix once per space");
    assert!(w.handle(&json!({ "do": "newTeam", "name": "Bad", "prefix": "9X" }), NOW).is_err());
    let a = ask(&mut w, json!({ "do": "create", "team": t, "title": "Book the van", "priority": 2 }));
    let b = ask(&mut w, json!({ "do": "create", "team": t, "title": "Pack the kitchen", "labels": ["bug"] }));
    assert_eq!(a["key"], "HOME-1");
    assert_eq!(b["key"], "HOME-2");
    assert!(w.handle(&json!({ "do": "create", "team": t, "title": "  " }), NOW).is_err());
    assert!(w.handle(&json!({ "do": "create", "team": t, "title": "x".repeat(501) }), NOW).is_err());
    let (a, b) = (a["id"].as_str().unwrap().to_string(), b["id"].as_str().unwrap().to_string());
    // a selection of two changed at once
    ask(&mut w, json!({ "do": "set", "ids": [a, b], "field": "status", "value": "doing" }));
    assert!(w.handle(&json!({ "do": "set", "ids": [a], "field": "status", "value": "nope" }), NOW).is_err());
    assert!(w.handle(&json!({ "do": "set", "ids": [a], "field": "parent", "value": a }), NOW).is_err());
    ask(&mut w, json!({ "do": "set", "ids": [b], "field": "parent", "value": a }));
    let l = ask(&mut w, json!({ "do": "list", "team": t, "group": "status", "order": "manual" }));
    let doing = l["groups"].as_array().unwrap().iter().find(|g| g["name"] == "In progress").unwrap();
    assert_eq!(doing["rows"], json!([[a, 0], [b, 1]]), "the sub-issue folded under its parent");
    assert_eq!(l["rows"][&a]["subs"], 1);
    // the filter language
    let f = ask(&mut w, json!({ "do": "list", "team": t, "filter": "label:bug" }));
    assert_eq!(f["count"], 1);
    let f = ask(&mut w, json!({ "do": "list", "team": t, "filter": "priority:>=high -label:bug" }));
    assert_eq!(f["count"], 1);
    assert!(w.handle(&json!({ "do": "list", "team": t, "filter": "\"open" }), NOW).is_err());
    // the board: a card dragged to Done
    ask(&mut w, json!({ "do": "move", "id": b, "status": "done", "after": a }));
    let board = ask(&mut w, json!({ "do": "list", "team": t, "layout": "board" }));
    let cols = board["board"]["columns"].as_array().unwrap();
    assert_eq!(cols.len(), 7);
    assert!(cols.iter().find(|c| c["key"] == "done").unwrap()["rows"].to_string().contains(&b));
    // the issue view: activity, comments, the branch name
    ask(&mut w, json!({ "do": "comment", "id": a, "text": "Booked for the 3rd" }));
    let v = ask(&mut w, json!({ "do": "issue", "id": a }));
    assert_eq!(v["branch"], "home-1-book-the-van");
    assert_eq!(v["comments"][0]["text"], "Booked for the 3rd");
    assert!(v["activity"].as_array().unwrap().iter().any(|x| x["field"] == "status" && x["to"] == "doing"));
    assert_eq!(v["subs"][0]["id"], b);
    // search finds words, prefixes, numbers and comments
    assert_eq!(ask(&mut w, json!({ "do": "search", "text": "kitch" }))["rows"][0]["id"], b);
    assert_eq!(ask(&mut w, json!({ "do": "search", "text": "booked" }))["rows"][0]["id"], a);
    assert_eq!(ask(&mut w, json!({ "do": "search", "text": "home 2" }))["rows"][0]["id"], b);
    ask(&mut w, json!({ "do": "delete", "ids": [b] }));
    assert!(ask(&mut w, json!({ "do": "search", "text": "kitchen" }))["rows"].as_array().unwrap().is_empty());
}

#[test]
fn triage_projects_cycles_and_views() {
    let mut w = ws();
    let t = team(&mut w);
    let i = ask(&mut w, json!({ "do": "create", "team": t, "title": "Something", "status": "triage" }))["id"].as_str().unwrap().to_string();
    assert_eq!(ask(&mut w, json!({ "do": "home" }))["teams"][0]["triage"], 1);
    ask(&mut w, json!({ "do": "triage", "id": i, "action": "snooze", "until": "2026-01-05" }));
    assert_eq!(ask(&mut w, json!({ "do": "list", "team": t, "scope": "triage" }))["count"], 0);
    ask(&mut w, json!({ "do": "triage", "id": i, "action": "accept", "status": "todo", "assignee": "dana" }));
    assert_eq!(ask(&mut w, json!({ "do": "home" }))["mine"], 1);
    // projects with milestones and updates, on the roadmap
    let p = ask(&mut w, json!({ "do": "newProject", "team": t, "name": "House move", "start": "2025-12-01", "target": "2026-02-01" }))["id"].as_str().unwrap().to_string();
    ask(&mut w, json!({ "do": "milestone", "project": p, "name": "Packed", "date": "2026-01-15" }));
    ask(&mut w, json!({ "do": "postUpdate", "project": p, "health": "atRisk", "text": "Behind" }));
    ask(&mut w, json!({ "do": "set", "ids": [i], "field": "project", "value": p }));
    let page = ask(&mut w, json!({ "do": "project", "id": p }));
    assert_eq!(page["project"]["issues"], 1);
    assert_eq!(page["milestones"][0]["name"], "Packed");
    assert_eq!(page["updates"][0]["health"], "atRisk");
    assert_eq!(ask(&mut w, json!({ "do": "roadmap" }))["projects"][0]["health"], "atRisk");
    // cycles: on, the current and the next three made
    ask(&mut w, json!({ "do": "setTeam", "team": t, "field": "cycleStart", "value": "2025-12-01" }));
    ask(&mut w, json!({ "do": "setTeam", "team": t, "field": "cycleWeeks", "value": 2 }));
    let c = ask(&mut w, json!({ "do": "cycles", "team": t }));
    let cycles = c["cycles"].as_array().unwrap();
    assert_eq!(cycles.len(), 4);
    assert_eq!(cycles.iter().filter(|c| c["current"] == true).count(), 1);
    // a view saved for the team
    ask(&mut w, json!({ "do": "saveView", "team": t, "name": "Mine", "filter": "assignee:me", "group": "priority", "layout": "list" }));
    assert_eq!(ask(&mut w, json!({ "do": "home" }))["teams"][0]["views"][0]["name"], "Mine");
    assert!(w.handle(&json!({ "do": "saveView", "team": t, "name": "Bad", "filter": "\"x" }), NOW).is_err());
}

#[test]
fn a_big_team_answers_in_time() {
    let mut w = ws();
    let t = team(&mut w);
    for n in 0..2000 {
        ask(&mut w, json!({ "do": "create", "team": t, "title": format!("Issue number {n}"), "priority": n % 5, "status": STATUSES[n % 3] }));
    }
    let started = std::time::Instant::now();
    let l = ask(&mut w, json!({ "do": "list", "team": t, "group": "status", "layout": "board" }));
    let s = ask(&mut w, json!({ "do": "search", "text": "number 1999" }));
    let took = started.elapsed();
    assert_eq!(l["count"], 2000);
    assert!(!s["rows"].as_array().unwrap().is_empty());
    assert!(took < std::time::Duration::from_millis(1500), "{took:?}");
}
