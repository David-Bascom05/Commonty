//! The threats docs/design/projects.md lists for the core, each with its
//! test: P2b, P3, P7, P14, P15, P17, P19
use commonty_projects::date::Date;
use commonty_projects::filter;
use commonty_projects::local::{LocalAccess, LocalBlocks};
use commonty_projects::model::*;
use commonty_projects::numbers::{claim, Block};
use commonty_projects::rules;
use commonty_projects::store::{Change, Entity, Key, MemoryLog, Person, Team};
use proptest::prelude::*;
use serde_json::{json, Value};
use std::sync::Arc;

const TEAM: &str = "team0000000000000000000000000000";
const NOW: i64 = 1_766_200_000; // 2025-12-20

fn people() -> Arc<LocalAccess> {
    let p = |a: &str, kind, rung| (Person { account: a.into(), name: a.into(), kind }, rung);
    LocalAccess::with(vec![
        p("ann", Kind::Person, Rung::Owner),
        p("bob", Kind::Person, Rung::Write),
        p("cat", Kind::Person, Rung::Comment),
        p("gus", Kind::Guest, Rung::Comment),
        p("rex", Kind::Person, Rung::Read),
    ])
}

fn team(access: Arc<LocalAccess>) -> Team {
    Team::new(TEAM, Box::new(MemoryLog::default()), access, Arc::new(LocalBlocks))
}

fn k(e: Entity, id: &str, f: &str) -> Key {
    Key::new(e, id, f)
}

fn setup(t: &mut Team) {
    let mut w = vec![(k(Entity::Team, "", "name"), json!("Eng")), (k(Entity::Team, "", "prefix"), json!("ENG"))];
    for (id, name, kind) in default_statuses() {
        w.push((k(Entity::Status, id, "name"), json!(name)));
        w.push((k(Entity::Status, id, "kind"), json!(kind)));
        w.push((k(Entity::Status, id, "order"), json!(commonty_projects::order::between(None, None))));
    }
    w.push((k(Entity::Label, "bug", "name"), json!("Bug")));
    t.write("ann-d", "ann", 0, NOW, w);
}

/// Who made the issue a test names: ids are made from their creator
fn owner(name: &str) -> &'static str {
    let who = ["ann", "bob", "cat", "gus"];
    match name.as_bytes()[0] {
        b'g' => "gus",
        b'b' => "bob",
        b'r' => "rex",
        b'c' => "cat",
        b'p' => who[name[1..].parse::<usize>().unwrap_or(0) % 4],
        _ if name == "n2" => "bob",
        _ => "ann",
    }
}

fn id(name: &str) -> String {
    rules::issue_id(owner(name), name)
}

fn ik(name: &str, field: &str) -> Key {
    Key::new(Entity::Issue, &id(name), field)
}

fn created(name: &str) -> (Key, Value) {
    (ik(name, "created"), json!({ "nonce": name }))
}

fn issue(t: &mut Team, who: &str, name: &str, title: &str) -> Vec<Change> {
    t.write(&format!("{who}-d"), who, 0, NOW, vec![
        created(name),
        (ik(name, "title"), json!(title)),
        (ik(name, "status"), json!("todo")),
    ])
}

fn set(t: &mut Team, who: &str, name: &str, field: &str, v: Value) {
    t.write(&format!("{who}-d"), who, 0, NOW, vec![(ik(name, field), v)]);
}

fn sync(a: &mut Team, b: &mut Team) {
    let (ca, cb) = (a.changes().to_vec(), b.changes().to_vec());
    a.receive(cb, NOW);
    b.receive(ca, NOW);
}

