//! Undo (docs/design/projects.md, Undo): every kind of action taken back
//! shows what stood before it, redone shows what it made, nothing leaves the
//! log, and what another device changed since stays
use commonty_projects::local::LocalAccess;
use commonty_projects::model::{Kind, Rung};
use commonty_projects::store::Person;
use commonty_projects::Workspace;
use serde_json::{json, Value};
use std::sync::Arc;

const NOW: i64 = 1_766_200_000;

fn device(name: &str, access: &Arc<LocalAccess>) -> Workspace {
    access.add_device("ann", name);
    let (mut n, tag) = (0u64, name.bytes().map(|b| format!("{b:02x}")).collect::<String>());
    commonty_projects::in_memory_with("ann", name, access.clone(), Box::new(move || {
        n += 1;
        format!("{tag}{n:0>width$x}", width = 32 - tag.len())
    }))
}

fn access() -> Arc<LocalAccess> {
    LocalAccess::with(vec![(Person { account: "ann".into(), name: "Ann".into(), kind: Kind::Person }, Rung::Owner)])
}

fn ask(w: &mut Workspace, a: Value) -> Value {
    w.handle(&a, NOW).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn id(v: Value) -> String {
    v["id"].as_str().unwrap_or_else(|| panic!("no id in {v}")).to_string()
}

// what only says that something was written, and when
fn still(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for k in ["version", "updated", "activity", "edited", "pending"] {
                o.remove(k);
            }
            // a recurring issue taken back is one stopped
            if let Some(Value::Array(t)) = o.get_mut("templates") {
                t.retain(|t| t["stopped"] != json!(true));
            }
            o.values_mut().for_each(still);
        }
        Value::Array(a) => a.iter_mut().for_each(still),
        _ => {}
    }
}

/// Everything a person can see of it
fn seen(w: &mut Workspace, team: &str, issue: &str, other: &str, project: &str) -> Value {
    let mut all = json!([
        ask(w, json!({ "do": "team", "team": team })),
        ask(w, json!({ "do": "list", "team": team, "scope": "", "group": "status", "order": "manual", "filter": "" })),
        ask(w, json!({ "do": "list", "team": team, "scope": "triage" })),
        ask(w, json!({ "do": "issue", "id": issue })),
        ask(w, json!({ "do": "project", "id": project })),
        ask(w, json!({ "do": "issueLinks", "id": issue })),
        ask(w, json!({ "do": "projectLinks", "id": project })),
        ask(w, json!({ "do": "notifySettings" })),
        ask(w, json!({ "do": "money", "team": team })),
        ask(w, json!({ "do": "time", "team": team })),
        ask(w, json!({ "do": "gantt", "project": project })),
        ask(w, json!({ "do": "gitFollow", "team": team })),
        ask(w, json!({ "do": "home" })),
        ask(w, json!({ "do": "roadmap" })),
        ask(w, json!({ "do": "issue", "id": other })),
        ask(w, json!({ "do": "issueLinks", "id": other })),
    ]);
    // a comment taken back stays as one deleted, with no words
    for v in all.as_array_mut().unwrap() {
        if let Some(c) = v.get_mut("comments").and_then(|c| c.as_array_mut()) {
            c.retain(|c| c["deleted"] != json!(true));
        }
    }
    still(&mut all);
    all
}

struct World {
    w: Workspace,
    access: Arc<LocalAccess>,
    team: String,
    a: String,
    b: String,
    project: String,
}

