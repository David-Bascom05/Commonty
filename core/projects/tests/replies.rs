//! Answers and reactions to a comment (docs/design/projects.md, Comments): what
//! is kept, who counts, and that the version before them loses none
use commonty_projects::local::LocalAccess;
use commonty_projects::model::*;
use commonty_projects::store::{Change, Person};
use commonty_projects::Workspace;
use serde_json::{json, Value};
use std::sync::Arc;

const NOW: i64 = 1_766_200_000; // 2025-12-20

fn access() -> Arc<LocalAccess> {
    let p = |a: &str, kind, rung| (Person { account: a.into(), name: a.into(), kind }, rung);
    LocalAccess::with(vec![
        p("ann", Kind::Person, Rung::Owner),
        p("bob", Kind::Person, Rung::Write),
        p("gus", Kind::Guest, Rung::Comment),
    ])
}

fn ws(acc: Arc<dyn commonty_projects::Access>, me: &str) -> Workspace {
    let mut n = 0u64;
    let tag = me.to_string();
    let counter = Arc::new(commonty_projects::local::LocalCounter::default());
    let dev = format!("{me}-d");
    let mut w = commonty_projects::in_memory_with(me, &dev, acc, Box::new(move || {
        n += 1;
        format!("{:0>32}", format!("{tag}{n}"))
    }));
    let d = dev.clone();
    w.give_block = Box::new(move |team, _| (d == "ann-d").then(|| counter.give(team, &d)));
    w
}

fn ask(w: &mut Workspace, a: Value) -> Value {
    w.handle(&a, NOW).unwrap_or_else(|e| panic!("{a}: {e}"))
}


// one reads what the other wrote
fn pass(from: &Workspace, to: &mut Workspace) {
    let t = from.teams[0].team.id.clone();
    to.receive(&t, from.teams[0].team.changes().to_vec(), NOW).unwrap();
}