#[test]
fn guest_issue_lands_in_triage() {
    let access = people();
    let mut ann = team(access.clone());
    setup(&mut ann);
    let mut gus = team(access.clone());
    gus.receive(ann.changes().to_vec(), NOW);
    // a crafted issue: created by the guest, naming Done and an assignee
    gus.write("gus-d", "gus", 0, NOW, vec![
        created("g1"),
        (ik("g1", "title"), json!("The gate squeaks")),
        (ik("g1", "status"), json!("done")),
        (ik("g1", "assignee"), json!("bob")),
        (ik("g1", "priority"), json!(1)),
        (ik("g1", "accepted"), json!(true)),
    ]);
    ann.receive(gus.changes().to_vec(), NOW);
    let i = ann.issue(&id("g1")).expect("the guest's issue is shown");
    assert_eq!(i.title, "The gate squeaks");
    assert_eq!(i.status, "triage");
    assert_eq!(i.assignee, None);
    assert_eq!(i.priority, Priority(0));
    assert!(i.from_triage && !i.accepted);
    // the guest edits its own words, and nobody else's
    gus.write("gus-d", "gus", 0, NOW, vec![(ik("g1", "title"), json!("The gate squeaks loudly"))]);
    issue(&mut ann, "bob", "b1", "Oil the gate");
    gus.receive(ann.changes().to_vec(), NOW);
    gus.write("gus-d", "gus", 0, NOW, vec![(ik("b1", "title"), json!("hijacked"))]);
    ann.receive(gus.changes().to_vec(), NOW);
    assert_eq!(ann.issue(&id("g1")).unwrap().title, "The gate squeaks loudly");
    assert_eq!(ann.issue(&id("b1")).unwrap().title, "Oil the gate");
    // accepted by someone with Write: to a status, with an assignee
    ann.write("bob-d", "bob", 0, NOW, vec![
        (ik("g1", "accepted"), json!(true)),
        (ik("g1", "status"), json!("todo")),
        (ik("g1", "assignee"), json!("bob")),
    ]);
    let i = ann.issue(&id("g1")).unwrap();
    assert_eq!((i.status.as_str(), i.assignee.as_deref()), ("todo", Some("bob")));
    // with guests' issues off, a guest makes nothing
    ann.write("ann-d", "ann", 0, NOW, vec![(k(Entity::Team, "", "guestIssues"), json!(false))]);
    gus.receive(ann.changes().to_vec(), NOW);
    issue(&mut gus, "gus", "g2", "Another");
    ann.receive(gus.changes().to_vec(), NOW);
    assert!(ann.issue(&id("g2")).is_none());
    // a reader with Read alone makes nothing
    let mut rex = team(access.clone());
    rex.receive(ann.changes().to_vec(), NOW);
    issue(&mut rex, "rex", "r1", "Nope");
    ann.receive(rex.changes().to_vec(), NOW);
    assert!(ann.issue(&id("r1")).is_none());
}

#[test]
fn role_limits_hold_on_every_device() {
    let access = people();
    let mut ann = team(access.clone());
    setup(&mut ann);
    // Contributor: Write, but may not delete issues, change cycles or edit others' issues
    ann.write("ann-d", "ann", 0, NOW, vec![
        (k(Entity::Role, "contributor", "role"), json!({ "id": "", "name": "Contributor", "rung": "write", "limits": ["deleteIssues", "editCycles", "editOthers", "complete"] })),
        (k(Entity::Person, "bob", "role"), json!("contributor")),
    ]);
    issue(&mut ann, "ann", "a1", "Ann's");
    let mut bob = team(access.clone());
    bob.receive(ann.changes().to_vec(), NOW);
    // a modified client writes what its role forbids
    issue(&mut bob, "bob", "b1", "Bob's");
    set(&mut bob, "bob", "b1", "deleted", json!(true));
    set(&mut bob, "bob", "a1", "title", json!("bob was here"));
    set(&mut bob, "bob", "b1", "status", json!("done"));
    set(&mut bob, "bob", "b1", "priority", json!(2));
    bob.write("bob-d", "bob", 0, NOW, vec![(k(Entity::Cycle, "c1", "cycle"), json!({ "id": "", "number": 1, "start": "2026-01-05", "end": "2026-01-18" }))]);
    // a commenter changes a status; a guest edits a field
    let mut cat = team(access.clone());
    cat.receive(bob.changes().to_vec(), NOW);
    set(&mut cat, "cat", "b1", "status", json!("doing"));
    set(&mut cat, "cat", "a1", "assignee", json!("cat"));
    // a change claiming Ann, signed by Cat's device
    let mut forged = cat.changes().last().unwrap().clone();
    forged.stamp.lamport += 100;
    forged.author = "ann".into();
    forged.key = ik("a1", "title");
    forged.value = json!("forged");
    let mut other = team(access.clone());
    other.receive(cat.changes().to_vec(), NOW);
    other.receive([forged], NOW);
    for t in [&mut ann, &mut other] {
        t.receive(cat.changes().to_vec(), NOW);
        let b1 = t.issue(&id("b1")).expect("Bob's issue stands");
        assert!(!b1.deleted);
        assert_eq!(b1.status, "todo");
        assert_eq!(b1.priority, Priority(2), "his own issue's other fields count");
        assert_eq!(t.issue(&id("a1")).unwrap().title, "Ann's");
        assert_eq!(t.issue(&id("a1")).unwrap().assignee, None);
        assert!(t.cycles().is_empty());
    }
    // someone without Manage cannot give themselves a role
    bob.write("bob-d", "bob", 0, NOW, vec![(k(Entity::Person, "bob", "role"), json!("admin"))]);
    ann.receive(bob.changes().to_vec(), NOW);
    assert_eq!(ann.role_of("bob", Rung::Write).id, "contributor");
    // a demotion counts on writes judged after it on every device
    access.set("bob", Rung::Comment);
    let mut fresh = team(access.clone());
    fresh.receive(ann.changes().to_vec(), NOW);
    // the stand-in access record has no history: judged as Comment now, his
    // issue is one from someone without Write, so it shows at triage
    assert_eq!(fresh.issue(&id("b1")).unwrap().status, "triage");
}