fn world() -> World {
    let access = access();
    let mut w = device("desk", &access);
    let team = id(ask(&mut w, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    for (field, value) in [("estimates", json!("points")), ("cycleStart", json!("2025-12-01")), ("cycleWeeks", json!(2)), ("archiveMonths", json!(6))] {
        ask(&mut w, json!({ "do": "setTeam", "team": team, "field": field, "value": value }));
    }
    let project = id(ask(&mut w, json!({ "do": "newProject", "team": team, "name": "Move" })));
    let a = id(ask(&mut w, json!({ "do": "create", "team": team, "title": "Paint the door", "project": project, "labels": ["bug"] })));
    let b = id(ask(&mut w, json!({ "do": "create", "team": team, "title": "Oil the hinge" })));
    ask(&mut w, json!({ "do": "home" }));
    World { w, access, team, a, b, project }
}

#[test]
fn every_action_is_undone_and_done_again() {
    let World { mut w, team, a, b, project, .. } = world();
    let w = &mut w;
    let cost = id(ask(w, json!({ "do": "addCost", "team": team, "project": project, "amount": 40, "what": "Paint", "date": "2025-12-20" }))["costs"][0].clone());
    let comment = id(ask(w, json!({ "do": "comment", "id": a, "text": "Which colour?" })));
    let label = id(ask(w, json!({ "do": "addLabel", "team": team, "name": "Outside" })));
    let field = id(ask(w, json!({ "do": "addField", "team": team, "name": "Room", "kind": "text" })));
    let rel = id(ask(w, json!({ "do": "relate", "from": b, "to": a, "kind": "blocks" })));
    let hours = id(ask(w, json!({ "do": "logTime", "issue": a, "hours": 1, "date": "2025-12-19" })));
    let mile = id(ask(w, json!({ "do": "milestone", "project": project, "name": "Packed" })));
    ask(w, json!({ "do": "set", "ids": [b], "field": "project", "value": project }));
    let view = id(ask(w, json!({ "do": "saveView", "team": team, "name": "Bugs", "filter": "label:bug", "group": "status", "order": "manual", "layout": "list" })));
    let own = id(ask(w, json!({ "do": "saveView", "team": team, "mine": true, "name": "Mine", "filter": "", "group": "status", "order": "manual", "layout": "list" })));
    let tpl = json!({ "id": "", "title": "Water the plants", "repeat": { "every": "weeks", "weeks": 1, "weekday": 0 }, "from": "2026-03-01", "status": null, "assignee": null, "labels": [], "stopped": false });
    let update = id(ask(w, json!({ "do": "postUpdate", "project": project, "health": "onTrack", "text": "Begun" })));
    let both = json!([a, b]);
    let all = vec![
        json!({ "do": "create", "team": team, "title": "Sweep", "project": project, "labels": ["bug"], "parent": a, "due": "2026-01-02" }),
        json!({ "do": "set", "ids": both, "field": "status", "value": "done" }),
        json!({ "do": "set", "ids": both, "field": "title", "value": "Something else" }),
        json!({ "do": "set", "ids": [a], "field": "description", "value": "Two coats" }),
        json!({ "do": "set", "ids": both, "field": "assignee", "value": "ann" }),
        json!({ "do": "set", "ids": both, "field": "priority", "value": 1 }),
        json!({ "do": "set", "ids": both, "field": "estimate", "value": 5 }),
        json!({ "do": "set", "ids": both, "field": "due", "value": "2026-02-01" }),
        json!({ "do": "set", "ids": [a], "field": "project", "value": "" }),
        json!({ "do": "set", "ids": [b], "field": "parent", "value": a }),
        json!({ "do": "set", "ids": [b], "field": "milestone", "value": mile }),
        json!({ "do": "label", "ids": both, "label": "bug", "on": false }),
        json!({ "do": "label", "ids": both, "label": "feature", "on": true }),
        json!({ "do": "move", "id": b, "before": a, "status": "doing" }),
        json!({ "do": "delete", "ids": both }),
        json!({ "do": "initiative", "team": team, "name": "A home", "target": "2026-06-01" }),
        json!({ "do": "issueTemplate", "team": team, "name": "Bug", "issue": { "title": "Broken: " } }),
        json!({ "do": "projectTemplate", "team": team, "project": project, "name": "A move" }),
        json!({ "do": "comment", "id": b, "text": "Done tomorrow" }),
        json!({ "do": "editComment", "issue": a, "id": comment, "text": "Which blue?" }),
        json!({ "do": "relate", "from": a, "to": b, "kind": "relates" }),
        json!({ "do": "relate", "from": a, "to": b, "kind": "follows", "lag": 2 }),
        json!({ "do": "unrelate", "issue": a, "id": rel }),
        json!({ "do": "newProject", "team": team, "name": "Garden", "target": "2026-03-01" }),
        json!({ "do": "setProject", "id": project, "field": "state", "value": "started" }),
        json!({ "do": "setProject", "id": project, "field": "target", "value": "2026-04-01" }),
        json!({ "do": "setProject", "id": project, "field": "lead", "value": "ann" }),
        json!({ "do": "setProject", "id": project, "field": "member:ann", "value": true }),
        json!({ "do": "setProject", "id": project, "field": "description", "value": "Everything out by May" }),
        json!({ "do": "setProject", "id": project, "field": "icon", "value": "box" }),
        json!({ "do": "setExtras", "project": project, "extras": { "gantt": true } }),
        json!({ "do": "milestone", "project": project, "name": "Moved in", "date": "2026-02-01" }),
        json!({ "do": "milestone", "project": project, "id": mile, "name": "Packed", "deleted": true }),
        json!({ "do": "postUpdate", "project": project, "health": "atRisk", "text": "Late" }),
        json!({ "do": "editUpdate", "id": update, "health": "atRisk", "text": "Begun late" }),
        json!({ "do": "answerUpdate", "id": update, "text": "Why?" }),
        json!({ "do": "deleteUpdate", "id": update }),
        json!({ "do": "saveView", "team": team, "name": "Late", "filter": "due:<1d", "group": "none", "order": "due", "layout": "list" }),
        json!({ "do": "saveView", "team": team, "id": own, "name": "Mine", "filter": "label:bug", "group": "status", "order": "manual", "layout": "board" }),
        json!({ "do": "deleteView", "team": team, "id": view }),
        json!({ "do": "deleteView", "team": team, "id": own }),
        json!({ "do": "setTeam", "team": team, "field": "name", "value": "Home" }),
        json!({ "do": "setTeam", "team": team, "field": "estimates", "value": "tshirt" }),
        json!({ "do": "setTeam", "team": team, "field": "wip", "status": "doing", "value": 3 }),
        json!({ "do": "setTeam", "team": team, "field": "guestIssues", "value": false }),
        json!({ "do": "setTeam", "team": team, "field": "removeLabel", "value": "bug" }),
        json!({ "do": "addLabel", "team": team, "name": "Inside" }),
        json!({ "do": "setTeam", "team": team, "field": "removeLabel", "value": label }),
        json!({ "do": "addField", "team": team, "name": "Floor", "kind": "number" }),
        json!({ "do": "setCustom", "ids": both, "field": field, "value": "Hall" }),
        json!({ "do": "editField", "team": team, "id": field, "deleted": true }),
        json!({ "do": "setCalendar", "team": team, "week": 127, "holidays": ["2026-01-01"] }),
        json!({ "do": "setCalendar", "team": team, "workload": true }),
        json!({ "do": "setCapacity", "team": team, "person": "ann", "hours": 20, "daysOff": ["2026-01-05"] }),
        json!({ "do": "schedule", "id": a, "duration": 4 }),
        json!({ "do": "logTime", "issue": a, "hours": 2.5, "date": "2025-12-20", "note": "Sanding" }),
        json!({ "do": "editTime", "id": hours, "hours": 3 }),
        json!({ "do": "editTime", "id": hours, "deleted": true }),
        json!({ "do": "setRate", "team": team, "person": "ann", "from": "2025-12-01", "perHour": 30 }),
        json!({ "do": "addCost", "team": team, "project": project, "amount": 12, "what": "Brush", "date": "2025-12-20" }),
        json!({ "do": "deleteCost", "team": team, "id": cost }),
        json!({ "do": "setBudget", "team": team, "project": project, "hours": 10, "labour": 300, "other": 50 }),
        json!({ "do": "template", "team": team, "template": tpl }),
        json!({ "do": "setGitFollow", "team": team, "step": "merged", "on": false }),
        json!({ "do": "setReach", "kind": "assigned", "reach": "off" }),
        json!({ "do": "mute", "scope": { "on": "team", "id": team }, "on": true }),
        json!({ "do": "subscribe", "issue": b, "on": false }),
        json!({ "do": "subscribeProject", "project": project, "on": true }),
        json!({ "do": "favourite", "id": project, "on": true }),
    ];
    for action in &all {
        let was = seen(w, &team, &a, &b, &project);
        let log = w.teams[0].team.changes().len();
        ask(w, action.clone());
        let done = seen(w, &team, &a, &b, &project);
        assert!(was != done, "{action} shows nothing");
        ask(w, json!({ "do": "undo" }));
        let back = seen(w, &team, &a, &b, &project);
        for (n, (x, y)) in was.as_array().unwrap().iter().zip(back.as_array().unwrap()).enumerate() {
            assert_eq!(x, y, "{action}, undone: view {n}");
        }
        assert!(w.teams[0].team.changes().len() >= log, "{action}: something left the log");
        ask(w, json!({ "do": "redo" }));
        let again = seen(w, &team, &a, &b, &project);
        for (n, (x, y)) in done.as_array().unwrap().iter().zip(again.as_array().unwrap()).enumerate() {
            assert_eq!(x, y, "{action}, done again: view {n}");
        }
        ask(w, json!({ "do": "undo" }));
    }
}

#[test]
fn a_deleted_issue_comes_back_whole_with_its_number() {
    let World { mut w, team, a, b, project, .. } = world();
    ask(&mut w, json!({ "do": "set", "ids": [b], "field": "parent", "value": a }));
    ask(&mut w, json!({ "do": "comment", "id": a, "text": "Which colour?" }));
    let was = seen(&mut w, &team, &a, &b, &project);
    ask(&mut w, json!({ "do": "delete", "ids": [a] }));
    let gone = ask(&mut w, json!({ "do": "list", "team": team, "scope": "deleted" }));
    assert_eq!(gone["rows"].as_object().unwrap().keys().collect::<Vec<_>>(), [&a]);
    assert_eq!(gone["rows"][&a]["deleted"], json!(true));
    // long after, with undo gone: by the list of what was deleted
    ask(&mut w, json!({ "do": "restore", "ids": [a] }));
    assert_eq!(seen(&mut w, &team, &a, &b, &project), was);
    assert_eq!(ask(&mut w, json!({ "do": "list", "team": team, "scope": "deleted" }))["count"], 0);
}

#[test]
fn undo_goes_back_step_by_step_and_a_new_change_ends_redo() {
    let World { mut w, a, .. } = world();
    let title = |w: &mut Workspace| ask(w, json!({ "do": "issue", "id": a }))["issue"]["title"].clone();
    for t in ["One", "Two", "Three"] {
        ask(&mut w, json!({ "do": "set", "ids": [a], "field": "title", "value": t }));
    }
    assert_eq!(ask(&mut w, json!({ "do": "undo" }))["keys"], json!(["HM-1"]));
    assert_eq!(title(&mut w), "Two");
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(title(&mut w), "One");
    ask(&mut w, json!({ "do": "redo" }));
    assert_eq!(title(&mut w), "Two");
    ask(&mut w, json!({ "do": "undo" }));
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(title(&mut w), "Paint the door");
    ask(&mut w, json!({ "do": "set", "ids": [a], "field": "title", "value": "Four" }));
    assert_eq!(w.handle(&json!({ "do": "redo" }), NOW), Err("Nothing to redo".into()));
    // looking at things is no step
    ask(&mut w, json!({ "do": "home" }));
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(title(&mut w), "Paint the door");
}

#[test]
fn what_another_device_changed_since_stays() {
    let World { w: mut desk, access, team, a, b, .. } = world();
    let mut phone = device("phone", &access);
    phone.join(&team, "", desk.teams[0].team.changes().to_vec(), NOW);
    ask(&mut desk, json!({ "do": "set", "ids": [a, b], "field": "priority", "value": 1 }));
    phone.receive(&team, desk.teams[0].team.changes().to_vec(), NOW).unwrap();
    ask(&mut phone, json!({ "do": "set", "ids": [a], "field": "priority", "value": 4 }));
    desk.receive(&team, phone.teams[0].team.changes().to_vec(), NOW).unwrap();
    // one of the two is still as this device left it: that one goes back
    ask(&mut desk, json!({ "do": "undo" }));
    let prio = |w: &Workspace, i: &str| w.teams[0].team.issue(i).unwrap().priority.0;
    assert_eq!((prio(&desk, &a), prio(&desk, &b)), (4, 0));
    // and an undo syncs like any change
    phone.receive(&team, desk.teams[0].team.changes().to_vec(), NOW).unwrap();
    assert_eq!((prio(&phone, &a), prio(&phone, &b)), (4, 0));
    // all of it changed since: said, and the step before is not undone instead
    ask(&mut desk, json!({ "do": "set", "ids": [a], "field": "title", "value": "Desk's" }));
    phone.receive(&team, desk.teams[0].team.changes().to_vec(), NOW).unwrap();
    ask(&mut phone, json!({ "do": "set", "ids": [a], "field": "title", "value": "Phone's" }));
    desk.receive(&team, phone.teams[0].team.changes().to_vec(), NOW).unwrap();
    assert!(desk.handle(&json!({ "do": "undo" }), NOW).unwrap_err().contains("another device"));
    assert_eq!(desk.teams[0].team.issue(&a).unwrap().title, "Phone's");
}

#[test]
fn a_deleted_project_leaves_its_issues_and_comes_back_whole() {
    let access = access();
    let mut w = device("a", &access);
    let t = id(ask(&mut w, json!({ "do": "newTeam", "name": "Home", "prefix": "HOME" })));
    let p = id(ask(&mut w, json!({ "do": "newProject", "team": t, "name": "Garden" })));
    let m = id(ask(&mut w, json!({ "do": "milestone", "project": p, "name": "Spring" })));
    let i = id(ask(&mut w, json!({ "do": "create", "team": t, "title": "Dig", "project": p })));
    ask(&mut w, json!({ "do": "set", "ids": [i], "field": "milestone", "value": m }));
    let row = |w: &mut Workspace| { let v = ask(w, json!({ "do": "issue", "id": i })); (v["issue"]["project"].clone(), v["issue"]["milestone"].clone()) };
    let named = |w: &mut Workspace| ask(w, json!({ "do": "list", "team": t, "group": "project" }))["groups"][0]["name"].clone();
    assert_eq!(row(&mut w), (json!(p), json!(m)));
    ask(&mut w, json!({ "do": "setProject", "id": p, "field": "deleted" }));
    assert_eq!(row(&mut w), (Value::Null, Value::Null), "the issue stays, in no project");
    assert!(ask(&mut w, json!({ "do": "team", "team": t }))["projects"].as_array().unwrap().is_empty());
    assert_eq!(named(&mut w), json!("No project"));
    assert!(w.handle(&json!({ "do": "project", "id": p }), NOW).is_err());
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(row(&mut w), (json!(p), json!(m)));
    assert_eq!(named(&mut w), json!("Garden"));
}
