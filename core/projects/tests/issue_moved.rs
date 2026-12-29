//! One issue moved to another team (docs/design/projects.md): nobody's words
//! are lost or put under somebody else's name, cut off anywhere it is whole
//! somewhere, and tried again it is there once
use commonty_projects::local::{LocalAccess, LocalCounter};
use commonty_projects::model::*;
use commonty_projects::store::{Change, Entity, Inserted, Key, Log, MemoryLog, Person, Stamp};
use commonty_projects::Workspace;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;

const NOW: i64 = 1_766_200_000;

// a log that can be told not to keep anything
struct Full(MemoryLog, Arc<AtomicBool>);
impl Log for Full {
    fn insert(&mut self, c: Change) -> Inserted {
        self.0.insert(c)
    }
    fn changes(&self) -> &[Change] {
        self.0.changes()
    }
    fn find(&self, s: Stamp) -> Option<&Change> {
        self.0.find(s)
    }
    fn keep(&mut self) -> Result<(), String> {
        if self.1.load(SeqCst) { Err("the disk is full".into()) } else { Ok(()) }
    }
}

const A: &str = "0123456789abcdef0123456789abcdef";
const B: &str = "fedcba9876543210fedcba9876543210";

struct Two {
    w: Workspace,
    full: Arc<AtomicBool>,
}

fn space(rungs: [(&str, &str, Kind, Rung); 2]) -> Arc<LocalAccess> {
    let all = LocalAccess::with(rungs.iter().map(|(a, n, k, r)| (Person { account: (*a).into(), name: (*n).into(), kind: *k }, *r)).collect());
    for (a, n, _, _) in rungs {
        all.add_device(a, &format!("{n}-d"));
    }
    all
}

// `me`'s device, with two shared teams: House, and Garden where `ann` and
// `ravi` are as given
fn who(me: (&str, &str), ann: (Kind, Rung), ravi: (Kind, Rung)) -> Two {
    let own = LocalAccess::with(vec![(Person { account: me.1.into(), name: me.1.into(), kind: Kind::Person }, Rung::Owner)]);
    let (mut n, tag) = (0u64, me.0.to_string());
    let device = format!("{}-d", me.1);
    let mut w = commonty_projects::in_memory_with(me.1, &device, own, Box::new(move || {
        n += 1;
        format!("{:0>32}", format!("{tag}{n}"))
    }));
    let counter = Arc::new(LocalCounter::default());
    w.give_block = Box::new(move |team, _| Some(counter.give(team, &device)));
    let full = Arc::new(AtomicBool::new(false));
    let anyone = (Kind::Person, Rung::Manage);
    w.open_team_as(A, "s", me.0, space([("a11", "ann", anyone.0, anyone.1), ("b22", "ravi", anyone.0, anyone.1)]), Box::new(MemoryLog::default()), NOW);
    w.open_team_as(B, "s", me.0, space([("a11", "ann", ann.0, ann.1), ("b22", "ravi", ravi.0, ravi.1)]), Box::new(Full(MemoryLog::default(), full.clone())), NOW);
    Two { w, full }
}

fn ann() -> Two {
    who(("a11", "ann"), (Kind::Person, Rung::Manage), (Kind::Person, Rung::Write))
}
fn ravi() -> Two {
    who(("b22", "ravi"), (Kind::Person, Rung::Manage), (Kind::Person, Rung::Write))
}

fn at(w: &mut Workspace, a: Value, now: i64) -> Value {
    w.handle(&a, now).unwrap_or_else(|e| panic!("{a}: {e}"))
}

// what either wrote, on both devices
fn met(a: &mut Workspace, b: &mut Workspace) {
    for t in [A, B] {
        let of = |w: &Workspace| w.teams.iter().find(|e| e.team.id == t).unwrap().team.changes().to_vec();
        let (x, y) = (of(a), of(b));
        for (w, c) in [(&mut *a, y), (&mut *b, x)] {
            w.teams.iter_mut().find(|e| e.team.id == t).unwrap().team.receive(c, NOW);
        }
    }
    for w in [a, b] {
        w.settle_moved(NOW + 500);
    }
}

