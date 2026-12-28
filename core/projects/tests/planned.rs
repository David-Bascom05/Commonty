//! A project's template (docs/design/projects.md): what is kept of a project,
//! what is made of it, and that the version before loses none of it
use commonty_projects::local::LocalAccess;
use commonty_projects::model::*;
use commonty_projects::store::{Change, Person};
use commonty_projects::Workspace;
use serde_json::{json, Value};

const NOW: i64 = 1_766_200_000; // 2025-12-20

fn ws(from: u64) -> Workspace {
    let p = |a: &str, rung| (Person { account: a.into(), name: a.into(), kind: Kind::Person }, rung);
    let mut n = from;
    commonty_projects::in_memory_with("ann", "ann-d", LocalAccess::with(vec![p("ann", Rung::Owner), p("bob", Rung::Write)]), Box::new(move || {
        n += 1;
        format!("{n:0>32x}")
    }))
}

fn ask(w: &mut Workspace, a: Value) -> Value {
    w.handle(&a, NOW).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn id(v: Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

// a move in 60 days: two milestones, four issues, one under another, one
// cancelled, one done
fn house(w: &mut Workspace) -> (String, String) {
    let team = id(ask(w, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    let p = id(ask(w, json!({ "do": "newProject", "team": team, "name": "Move", "icon": "box", "lead": "ann", "start": "2025-10-01", "target": "2025-11-30" })));
    for (f, v) in [("summary", json!("Out by winter")), ("description", json!("# Rooms")), ("member:bob", json!(true)), ("state", json!("completed"))] {
        ask(w, json!({ "do": "setProject", "id": p, "field": f, "value": v }));
    }
    let packed = id(ask(w, json!({ "do": "milestone", "project": p, "name": "Packed", "date": "2025-11-01" })));
    ask(w, json!({ "do": "milestone", "project": p, "name": "Later" }));
    // the one it is under is made last, and stands after it in the list
    let boxes = id(ask(w, json!({ "do": "create", "team": team, "project": p, "title": "Buy boxes", "priority": 2, "assignee": "bob", "labels": ["bug"], "status": "done" })));
    let van = id(ask(w, json!({ "do": "create", "team": team, "project": p, "title": "Book the van", "description": "A big one", "milestone": packed, "due": "2025-10-11" })));
    ask(w, json!({ "do": "set", "ids": [boxes], "field": "parent", "value": van }));
    ask(w, json!({ "do": "create", "team": team, "project": p, "title": "Hire a crane", "status": "cancelled" }));
    ask(w, json!({ "do": "create", "team": team, "title": "Of no project" }));
    (team, p)
}

fn templates(w: &mut Workspace, team: &str) -> Vec<Value> {
    ask(w, json!({ "do": "team", "team": team }))["projectTemplates"].as_array().unwrap().clone()
}

#[test]
fn a_project_is_made_from_one_saved_with_its_days_moved() {
    let mut w = ws(0);
    let (team, p) = house(&mut w);
    let x = id(ask(&mut w, json!({ "do": "projectTemplate", "team": team, "project": p, "name": " A move " })));
    assert_eq!(templates(&mut w, &team), [json!({ "id": x, "name": "A move", "icon": "box", "issues": 2, "milestones": 2, "target": 60 })]);
    // the project it was saved from is no part of it
    ask(&mut w, json!({ "do": "setProject", "id": p, "field": "deleted", "value": true }));
    let new = id(ask(&mut w, json!({ "do": "newProject", "team": team, "name": "Another move", "template": x, "start": "2026-03-01", "lead": "bob" })));
    let page = ask(&mut w, json!({ "do": "project", "id": new }));
    let q = &page["project"];
    assert_eq!((&q["name"], &q["icon"], &q["summary"], &q["description"], &q["members"]), (&json!("Another move"), &json!("box"), &json!("Out by winter"), &json!("# Rooms"), &json!(["bob"])));
    assert_eq!((&q["start"], &q["target"], &q["lead"], &q["state"]), (&json!("2026-03-01"), &json!("2026-04-30"), &json!("bob"), &json!("planned")));
    assert_eq!(page["milestones"].as_array().unwrap().iter().map(|m| (m["name"].as_str().unwrap(), m["date"].clone(), m["issues"].as_u64().unwrap())).collect::<Vec<_>>(), [("Later", Value::Null, 0), ("Packed", json!("2026-04-01"), 1)]);
    let t = &w.teams[0].team;
    let of = |title: &str| t.issues().into_iter().find(|i| i.title == title && i.project.as_deref() == Some(&new)).unwrap();
    let (van, boxes) = (of("Book the van"), of("Buy boxes"));
    assert_eq!(t.issues().iter().filter(|i| i.project.as_deref() == Some(&new)).count(), 2);
    assert_eq!((van.description.as_str(), van.due.map(|d| d.to_string()).as_deref(), boxes.parent.as_deref()), ("A big one", Some("2026-03-11"), Some(van.id.as_str())));
    assert_eq!((boxes.assignee.as_deref(), boxes.labels.len(), t.status_kind(&boxes.status)), (Some("bob"), 1, Some(StatusKind::Unstarted)), "begun anew");
    assert!(van.number.is_some() && van.number != boxes.number);
    // all of it one step back
    ask(&mut w, json!({ "do": "undo" }));
    assert!(w.teams[0].team.projects().iter().all(|x| x.id != new));
    assert!(w.teams[0].team.issues().iter().all(|i| i.deleted || i.project.as_deref() != Some(&new)));
}

#[test]
fn a_template_is_renamed_saved_again_and_deleted() {
    let mut w = ws(0);
    let (team, p) = house(&mut w);
    let x = id(ask(&mut w, json!({ "do": "projectTemplate", "team": team, "project": p, "name": "Move" })));
    ask(&mut w, json!({ "do": "projectTemplate", "team": team, "id": x, "name": "A move" }));
    assert_eq!((&templates(&mut w, &team)[0]["name"], &templates(&mut w, &team)[0]["issues"]), (&json!("A move"), &json!(2)));
    ask(&mut w, json!({ "do": "create", "team": team, "project": p, "title": "Sweep" }));
    ask(&mut w, json!({ "do": "projectTemplate", "team": team, "id": x, "project": p, "name": "A move" }));
    assert_eq!((templates(&mut w, &team).len(), &templates(&mut w, &team)[0]["issues"]), (1, &json!(3)));
    ask(&mut w, json!({ "do": "projectTemplate", "team": team, "id": x, "deleted": true }));
    assert!(templates(&mut w, &team).is_empty());
    assert!(w.handle(&json!({ "do": "newProject", "team": team, "name": "x", "template": x }), NOW).is_err());
    assert!(!w.teams[0].team.projects().iter().any(|p| p.name == "x"), "nothing is half made");
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(templates(&mut w, &team).len(), 1);
    for bad in [json!({ "do": "projectTemplate", "team": team, "project": p, "name": " " }), json!({ "do": "projectTemplate", "team": team, "project": "none", "name": "x" }), json!({ "do": "projectTemplate", "team": team, "name": "x" })] {
        assert!(w.handle(&bad, NOW).is_err(), "{bad}");
    }
    // never a view or what an issue starts from
    let t = ask(&mut w, json!({ "do": "team", "team": team }));
    assert_eq!((&t["views"], &t["issueTemplates"], &t["templates"]), (&json!([]), &json!([]), &json!([])));
}

// planned.json: a team by the version before this (f86bb34b5), a template and
// a project from it by this one; then that version made an issue. It showed the
// project and no template
#[test]
fn the_version_before_keeps_a_projects_template() {
    let v: Value = serde_json::from_str(include_str!("planned.json")).unwrap();
    let team = v["team"].as_str().unwrap();
    let changes: Vec<Change> = serde_json::from_value(v["changes"].clone()).unwrap();
    let mut w = ws(900);
    w.join(team, "", changes, NOW);
    assert_eq!(v["shown"], json!({ "views": [], "issueTemplates": [], "projects": ["Another move", "Move"] }), "what the version before showed");
    assert_eq!(templates(&mut w, team)[0]["name"], "A move");
    assert!(w.teams[0].team.issues().iter().any(|i| i.title == "Made since"));
    let again = id(ask(&mut w, json!({ "do": "newProject", "team": team, "name": "A third", "template": v["template"] })));
    assert_eq!(w.teams[0].team.issues().iter().filter(|i| i.project.as_deref() == Some(&again)).count(), 2);
}
