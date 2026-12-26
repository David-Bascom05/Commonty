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
fn an_issues_milestone_is_its_projects_and_goes_with_it() {
    let mut w = ws();
    let t = team(&mut w);
    let id = |v: Value| v["id"].as_str().unwrap().to_string();
    let p = id(ask(&mut w, json!({ "do": "newProject", "team": t, "name": "House move" })));
    let q = id(ask(&mut w, json!({ "do": "newProject", "team": t, "name": "Garden" })));
    let late = id(ask(&mut w, json!({ "do": "milestone", "project": p, "name": "Moved in", "date": "2026-02-01" })));
    let first = id(ask(&mut w, json!({ "do": "milestone", "project": p, "name": "Packed", "date": "2026-01-15" })));
    let i = id(ask(&mut w, json!({ "do": "create", "team": t, "title": "Boxes", "project": p, "milestone": first })));
    let j = id(ask(&mut w, json!({ "do": "create", "team": t, "title": "Hedge", "project": q })));
    let of = |w: &mut Workspace, i: &str| ask(w, json!({ "do": "issue", "id": i }))["issue"]["milestone"].clone();
    assert_eq!(of(&mut w, &i), json!(first));
    // another project's is refused, set or dropped on, for all of them
    for a in [json!({ "do": "set", "ids": [j], "field": "milestone", "value": first }), json!({ "do": "move", "id": j, "milestone": first })] {
        assert!(w.handle(&a, NOW).is_err(), "{a}");
    }
    assert_eq!(of(&mut w, &j), Value::Null);
    // grouped: milestones by their dates, then the issues of none
    let groups = |w: &mut Workspace| {
        let l = ask(w, json!({ "do": "list", "team": t, "group": "milestone" }));
        l["groups"].as_array().unwrap().iter().map(|g| format!("{} {}", g["name"].as_str().unwrap(), g["count"])).collect::<Vec<_>>()
    };
    let k = id(ask(&mut w, json!({ "do": "create", "team": t, "title": "Keys", "project": p, "milestone": late })));
    assert_eq!(groups(&mut w), ["Packed 1", "Moved in 1", "No milestone 1"]);
    // renamed, its date taken off; a name is needed
    ask(&mut w, json!({ "do": "milestone", "project": p, "id": late, "name": "Living there", "date": "" }));
    let page = ask(&mut w, json!({ "do": "project", "id": p }));
    let m = page["milestones"].as_array().unwrap().iter().find(|m| m["id"] == json!(late)).unwrap().clone();
    assert_eq!((&m["name"], &m["date"], &m["issues"]), (&json!("Living there"), &Value::Null, &json!(1)));
    assert!(w.handle(&json!({ "do": "milestone", "project": p, "id": late, "name": " " }), NOW).is_err());
    // the issue to another project, or the milestone deleted: none; Undo
    // brings both back
    ask(&mut w, json!({ "do": "set", "ids": [i], "field": "project", "value": q }));
    assert_eq!(of(&mut w, &i), Value::Null);
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(of(&mut w, &i), json!(first));
    ask(&mut w, json!({ "do": "milestone", "project": p, "id": late, "deleted": true }));
    assert_eq!(of(&mut w, &k), Value::Null);
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(of(&mut w, &k), json!(late));
}

#[test]
fn a_teams_templates_are_kept_changed_and_deleted() {
    let mut w = ws();
    let t = team(&mut w);
    let held = |w: &mut Workspace| ask(w, json!({ "do": "team", "team": t }))["issueTemplates"].clone();
    let bug = json!({ "title": "Broken: ", "description": "What happened?", "priority": 9, "labels": ["bug"], "estimate": 2, "status": "todo" });
    let id = ask(&mut w, json!({ "do": "issueTemplate", "team": t, "name": " Bug ", "issue": bug }))["id"].clone();
    ask(&mut w, json!({ "do": "issueTemplate", "team": t, "name": "Ask", "issue": {} }));
    let l = held(&mut w);
    assert_eq!((&l[0]["name"], &l[1]["name"]), (&json!("Ask"), &json!("Bug")));
    assert_eq!((&l[1]["title"], &l[1]["priority"], &l[1]["labels"], &l[1]["estimate"]), (&json!("Broken:"), &json!(4), &json!(["bug"]), &json!(2)));
    // never a view, nor a recurring issue
    assert_eq!(ask(&mut w, json!({ "do": "home" }))["teams"][0]["views"], json!([]));
    assert_eq!(ask(&mut w, json!({ "do": "team", "team": t }))["templates"], json!([]));
    ask(&mut w, json!({ "do": "issueTemplate", "team": t, "id": id, "name": "Fault", "issue": {} }));
    assert_eq!((held(&mut w)[1]["name"].clone(), held(&mut w)[1]["title"].clone()), (json!("Fault"), json!("")));
    ask(&mut w, json!({ "do": "issueTemplate", "team": t, "id": id, "deleted": true }));
    assert_eq!(held(&mut w).as_array().unwrap().len(), 1);
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(held(&mut w).as_array().unwrap().len(), 2);
    for bad in [json!({ "do": "issueTemplate", "team": t, "name": " ", "issue": {} }), json!({ "do": "issueTemplate", "team": t, "name": "x", "issue": 3 })] {
        assert!(w.handle(&bad, NOW).is_err(), "{bad}");
    }
}