#[test]
fn offline_week_merges() {
    let access = people();
    let mut a = team(access.clone());
    setup(&mut a);
    for n in 0..20 {
        issue(&mut a, "ann", &format!("i{n}"), &format!("Issue {n}"));
    }
    let mut b = team(access.clone());
    b.receive(a.changes().to_vec(), NOW);
    // a week offline: both edit the same issues
    for day in 0..7 {
        for n in 0..20 {
            let id = format!("i{n}");
            if (n + day) % 3 == 0 {
                set(&mut a, "ann", &id, "title", json!(format!("ann {day} {n}")));
            }
            if (n + day) % 2 == 0 {
                set(&mut b, "bob", &id, "priority", json!((day % 4) + 1));
                set(&mut b, "bob", &id, "status", json!(if day % 2 == 0 { "doing" } else { "review" }));
            }
            if n % 5 == day % 5 {
                set(&mut a, "ann", &id, "status", json!("done"));
            }
        }
        b.write("bob-d", "bob", 0, NOW, vec![(ik("i1", "label:bug"), json!(day % 2 == 0))]);
    }
    let ann_changes = a.changes().len();
    let bob_changes = b.changes().len();
    sync(&mut a, &mut b);
    assert_eq!(a.changes().len(), b.changes().len());
    let mut ia = a.issues();
    let mut ib = b.issues();
    ia.sort_by(|x, y| x.id.cmp(&y.id));
    ib.sort_by(|x, y| x.id.cmp(&y.id));
    assert_eq!(ia, ib);
    // every change of both is in the activity logs
    let logged: usize = (0..20).map(|n| a.activity(&id(&format!("i{n}"))).len()).sum();
    let issue_changes = a.changes().iter().filter(|c| c.key.entity == Entity::Issue).count();
    assert_eq!(logged, issue_changes);
    assert!(ann_changes > 0 && bob_changes > 0);
    // a field both changed shows both changes
    let i0 = a.activity(&id("i0"));
    assert!(i0.iter().any(|x| x.who == "ann" && x.field == "status"));
    assert!(i0.iter().any(|x| x.who == "bob" && x.field == "status"));
}

#[test]
fn numbers_unique_or_shown() {
    let access = people();
    let mut t = team(access.clone());
    setup(&mut t);
    let block = |first, device: &str| Block { team: TEAM.into(), first, last: first + 9, device: device.into(), sig: "local".into() };
    issue(&mut t, "ann", "n1", "one");
    t.write("ann-d", "ann", 0, NOW, vec![(ik("n1", "number"), claim(1, &block(1, "ann-d")))]);
    assert_eq!(t.issue(&id("n1")).unwrap().number, Some(1));
    // numbered outside its block, from another device's block, or unsigned
    issue(&mut t, "bob", "n2", "two");
    t.write("bob-d", "bob", 0, NOW, vec![(ik("n2", "number"), claim(42, &block(1, "bob-d")))]);
    assert_eq!(t.issue(&id("n2")).unwrap().number, None);
    t.write("bob-d", "bob", 0, NOW, vec![(ik("n2", "number"), claim(2, &block(1, "ann-d")))]);
    assert_eq!(t.issue(&id("n2")).unwrap().number, None);
    let mut unsigned = block(11, "bob-d");
    unsigned.sig = "forged".into();
    t.write("bob-d", "bob", 0, NOW, vec![(ik("n2", "number"), claim(11, &unsigned))]);
    assert_eq!(t.issue(&id("n2")).unwrap().number, None);
    // someone else's device writes the number of an issue it did not make
    t.write("ann-d", "ann", 0, NOW, vec![(ik("n2", "number"), claim(3, &block(1, "ann-d")))]);
    assert_eq!(t.issue(&id("n2")).unwrap().number, None);
    // a Worker that signed one block twice: both issues show the clash
    t.write("bob-d", "bob", 0, NOW, vec![(ik("n2", "number"), claim(1, &block(1, "bob-d")))]);
    assert_eq!(t.issue(&id("n2")).unwrap().number, Some(1));
    assert!(t.issue(&id("n1")).unwrap().clash && t.issue(&id("n2")).unwrap().clash);
}