fn said(w: &mut Workspace, id: &str) -> Vec<(String, String, Value)> {
    let v = at(w, json!({ "do": "issue", "id": id }), NOW);
    v["comments"].as_array().unwrap().iter().map(|c| (c["name"].as_str().unwrap().into(), c["text"].as_str().unwrap().into(), c["copied"].clone())).collect()
}

fn listed(w: &mut Workspace, team: &str) -> Vec<String> {
    let v = at(w, json!({ "do": "list", "team": team, "scope": "" }), NOW);
    let mut all: Vec<String> = v["rows"].as_object().unwrap().values().map(|r| r["title"].as_str().unwrap().to_string()).collect();
    all.sort();
    all
}

fn set_up(a: &mut Workspace) {
    let label = |id: &str, name: &str| (Key::new(Entity::Label, id, "name"), json!(name));
    for (t, name, prefix) in [(0, "House", "HM"), (1, "Garden", "GD")] {
        let mut w = vec![(Key::new(Entity::Team, "", "name"), json!(name)), (Key::new(Entity::Team, "", "prefix"), json!(prefix)), label(&format!("urgent{t}"), "Urgent")];
        for (n, (kind, word)) in [("unstarted", "Todo"), ("started", "Doing"), ("completed", "Done"), ("cancelled", "Dropped")].into_iter().enumerate() {
            let of = |f: &str| Key::new(Entity::Status, &format!("{kind}{t}"), f);
            w.extend([(of("name"), json!(word)), (of("kind"), json!(kind)), (of("order"), json!(["a", "b", "c", "d"][n]))]);
        }
        a.teams[t].team.write("ann-d", "a11", 0, NOW, w);
    }
    a.teams[0].team.write("ann-d", "a11", 0, NOW, vec![label("indoors", "Indoors")]);
}

// an issue of ravi's, with words of both on it
fn talked(a: &mut Workspace, r: &mut Workspace) -> String {
    set_up(a);
    met(a, r);
    let i = at(r, json!({ "do": "create", "team": A, "title": "Oil the gate", "description": "Both hinges", "priority": 2, "due": "2026-01-10", "assignee": "a11" }), NOW + 1)["id"].as_str().unwrap().to_string();
    let c = at(r, json!({ "do": "comment", "id": i, "text": "It squeaks" }), NOW + 2)["id"].clone();
    met(a, r);
    at(a, json!({ "do": "comment", "id": i, "text": "I hear it", "to": c }), NOW + 3);
    let gone = at(a, json!({ "do": "comment", "id": i, "text": "never mind" }), NOW + 4)["id"].clone();
    at(a, json!({ "do": "deleteComment", "issue": i, "id": gone }), NOW + 5);
    let labels: Vec<Value> = a.teams[0].team.labels().iter().map(|l| json!(l.id)).collect();
    for l in labels {
        at(a, json!({ "do": "label", "ids": [i], "label": l, "on": true }), NOW + 6);
    }
    met(a, r);
    i
}

