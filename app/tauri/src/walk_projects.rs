// The walk's Projects, made up on the real core (core/projects): david's Eng
// team with a few hundred issues, cycles and a guest's issue in triage, and a
// family's Home team with the House move project; a repository linked to Eng
// with pull requests naming its issues, a page and files to link, and an
// inbox made on this device from teammates' changes
use commonty_projects::links::{Pull, PullState};
use commonty_projects::local::{LocalAccess, LocalGit, LocalLibrary};
use commonty_projects::model::{Kind, Rung};
use commonty_projects::store::{Entity, Key, Person};
use commonty_projects::Workspace;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

static WORLD: Mutex<Option<Workspace>> = Mutex::new(None);

const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;
const REPO: &str = "a0000000000000000000000000000001";
const SPEC: &str = "page-gate-spec";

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
    // what this device holds of Git, Pages, Files and Photos
    let git = Arc::new(LocalGit::default());
    git.add_repo(REPO, "david/gate");
    git.put_pull(REPO, Pull { number: 14, title: "Refuse expired tickets".into(), text: "Fixes ENG-301".into(), branch: "eng-301-gate-refuses-expired-tickets".into(),
        base: "main".into(), state: PullState::Review, messages: vec![], checks: "passing".into() });
    git.put_pull(REPO, Pull { number: 15, title: "Speed up the board".into(), text: String::new(), branch: "board-speed".into(),
        base: "main".into(), state: PullState::Draft, messages: vec![], checks: "running".into() });
    w.git = git;
    let lib = Arc::new(LocalLibrary::default());
    lib.add(SPEC, "Gate service spec", "page");
    lib.add("file-timings", "gate-timings.csv", "file");
    lib.add("photo-hinge", "The broken hinge", "photo");
    w.library = lib;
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
    let expired = ask(&mut w, json!({ "do": "create", "team": eng, "title": "Gate refuses expired tickets", "status": "doing", "priority": 1, "assignee": "david", "project": gate, "description": "A ticket older than five minutes is refused, and the refusal says why." }))["id"].as_str().unwrap_or_default().to_string();
    // the repository linked to the team and the project, the spec to both
    ask(&mut w, json!({ "do": "link", "team": eng, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    ask(&mut w, json!({ "do": "link", "from": { "on": "project", "id": gate }, "to": { "kind": "repo", "repo": REPO } }));
    ask(&mut w, json!({ "do": "link", "from": { "on": "project", "id": gate }, "to": { "kind": "page", "page": SPEC } }));
    ask(&mut w, json!({ "do": "link", "from": { "on": "issue", "id": expired }, "to": { "kind": "page", "page": SPEC } }));
    // what this device knew before teammates' changes came in
    w.notice();
    // a guest's issue, waiting in triage
    let ti = w.teams.iter().position(|e| e.team.id == eng).unwrap_or(0);
    let gid = commonty_projects::rules::issue_id("gus", "walk-guest");
    w.teams[ti].team.write("gus-d", "gus", 0, t - DAY, vec![
        (Key::new(Entity::Issue, &gid, "created"), json!({ "nonce": "walk-guest" })),
        (Key::new(Entity::Issue, &gid, "title"), json!("The invite link says expired")),
        (Key::new(Entity::Issue, &gid, "description"), json!("It opened fine yesterday.")),
    ]);
    // teammates' changes, told to david by his own device
    let second = w.teams[ti].team.issues().into_iter().find(|i| i.number == Some(2)).map(|i| i.id).unwrap_or_default();
    w.teams[ti].team.write("ann-d", "ann", 0, t - 2 * HOUR, vec![(Key::new(Entity::Issue, &second, "assignee"), json!("david"))]);
    let cid = commonty_projects::rules::comment_id("sam", "walk-comment");
    w.teams[ti].team.write("sam-d", "sam", 0, t - 3 * HOUR, vec![(Key::new(Entity::Comment, &cid, "created"),
        json!({ "issue": expired, "text": "@david the clock on home2 is two minutes fast; that may be it.", "nonce": "walk-comment" }))]);
    // the family's move
    let mv = ask(&mut w, json!({ "do": "newProject", "team": home, "name": "House move", "start": today.add_days(-10).to_string(), "target": today.add_days(60).to_string(), "lead": "david" }))["id"].as_str().unwrap_or_default().to_string();
    ask(&mut w, json!({ "do": "milestone", "project": mv, "name": "Boxes packed", "date": today.add_days(30).to_string() }));
    ask(&mut w, json!({ "do": "postUpdate", "project": mv, "health": "atRisk", "text": "The van is booked; packing is behind." }));
    for (title, status) in [("Book the van", "done"), ("Pack the kitchen", "doing"), ("Change the address with the bank", "todo"), ("Measure the new living room", "todo")] {
        ask(&mut w, json!({ "do": "create", "team": home, "title": title, "status": status, "project": mv, "assignee": "david" }));
    }
    let hi = w.teams.iter().position(|e| e.team.id == home).unwrap_or(0);
    w.notice();
    w.teams[hi].team.write("ann-d", "ann", 0, t - 4 * HOUR, vec![(Key::new(Entity::Update, "u0000000000000000000000000000001", "update"),
        json!({ "project": mv, "health": "onTrack", "text": "Boxes are coming on Thursday." }))]);
    w.tick(t);
    w
}

pub fn projects(action: &Value) -> Result<Value, String> {
    let mut g = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(seed());
    }
    g.as_mut().expect("seeded").handle(action, now())
}