#[test]
fn timer_rules_idempotent() {
    let access = people();
    let mut a = team(access.clone());
    setup(&mut a);
    a.write("ann-d", "ann", 0, NOW, vec![
        (k(Entity::Team, "", "cycleWeeks"), json!(2)),
        (k(Entity::Team, "", "cycleStart"), json!("2025-11-03")),
        (k(Entity::Template, &tid("ann", "standup"), "template"), template("ann", "standup", "Plan the week", None, None)),
    ]);
    a.write("ann-d", "ann", 0, NOW - 200 * 86_400, vec![
        created("old"),
        (ik("old", "title"), json!("Done long ago")),
        (ik("old", "status"), json!("done")),
    ]);
    let mut b = team(access.clone());
    b.receive(a.changes().to_vec(), NOW);
    let day = Date::from_unix(NOW);
    // both devices run every rule at once
    for (t, dev) in [(&mut a, "ann-d"), (&mut b, "bob-d")] {
        let who = &dev[..3];
        let mut w = rules::wanted_cycles(t, day);
        w.extend(rules::to_archive(t, day));
        for (id, tpl, d, version) in rules::due_occurrences(t, day) {
            w.extend(rules::occurrence_writes(&id, &tpl, d, version));
        }
        t.write(dev, who, 0, NOW, w);
    }
    sync(&mut a, &mut b);
    for t in [&a, &b] {
        assert_eq!(t.cycles().len(), 4, "the current cycle and the next three, once");
        let occurrences: Vec<_> = t.issues().into_iter().filter(|i| i.template.as_deref() == Some(tid("ann", "standup").as_str())).collect();
        assert_eq!(occurrences.len(), 1, "one issue per occurrence");
        assert_eq!(occurrences[0].due, Date::parse("2025-12-15"));
        assert_eq!(t.issue(&id("old")).unwrap().archived.as_deref(), Some("2025Q2"));
        assert!(rules::wanted_cycles(t, day).is_empty() && rules::due_occurrences(t, day).is_empty() && rules::to_archive(t, day).is_empty());
    }
    // rollover: an unfinished issue of an ended cycle shows in the current one
    let cycles = a.cycles();
    let ended = rules::cycle_id(TEAM, Date::parse("2025-11-17").unwrap());
    a.write("ann-d", "ann", 0, NOW, vec![(k(Entity::Cycle, &ended, "cycle"), json!({ "id": "", "number": 2, "start": "2025-11-17", "end": "2025-11-30" }))]);
    set(&mut a, "ann", "old", "cycle", json!(ended));
    issue(&mut a, "ann", "late", "Not done");
    set(&mut a, "ann", "late", "cycle", json!(ended));
    let cycles_now = a.cycles();
    let late = a.issue(&id("late")).unwrap();
    let (shown, carried) = rules::shown_cycle(&a, &cycles_now, &late, day);
    assert!(carried);
    assert_eq!(shown, rules::current_cycle(&a, day).map(|c| c.id));
    assert_eq!(late.cycle.as_deref(), Some(ended.as_str()), "the plan is kept");
    let old = a.issue(&id("old")).unwrap();
    assert_eq!(rules::shown_cycle(&a, &cycles_now, &old, day), (Some(ended), false));
    assert!(!cycles.is_empty());
}

fn tid(author: &str, nonce: &str) -> String {
    rules::template_id(author, nonce)
}