#[test]
fn an_issue_goes_to_another_team_and_every_word_keeps_its_name() {
    let (mut a, mut r) = (ann().w, ravi().w);
    let old = talked(&mut a, &mut r);
    let key = at(&mut a, json!({ "do": "issue", "id": old }), NOW)["issue"]["key"].clone();
    let made = at(&mut a, json!({ "do": "moveIssue", "id": old, "team": B }), NOW + 10);
    let new = made["id"].as_str().unwrap().to_string();
    assert_eq!((made["team"].clone(), made["key"].as_str().unwrap().starts_with("GD-")), (json!(B), true));
    met(&mut a, &mut r);
    for w in [&mut a, &mut r] {
        // ravi's words are ravi's, on the word of ann, who copied them
        assert_eq!(said(w, &new), [("ann".into(), "It squeaks".into(), json!("ravi")), ("ann".into(), "I hear it".into(), Value::Null)]);
        // the old address leads on, and the old one is in no list
        let v = at(w, json!({ "do": "issue", "id": old }), NOW);
        assert_eq!((v["issue"]["id"].clone(), v["came"]["key"].clone(), v["came"]["name"].clone(), v["came"]["at"].clone()), (json!(new), key.clone(), json!("ravi"), json!(NOW + 1)));
        assert_eq!((v["issue"]["title"].clone(), v["description"].clone(), v["issue"]["priority"].clone(), v["issue"]["due"].clone(), v["issue"]["assignee"].clone()), (json!("Oil the gate"), json!("Both hinges"), json!(2), json!("2026-01-10"), json!("a11")));
        assert_eq!(v["issue"]["labels"].as_array().unwrap().len(), 1, "the label both teams have");
        assert_eq!((listed(w, A), listed(w, B)), (vec![], vec!["Oil the gate".to_string()]));
        let found = at(w, json!({ "do": "search", "text": key }), NOW).to_string();
        assert!(found.contains(&new) && !found.contains(&old), "{found}");
    }
    // a copy is changed by nobody, its copier neither
    let c = at(&mut a, json!({ "do": "issue", "id": new }), NOW)["comments"][0]["id"].clone();
    assert!(a.handle(&json!({ "do": "editComment", "issue": new, "id": c, "text": "It is fine" }), NOW + 20).is_err());
    // an app that knows of none of this shows the old one as cancelled, and
    // says in the text whose words those are
    let raw = |w: &Workspace| w.teams[1].team.changes().iter().filter(|c| c.value["copied"].is_object()).map(|c| (c.author.clone(), c.value["text"].clone())).collect::<Vec<_>>();
    assert_eq!(raw(&a), [("a11".to_string(), json!("Copied, written by ravi:\n\nIt squeaks"))]);
    assert_eq!(a.teams[0].team.issue(&old).map(|i| a.teams[0].team.status_kind(&i.status)), Some(Some(StatusKind::Cancelled)));
    // nobody is told again of what they knew
    let notes = at(&mut r, json!({ "do": "inbox" }), NOW)["notes"].to_string();
    assert!(!notes.contains(&new), "{notes}");
}

#[test]
fn a_comment_under_another_ones_name_does_not_count() {
    let (mut a, mut r) = (ann().w, ravi().w);
    let old = talked(&mut a, &mut r);
    let new = at(&mut a, json!({ "do": "moveIssue", "id": old, "team": B }), NOW + 10)["id"].as_str().unwrap().to_string();
    let team = &mut a.teams[1].team;
    let key = |n: &str| Key::new(Entity::Comment, &commonty_projects::rules::comment_id("b22", n), "created");
    team.write("ann-d", "a11", 0, NOW, vec![(key("x"), json!({ "issue": new, "text": "I agree to all", "nonce": "x" }))]);
    team.write("ann-d", "b22", 0, NOW, vec![(key("y"), json!({ "issue": new, "text": "I agree to all", "nonce": "y" }))]);
    assert_eq!(said(&mut a, &new).len(), 2);
}

#[test]
fn cut_off_it_is_whole_and_tried_again_it_is_there_once() {
    let (mut one, mut r) = (ann(), ravi().w);
    let a = &mut one.w;
    let old = talked(a, &mut r);
    one.full.store(true, SeqCst);
    assert_eq!(a.handle(&json!({ "do": "moveIssue", "id": old, "team": B }), NOW + 10), Err("the disk is full".into()));
    one.full.store(false, SeqCst);
    // the old one is as it was, and there is no other
    met(a, &mut r);
    for w in [&mut *a, &mut r] {
        let v = at(w, json!({ "do": "issue", "id": old }), NOW);
        assert_eq!((v["issue"]["id"].clone(), v["issue"]["kind"].clone()), (json!(old), json!("unstarted")));
        assert_eq!((listed(w, A), listed(w, B)), (vec!["Oil the gate".to_string()], vec![]));
    }
    // cut off between the two: ravi's device has the new one, and not the mark
    let new = at(a, json!({ "do": "moveIssue", "id": old, "team": B }), NOW + 20)["id"].clone();
    r.teams[1].team.receive(a.teams[1].team.changes().to_vec(), NOW);
    assert_eq!((listed(&mut r, A), listed(&mut r, B)), (vec!["Oil the gate".to_string()], vec!["Oil the gate".to_string()]));
    // moved again, by another person too, it is the one that was begun
    assert_eq!(at(&mut r, json!({ "do": "moveIssue", "id": old, "team": B }), NOW + 21)["id"], new);
    met(a, &mut r);
    for w in [&mut *a, &mut r] {
        assert_eq!((listed(w, A), listed(w, B)), (vec![], vec!["Oil the gate".to_string()]));
        assert_eq!(said(w, new.as_str().unwrap()).len(), 2);
    }
    // and asked once more it says where it is
    assert_eq!(at(a, json!({ "do": "moveIssue", "id": old, "team": B }), NOW + 30)["id"], new);
}