#[test]
fn favourites_are_the_persons_own_and_go_with_what_they_name() {
    let mut w = ws();
    let t = team(&mut w);
    let id = |v: Value| v["id"].as_str().unwrap().to_string();
    let issue = id(ask(&mut w, json!({ "do": "create", "team": t, "title": "Boxes" })));
    let project = id(ask(&mut w, json!({ "do": "newProject", "team": t, "name": "House move" })));
    let view = id(ask(&mut w, json!({ "do": "saveView", "team": t, "name": "Mine", "filter": "", "group": "status", "order": "manual", "layout": "list" })));
    let names = |w: &mut Workspace| ask(w, json!({ "do": "home" }))["favourites"].as_array().unwrap().iter().map(|f| format!("{} {}", f["kind"].as_str().unwrap(), f["name"].as_str().unwrap())).collect::<Vec<_>>();
    for x in [&project, &issue, &view] {
        ask(&mut w, json!({ "do": "favourite", "id": x, "on": true }));
    }
    assert_eq!(names(&mut w), ["issue HOME-1 Boxes", "project House move", "view Mine"]);
    assert!(w.handle(&json!({ "do": "favourite", "id": "nothing", "on": true }), NOW).is_err());
    // nobody is told more of the project for it
    let page = ask(&mut w, json!({ "do": "projectLinks", "id": project }));
    assert_eq!(page["subscribed"], json!(false), "{page}");
    ask(&mut w, json!({ "do": "delete", "ids": [issue] }));
    assert_eq!(names(&mut w), ["project House move", "view Mine"]);
    ask(&mut w, json!({ "do": "favourite", "id": project, "on": false }));
    assert_eq!(names(&mut w), ["view Mine"]);
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(names(&mut w), ["project House move", "view Mine"]);
}