fn two() -> (Workspace, Workspace, String, String) {
    let acc = access();
    let (mut ann, mut bob) = (ws(acc.clone(), "ann"), ws(acc, "bob"));
    let team = ask(&mut ann, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" }))["id"].as_str().unwrap().to_string();
    let issue = ask(&mut ann, json!({ "do": "create", "team": team, "title": "Fix the gate" }))["id"].as_str().unwrap().to_string();
    let c = ask(&mut ann, json!({ "do": "comment", "id": issue, "text": "The hinge is loose" }))["id"].as_str().unwrap().to_string();
    bob.join(&team, "", ann.teams[0].team.changes().to_vec(), NOW);
    (ann, bob, issue, c)
}

fn comments(w: &mut Workspace, issue: &str) -> Vec<Value> {
    ask(w, json!({ "do": "issue", "id": issue }))["comments"].as_array().unwrap().clone()
}

#[test]
fn an_answer_stands_under_the_comment_that_began_it() {
    let (mut ann, mut bob, i, c) = two();
    let r = ask(&mut bob, json!({ "do": "comment", "id": i, "text": "Which one?", "to": c }))["id"].clone();
    pass(&bob, &mut ann);
    let again = ask(&mut ann, json!({ "do": "comment", "id": i, "text": "The lower", "to": r }))["id"].clone();
    let all = comments(&mut ann, &i);
    let to = |id: &Value| all.iter().find(|c| c["id"] == *id).unwrap()["to"].clone();
    assert_eq!((to(&r), to(&again), to(&json!(c))), (json!(c), json!(c), Value::Null));
    assert!(ann.handle(&json!({ "do": "comment", "id": i, "text": "x", "to": "nowhere" }), NOW).is_err());
    // the first one taken away: its answers stay
    ask(&mut ann, json!({ "do": "deleteComment", "issue": i, "id": c }));
    assert_eq!(comments(&mut ann, &i).iter().filter(|x| x["to"] == json!(c)).count(), 2);
}

#[test]
fn a_reaction_is_its_own_accounts() {
    let (mut ann, mut bob, i, c) = two();
    ask(&mut bob, json!({ "do": "react", "issue": i, "id": c, "emoji": "👍", "on": true }));
    for e in ["👍", "🎉"] {
        ask(&mut ann, json!({ "do": "react", "issue": i, "id": c, "emoji": e, "on": true }));
    }
    pass(&bob, &mut ann);
    let seen = |w: &mut Workspace| comments(w, &i)[0]["reactions"].clone();
    assert_eq!(seen(&mut ann), json!([{ "emoji": "🎉", "names": ["ann"], "mine": true }, { "emoji": "👍", "names": ["ann", "bob"], "mine": true }]));
    // ann's device writes one for bob: it counts for nobody, on no device
    let (mut forged, stamp) = {
        let all = ann.teams[0].team.changes();
        (all.iter().rfind(|x| x.key.field == "react:ann").unwrap().clone(), all.iter().map(|x| x.stamp.lamport).max().unwrap() + 1)
    };
    forged.key.field = "react:bob".into();
    forged.stamp.lamport = stamp;
    forged.value = json!(["👎"]);
    let team = ann.teams[0].team.id.clone();
    for w in [&mut ann, &mut bob] {
        let before = seen(w);
        w.receive(&team, vec![forged.clone()], NOW).unwrap();
        assert_eq!(seen(w), before);
        assert!(w.teams[0].team.changes().iter().any(|x| x.stamp == forged.stamp), "it is kept all the same");
    }
    // taken back, and that undone
    ask(&mut ann, json!({ "do": "react", "issue": i, "id": c, "emoji": "👍", "on": false }));
    assert_eq!(seen(&mut ann)[1], json!({ "emoji": "👍", "names": ["bob"], "mine": false }));
    ask(&mut ann, json!({ "do": "undo" }));
    assert_eq!(seen(&mut ann)[1]["names"], json!(["ann", "bob"]));
    for bad in ["", "ok", "👍 yes", "é", &"👍".repeat(20)] {
        assert!(ann.handle(&json!({ "do": "react", "issue": i, "id": c, "emoji": bad, "on": true }), NOW).is_err(), "{bad}");
    }
    for good in ["❤️", "1️⃣", "🅰️", "ℹ️", "🇩🇪", "👩‍👩‍👧‍👦", "Ⓜ️"] {
        ask(&mut ann, json!({ "do": "react", "issue": i, "id": c, "emoji": good, "on": true }));
    }
}

// replies.json: an issue and a comment by the version before answers and
// reactions (main at f1f0b48a4); answered and reacted to by this one; then
// that version changed the comment, the answer and the issue
#[test]
fn the_version_before_keeps_answers_and_reactions() {
    let v: Value = serde_json::from_str(include_str!("replies.json")).unwrap();
    let id = |k: &str| v[k].as_str().unwrap().to_string();
    let changes: Vec<Change> = serde_json::from_value(v["changes"].clone()).unwrap();
    let mut ann = ws(access(), "ann");
    ann.join(&id("team"), "", changes, NOW);
    let issue = ask(&mut ann, json!({ "do": "issue", "id": id("issue") }));
    assert_eq!(issue["issue"]["title"], "Mend the gate");
    let c = issue["comments"].as_array().unwrap();
    assert_eq!(c.iter().map(|c| c["text"].as_str().unwrap()).collect::<std::collections::BTreeSet<_>>(), std::collections::BTreeSet::from(["The lower hinge is loose", "Which hinge?"]));
    let of = |k: &str| c.iter().find(|c| c["id"] == v[k]).unwrap();
    assert_eq!(of("reply")["to"], v["comment"]);
    assert_eq!(of("comment")["reactions"], json!([{ "emoji": "🎉", "names": ["ann"], "mine": true }, { "emoji": "👍", "names": ["ann", "bob"], "mine": true }]));
}

// whoever may answer settles a thread, on every device; an answer opens it again
#[test]
fn a_thread_is_settled_and_an_answer_opens_it() {
    let (mut ann, mut bob, i, c) = two();
    let by = |w: &mut Workspace| comments(w, &i).iter().find(|x| x["id"] == json!(c)).unwrap()["resolved"].clone();
    assert_eq!(by(&mut bob), Value::Null);
    ask(&mut bob, json!({ "do": "resolve", "issue": i, "id": c, "on": true }));
    pass(&bob, &mut ann);
    assert_eq!((by(&mut ann), by(&mut bob)), (json!("bob"), json!("bob")));
    let answer = ask(&mut ann, json!({ "do": "comment", "id": i, "to": c, "text": "One more thing" }))["id"].clone();
    pass(&ann, &mut bob);
    assert_eq!((by(&mut ann), by(&mut bob)), (Value::Null, Value::Null));
    // an answer is settled with its thread, not by itself
    assert!(ann.handle(&json!({ "do": "resolve", "issue": i, "id": answer, "on": true }), NOW).is_err());
    // undone in one step
    ask(&mut ann, json!({ "do": "resolve", "issue": i, "id": c, "on": true }));
    assert_eq!(by(&mut ann), "ann");
    ask(&mut ann, json!({ "do": "undo" }));
    assert_eq!(by(&mut ann), Value::Null);
}
