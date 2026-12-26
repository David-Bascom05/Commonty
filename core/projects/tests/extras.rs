//! The threats docs/design/projects.md lists for the extras, each with its
//! test: P4 (money needs its grant), P5 (schedules converge), P6 (loops set
//! aside alike), P16 (importers bounded and fuzzed; tokens go only to their
//! service), P21 (cross-team dependencies warn and never move dates); and
//! the extras' actions end to end on one device
use commonty_projects::date::Date;
use commonty_projects::import::{self, Format};
use commonty_projects::local::{LocalAccess, LocalBlocks};
use commonty_projects::model::*;
use commonty_projects::rules;
use commonty_projects::store::{Change, Entity, Key, MemoryLog, Person, Team};
use commonty_projects::Workspace;
use proptest::prelude::*;
use serde_json::{json, Value};
use std::sync::Arc;

const TEAM: &str = "team0000000000000000000000000000";
const NOW: i64 = 1_766_200_000; // 2025-12-20, a Saturday

fn people() -> Arc<LocalAccess> {
    let p = |a: &str, kind, rung| (Person { account: a.into(), name: a.into(), kind }, rung);
    LocalAccess::with(vec![p("ann", Kind::Person, Rung::Owner), p("bob", Kind::Person, Rung::Write), p("cat", Kind::Person, Rung::Comment)])
}

fn team(access: Arc<LocalAccess>) -> Team {
    Team::new(TEAM, Box::new(MemoryLog::default()), access, Arc::new(LocalBlocks))
}

fn k(e: Entity, id: &str, f: &str) -> Key {
    Key::new(e, id, f)
}

/// An issue's id as its creator makes it
fn iid(who: &str, n: u32) -> String {
    rules::issue_id(who, &n.to_string())
}

fn setup(t: &mut Team) {
    let mut w = vec![(k(Entity::Team, "", "name"), json!("Eng")), (k(Entity::Team, "", "prefix"), json!("ENG"))];
    for (id, name, kind) in default_statuses() {
        w.push((k(Entity::Status, id, "name"), json!(name)));
        w.push((k(Entity::Status, id, "kind"), json!(kind)));
        w.push((k(Entity::Status, id, "order"), json!(commonty_projects::order::between(None, None))));
    }
    t.write("ann-d", "ann", 0, NOW, w);
}

fn make(t: &mut Team, who: &str, n: u32) -> String {
    let id = iid(who, n);
    t.write(&format!("{who}-d"), who, 0, NOW, vec![(k(Entity::Issue, &id, "created"), json!({ "nonce": n.to_string() })), (k(Entity::Issue, &id, "title"), json!(format!("Issue {n}"))), (k(Entity::Issue, &id, "status"), json!("todo"))]);
    id
}