fn template(author: &str, nonce: &str, title: &str, status: Option<&str>, assignee: Option<&str>) -> Value {
    json!({ "id": "", "title": title, "repeat": { "every": "weeks", "weeks": 1, "weekday": 0 }, "from": "2025-11-01", "status": status,
            "assignee": assignee, "labels": ["bug"], "stopped": false, "author": author, "nonce": nonce })
}

fn occurrence(t: &mut Team, dev: &str, who: &str, now: i64) -> Vec<String> {
    let day = Date::from_unix(now);
    let mut made = vec![];
    for (id, tpl, d, version) in rules::due_occurrences(t, day) {
        t.write(dev, who, 0, now, rules::occurrence_writes(&id, &tpl, d, version));
        made.push(id);
    }
    made
}

#[test]
fn recurring_issues_carry_their_author_not_the_device() {
    let access = people();
    let mut a = team(access.clone());
    setup(&mut a);
    // Bob's role may not complete issues, so his template naming Done is refused
    a.write("ann-d", "ann", 0, NOW, vec![
        (k(Entity::Role, "contributor", "role"), json!({ "id": "", "name": "Contributor", "rung": "write", "limits": ["complete"] })),
        (k(Entity::Person, "bob", "role"), json!("contributor")),
    ]);
    let (closing, plants) = (tid("bob", "closing"), tid("bob", "plants"));
    a.write("bob-d", "bob", 0, NOW, vec![(k(Entity::Template, &closing, "template"), template("bob", "closing", "Close it", Some("done"), None))]);
    assert!(a.templates().is_empty());
    // a template id that is not made from its named author, or another's
    // template overwritten by someone without Manage, counts for nothing
    a.write("bob-d", "bob", 0, NOW, vec![(k(Entity::Template, "forged", "template"), template("bob", "x", "Forged", None, None))]);
    a.write("bob-d", "bob", 0, NOW, vec![(k(Entity::Template, &plants, "template"), template("bob", "plants", "Water the plants", Some("todo"), Some("cat")))]);
    a.write("cat-d", "cat", 0, NOW, vec![(k(Entity::Template, &plants, "template"), template("bob", "plants", "Hijacked", Some("todo"), None))]);
    assert_eq!(a.templates().len(), 1);
    // Ann's device, an owner's, notices it and makes the occurrence
    let made = occurrence(&mut a, "ann-d", "ann", NOW);
    assert_eq!(made.len(), 1);
    let oid = made[0].clone();
    let i = a.issue(&oid).unwrap();
    assert_eq!((i.title.as_str(), i.status.as_str(), i.assignee.as_deref(), i.creator.as_str()), ("Water the plants", "todo", Some("cat"), "bob"));
    // Ann (Manage) edits the template later: the made issue keeps its author
    // and its fields
    a.write("ann-d", "ann", 0, NOW, vec![(k(Entity::Template, &plants, "template"), template("bob", "plants", "Renamed", Some("todo"), Some("ann")))]);
    let i = a.issue(&oid).unwrap();
    assert_eq!((i.title.as_str(), i.assignee.as_deref(), i.creator.as_str()), ("Water the plants", Some("cat"), "bob"));
    // creates that name a template without a counted version, a day off its
    // schedule, a future day, other fields than the version's, or a nonce
    // beside a template, count for nothing
    let version = serde_json::to_value(a.reg(&Key::new(Entity::Template, &plants, "template")).unwrap().stamp).unwrap();
    let day = Date::from_unix(NOW);
    let monday = day.add_days(-(day.weekday() as i32));
    let base = |d: Date| { let mut v = json!({ "title": "Renamed", "status": "todo", "assignee": "ann", "labels": ["bug"], "template": plants, "day": d, "version": version }); v["day"] = json!(d); v };
    let off = monday.add_days(1);
    let future = monday.add_days(7);
    let mut wrong = base(monday.add_days(-7));
    wrong["title"] = json!("Something else");
    let mut nonce_too = base(monday.add_days(-14));
    nonce_too["nonce"] = json!("n");
    for (d, v) in [(off, base(off)), (future, base(future)), (monday.add_days(-7), wrong), (monday.add_days(-14), nonce_too)] {
        a.write("ann-d", "ann", 0, NOW, vec![(k(Entity::Issue, &rules::occurrence_id(&plants, d), "created"), v)]);
        assert!(a.issue(&rules::occurrence_id(&plants, d)).is_none(), "{d}");
    }
    let past = monday.add_days(-21);
    a.write("ann-d", "ann", 0, NOW, vec![(k(Entity::Issue, &rules::occurrence_id(&plants, past), "created"), base(past))]);
    assert_eq!(a.issue(&rules::occurrence_id(&plants, past)).map(|i| i.creator), Some("bob".to_string()));
    let fake = rules::occurrence_id(&closing, monday);
    a.write("ann-d", "ann", 0, NOW, vec![(k(Entity::Issue, &fake, "created"), json!({ "template": closing, "day": monday, "version": version, "title": "Close it", "status": "done", "assignee": null, "labels": ["bug"] }))]);
    assert!(a.issue(&fake).is_none());
    // a template whose author lost Write makes no issue, whoever notices
    access.set("bob", Rung::Comment);
    let mut fresh = team(access.clone());
    fresh.receive(a.changes().to_vec(), NOW);
    assert!(fresh.issue(&oid).is_none());
    assert!(occurrence(&mut fresh, "ann-d", "ann", NOW).iter().all(|id| fresh.issue(id).is_none()));
}