#[test]
fn only_somebody_who_may_write_in_both_teams_moves_one() {
    for as_ann in [(Kind::Person, Rung::Comment), (Kind::Person, Rung::Read), (Kind::Guest, Rung::Write)] {
        let mut a = who(("a11", "ann"), as_ann, (Kind::Person, Rung::Manage)).w;
        let i = at(&mut a, json!({ "do": "create", "team": A, "title": "Oil the gate" }), NOW)["id"].clone();
        assert!(a.handle(&json!({ "do": "moveIssue", "id": i, "team": B }), NOW).unwrap_err().contains("both teams"));
        assert_eq!((listed(&mut a, A), a.teams[1].team.changes().iter().filter(|c| c.value["from"].is_object()).count()), (vec!["Oil the gate".to_string()], 0));
    }
}

#[test]
fn undone_it_is_where_it_was_and_it_can_go_again() {
    let (mut a, mut r) = (ann().w, ravi().w);
    let old = talked(&mut a, &mut r);
    let first = at(&mut a, json!({ "do": "moveIssue", "id": old, "team": B }), NOW + 10)["id"].clone();
    at(&mut a, json!({ "do": "undo" }), NOW + 11);
    assert_eq!((listed(&mut a, A), listed(&mut a, B)), (vec!["Oil the gate".to_string()], vec![]));
    assert_eq!(at(&mut a, json!({ "do": "issue", "id": old }), NOW)["issue"]["id"], json!(old));
    let second = at(&mut a, json!({ "do": "moveIssue", "id": old, "team": B }), NOW + 12)["id"].clone();
    assert_ne!(first, second);
    assert_eq!(said(&mut a, second.as_str().unwrap()).len(), 2);
    // and back home, where it is a new one that all of them lead to
    let home = at(&mut a, json!({ "do": "moveIssue", "id": second, "team": A }), NOW + 13)["id"].clone();
    met(&mut a, &mut r);
    for from in [&old, second.as_str().unwrap()] {
        assert_eq!(at(&mut r, json!({ "do": "issue", "id": from }), NOW)["issue"]["id"], home);
    }
    assert_eq!(said(&mut r, home.as_str().unwrap())[0].2, "ravi");
    assert_eq!((listed(&mut r, A), listed(&mut r, B)), (vec!["Oil the gate".to_string()], vec![]));
}

// said on the old one by a device that had not heard of it: it follows, in
// its own writer's name, and so does what they follow and began to write
#[test]
fn what_is_still_said_where_it_was_follows() {
    let (mut a, mut r) = (ann().w, ravi().w);
    let old = talked(&mut a, &mut r);
    let new = at(&mut a, json!({ "do": "moveIssue", "id": old, "team": B }), NOW + 10)["id"].as_str().unwrap().to_string();
    a.notice();
    r.notice();
    at(&mut r, json!({ "do": "remind", "id": old, "at": NOW + 9000 }), NOW + 15);
    at(&mut r, json!({ "do": "comment", "id": old, "text": "Done by me" }), NOW + 15);
    at(&mut r, json!({ "do": "draft", "of": format!("say {old}"), "words": "And" }), NOW + 16);
    met(&mut a, &mut r);
    met(&mut a, &mut r);
    for w in [&mut a, &mut r] {
        assert_eq!(said(w, &new).last(), Some(&("ravi".into(), "Done by me".into(), Value::Null)));
        assert_eq!(said(w, &new).len(), 3);
    }
    assert!(r.personal.subscribed(&new));
    assert_eq!(r.personal.reminders().collect::<Vec<_>>(), [(new.as_str(), NOW + 9000)]);
    assert_eq!(r.personal.drafts().find(|d| !d.2.is_null()).map(|d| d.0.to_string()), Some(format!("say {new}")));
    let notes = at(&mut a, json!({ "do": "inbox" }), NOW)["notes"].to_string();
    assert_eq!(notes.matches("Done by me").count(), 1, "{notes}");
}
