// The walk's Projects, made up on the real core (core/projects): david's Eng
// team with a few hundred issues, cycles and a guest's issue in triage, and a
// family's Home team with the House move project
use commonty_projects::local::LocalAccess;
use commonty_projects::model::{Kind, Rung};
use commonty_projects::store::{Entity, Key, Person};
use commonty_projects::Workspace;
use serde_json::{json, Value};
use std::sync::Mutex;

static WORLD: Mutex<Option<Workspace>> = Mutex::new(None);

const DAY: i64 = 86_400;

fn now() -> i64 {
    crate::projects::now()
}

fn seed() -> Workspace {
    let p = |a: &str, n: &str, kind, rung| (Person { account: a.into(), name: n.into(), kind }, rung);
    let access = LocalAccess::with(vec![
        p("david", "David", Kind::Person, Rung::Owner),
        p("ann", "Ann Li", Kind::Person, Rung::Write),
        p("sam", "Sam Ortiz", Kind::Person, Rung::Write),
        p("gus", "Gus", Kind::Guest, Rung::Comment),
    ]);
    access.add_device("david", "walk-device");
    let mut n = 0u64;
    let mut w = commonty_projects::in_memory_with("david", "walk-device", access, Box::new(move || {
        n += 1;
        format!("{n:032x}")
    }));
    let t = now();
    let ask = |w: &mut Workspace, a: Value| w.handle(&a, t).expect("the walk's world");
    let eng = ask(&mut w, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" }))["id"].as_str().unwrap_or_default().to_string();
    let home = ask(&mut w, json!({ "do": "newTeam", "name": "Home", "prefix": "HOME" }))["id"].as_str().unwrap_or_default().to_string();
    // two-week cycles, the first four weeks ago on a Monday
    let today = commonty_projects::date::Date::from_unix(t);
    let monday = today.add_days(-(today.weekday() as i32) - 28);
    ask(&mut w, json!({ "do": "setTeam", "team": eng, "field": "estimates", "value": "points" }));
    ask(&mut w, json!({ "do": "setTeam", "team": eng, "field": "cycleStart", "value": monday.to_string() }));
    ask(&mut w, json!({ "do": "setTeam", "team": eng, "field": "cycleWeeks", "value": 2 }));
    let meta = ask(&mut w, json!({ "do": "team", "team": eng }));
    let cycles: Vec<String> = meta["cycles"].as_array().into_iter().flatten().filter_map(|c| c["id"].as_str().map(String::from)).collect();
    let gate = ask(&mut w, json!({ "do": "newProject", "team": eng, "name": "Gate service", "start": today.add_days(-20).to_string(), "target": today.add_days(40).to_string(), "lead": "ann" }))["id"].as_str().unwrap_or_default().to_string();
    let words = ["Fix", "Speed up", "Draw", "Check", "Move", "Name", "Test", "Seal", "Sync", "Show"];
    let things = ["the gate", "the board", "number blocks", "the triage list", "cycle rollover", "labels", "the filter bar", "sub-issues", "the roadmap", "comments"];
    let statuses = ["backlog", "todo", "todo", "doing", "review", "done", "done"];
    let who = [Some("david"), Some("ann"), Some("sam"), None];
    for i in 0..300u64 {
        let title = format!("{} {}", words[(i % 10) as usize], things[((i / 10) % 10) as usize]);
        let mut a = json!({ "do": "create", "team": eng, "title": title, "status": statuses[(i % 7) as usize], "priority": i % 5 });
        if let Some(x) = who[(i % 4) as usize] {
            a["assignee"] = json!(x);
        }
        if i % 3 == 0 {
            a["labels"] = json!(["bug"]);
        } else if i % 3 == 1 {
            a["labels"] = json!(["feature"]);
        }
        if let Some(c) = cycles.get((i % 3) as usize) {
            if i % 2 == 0 {
                a["cycle"] = json!(c);
            }
        }
        if i % 4 == 0 {
            a["estimate"] = json!([1, 2, 3, 5, 8][(i % 5) as usize]);
        }
        if i < 12 {
            a["project"] = json!(gate);
        }
        ask(&mut w, a);
    }
    ask(&mut w, json!({ "do": "create", "team": eng, "title": "Gate refuses expired tickets", "status": "doing", "priority": 1, "assignee": "david", "project": gate, "description": "A ticket older than five minutes is refused, and the refusal says why." }));
    // a guest's issue, waiting in triage
    let ti = w.teams.iter().position(|e| e.team.id == eng).unwrap_or(0);
    let gid = commonty_projects::rules::issue_id("gus", "walk-guest");
    w.teams[ti].team.write("gus-d", "gus", 0, t - DAY, vec![
        (Key::new(Entity::Issue, &gid, "created"), json!({ "nonce": "walk-guest" })),
        (Key::new(Entity::Issue, &gid, "title"), json!("The invite link says expired")),
        (Key::new(Entity::Issue, &gid, "description"), json!("It opened fine yesterday.")),
    ]);
    // the family's move
    let mv = ask(&mut w, json!({ "do": "newProject", "team": home, "name": "House move", "start": today.add_days(-10).to_string(), "target": today.add_days(60).to_string(), "lead": "david" }))["id"].as_str().unwrap_or_default().to_string();
    ask(&mut w, json!({ "do": "milestone", "project": mv, "name": "Boxes packed", "date": today.add_days(30).to_string() }));
    ask(&mut w, json!({ "do": "postUpdate", "project": mv, "health": "atRisk", "text": "The van is booked; packing is behind." }));
    for (title, status) in [("Book the van", "done"), ("Pack the kitchen", "doing"), ("Change the address with the bank", "todo"), ("Measure the new living room", "todo")] {
        ask(&mut w, json!({ "do": "create", "team": home, "title": title, "status": status, "project": mv, "assignee": "david" }));
    }
    w
}

// The extras, added by the walk once the core's screens are walked: the
// Gate service project with its Gantt chart (a chain of follows, sub-issues
// a parent spans, a manual issue that starts too early), hours logged,
// rates, a cost and a budget (david holds Eng's Money grant), custom fields,
// people's capacity and the workload view
fn extras(w: &mut Workspace) {
    let t = now();
    let ask = |w: &mut Workspace, a: Value| w.handle(&a, t).expect("the walk's extras");
    let today = commonty_projects::date::Date::from_unix(t);
    let home = ask(w, json!({ "do": "home" }));
    let eng = home["teams"][0]["id"].as_str().unwrap_or_default().to_string();
    let meta = ask(w, json!({ "do": "team", "team": eng }));
    let gate = meta["projects"].as_array().into_iter().flatten().find(|p| p["name"] == "Gate service").and_then(|p| p["id"].as_str()).unwrap_or_default().to_string();
    ask(w, json!({ "do": "setExtras", "project": gate, "extras": { "gantt": true, "time": true, "costs": true } }));
    let list = ask(w, json!({ "do": "list", "team": eng, "scope": format!("project:{gate}"), "order": "number", "group": "none" }));
    let mut ids: Vec<(u64, String)> = list["rows"].as_object().into_iter().flatten().map(|(id, r)| (r["key"].as_str().unwrap_or("").rsplit('-').next().and_then(|n| n.parse().ok()).unwrap_or(0), id.clone())).collect();
    ids.sort();
    let ids: Vec<String> = ids.into_iter().map(|x| x.1).collect();
    let monday = today.add_days(-(today.weekday() as i32) - 14);
    if let Some(first) = ids.first() {
        ask(w, json!({ "do": "schedule", "id": first, "notBefore": monday.to_string(), "duration": 3 }));
    }
    for k in 1..ids.len().min(9) {
        ask(w, json!({ "do": "schedule", "id": ids[k], "duration": 2 + k % 3 }));
        ask(w, json!({ "do": "relate", "kind": "follows", "from": ids[k], "to": ids[k - 1], "lag": if k == 4 { 1 } else { 0 } }));
    }
    if ids.len() >= 12 {
        // two sub-issues their parent spans, and a manual issue too early
        for k in [9, 10] {
            ask(w, json!({ "do": "set", "ids": [ids[k]], "field": "parent", "value": ids[8] }));
            ask(w, json!({ "do": "schedule", "id": ids[k], "notBefore": monday.add_days(21 + k as i32).to_string(), "duration": 2 }));
        }
        ask(w, json!({ "do": "schedule", "id": ids[11], "mode": "manual" }));
        ask(w, json!({ "do": "schedule", "id": ids[11], "start": monday.add_days(7).to_string(), "finish": monday.add_days(9).to_string() }));
        ask(w, json!({ "do": "relate", "kind": "follows", "from": ids[11], "to": ids[5] }));
    }
    for (k, id) in ids.iter().take(6).enumerate() {
        for d in 0..3_i32 {
            ask(w, json!({ "do": "logTime", "issue": id, "hours": 1.5 + (k as i32 + d) as f64 % 3.0, "date": monday.add_days(d * 2 + k as i32).to_string(), "note": (["Read the logs", "Wrote the test", "Review"][d as usize]) }));
        }
        if k % 2 == 0 {
            ask(w, json!({ "do": "logTime", "issue": id, "person": "ann", "hours": 2, "date": monday.add_days(k as i32 + 1).to_string(), "note": "Pairing" }));
        }
    }
    let year = monday.add_days(-200).to_string();
    ask(w, json!({ "do": "setRate", "team": eng, "person": "david", "from": year, "perHour": 85 }));
    ask(w, json!({ "do": "setRate", "team": eng, "person": "ann", "from": year, "perHour": 70 }));
    ask(w, json!({ "do": "addCost", "team": eng, "project": gate, "amount": 240, "what": "Test devices" }));
    ask(w, json!({ "do": "setBudget", "team": eng, "project": gate, "hours": 120, "labour": 9000, "other": 600 }));
    ask(w, json!({ "do": "addField", "team": eng, "name": "Area", "kind": "select", "options": ["Gate", "App", "Docs"] }));
    ask(w, json!({ "do": "addField", "team": eng, "name": "Customer", "kind": "text" }));
    ask(w, json!({ "do": "setCalendar", "team": eng, "workload": true }));
    for (p, h) in [("david", 32), ("ann", 40), ("sam", 24)] {
        ask(w, json!({ "do": "setCapacity", "team": eng, "person": p, "hours": h, "daysOff": [] }));
    }
}

pub fn projects(action: &Value) -> Result<Value, String> {
    let mut g = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(seed());
    }
    let w = g.as_mut().expect("seeded");
    match action["do"].as_str() {
        Some("walkExtras") => {
            extras(w);
            Ok(json!({}))
        }
        // the walk saves nowhere: it says what would be saved
        Some("save") => {
            let ans = w.handle(&action["action"], now())?;
            let (name, bytes) = crate::projects::file_of(&ans)?;
            Ok(json!({ "saved": true, "name": name, "bytes": bytes.len() }))
        }
        Some("importApi") => Err("reading another service needs the network".into()),
        _ => w.handle(action, now()),
    }
}