#[test]
fn activity_times_clamped() {
    let access = people();
    let mut a = team(access.clone());
    setup(&mut a);
    issue(&mut a, "ann", "i", "x");
    let mut b = team(access.clone());
    b.receive(a.changes().to_vec(), NOW);
    // a change claiming next week
    b.write("bob-d", "bob", 0, NOW + 7 * 86_400, vec![(ik("i", "priority"), json!(1))]);
    // and one backdated before what it follows
    b.write("bob-d", "bob", 0, NOW - 86_400, vec![(ik("i", "priority"), json!(2))]);
    a.receive(b.changes().to_vec(), NOW);
    let act = a.activity(&id("i"));
    let future = act.iter().find(|x| x.to == json!(1)).unwrap();
    assert_eq!(future.at, NOW + 300);
    let back = act.iter().find(|x| x.to == json!(2)).unwrap();
    assert!(back.at >= future.at, "never before the change it follows");
}

/// Two edits of one field made apart: the one from the device that had made
/// or seen more changes stands on both, whatever the clocks say, and the
/// activity ends with the edit that stands (store.rs, `standing`)
#[test]
fn edits_apart_stand_by_changes_seen_not_the_clock() {
    let access = people();
    let mut a = team(access.clone());
    setup(&mut a);
    issue(&mut a, "ann", "i", "Gate");
    let mut b = team(access);
    b.receive(a.changes().to_vec(), NOW);
    // Ann renames it at ten, after another change; Bob an hour later
    a.write("ann-d", "ann", 0, NOW, vec![(ik("i", "priority"), json!(1))]);
    a.write("ann-d", "ann", 0, NOW, vec![(ik("i", "title"), json!("Ann's, at ten"))]);
    b.write("bob-d", "bob", 0, NOW + 3600, vec![(ik("i", "title"), json!("Bob's, at eleven"))]);
    let (ca, cb) = (a.changes().to_vec(), b.changes().to_vec());
    a.receive(cb, NOW + 7200);
    b.receive(ca, NOW + 7200);
    for t in [&a, &b] {
        assert_eq!(t.issue(&id("i")).unwrap().title, "Ann's, at ten");
        let titles: Vec<Value> = t.activity(&id("i")).into_iter().filter(|x| x.field == "title").map(|x| x.to).collect();
        assert_eq!(titles, [json!("Gate"), json!("Bob's, at eleven"), json!("Ann's, at ten")]);
    }
}

