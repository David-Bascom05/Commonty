// The walk's Projects, made up on the real core (core/projects): david's Eng
// team with a few hundred issues, cycles and a guest's issue in triage, and a
// family's Home team with the House move project; a repository linked to Eng
// with pull requests naming its issues, a page and files to link, and an
// inbox made on this device from teammates' changes
use commonty_projects::links::{Pull, PullState};
use commonty_projects::local::{LocalAccess, LocalGit, LocalLibrary};
use commonty_projects::model::{Kind, Rung};
use commonty_projects::store::{Access, Entity, Key, MemoryLog, Person};
use commonty_projects::Workspace;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

static WORLD: Mutex<Option<Workspace>> = Mutex::new(None);
// a person who has no team yet, while the walk says so (`projectsEmpty`), and
// another on a device of their own (`projectsAs`: whose window it is)
static FIRST: Mutex<Option<Two>> = Mutex::new(None);

struct Two {
    people: [(&'static str, Workspace); 2],
    at: usize,
}

/// A team's people are those of its space, as its record says now
struct Family(String);

impl Access for Family {
    fn rung(&self, account: &str, _: u64) -> Rung {
        let role = crate::walk_org::people_of(&self.0).into_iter().find(|p| p.0 == account).map(|p| p.2);
        match role.as_deref() {
            Some("owner") => Rung::Owner,
            Some("admin") => Rung::Manage,
            Some("member") => Rung::Write,
            Some(_) => Rung::Read,
            None => Rung::None,
        }
    }
    fn kind(&self, _: &str) -> Kind {
        Kind::Person
    }
    fn people(&self) -> Vec<Person> {
        crate::walk_org::people_of(&self.0).into_iter().map(|(account, name, _)| Person { account, name, kind: Kind::Person }).collect()
    }
    fn position(&self) -> u64 {
        crate::walk_org::people_of(&self.0).len() as u64
    }
    fn holds(&self, account: &str, device: &str) -> bool {
        crate::walk_org::people_of(&self.0).iter().any(|p| p.0 == account && device == format!("{}-device", p.1))
    }
}

// `name`'s key in the space, and its people
fn seat(space: &str, name: &str) -> Option<(String, Arc<dyn Access>)> {
    let key = crate::walk_org::people_of(space).into_iter().find(|p| p.1 == name)?.0;
    Some((key, Arc::new(Family(space.into()))))
}

fn someone(name: &'static str, tag: u64) -> (&'static str, Workspace) {
    let device = format!("{name}-device");
    let access = LocalAccess::with(vec![(Person { account: name.into(), name: name.into(), kind: Kind::Person }, Rung::Owner)]);
    access.add_device(name, &device);
    let mut n = tag << 32;
    let mut w = commonty_projects::in_memory_with(name, &device, access, Box::new(move || {
        n += 1;
        format!("{n:032x}")
    }));
    w.in_space = Box::new(move |space| seat(space, name));
    (name, w)
}

impl Two {
    // what one wrote in a team of a space is brought to the other, while the
    // space's record has them in it
    fn carry(&mut self, t: i64) {
        for (from, to) in [(0, 1), (1, 0)] {
            let held: Vec<_> = self.people[from].1.teams.iter().filter(|e| !e.space.is_empty()).map(|e| (e.team.id.clone(), e.space.clone(), e.team.changes().to_vec())).collect();
            let (name, w) = &mut self.people[to];
            for (team, space, changes) in held {
                let Some((me, people)) = seat(&space, name) else { continue };
                if !w.teams.iter().any(|e| e.team.id == team) {
                    w.open_team_as(&team, &space, &me, people, Box::new(MemoryLog::default()), t);
                }
                w.receive(&team, changes, t).expect("a team just opened");
            }
        }
    }
}

pub fn set(value: &Value) {
    if let Some(on) = value["projectsEmpty"].as_bool() {
        *FIRST.lock().unwrap_or_else(|e| e.into_inner()) = on.then(|| Two { people: [someone("david", 1), someone("sam", 2)], at: 0 });
    }
    if let (Some(name), Some(two)) = (value["projectsAs"].as_str(), FIRST.lock().unwrap_or_else(|e| e.into_inner()).as_mut()) {
        two.at = two.people.iter().position(|p| p.0 == name).expect("one of the two");
    }
}

const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;
const REPO: &str = "a0000000000000000000000000000001";
const SPEC: &str = "page-gate-spec";

fn now() -> i64 {
    commonty_app_projects::now()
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
    // a picture in a text is there as it was given (the app keeps it by app/projects/src/pictures.rs)
    static PICTURE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let mut picture = PICTURE.lock().unwrap_or_else(|e| e.into_inner());
    match action["do"].as_str() {
        Some("picture") => {
            *picture = action["base64"].as_str().unwrap_or_default().into();
            return Ok(json!({ "url": ".commonty/projects/walk/f/1" }));
        }
        Some("pictureShow") => return Ok(json!({ "mime": "image/png", "base64": *picture })),
        // every team here is in its maker's list
        Some("aside") => return Ok(json!({ "teams": [] })),
        _ => drop(picture),
    }
    if let Some(two) = FIRST.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        two.carry(now());
        let done = two.people[two.at].1.handle(action, now());
        two.carry(now());
        return done;
    }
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
        // the walk opens no browser
        Some("openSite") => Ok(json!({ "ok": true })),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_team_shared_with_a_family_is_the_second_persons_too() {
        let _one = crate::walk_org::ONE.lock().unwrap_or_else(|e| e.into_inner());
        let say = |v: Value| {
            set(&v);
            crate::walk_org::set(&v);
        };
        let ask = |a: Value| projects(&a).unwrap_or_else(|e| panic!("{a}: {e}"));
        let org = |a: Value| crate::walk_org::org(a.clone(), false).unwrap_or_else(|e| panic!("{a}: {e}"));
        say(json!({ "projectsEmpty": true, "orgNone": true }));
        assert_eq!(org(json!({ "do": "list" })), json!([]));
        let own = ask(json!({ "do": "newTeam", "name": "House", "prefix": "HOU" }))["id"].clone();
        ask(json!({ "do": "create", "team": own, "title": "Bleed the radiators" }));
        let family = org(json!({ "do": "found", "name": "lakehouse", "kind": "family" }))["id"].clone();
        org(json!({ "do": "add", "id": family, "username": "sam", "role": "member" }));
        let team = ask(json!({ "do": "moveTeam", "team": own, "space": family }))["id"].clone();
        let people = ask(json!({ "do": "team", "team": team }))["people"].clone();
        assert_eq!(people.as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), ["david", "sam"]);
        say(json!({ "projectsAs": "sam" }));
        let rows = ask(json!({ "do": "list", "team": team }))["rows"].clone();
        let (id, issue) = rows.as_object().unwrap().iter().next().unwrap();
        assert_eq!(issue["title"], "Bleed the radiators");
        ask(json!({ "do": "comment", "id": id, "text": "I have the key." }));
        say(json!({ "projectsAs": "david" }));
        assert!(ask(json!({ "do": "issue", "id": id })).to_string().contains("I have the key."));
        assert!(ask(json!({ "do": "inbox" })).to_string().contains("I have the key."));
        say(json!({ "projectsEmpty": false, "orgNone": false }));
    }
}