fn follows(t: &mut Team, who: &str, rid: &str, from: &str, to: &str, lag: i32) {
    t.write(&format!("{who}-d"), who, 0, NOW, vec![(k(Entity::Relation, rid, "relation"), json!({ "id": "", "kind": "follows", "from": from, "to": to, "lag": lag }))]);
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

fn dates(t: &Team) -> Vec<(String, String, String)> {
    let p = t.plan();
    let mut v: Vec<(String, String, String)> = p.dates.iter().map(|(id, s)| (id.clone(), s.start.to_string(), s.finish.to_string())).collect();
    v.extend(p.set_aside.iter().map(|r| (r.clone(), "aside".into(), String::new())));
    v
}

/// P5: 500 random relations and date changes, merged in shuffled orders on
/// three replicas, give equal dates everywhere
#[test]
fn schedule_converges() {
    for seed in [1u64, 7, 42] {
        let access = people();
        let mut src = team(access.clone());
        setup(&mut src);
        let ids: Vec<String> = (0..16).map(|n| make(&mut src, "ann", n)).collect();
        let mut reps: Vec<Team> = (0..3).map(|_| {
            let mut t = team(access.clone());
            t.receive(src.changes().to_vec(), NOW);
            t
        }).collect();
        let mut rng = Lcg(seed);
        let who = ["ann", "bob", "ann"];
        for op in 0..500 {
            let r = rng.next(3) as usize;
            let a = ids[rng.next(16) as usize].clone();
            let b = ids[rng.next(16) as usize].clone();
            let day = Date::parse("2026-01-05").unwrap().add_days(rng.next(40) as i32).to_string();
            let w = match rng.next(7) {
                0 | 1 => {
                    follows(&mut reps[r], who[r], &format!("rel{op:04}"), &a, &b, rng.next(5) as i32 - 1);
                    continue;
                }
                2 => (k(Entity::Relation, &format!("rel{:04}", rng.next(op as u64 + 1)), "removed"), json!(true)),
                3 => (k(Entity::Issue, &a, "duration"), json!(rng.next(6))),
                4 => (k(Entity::Issue, &a, "notBefore"), json!(day)),
                5 => (k(Entity::Issue, &a, "mode"), json!(if rng.next(3) == 0 { "manual" } else { "automatic" })),
                _ => (k(Entity::Issue, &a, if rng.next(2) == 0 { "start" } else { "parent" }), if rng.next(2) == 0 { json!(day) } else { json!(b) }),
            };
            reps[r].write(&format!("{}-d", who[r]), who[r], 0, NOW, vec![w]);
        }
        let mut all: Vec<Change> = reps.iter().flat_map(|t| t.changes().to_vec()).collect();
        let mut seen = vec![];
        for _ in 0..3 {
            for i in (1..all.len()).rev() {
                all.swap(i, rng.next(i as u64 + 1) as usize);
            }
            let mut t = team(access.clone());
            t.receive(all.iter().cloned(), NOW);
            seen.push(dates(&t));
        }
        assert!(seen[0].len() > 5, "some issues are scheduled");
        assert_eq!(seen[0], seen[1]);
        assert_eq!(seen[1], seen[2]);
        // the replicas themselves, once each holds everything, agree too
        for t in &mut reps {
            t.receive(all.iter().cloned(), NOW);
            assert_eq!(dates(t), seen[0]);
        }
    }
}

/// P6: A follows B and B follows A, added offline on two devices, end with
/// one relation set aside, the same on both, marked on both issues
#[test]
fn loops_set_aside_alike() {
    let access = people();
    let mut a = team(access.clone());
    setup(&mut a);
    let x = make(&mut a, "ann", 1);
    let y = make(&mut a, "ann", 2);
    a.write("ann-d", "ann", 0, NOW, vec![(k(Entity::Issue, &x, "notBefore"), json!("2026-01-05")), (k(Entity::Issue, &y, "notBefore"), json!("2026-01-05"))]);
    let mut b = team(access.clone());
    b.receive(a.changes().to_vec(), NOW);
    follows(&mut a, "ann", "r-ann", &x, &y, 0);
    follows(&mut b, "bob", "r-bob", &y, &x, 0);
    let (ca, cb) = (a.changes().to_vec(), b.changes().to_vec());
    a.receive(cb, NOW);
    b.receive(ca, NOW);
    let (pa, pb) = (a.plan(), b.plan());
    assert_eq!(pa.set_aside, ["r-bob".to_string()].into(), "the higher id");
    assert_eq!(pa, pb);
    assert_eq!(pa.dates[&x].start.to_string(), "2026-01-06", "the relation that stands schedules");
    // both issues say so on the issue page
    let mut w = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    let t = ask(&mut w, json!({ "do": "newTeam", "name": "Home", "prefix": "HOME" }))["id"].as_str().unwrap().to_string();
    let i1 = ask(&mut w, json!({ "do": "create", "team": t, "title": "One" }))["id"].as_str().unwrap().to_string();
    let i2 = ask(&mut w, json!({ "do": "create", "team": t, "title": "Two" }))["id"].as_str().unwrap().to_string();
    ask(&mut w, json!({ "do": "relate", "kind": "follows", "from": i2, "to": i1 }));
    let e = w.handle(&json!({ "do": "relate", "kind": "follows", "from": i1, "to": i2 }), NOW).unwrap_err();
    assert_eq!(e, "That dependency makes a loop", "refused when added here");
    // a loop that arrives by merging is marked on both issues
    let ti = w.teams.iter().position(|e| e.team.id == t).unwrap();
    w.teams[ti].team.write("dana-d", "dana", 0, NOW, vec![(k(Entity::Relation, "ffff", "relation"), json!({ "id": "", "kind": "follows", "from": i1, "to": i2, "lag": 0 }))]);
    for i in [&i1, &i2] {
        let v = ask(&mut w, json!({ "do": "issue", "id": i }));
        assert_eq!(v["extras"]["aside"], json!(["ffff"]), "marked on both");
    }
}

fn ids() -> Box<dyn FnMut() -> String + Send> {
    let mut n = 0u64;
    Box::new(move || {
        n += 1;
        format!("{n:032x}")
    })
}

fn ask(w: &mut Workspace, a: Value) -> Value {
    w.handle(&a, NOW).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn team_of(w: &Workspace, id: &str) -> Vec<Change> {
    w.teams.iter().find(|e| e.team.id == id).unwrap().team.changes().to_vec()
}

/// P21: a follower in another team keeps its dates; on a device holding
/// both teams it shows "Blocked, now late" with the days, elsewhere that it
/// depends on an issue the device cannot see; accepting moves it
#[test]
fn cross_boundary_warns_only() {
    let mut a = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    let eng = ask(&mut a, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" }))["id"].as_str().unwrap().to_string();
    let ops = ask(&mut a, json!({ "do": "newTeam", "name": "Ops", "prefix": "OPS" }))["id"].as_str().unwrap().to_string();
    let p = ask(&mut a, json!({ "do": "newProject", "team": ops, "name": "Launch" }))["id"].as_str().unwrap().to_string();
    let pred = ask(&mut a, json!({ "do": "create", "team": eng, "title": "Build the gate" }))["id"].as_str().unwrap().to_string();
    let fol = ask(&mut a, json!({ "do": "create", "team": ops, "title": "Open the gate", "project": p }))["id"].as_str().unwrap().to_string();
    ask(&mut a, json!({ "do": "schedule", "id": pred, "notBefore": "2026-01-05", "duration": 5 }));
    ask(&mut a, json!({ "do": "schedule", "id": fol, "notBefore": "2026-01-07", "duration": 2 }));
    ask(&mut a, json!({ "do": "relate", "kind": "follows", "from": fol, "to": pred }));
    let g = ask(&mut a, json!({ "do": "gantt", "project": p }));
    let row = &g["rows"][0];
    assert_eq!((row["start"].as_str(), row["finish"].as_str()), (Some("2026-01-07"), Some("2026-01-08")), "dates never move across teams");
    assert_eq!(g["cross"][0]["days"], 3, "from Wednesday to Monday the 12th: three working days late");
    assert_eq!(g["cross"][0]["text"], "Blocked, now late by 3 working days");
    // a device holding only Ops sees no warning and the same dates
    let mut b = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    b.join(&ops, "", team_of(&a, &ops), NOW);
    let g2 = ask(&mut b, json!({ "do": "gantt", "project": p }));
    assert_eq!(g2["rows"][0]["start"], row["start"]);
    assert_eq!(g2["cross"][0]["hidden"], true);
    assert_eq!(g2["cross"][0]["text"], "Depends on an issue you cannot see");
    assert!(g2["cross"][0].get("days").is_none());
    // dismissed for this finish date: quiet until the other side moves
    ask(&mut a, json!({ "do": "crossDismiss", "issue": fol, "relation": g["cross"][0]["relation"] }));
    assert!(ask(&mut a, json!({ "do": "gantt", "project": p }))["cross"].as_array().unwrap().is_empty());
    ask(&mut a, json!({ "do": "schedule", "id": pred, "duration": 6 }));
    let g = ask(&mut a, json!({ "do": "gantt", "project": p }));
    assert_eq!(g["cross"][0]["days"], 4, "a later move warns again");
    // accepted: an ordinary write of its "not before"
    ask(&mut a, json!({ "do": "crossAccept", "issue": fol, "relation": g["cross"][0]["relation"] }));
    let g = ask(&mut a, json!({ "do": "gantt", "project": p }));
    assert_eq!(g["rows"][0]["start"], "2026-01-13");
    assert!(g["cross"].as_array().unwrap().is_empty());
}

/// P4: a member without the Money grant holds nothing of money, and no
/// report, export or view on their device names a cost
#[test]
fn money_needs_its_grant() {
    let access = LocalAccess::with(vec![
        (Person { account: "ann".into(), name: "Ann".into(), kind: Kind::Person }, Rung::Owner),
        (Person { account: "bob".into(), name: "Bob".into(), kind: Kind::Person }, Rung::Write),
    ]);
    access.add_device("ann", "ann-d");
    access.add_device("bob", "bob-d");
    let mut ann = commonty_projects::in_memory_with("ann", "ann-d", access.clone(), ids());
    let t = ask(&mut ann, json!({ "do": "newTeam", "name": "Firm", "prefix": "FIRM" }))["id"].as_str().unwrap().to_string();
    let p = ask(&mut ann, json!({ "do": "newProject", "team": t, "name": "Kitchen job" }))["id"].as_str().unwrap().to_string();
    let i = ask(&mut ann, json!({ "do": "create", "team": t, "title": "Fit the cupboards", "project": p }))["id"].as_str().unwrap().to_string();
    ask(&mut ann, json!({ "do": "logTime", "issue": i, "hours": 3, "date": "2025-12-18", "note": "measured" }));
    // rates, costs and a budget, with planted words and amounts
    ask(&mut ann, json!({ "do": "setRate", "team": t, "person": "ann", "from": "2025-01-01", "perHour": 913.37 }));
    ask(&mut ann, json!({ "do": "addCost", "team": t, "project": p, "amount": 4242.42, "what": "PLANTED oak worktop" }));
    ask(&mut ann, json!({ "do": "setBudget", "team": t, "project": p, "labour": 7777.5, "other": 100 }));
    let m = ask(&mut ann, json!({ "do": "money", "team": t }));
    assert_eq!(m["report"]["table"]["rows"][0][2], "2740.11", "3 hours at 913.37");
    // nothing of money is in the team's own changes
    let changes = team_of(&ann, &t);
    assert!(changes.iter().all(|c| !matches!(c.key.entity, Entity::Rate | Entity::Cost | Entity::Budget)));
    let text = serde_json::to_string(&changes).unwrap();
    for planted in ["913.37", "4242.42", "PLANTED", "7777.5"] {
        assert!(!text.contains(planted), "{planted} in the team's changes");
    }
    // Bob holds the team, not its money
    let mut bob = commonty_projects::in_memory_with("bob", "bob-d", access.clone(), ids());
    bob.join(&t, "", changes, NOW);
    assert!(!bob.holds_money(&t));
    assert!(bob.handle(&json!({ "do": "money", "team": t }), NOW).is_err());
    assert!(bob.handle(&json!({ "do": "report", "team": t, "kind": "costs" }), NOW).is_err());
    assert!(bob.handle(&json!({ "do": "setRate", "team": t, "person": "bob", "from": "2025-01-01", "perHour": 1 }), NOW).is_err());
    let mut seen = String::new();
    for a in [
        json!({ "do": "team", "team": t }),
        json!({ "do": "project", "id": p }),
        json!({ "do": "issue", "id": i }),
        json!({ "do": "gantt", "project": p }),
        json!({ "do": "time", "team": t }),
        json!({ "do": "report", "team": t, "kind": "time" }),
        json!({ "do": "report", "kind": "project", "id": p }),
        json!({ "do": "report", "team": t, "kind": "team" }),
        json!({ "do": "csv", "team": t, "of": "view" }),
        json!({ "do": "csv", "team": t, "of": "report", "kind": "time" }),
        json!({ "do": "workload", "team": t }),
        json!({ "do": "list", "team": t }),
    ] {
        seen.push_str(&ask(&mut bob, a).to_string());
    }
    let (_, zip) = bob.export_team(&t, NOW).unwrap();
    let files = commonty_projects::zip::entries(&zip).unwrap();
    assert!(files.iter().all(|(n, _)| !n.contains("money")));
    for (_, b) in &files {
        seen.push_str(&String::from_utf8_lossy(b));
    }
    for planted in ["913.37", "4242.42", "PLANTED", "7777.5", "2740.11", "oak"] {
        assert!(!seen.contains(planted), "{planted} shown to Bob");
    }
    assert!(seen.contains("measured"), "hours are the whole team's");
    // Ann's export carries money, as she holds it
    let (_, zip) = ann.export_team(&t, NOW).unwrap();
    assert!(commonty_projects::zip::entries(&zip).unwrap().iter().any(|(n, b)| n.ends_with("money/costs.csv") && String::from_utf8_lossy(b).contains("PLANTED")));
}

#[test]
fn time_follows_roles_and_the_timer_stays_here() {
    let access = people();
    let mut a = team(access.clone());
    setup(&mut a);
    let i = make(&mut a, "ann", 1);
    a.write("ann-d", "ann", 0, NOW, vec![
        (k(Entity::Role, "noclock", "role"), json!({ "id": "", "name": "No clock", "rung": "write", "limits": ["logTime"] })),
        (k(Entity::Role, "own", "role"), json!({ "id": "", "name": "Own time", "rung": "write", "limits": ["editOthersTime"] })),
        (k(Entity::Person, "bob", "role"), json!("own")),
    ]);
    let tid = |who: &str, n: &str| commonty_projects::store::time_id(who, n);
    let entry = |who: &str, n: &str, person: &str| (k(Entity::Time, &tid(who, n), "created"), json!({ "nonce": n, "person": person, "issue": i, "date": "2025-12-18", "hours": 2, "note": "" }));
    a.write("bob-d", "bob", 0, NOW, vec![entry("bob", "1", "bob"), entry("bob", "2", "ann")]);
    a.write("ann-d", "ann", 0, NOW, vec![entry("ann", "3", "ann"), entry("bob", "4", "bob")]);
    // Bob edits Ann's; a commenter logs
    a.write("bob-d", "bob", 0, NOW, vec![(k(Entity::Time, &tid("ann", "3"), "hours"), json!(9))]);
    a.write("cat-d", "cat", 0, NOW, vec![entry("cat", "5", "cat")]);
    let e = a.time_entries();
    let mine: Vec<(&str, f64)> = e.iter().map(|e| (e.person.as_str(), e.hours)).collect();
    assert_eq!(e.len(), 2, "his own, and Ann's own; not his for Ann, not one claimed under his name by Ann, not Cat's: {mine:?}");
    assert!(e.iter().all(|x| x.hours == 2.0), "his edit of Ann's counts for nothing");
    a.write("ann-d", "ann", 0, NOW, vec![(k(Entity::Person, "bob", "role"), json!("noclock"))]);
    let mut b = team(access.clone());
    b.receive(a.changes().to_vec(), NOW);
    b.write("bob-d", "bob", 0, NOW, vec![entry("bob", "6", "bob")]);
    assert!(!b.time_entries().iter().any(|e| e.person == "bob"), "a role that may not log time logs none");
    // the timer is the device's: nothing is written until it stops
    let mut w = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    let t = ask(&mut w, json!({ "do": "newTeam", "name": "Home", "prefix": "HOME" }))["id"].as_str().unwrap().to_string();
    let x = ask(&mut w, json!({ "do": "create", "team": t, "title": "Paint" }))["id"].as_str().unwrap().to_string();
    let before = team_of(&w, &t).len();
    w.handle(&json!({ "do": "timerStart", "issue": x }), NOW).unwrap();
    assert_eq!(team_of(&w, &t).len(), before);
    let r = w.handle(&json!({ "do": "timerStop" }), NOW + 5400).unwrap();
    assert_eq!(r["hours"], 1.5);
    assert_eq!(ask(&mut w, json!({ "do": "time", "team": t }))["report"]["facts"][0][1], "1.50");
}

#[test]
fn custom_fields_filter_and_export() {
    let mut w = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    let t = ask(&mut w, json!({ "do": "newTeam", "name": "Club", "prefix": "CLUB" }))["id"].as_str().unwrap().to_string();
    let room = ask(&mut w, json!({ "do": "addField", "team": t, "name": "Room", "kind": "select", "options": ["Hall", "Kitchen"] }))["id"].as_str().unwrap().to_string();
    let cost = ask(&mut w, json!({ "do": "addField", "team": t, "name": "Seats", "kind": "number" }))["id"].as_str().unwrap().to_string();
    let site = ask(&mut w, json!({ "do": "addField", "team": t, "name": "Site", "kind": "url" }))["id"].as_str().unwrap().to_string();
    assert!(w.handle(&json!({ "do": "addField", "team": t, "name": "a:b", "kind": "text" }), NOW).is_err());
    let a = ask(&mut w, json!({ "do": "create", "team": t, "title": "Chairs" }))["id"].as_str().unwrap().to_string();
    let b = ask(&mut w, json!({ "do": "create", "team": t, "title": "Tables" }))["id"].as_str().unwrap().to_string();
    ask(&mut w, json!({ "do": "setCustom", "ids": [a], "field": room, "value": "Hall" }));
    ask(&mut w, json!({ "do": "setCustom", "ids": [a, b], "field": cost, "value": "40" }));
    ask(&mut w, json!({ "do": "setCustom", "ids": [b], "field": cost, "value": 12 }));
    assert!(w.handle(&json!({ "do": "setCustom", "ids": [a], "field": room, "value": "Garden" }), NOW).is_err());
    assert!(w.handle(&json!({ "do": "setCustom", "ids": [a], "field": site, "value": "javascript:alert(1)" }), NOW).is_err());
    let count = |w: &mut Workspace, f: &str| ask(w, json!({ "do": "list", "team": t, "filter": f }))["count"].as_u64().unwrap();
    assert_eq!(count(&mut w, "room:hall"), 1);
    assert_eq!(count(&mut w, "seats:>20"), 1);
    assert_eq!(count(&mut w, "-room:hall"), 1);
    assert_eq!(count(&mut w, "room:none"), 1);
    assert_eq!(count(&mut w, "nosuchfield:x"), 0, "an unknown key is text, as before");
    let v = ask(&mut w, json!({ "do": "issue", "id": a }));
    assert_eq!(v["issue"]["custom"][&cost], 40.0);
    let csv = ask(&mut w, json!({ "do": "csv", "team": t, "of": "view", "filter": "seats:>1", "order": "title" }));
    let text = csv["text"].as_str().unwrap();
    assert!(text.starts_with("Key,Title,Status,"));
    assert!(text.contains("Room") && text.contains("Hall"));
    assert_eq!(csv["rows"], 2);
}

/// A custom value another device wrote counts only when it fits its field:
/// a `javascript:` link or a word in a number field is not counted by the
/// store, and never reaches a row, an issue or a CSV
#[test]
fn custom_values_from_elsewhere_must_fit() {
    let access = people();
    let mut a = team(access.clone());
    setup(&mut a);
    let i = make(&mut a, "ann", 1);
    a.write("ann-d", "ann", 0, NOW, vec![
        (k(Entity::Field, "site", "def"), json!({ "name": "Site", "kind": "url" })),
        (k(Entity::Field, "seats", "def"), json!({ "name": "Seats", "kind": "number" })),
        (k(Entity::Field, "room", "def"), json!({ "name": "Room", "kind": "select", "options": [{ "id": "o1", "name": "Hall" }] })),
    ]);
    // a modified client on another replica writes values that do not fit
    let mut b = team(access.clone());
    b.receive(a.changes().to_vec(), NOW);
    b.write("bob-d", "bob", 0, NOW, vec![
        (k(Entity::Issue, &i, "custom:site"), json!("javascript:alert(document.cookie)")),
        (k(Entity::Issue, &i, "custom:seats"), json!("forty")),
        (k(Entity::Issue, &i, "custom:room"), json!("o9")),
        (k(Entity::Issue, &i, "custom:nosuch"), json!("x")),
    ]);
    // a value written before its field exists, by order of arrival
    let mut c = team(access.clone());
    let mut later: Vec<Change> = b.changes().to_vec();
    later.reverse();
    c.receive(later, NOW);
    for t in [&mut a, &mut c] {
        t.receive(b.changes().to_vec(), NOW);
        assert!(t.issue(&i).unwrap().custom.is_empty(), "nothing that does not fit is read");
        for f in ["site", "seats", "room", "nosuch"] {
            assert!(t.reg(&k(Entity::Issue, &i, &format!("custom:{f}"))).is_none(), "{f} is not counted");
        }
    }
    // values that fit count, on every replica, whatever the order
    b.write("bob-d", "bob", 0, NOW, vec![(k(Entity::Issue, &i, "custom:site"), json!("https://example.org/hall")), (k(Entity::Issue, &i, "custom:seats"), json!(40))]);
    a.receive(b.changes().to_vec(), NOW);
    let mut rev: Vec<Change> = b.changes().to_vec();
    rev.reverse();
    let mut d = team(access.clone());
    d.receive(rev, NOW);
    assert_eq!(a.issue(&i).unwrap().custom, d.issue(&i).unwrap().custom);
    assert_eq!(a.issue(&i).unwrap().custom.len(), 2);
    // and through the window: a javascript: link written elsewhere never shows
    let mut w = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    let t = ask(&mut w, json!({ "do": "newTeam", "name": "Club", "prefix": "CLUB" }))["id"].as_str().unwrap().to_string();
    let site = ask(&mut w, json!({ "do": "addField", "team": t, "name": "Site", "kind": "url" }))["id"].as_str().unwrap().to_string();
    let x = ask(&mut w, json!({ "do": "create", "team": t, "title": "Chairs" }))["id"].as_str().unwrap().to_string();
    let ti = w.teams.iter().position(|e| e.team.id == t).unwrap();
    w.teams[ti].team.write("dana-d", "dana", 0, NOW, vec![(k(Entity::Issue, &x, &format!("custom:{site}")), json!("javascript:alert(1)"))]);
    let seen = [ask(&mut w, json!({ "do": "issue", "id": x })), ask(&mut w, json!({ "do": "list", "team": t })), ask(&mut w, json!({ "do": "csv", "team": t, "of": "view" }))];
    for v in seen {
        assert!(!v.to_string().contains("javascript:"), "{v}");
    }
}

#[test]
fn gantt_drag_snaps_back_with_why() {
    let mut w = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    let t = ask(&mut w, json!({ "do": "newTeam", "name": "Home", "prefix": "HOME" }))["id"].as_str().unwrap().to_string();
    let p = ask(&mut w, json!({ "do": "newProject", "team": t, "name": "Move" }))["id"].as_str().unwrap().to_string();
    ask(&mut w, json!({ "do": "setExtras", "project": p, "extras": { "gantt": true, "time": true } }));
    let a = ask(&mut w, json!({ "do": "create", "team": t, "title": "Pack", "project": p }))["id"].as_str().unwrap().to_string();
    let b = ask(&mut w, json!({ "do": "create", "team": t, "title": "Drive", "project": p }))["id"].as_str().unwrap().to_string();
    ask(&mut w, json!({ "do": "schedule", "id": a, "notBefore": "2026-01-05", "duration": 3 }));
    ask(&mut w, json!({ "do": "relate", "kind": "follows", "from": b, "to": a, "lag": 1 }));
    let r = ask(&mut w, json!({ "do": "schedule", "id": b, "notBefore": "2026-01-06" }));
    assert_eq!(r["snapped"], true);
    assert_eq!(r["reason"], "Starts after HOME-1 finishes, on 2026-01-09");
    let r = ask(&mut w, json!({ "do": "schedule", "id": b, "finishDay": "2026-01-13" }));
    assert_eq!((r["start"].as_str(), r["finish"].as_str()), (Some("2026-01-09"), Some("2026-01-13")));
    // manual, drawn with a warning when it starts too early
    ask(&mut w, json!({ "do": "schedule", "id": b, "mode": "manual" }));
    ask(&mut w, json!({ "do": "schedule", "id": b, "start": "2026-01-06", "finish": "2026-01-07" }));
    let g = ask(&mut w, json!({ "do": "gantt", "project": p }));
    assert_eq!(g["warnings"][0]["days"], 3);
    assert_eq!(g["extras"]["gantt"], true);
    assert_eq!(g["relations"].as_array().unwrap().len(), 1);
}

#[test]
fn reports_workload_and_export() {
    let mut w = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    let t = ask(&mut w, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" }))["id"].as_str().unwrap().to_string();
    ask(&mut w, json!({ "do": "setTeam", "team": t, "field": "estimates", "value": "hours" }));
    ask(&mut w, json!({ "do": "setTeam", "team": t, "field": "cycleStart", "value": "2025-12-15" }));
    ask(&mut w, json!({ "do": "setTeam", "team": t, "field": "cycleWeeks", "value": 2 }));
    let p = ask(&mut w, json!({ "do": "newProject", "team": t, "name": "Gate", "start": "2025-11-01", "target": "2026-03-01" }))["id"].as_str().unwrap().to_string();
    let mut made = vec![];
    for n in 0..6 {
        let id = ask(&mut w, json!({ "do": "create", "team": t, "title": format!("Task {n}"), "project": p, "assignee": "dana", "estimate": 8, "due": "2025-12-23" }))["id"].as_str().unwrap().to_string();
        made.push(id);
    }
    let cycle = ask(&mut w, json!({ "do": "cycles", "team": t }))["cycles"][0]["id"].as_str().unwrap().to_string();
    ask(&mut w, json!({ "do": "set", "ids": made, "field": "cycle", "value": cycle }));
    ask(&mut w, json!({ "do": "set", "ids": [made[0], made[1]], "field": "status", "value": "done" }));
    let r = ask(&mut w, json!({ "do": "report", "team": t, "kind": "cycle" }));
    let completed = r["chart"]["series"].as_array().unwrap().iter().find(|s| s["name"] == "Completed").unwrap();
    assert_eq!(completed["values"].as_array().unwrap().last().unwrap(), 2.0);
    let r = ask(&mut w, json!({ "do": "report", "kind": "project", "id": p }));
    assert!(r["facts"].as_array().unwrap().iter().any(|f| f[0] == "Done" && f[1] == "2 of 6"));
    let r = ask(&mut w, json!({ "do": "report", "team": t, "kind": "team" }));
    assert_eq!(r["table"]["rows"].as_array().unwrap().last().unwrap()[1], "6");
    // workload: 4 open issues of 8 hours on Tuesday the 23rd, against 40 hours
    ask(&mut w, json!({ "do": "setCapacity", "team": t, "person": "dana", "hours": 40, "daysOff": ["2025-12-26"] }));
    let wl = ask(&mut w, json!({ "do": "workload", "team": t, "from": "2025-12-22", "weeks": 2 }));
    let cell = &wl["grid"]["people"]["dana"][0];
    assert_eq!((cell["load"].as_f64(), cell["capacity"].as_f64(), cell["over"].as_bool()), (Some(32.0), Some(32.0), Some(false)));
    assert_eq!(wl["unit"], "hours");
    let csv = ask(&mut w, json!({ "do": "csv", "of": "report", "kind": "project", "id": p }));
    assert!(csv["text"].as_str().unwrap().starts_with("By,Which,Issues\r\n"));
    // the export: CSV and a Markdown file per issue, as a zip
    ask(&mut w, json!({ "do": "comment", "id": made[0], "text": "Done on Monday" }));
    let e = ask(&mut w, json!({ "do": "exportTeam", "team": t }));
    let zip = commonty_projects::zip::unb64(e["base64"].as_str().unwrap()).unwrap();
    let files = commonty_projects::zip::entries(&zip).unwrap();
    assert_eq!(files[0].0, "Eng/issues.csv");
    assert!(files.iter().any(|(n, b)| n == "Eng/issues/ENG-1.md" && String::from_utf8_lossy(b).contains("Done on Monday")));
}

#[test]
fn import_writes_one_batch_with_its_mapping() {
    let mut w = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    let t = ask(&mut w, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" }))["id"].as_str().unwrap().to_string();
    let gh = br#"[{"number":7,"title":"Crash on start","body":"Stack","state":"closed","labels":[{"name":"bug"},{"name":"ux"}],"assignee":{"login":"dana"},"milestone":{"title":"v1"}},{"number":8,"title":"Slow","state":"open","labels":[],"assignee":{"login":"stranger"}}]"#;
    let found = ask(&mut w, json!({ "do": "importRead", "team": t, "format": "github", "data": commonty_projects::zip::b64(gh) }));
    assert_eq!(found["issues"], 2);
    let mut mapping = found["mapping"].clone();
    assert_eq!(mapping["people"]["dana"], "dana");
    assert_eq!(mapping["statuses"]["closed"], "done");
    assert_eq!(mapping["labels"]["bug"], "bug", "an existing label by its name");
    assert_eq!(mapping["labels"]["ux"], "new");
    mapping["projects"]["v1"] = json!("new");
    let before = team_of(&w, &t).len();
    let r = ask(&mut w, json!({ "do": "importApply", "team": t, "pending": found["pending"], "mapping": mapping }));
    assert_eq!(r["made"], 2);
    let l = ask(&mut w, json!({ "do": "list", "team": t, "filter": "label:ux" }));
    assert_eq!(l["count"], 1);
    let id = l["rows"].as_object().unwrap().keys().next().unwrap().clone();
    let v = ask(&mut w, json!({ "do": "issue", "id": id }));
    assert_eq!(v["issue"]["status"], "done");
    assert!(v["description"].as_str().unwrap().contains("Github #7"));
    let slow = ask(&mut w, json!({ "do": "search", "text": "slow" }))["rows"][0]["id"].as_str().unwrap().to_string();
    assert!(ask(&mut w, json!({ "do": "issue", "id": slow }))["description"].as_str().unwrap().contains("Assignee: stranger"));
    assert!(team_of(&w, &t).len() > before);
    assert!(w.handle(&json!({ "do": "importApply", "team": t, "pending": found["pending"], "mapping": mapping }), NOW).is_err(), "applied once");
    // a CSV is mapped by hand, and the map is kept for the next file like it
    let csv = b"Name,Where,Points\nBuy paint,Todo,3\n";
    let f = ask(&mut w, json!({ "do": "importRead", "team": t, "format": "csv", "data": commonty_projects::zip::b64(csv) }));
    assert_eq!(f["mapping"]["columns"]["Name"], "title");
    let mut m = f["mapping"].clone();
    m["columns"]["Where"] = json!("status");
    m["columns"]["Points"] = json!("estimate");
    ask(&mut w, json!({ "do": "importApply", "team": t, "pending": f["pending"], "mapping": m }));
    let f = ask(&mut w, json!({ "do": "importRead", "team": t, "format": "csv", "data": commonty_projects::zip::b64(csv) }));
    assert_eq!(f["mapping"]["columns"]["Where"], "status", "the saved map");
}

/// P16: the token's only destination is its service, in its header
#[test]
fn import_token_stays() {
    for (f, repo, host) in [(Format::Github, "octo/repo", "api.github.com"), (Format::Gitlab, "group/proj", "gitlab.com")] {
        for page in [1, 2, 900] {
            let r = import::api_request(f, repo, "TOKEN-123", page).unwrap();
            assert_eq!(r.host, host);
            assert!(r.url.starts_with(&format!("https://{host}/")));
            assert!(!r.url.contains("TOKEN-123"));
            assert!(r.header.1.contains("TOKEN-123"));
        }
    }
    for repo in ["a/b@evil.com", "a/b#x", "https://evil.com/a/b", "a/../../b", "a/b c"] {
        assert!(import::api_request(Format::Github, repo, "TOKEN", 1).is_err(), "{repo}");
    }
}

fn fuzz_one(format: Format, bytes: &[u8]) {
    let started = std::time::Instant::now();
    if let Ok(f) = import::read(format, bytes, Some(&import::guess_columns(&["title".into(), "status".into()]))) {
        assert!(f.issues.len() <= import::MAX_ISSUES);
        for i in &f.issues {
            assert!(i.title.len() <= import::MAX_TITLE && i.description.len() <= import::MAX_TEXT && i.comments.len() <= import::MAX_COMMENTS);
        }
    }
    assert!(started.elapsed() < std::time::Duration::from_millis(200));
}

fn json_like() -> impl Strategy<Value = String> {
    let leaf = prop_oneof![Just("null".to_string()), "[a-z]{0,6}".prop_map(|s| format!("\"{s}\"")), any::<i32>().prop_map(|n| n.to_string()), Just("true".to_string())];
    leaf.prop_recursive(5, 64, 6, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..6).prop_map(|v| format!("[{}]", v.join(","))),
            proptest::collection::vec((prop_oneof![Just("title"), Just("name"), Just("state"), Just("labels"), Just("cards"), Just("lists"), Just("data"), Just("issues"), Just("nodes"), Just("assignee"), Just("checklists"), Just("idList"), Just("memberships"), Just("comments")], inner), 0..6)
                .prop_map(|v| format!("{{{}}}", v.iter().map(|(k, x)| format!("\"{k}\":{x}")).collect::<Vec<_>>().join(","))),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// P16: every importer, on any bytes, ends within its bound and keeps
    /// its limits
    #[test]
    fn import_fuzz(bytes in proptest::collection::vec(any::<u8>(), 0..4000), pick in 0usize..7) {
        let formats = [Format::Csv, Format::Linear, Format::Github, Format::Gitlab, Format::Jira, Format::Trello, Format::Asana];
        fuzz_one(formats[pick], &bytes);
    }

    #[test]
    fn import_fuzz_shaped(doc in json_like(), pick in 0usize..5) {
        let formats = [Format::Linear, Format::Github, Format::Gitlab, Format::Trello, Format::Asana];
        fuzz_one(formats[pick], doc.as_bytes());
    }

    #[test]
    fn import_fuzz_csv(rows in proptest::collection::vec(proptest::collection::vec("[a-z\",;\\n\\r\\t ]{0,8}", 0..8), 0..40), pick in 0usize..3) {
        let text: String = rows.iter().map(|r| r.join(",")).collect::<Vec<_>>().join("\n");
        fuzz_one([Format::Csv, Format::Jira, Format::Linear][pick], text.as_bytes());
        // what we write, we read back the same
        let back = commonty_projects::csv::read(commonty_projects::csv::write(&rows.iter().filter(|r| !r.is_empty()).cloned().collect::<Vec<_>>()).as_bytes());
        prop_assert!(back.is_ok());
    }
}

#[test]
fn the_timer_goes_from_one_issue_to_the_next() {
    let mut w = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    let t = ask(&mut w, json!({ "do": "newTeam", "name": "Home", "prefix": "HOME" }))["id"].as_str().unwrap().to_string();
    let mut make = |title: &str| ask(&mut w, json!({ "do": "create", "team": t, "title": title }))["id"].as_str().unwrap().to_string();
    let (paint, sand) = (make("Paint"), make("Sand"));
    let logged = |w: &mut Workspace| {
        let e = ask(w, json!({ "do": "time", "team": t }))["entries"].clone();
        let mut l: Vec<(String, f64)> = e.as_array().unwrap().iter().map(|e| (e["issue"].as_str().unwrap().into(), e["hours"].as_f64().unwrap())).collect();
        l.sort_by(|a, b| a.1.total_cmp(&b.1));
        l
    };
    w.handle(&json!({ "do": "timerStart", "issue": paint }), NOW).unwrap();
    // the same one again: it runs on from when it was started
    let r = w.handle(&json!({ "do": "timerStart", "issue": paint }), NOW + 1800).unwrap();
    assert_eq!((&r["since"], logged(&mut w).len()), (&json!(NOW), 0));
    let r = w.handle(&json!({ "do": "timerStart", "issue": sand }), NOW + 5400).unwrap();
    assert_eq!(logged(&mut w), [(paint.clone(), 1.5)]);
    assert_eq!((&r["issue"], &r["was"]["key"], &r["was"]["hours"]), (&json!(sand), &json!("HOME-1"), &json!(1.5)));
    w.handle(&json!({ "do": "timerStop" }), NOW + 9000).unwrap();
    assert_eq!(logged(&mut w), [(sand.clone(), 1.0), (paint.clone(), 1.5)]);
    // a few seconds are no hours, there as when it is stopped
    w.handle(&json!({ "do": "timerStart", "issue": paint }), NOW + 10_000).unwrap();
    let r = w.handle(&json!({ "do": "timerStart", "issue": sand }), NOW + 10_005).unwrap();
    assert_eq!((&r["was"]["logged"], logged(&mut w).len()), (&json!(false), 2));
}

#[test]
fn the_timer_stops_with_and_without_logging() {
    let mut w = commonty_projects::in_memory("dana", "Dana", "dana-d", ids());
    let t = ask(&mut w, json!({ "do": "newTeam", "name": "Home", "prefix": "HOME" }))["id"].as_str().unwrap().to_string();
    let mut make = |title: &str| ask(&mut w, json!({ "do": "create", "team": t, "title": title }))["id"].as_str().unwrap().to_string();
    let (paint, sand) = (make("Paint"), make("Sand"));
    w.handle(&json!({ "do": "timerStart", "issue": paint }), NOW).unwrap();
    // refused, as by a role or for a note too long
    let long = json!({ "do": "timerStop", "note": "x".repeat(2000) });
    assert!(w.handle(&long, NOW + 7200).is_err());
    assert_eq!(ask(&mut w, json!({ "do": "timer" }))["issue"], json!(paint), "refused, it runs on");
    let r = w.handle(&json!({ "do": "timerStop", "drop": true }), NOW + 7200).unwrap();
    assert_eq!(r["logged"], json!(false));
    assert_eq!(ask(&mut w, json!({ "do": "timer" }))["running"], json!(false));
    assert!(ask(&mut w, json!({ "do": "time", "team": t }))["entries"].as_array().unwrap().is_empty());
    // more than an entry holds: what it ran is told
    w.handle(&json!({ "do": "timerStart", "issue": sand }), NOW + 10_000).unwrap();
    let r = w.handle(&json!({ "do": "timerStop" }), NOW + 10_000 + 30 * 3600).unwrap();
    assert_eq!((&r["hours"], &r["ran"]), (&json!(24.0), &json!(30.0)));
}