#[test]
fn sub_issue_moves_never_loop() {
    let access = people();
    let mut a = team(access.clone());
    setup(&mut a);
    issue(&mut a, "ann", "x", "x");
    issue(&mut a, "ann", "y", "y");
    let mut b = team(access.clone());
    b.receive(a.changes().to_vec(), NOW);
    set(&mut a, "ann", "x", "parent", json!(id("y")));
    set(&mut b, "bob", "y", "parent", json!(id("x")));
    sync(&mut a, &mut b);
    for t in [&a, &b] {
        let (px, py) = (t.issue(&id("x")).unwrap().parent, t.issue(&id("y")).unwrap().parent);
        assert!(px.is_none() || py.is_none(), "no loop: {px:?} {py:?}");
        assert!(px.is_some() || py.is_some(), "one move stands");
    }
    assert_eq!(a.issue(&id("x")).unwrap().parent, b.issue(&id("x")).unwrap().parent);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    /// Any changes, taken in any order and any number of times, give the
    /// same issues on every device
    #[test]
    fn merges_converge(ops in proptest::collection::vec((0usize..4, 0usize..6, 0usize..8, 0u64..5), 1..80), seed in any::<u64>()) {
        let access = people();
        let who = ["ann", "bob", "cat", "gus"];
        let mut src = team(access.clone());
        setup(&mut src);
        let mut replicas: Vec<Team> = (0..4).map(|_| { let mut t = team(access.clone()); t.receive(src.changes().to_vec(), NOW); t }).collect();
        for (w, i, f, v) in ops {
            let name = format!("p{i}");
            let id = id(&name);
            let r = &mut replicas[w];
            let val = match f {
                0 => (k(Entity::Issue, &id, "created"), json!({ "nonce": name })),
                1 => (k(Entity::Issue, &id, "title"), json!(format!("t{v}"))),
                2 => (k(Entity::Issue, &id, "status"), json!(["todo", "doing", "done", "triage", "cancelled"][v as usize])),
                3 => (k(Entity::Issue, &id, "parent"), json!(self::id(&format!("p{v}")))),
                4 => (k(Entity::Issue, &id, "label:bug"), json!(v % 2 == 0)),
                5 => (k(Entity::Issue, &id, "accepted"), json!(true)),
                6 => (k(Entity::Person, who[v as usize % 4], "role"), json!(["member", "viewer", "admin", "commenter", "x"][v as usize])),
                _ => (k(Entity::Issue, &id, "deleted"), json!(v == 0)),
            };
            r.write(&format!("{}-d", who[w]), who[w], 0, NOW, vec![val]);
        }
        let mut all: Vec<Change> = replicas.iter().flat_map(|r| r.changes().to_vec()).collect();
        let mut rng = seed;
        let mut views = vec![];
        for _ in 0..3 {
            // a shuffled order, with repeats
            for i in (1..all.len()).rev() {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                all.swap(i, (rng >> 33) as usize % (i + 1));
            }
            let mut t = team(access.clone());
            t.receive(all.iter().cloned(), NOW);
            t.receive(all.iter().take(all.len() / 2).cloned(), NOW);
            let mut is = t.issues();
            is.sort_by(|x, y| x.id.cmp(&y.id));
            views.push(is);
        }
        prop_assert_eq!(&views[0], &views[1]);
        prop_assert_eq!(&views[1], &views[2]);
    }

    /// No sequence of writes, by anyone, makes someone other than the first
    /// creator an issue's or a comment's creator
    #[test]
    fn creator_never_changes(ops in proptest::collection::vec((0usize..5, 0usize..3, 0u64..4, any::<bool>()), 1..40), seed in any::<u64>()) {
        let access = people();
        let who = ["ann", "bob", "cat", "gus", "rex"];
        let mut src = team(access.clone());
        setup(&mut src);
        let target = id("a1");
        let comment = rules::comment_id("bob", "c1");
        src.write("ann-d", "ann", 0, NOW, vec![created("a1"), (ik("a1", "title"), json!("Ann's"))]);
        src.write("bob-d", "bob", 0, NOW, vec![(k(Entity::Comment, &comment, "created"), json!({ "issue": target, "text": "Bob's", "nonce": "c1" }))]);
        let mut all = src.changes().to_vec();
        let mut t = team(access.clone());
        t.receive(all.iter().cloned(), NOW);
        for (w, what, nonce, low) in ops {
            let me = who[w];
            let mut c = match what {
                0 => t.write(&format!("{me}-d"), me, 0, NOW, vec![(ik("a1", "created"), json!({ "nonce": format!("x{nonce}") }))]),
                1 => t.write(&format!("{me}-d"), me, 0, NOW, vec![(ik("a1", "created"), json!({ "template": "t", "day": "2025-12-15" }))]),
                _ => t.write(&format!("{me}-d"), me, 0, NOW, vec![(k(Entity::Comment, &comment, "created"), json!({ "issue": target, "text": "mine", "nonce": format!("x{nonce}") }))]),
            };
            // a forged early stamp
            if low {
                for x in c.iter_mut() { x.stamp.lamport = 0; }
                t.receive(c.clone(), NOW);
            }
            all.extend(c);
            prop_assert_eq!(t.creator(&target).map(|c| c.0), Some("ann".to_string()));
            prop_assert_eq!(t.comments(&target).first().map(|c| (c.by.clone(), c.text.clone())), Some(("bob".to_string(), "Bob's".to_string())));
        }
        // in any order, on a fresh device
        let mut rng = seed;
        for i in (1..all.len()).rev() {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            all.swap(i, (rng >> 33) as usize % (i + 1));
        }
        let mut fresh = team(access.clone());
        fresh.receive(all, NOW);
        prop_assert_eq!(fresh.creator(&target).map(|c| c.0), Some("ann".to_string()));
        prop_assert_eq!(fresh.issue(&target).map(|i| i.title), Some("Ann's".to_string()));
        prop_assert_eq!(fresh.comments(&target).len(), 1);
    }

    /// Random writes of templates and creates, by anyone: an issue's creator
    /// never changes, and every recurring issue shown is on a day its
    /// template version comes on
    #[test]
    fn occurrences_only_on_schedule(ops in proptest::collection::vec((0usize..4, 0usize..6, -40i32..10, 0u32..3), 1..40)) {
        let access = people();
        let who = ["ann", "bob", "cat", "gus"];
        let mut t = team(access.clone());
        setup(&mut t);
        let mut creators: std::collections::HashMap<String, String> = Default::default();
        for (w, what, off, weekday) in ops {
            let me = who[w];
            let dev = format!("{me}-d");
            let day = Date::from_unix(NOW).add_days(off);
            match what {
                0 | 1 => {
                    let mut v = template(who[(w + what) % 4], "r", "Recurring", Some("todo"), None);
                    v["repeat"]["weekday"] = json!(weekday);
                    t.write(&dev, me, 0, NOW, vec![(k(Entity::Template, &tid(who[(w + what) % 4], "r"), "template"), v)]);
                }
                2 => { occurrence(&mut t, &dev, me, NOW + off as i64 * 86_400); }
                _ => {
                    // a create of someone's choosing for any day
                    let owner = who[(w + 1) % 4];
                    let tpl = tid(owner, "r");
                    let version = t.reg(&Key::new(Entity::Template, &tpl, "template")).map(|r| serde_json::to_value(r.stamp).unwrap()).unwrap_or(json!(null));
                    let v = json!({ "title": "Recurring", "status": "todo", "assignee": null, "labels": ["bug"], "template": tpl, "day": day, "version": version });
                    t.write(&dev, me, 0, NOW, vec![(k(Entity::Issue, &rules::occurrence_id(&tpl, day), "created"), v)]);
                }
            }
            for i in t.issues() {
                let c = t.creator(&i.id).unwrap();
                if let Some(old) = creators.insert(i.id.clone(), c.0.clone()) {
                    prop_assert_eq!(old, c.0.clone());
                }
                let r = t.reg(&Key::new(Entity::Issue, &i.id, "created")).unwrap();
                let stamp: commonty_projects::store::Stamp = serde_json::from_value(r.value["version"].clone()).unwrap();
                let ch = t.changes().iter().find(|x| x.stamp == stamp).unwrap();
                let tpl: Template = serde_json::from_value(ch.value.clone()).unwrap();
                prop_assert!(rules::on_schedule(&tpl, i.due.unwrap()));
                prop_assert!(i.due.unwrap() <= Date::from_unix(r.at));
                prop_assert_eq!(&c.0, &tpl.author);
            }
        }
    }

    /// P17: the filter parser finishes, within its bound, on any input
    #[test]
    fn filter_parser_bounded(s in "\\PC{0,3000}") {
        let started = std::time::Instant::now();
        let _ = filter::parse(&s);
        prop_assert!(started.elapsed() < std::time::Duration::from_millis(50));
    }

    #[test]
    fn filter_parser_bounded_structured(parts in proptest::collection::vec(("[-]?", "(assignee|status|label|priority|due|is|has|cycle|x)", "[:<>=]{0,3}", "[\"a-z0-9,]{0,12}"), 0..200)) {
        let s: String = parts.iter().map(|(n, k, o, v)| format!("{n}{k}{o}{v} ")).collect();
        let started = std::time::Instant::now();
        let r = filter::parse(&s);
        if let Ok(f) = r { prop_assert!(f.terms.len() <= filter::MAX_TERMS); }
        prop_assert!(started.elapsed() < std::time::Duration::from_millis(50));
    }
}
