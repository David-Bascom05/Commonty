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

pub fn projects(action: &Value) -> Result<Value, String> {
    let mut g = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(seed());
    }
    g.as_mut().expect("seeded").handle(action, now())
}