#[test]
fn an_initiative_holds_projects_of_every_team() {
    let mut w = ws();
    let id = |v: Value| v["id"].as_str().unwrap().to_string();
    let home = team(&mut w);
    let work = id(ask(&mut w, json!({ "do": "newTeam", "name": "Work", "prefix": "wk" })));
    let goal = id(ask(&mut w, json!({ "do": "initiative", "team": home, "name": "Settle in", "description": "By summer", "target": "2026-06-01" })));
    let (p, q) = (id(ask(&mut w, json!({ "do": "newProject", "team": home, "name": "Move" }))), id(ask(&mut w, json!({ "do": "newProject", "team": work, "name": "New desk" }))));
    for x in [&p, &q] {
        ask(&mut w, json!({ "do": "setProject", "id": x, "field": "initiative", "value": goal }));
    }
    let at = |w: &mut Workspace| {
        let r = ask(w, json!({ "do": "roadmap" }));
        let l = |k: &str, f: &str| r[k].as_array().unwrap().iter().map(|x| x[f].as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
        (l("initiatives", "name"), l("projects", "initiative"))
    };
    assert_eq!(at(&mut w), (vec!["Settle in".into()], vec![goal.clone(), goal.clone()]));
    ask(&mut w, json!({ "do": "initiative", "team": home, "id": goal, "name": "At home" }));
    ask(&mut w, json!({ "do": "setProject", "id": q, "field": "initiative", "value": "" }));
    assert_eq!(at(&mut w), (vec!["At home".into()], vec![goal.clone(), String::new()]));
    assert_eq!(ask(&mut w, json!({ "do": "home" }))["teams"][0]["views"], json!([]), "never a view");
    // deleted: the project stays, and Undo brings it back with its projects
    ask(&mut w, json!({ "do": "initiative", "team": home, "id": goal, "deleted": true }));
    assert_eq!(at(&mut w).0.len(), 0);
    assert_eq!(at(&mut w).1.len(), 2);
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(at(&mut w), (vec!["At home".into()], vec![goal.clone(), String::new()]));
    for bad in [json!({ "do": "initiative", "team": home, "name": " " }), json!({ "do": "setProject", "id": p, "field": "initiative", "value": "nothing" })] {
        assert!(w.handle(&bad, NOW).is_err(), "{bad}");
    }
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
    // what one says of how it goes: under way, done, and who has what
    let now = cycles.iter().find(|c| c["current"] == true).unwrap()["id"].clone();
    for (title, status, who) in [("One", "done", Some("dana")), ("Two", "doing", Some("dana")), ("Three", "todo", None)] {
        ask(&mut w, json!({ "do": "create", "team": t, "title": title, "status": status, "cycle": now, "assignee": who }));
    }
    let c = ask(&mut w, json!({ "do": "cycles", "team": t }));
    let c = c["cycles"].as_array().unwrap().iter().find(|c| c["id"] == now).unwrap().clone();
    assert_eq!((&c["issues"], &c["started"], &c["done"]), (&json!(3), &json!(1), &json!(1)));
    assert_eq!(c["people"], json!([["dana", 1, 2], [null, 0, 1]]));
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

#[test]
fn a_select_fields_options_are_the_boards_columns() {
    let mut w = ws();
    let t = team(&mut w);
    let room = ask(&mut w, json!({ "do": "addField", "team": t, "name": "Room", "kind": "select", "options": ["Hall", "Kitchen"] }))["id"].as_str().unwrap().to_string();
    let a = ask(&mut w, json!({ "do": "create", "team": t, "title": "Paint it" }))["id"].as_str().unwrap().to_string();
    let columns = |w: &mut Workspace| -> Vec<(String, String, bool)> {
        let b = ask(w, json!({ "do": "list", "team": t, "layout": "board", "group": format!("field:{room}") }));
        b["board"]["columns"].as_array().unwrap().iter().map(|c| (c["name"].as_str().unwrap_or_default().to_string(), c["key"].as_str().unwrap_or_default().to_string(), c["rows"].to_string().contains(&a))).collect()
    };
    let has = |l: &[(String, String, bool)], name: &str| l.iter().find(|c| c.0 == name).map(|c| c.2);
    let first = columns(&mut w);
    assert_eq!((has(&first, "Hall"), has(&first, "Kitchen")), (Some(false), Some(false)), "an option with no issue still has its column: {first:?}");
    assert!(first.iter().any(|c| c.1.is_empty() && c.2), "{first:?}");
    // a card dropped in a column sends the column's key
    let kitchen = first.iter().find(|c| c.0 == "Kitchen").unwrap().1.clone();
    ask(&mut w, json!({ "do": "setCustom", "ids": [a], "field": room, "value": kitchen }));
    assert_eq!(has(&columns(&mut w), "Kitchen"), Some(true));
}

#[test]
fn a_view_is_the_persons_own_until_shared() {
    let mut w = ws();
    let t = team(&mut w);
    let views = |w: &mut Workspace| ask(w, json!({ "do": "home" }))["teams"][0]["views"].as_array().unwrap().clone();
    let mut v = json!({ "do": "saveView", "team": t, "name": "Mine", "filter": "is:open", "layout": "list", "hide": ["due", "nonsense", "project"], "mine": true });
    let id = ask(&mut w, v.clone())["id"].as_str().unwrap().to_string();
    assert!(w.teams[0].team.views().is_empty(), "the team is not told of it");
    let own = views(&mut w);
    assert_eq!((own.len(), &own[0]["mine"], &own[0]["hide"]), (1, &json!(true), &json!(["due", "project"])));
    // shared: the same view, the team's now, there once
    v["id"] = json!(id);
    v["mine"] = json!(false);
    ask(&mut w, v);
    let shared = views(&mut w);
    assert_eq!((shared.len(), &shared[0]["id"], shared[0].get("mine")), (1, &json!(id), None));
    assert_eq!(w.teams[0].team.views().len(), 1);
    ask(&mut w, json!({ "do": "deleteView", "team": t, "id": id }));
    assert!(views(&mut w).is_empty(), "shared, then deleted: gone for the team");
    // one of their own deleted
    let own = ask(&mut w, json!({ "do": "saveView", "team": t, "name": "Other", "mine": true }))["id"].clone();
    assert_eq!(views(&mut w).len(), 1);
    ask(&mut w, json!({ "do": "deleteView", "team": t, "id": own }));
    assert!(views(&mut w).is_empty());
}

#[test]
fn a_recurring_issue_is_listed_and_stopped() {
    let mut w = ws();
    let t = team(&mut w);
    let mut tpl = json!({ "id": "", "title": "Water the plants", "repeat": { "every": "weeks", "weeks": 1, "weekday": 0 }, "from": "2025-12-20", "status": null, "assignee": null, "labels": [], "stopped": false });
    let id = ask(&mut w, json!({ "do": "template", "team": t, "template": tpl }))["id"].clone();
    let listed = |w: &mut Workspace| ask(w, json!({ "do": "team", "team": t }))["templates"].clone();
    assert_eq!((&listed(&mut w)[0]["id"], &listed(&mut w)[0]["title"]), (&id, &json!("Water the plants")));
    tpl["stopped"] = json!(true);
    ask(&mut w, json!({ "do": "template", "team": t, "id": id, "template": tpl }));
    assert_eq!(listed(&mut w)[0]["stopped"], true);
    let before = ask(&mut w, json!({ "do": "list", "team": t }))["count"].clone();
    w.handle(&json!({ "do": "home" }), NOW + 30 * 86_400).unwrap();
    assert_eq!(ask(&mut w, json!({ "do": "list", "team": t }))["count"], before, "none made after it was stopped");
}

#[test]
fn several_issues_dragged_together_land_in_their_order_and_undo_as_one() {
    let mut w = ws();
    let t = team(&mut w);
    let made = |w: &mut Workspace, title: &str| ask(w, json!({ "do": "create", "team": t, "title": title, "status": "todo" }))["id"].as_str().unwrap().to_string();
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|x| made(&mut w, x));
    let rows = |w: &mut Workspace, status: &str| {
        let l = ask(w, json!({ "do": "list", "team": t, "group": "status", "order": "manual" }));
        let g = l["groups"].as_array().unwrap().iter().find(|g| g["key"] == status).unwrap()["rows"].clone();
        g.as_array().unwrap().iter().map(|r| r[0].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let was = rows(&mut w, "todo");
    assert_eq!(was.len(), 4);
    let [first, second, third, last] = [0, 1, 2, 3].map(|i| was[i].clone());
    // the last and the first, in between the other two
    ask(&mut w, json!({ "do": "move", "ids": [last, first], "after": second, "before": third }));
    let now = vec![second.clone(), last.clone(), first.clone(), third.clone()];
    assert_eq!(rows(&mut w, "todo"), now);
    // to another group with nothing in it: its value, and the order they had
    let blue = json!({ "do": "move", "ids": [second, first], "status": "doing", "priority": 1 });
    ask(&mut w, blue);
    assert_eq!(rows(&mut w, "doing"), [second.clone(), first.clone()]);
    assert_eq!(rows(&mut w, "todo"), [last.clone(), third.clone()]);
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(rows(&mut w, "todo"), now, "status, priority and both issues in one step");
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(rows(&mut w, "todo"), was);
    // refused whole
    assert!(w.handle(&json!({ "do": "move", "ids": [a, b], "after": c, "before": d, "status": "nope" }), NOW).is_err());
    assert_eq!(rows(&mut w, "todo"), was);
    let other = ask(&mut w, json!({ "do": "newTeam", "name": "Work", "prefix": "WRK" }))["id"].clone();
    let far = ask(&mut w, json!({ "do": "create", "team": other, "title": "Far" }))["id"].clone();
    assert!(w.handle(&json!({ "do": "move", "ids": [a, far], "status": "done" }), NOW).is_err());
    assert_eq!(rows(&mut w, "todo"), was);
}

#[test]
fn a_project_keeps_a_summary_and_web_pages() {
    let mut w = ws();
    let t = team(&mut w);
    let id = |v: Value| v["id"].as_str().unwrap().to_string();
    let p = id(ask(&mut w, json!({ "do": "newProject", "team": t, "name": "House move" })));
    ask(&mut w, json!({ "do": "setProject", "id": p, "field": "summary", "value": " Out by spring " }));
    assert!(w.handle(&json!({ "do": "setProject", "id": p, "field": "summary", "value": "x".repeat(301) }), NOW).is_err());
    let page = p.clone();
    let web = move |w: &mut Workspace| -> Vec<String> {
        ask(w, json!({ "do": "projectLinks", "id": page }))["links"].as_array().unwrap().iter().map(|l| format!("{} {} {}", l["kind"].as_str().unwrap(), l["title"].as_str().unwrap(), l["url"].as_str().unwrap())).collect()
    };
    let plan = id(ask(&mut w, json!({ "do": "resource", "project": p, "title": "Floor plan", "url": "https://example.com/plan" })));
    ask(&mut w, json!({ "do": "resource", "project": p, "id": plan, "title": "The plan", "url": "https://example.com/plan" }));
    assert_eq!(web(&mut w), ["web The plan https://example.com/plan"]);
    // nothing but a web page, and only a link that is there is changed
    for bad in ["javascript:alert(1)", "example.com", "https://a b", ""] {
        assert!(w.handle(&json!({ "do": "resource", "project": p, "url": bad }), NOW).is_err(), "{bad}");
    }
    assert!(w.handle(&json!({ "do": "resource", "project": p, "id": "other", "url": "https://example.com" }), NOW).is_err());
    ask(&mut w, json!({ "do": "resource", "project": p, "id": plan, "deleted": true }));
    assert!(web(&mut w).is_empty());
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(web(&mut w).len(), 1);
    assert_eq!(ask(&mut w, json!({ "do": "project", "id": p }))["project"]["summary"], "Out by spring");
}

#[test]
fn my_issues_are_those_assigned_created_and_subscribed_to_over_every_team() {
    let mut w = ws();
    let a = team(&mut w);
    let b = ask(&mut w, json!({ "do": "newTeam", "name": "Garden", "prefix": "GRD" }))["id"].as_str().unwrap().to_string();
    let mut ids = vec![];
    for t in [&a, &b] {
        ids.push(ask(&mut w, json!({ "do": "create", "team": t, "title": "Made", "status": "todo" }))["id"].as_str().unwrap().to_string());
    }
    w.notice(); // as each tick of the app does
    let list = |w: &mut Workspace, scope: &str| ask(w, json!({ "do": "list", "scope": scope, "group": "status", "layout": "list" }));
    assert_eq!((&list(&mut w, "mine")["count"], &list(&mut w, "created")["count"], &list(&mut w, "subscribed")["count"]), (&json!(0), &json!(2), &json!(2)));
    // the teams' groups of one name are one
    let made = list(&mut w, "created");
    let todo: Vec<&Value> = made["groups"].as_array().unwrap().iter().filter(|g| g["name"] == "Todo").collect();
    assert_eq!((todo.len(), &todo[0]["count"], todo[0]["rows"].as_array().unwrap().len()), (1, &json!(2), 2));
    ask(&mut w, json!({ "do": "subscribe", "issue": ids[0], "on": false }));
    assert_eq!(list(&mut w, "subscribed")["count"], 1);
    ask(&mut w, json!({ "do": "set", "ids": [ids[1]], "field": "status", "value": "done" }));
    assert_eq!((&list(&mut w, "created")["count"], &list(&mut w, "subscribed")["count"]), (&json!(1), &json!(0)), "closed ones are not listed");
}

#[test]
fn a_list_says_what_an_open_issue_blocks() {
    let mut w = ws();
    let t = team(&mut w);
    let mut make = |title: &str| ask(&mut w, json!({ "do": "create", "team": t, "title": title, "status": "todo" }))["id"].as_str().unwrap().to_string();
    let (a, b) = (make("Buy paint"), make("Paint"));
    ask(&mut w, json!({ "do": "relate", "from": a, "to": b, "kind": "blocks" }));
    let blocked = |w: &mut Workspace| {
        let rows = ask(w, json!({ "do": "list", "team": t, "scope": "", "layout": "list" }))["rows"].clone();
        (rows[&a]["blocked"].clone(), rows[&b]["blocked"].clone())
    };
    assert_eq!(blocked(&mut w), (json!(false), json!(true)));
    ask(&mut w, json!({ "do": "set", "ids": [a], "field": "status", "value": "done" }));
    assert_eq!(blocked(&mut w), (json!(false), json!(false)), "what is done blocks nothing");
}

#[test]
fn a_teams_issues_in_parts() {
    let mut w = ws();
    let t = team(&mut w);
    let ids: Vec<String> = ["backlog", "todo", "doing", "done"]
        .iter()
        .map(|st| {
            let i = ask(&mut w, json!({ "do": "create", "team": t, "title": st, "status": st }));
            i["id"].as_str().unwrap().to_string()
        })
        .collect();
    let mut part = |scope: &str| -> Vec<String> {
        let l = ask(&mut w, json!({ "do": "list", "team": t, "scope": scope }));
        ids.iter().filter(|i| l["rows"].get(i.as_str()).is_some()).cloned().collect()
    };
    assert_eq!(part(""), ids);
    assert_eq!(part("backlog"), ids[..1]);
    assert_eq!(part("planned"), ids[1..3], "to do and under way");
    assert_eq!(part("active"), ids[..3], "all that is open");
}

#[test]
fn a_teams_own_statuses_and_labels() {
    let mut w = ws();
    let t = team(&mut w);
    let mut set = |a: Value| -> Result<Value, String> {
        let mut a = a;
        a["do"] = json!("setTeam");
        a["team"] = json!(t);
        w.handle(&a, NOW)
    };
    let names = |m: &Value| -> Vec<String> { m["statuses"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().to_string()).collect() };
    // one more, last of its kind, then before the others
    let m = set(json!({ "field": "addStatus", "value": "Waiting", "kind": "started" })).unwrap();
    assert_eq!(names(&m), ["Triage", "Backlog", "Todo", "In progress", "In review", "Waiting", "Done", "Cancelled"]);
    let id = m["statuses"][5]["id"].as_str().unwrap().to_string();
    set(json!({ "field": "statusMove", "status": id, "value": -1 })).unwrap();
    let m = set(json!({ "field": "statusMove", "status": id, "value": -1 })).unwrap();
    assert_eq!(names(&m)[3..6], ["Waiting", "In progress", "In review"]);
    assert_eq!(names(&set(json!({ "field": "statusMove", "status": id, "value": -1 })).unwrap()), names(&m), "the first goes no further");
    assert_eq!(names(&set(json!({ "field": "statusMove", "status": id, "value": 1 })).unwrap())[3..6], ["In progress", "Waiting", "In review"]);
    assert_eq!(names(&set(json!({ "field": "statusName", "status": id, "value": " On hold " })).unwrap())[4], "On hold");
    assert!(set(json!({ "field": "statusName", "status": id, "value": " " })).is_err());
    assert!(set(json!({ "field": "statusName", "status": "none", "value": "x" })).is_err());
    assert!(set(json!({ "field": "addStatus", "value": "x", "kind": "triage" })).is_err());
    assert!(set(json!({ "field": "removeStatus", "value": "todo" })).is_err(), "the last of its kind stays");
    // a label's name and colour
    let m = set(json!({ "field": "labelColor", "label": "bug", "value": "#0F766E" })).unwrap();
    assert!(m["labels"].as_array().unwrap().iter().any(|l| l["id"] == "bug" && l["color"] == "#0F766E"));
    let m = set(json!({ "field": "labelName", "label": "bug", "value": "Fault" })).unwrap();
    assert!(m["labels"].as_array().unwrap().iter().any(|l| l["id"] == "bug" && l["name"] == "Fault"));
    assert!(set(json!({ "field": "labelColor", "label": "bug", "value": "red" })).is_err());
    // taken away, its issues are under the first of its kind; undone, back
    let i = ask(&mut w, json!({ "do": "create", "team": t, "title": "Call", "status": id }))["id"].clone();
    let status = |w: &mut Workspace| ask(w, json!({ "do": "issue", "id": i }))["issue"]["status"].clone();
    ask(&mut w, json!({ "do": "setTeam", "team": t, "field": "removeStatus", "value": id }));
    assert_eq!(status(&mut w), "doing");
    let l = ask(&mut w, json!({ "do": "list", "team": t, "scope": "", "group": "status" }));
    assert_eq!(l["groups"].as_array().unwrap().iter().map(|g| g["rows"].as_array().unwrap().len()).sum::<usize>(), 1);
    ask(&mut w, json!({ "do": "undo" }));
    assert_eq!(status(&mut w), json!(id));
    // one just made, taken back
    ask(&mut w, json!({ "do": "setTeam", "team": t, "field": "addStatus", "value": "Later", "kind": "backlog" }));
    ask(&mut w, json!({ "do": "undo" }));
    let m = ask(&mut w, json!({ "do": "team", "team": t }));
    assert!(!names(&m).iter().any(|n| n == "Later" || n.is_empty()));
}
