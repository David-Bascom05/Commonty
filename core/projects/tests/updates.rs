//! A project update changed, deleted and answered (docs/design/projects.md):
//! who may, who is told, and that the version before loses none of it
use commonty_projects::local::LocalAccess;
use commonty_projects::model::*;
use commonty_projects::store::{Change, Entity, Key, Person};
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

fn id(v: Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

struct Two {
    ann: Workspace,
    bob: Workspace,
    team: String,
    project: String,
    update: String,
}

// ann's team with one project and one update of hers, read by bob
fn two() -> Two {
    let acc = access();
    let (mut ann, mut bob) = (ws(acc.clone(), "ann"), ws(acc, "bob"));
    let team = id(ask(&mut ann, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    let project = id(ask(&mut ann, json!({ "do": "newProject", "team": team, "name": "Roof" })));
    let update = id(ask(&mut ann, json!({ "do": "postUpdate", "project": project, "health": "onTrack", "text": "Tiles are here" })));
    bob.join(&team, "", ann.teams[0].team.changes().to_vec(), NOW);
    Two { ann, bob, team, project, update }
}

fn updates(w: &mut Workspace, project: &str) -> Vec<Value> {
    ask(w, json!({ "do": "project", "id": project }))["updates"].as_array().unwrap().clone()
}

#[test]
fn an_update_is_changed_and_deleted_by_who_posted_it() {
    let Two { mut ann, mut bob, project, update, .. } = two();
    ask(&mut ann, json!({ "do": "editUpdate", "id": update, "health": "atRisk", "text": "Half the tiles are here" }));
    pass(&ann, &mut bob);
    let u = &updates(&mut bob, &project)[0];
    assert_eq!((&u["text"], &u["health"], &u["edited"], &u["mine"], &u["name"]), (&json!("Half the tiles are here"), &json!("atRisk"), &json!(true), &json!(false), &json!("ann")));
    assert_eq!(bob.teams[0].team.updates(&project)[0].health, Health::AtRisk, "the project goes as it says now");
    // no other member's word changes it, takes it over or takes it away
    for (field, value) in [("edited", json!({ "health": "offTrack", "text": "bob's" })), ("update", json!({ "project": project, "health": "offTrack", "text": "bob's" })), ("deleted", json!(true))] {
        bob.teams[0].team.write("bob-d", "bob", 0, NOW + 9, vec![(Key::new(Entity::Update, &update, field), value)]);
        pass(&bob, &mut ann);
        for w in [&mut ann, &mut bob] {
            let all = updates(w, &project);
            assert_eq!((all.len(), &all[0]["text"], &all[0]["by"]), (1, &json!("Half the tiles are here"), &json!("ann")), "{field}");
        }
    }
    assert!(ann.handle(&json!({ "do": "editUpdate", "id": update, "health": "atRisk", "text": " " }), NOW).is_err());
    ask(&mut ann, json!({ "do": "deleteUpdate", "id": update }));
    pass(&ann, &mut bob);
    assert!(updates(&mut bob, &project).is_empty());
    assert!(bob.handle(&json!({ "do": "answerUpdate", "id": update, "text": "Oh" }), NOW).is_err());
    // whoever manages the team takes away another's
    let his = id(ask(&mut bob, json!({ "do": "postUpdate", "project": project, "health": "onTrack", "text": "Mine" })));
    pass(&bob, &mut ann);
    ask(&mut ann, json!({ "do": "deleteUpdate", "id": his }));
    pass(&ann, &mut bob);
    assert!(updates(&mut bob, &project).is_empty());
}

#[test]
fn who_posted_it_is_the_same_in_whatever_order_it_comes() {
    let Two { mut ann, bob, team, project, update } = two();
    ask(&mut ann, json!({ "do": "editUpdate", "id": update, "health": "atRisk", "text": "Half" }));
    // one of bob's, stamped before hers, that says it is his
    let mut all = ann.teams[0].team.changes().to_vec();
    let mut his = bob.teams[0].team.changes().iter().find(|c| c.key.entity == Entity::Update).unwrap().clone();
    his.author = "bob".into();
    his.device = "bob-d".into();
    his.stamp.peer = commonty_projects::store::peer_of("bob-d", &team);
    his.stamp.lamport = 1;
    his.value = json!({ "project": project, "health": "offTrack", "text": "bob's" });
    all.push(his);
    for turn in 0..all.len() {
        let mut order = all.clone();
        order.rotate_left(turn);
        for order in [order.clone(), order.into_iter().rev().collect()] {
            let mut w = ws(access(), "ann");
            w.join(&team, "", vec![], NOW);
            for c in order {
                w.receive(&team, vec![c], NOW).unwrap();
            }
            let u = &w.teams[0].team.updates(&project)[0];
            assert_eq!((u.by.as_str(), u.text.as_str(), u.edited), ("ann", "Half", true), "{turn}");
        }
    }
}

#[test]
fn an_update_is_answered_and_the_answers_are_their_writers() {
    let Two { mut ann, mut bob, project, update, .. } = two();
    let a = id(ask(&mut bob, json!({ "do": "answerUpdate", "id": update, "text": "All of them?" })));
    pass(&bob, &mut ann);
    ask(&mut ann, json!({ "do": "answerUpdate", "id": update, "text": "Half" }));
    ask(&mut bob, json!({ "do": "editComment", "update": update, "id": a, "text": "All the tiles?" }));
    pass(&bob, &mut ann);
    let said = |w: &mut Workspace| updates(w, &project)[0]["answers"].as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap().to_string()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(said(&mut ann), ["All the tiles?".to_string(), "Half".into()].into());
    // taken away, and that undone
    ask(&mut bob, json!({ "do": "deleteComment", "update": update, "id": a }));
    pass(&bob, &mut ann);
    assert_eq!(said(&mut ann), ["Half".to_string()].into());
    ask(&mut bob, json!({ "do": "undo" }));
    pass(&bob, &mut ann);
    assert_eq!(said(&mut ann).len(), 2);
    assert!(ann.handle(&json!({ "do": "answerUpdate", "id": update, "text": " " }), NOW).is_err());
}

#[test]
fn an_answer_is_told_to_who_it_is_for() {
    let Two { mut ann, mut bob, project, update, .. } = two();
    let inbox = |w: &mut Workspace| {
        w.notice();
        ask(w, json!({ "do": "inbox" }))["notes"].as_array().unwrap().iter().map(|n| (n["what"].as_str().unwrap().to_string(), n["project"].clone())).collect::<Vec<_>>()
    };
    assert!(inbox(&mut ann).is_empty() && inbox(&mut bob).is_empty());
    ask(&mut bob, json!({ "do": "answerUpdate", "id": update, "text": "All of them?" }));
    pass(&bob, &mut ann);
    assert_eq!(inbox(&mut ann), [("answered".to_string(), json!(project))]);
    assert!(inbox(&mut bob).is_empty(), "nobody hears their own");
    // bob does not follow the project; he answered
    ask(&mut ann, json!({ "do": "answerUpdate", "id": update, "text": "Half" }));
    pass(&ann, &mut bob);
    assert_eq!(inbox(&mut bob)[0].0, "answered");
    // and one named hears it, once
    let other = id(ask(&mut ann, json!({ "do": "postUpdate", "project": project, "health": "onTrack", "text": "The rest came" })));
    ask(&mut ann, json!({ "do": "answerUpdate", "id": other, "text": "@bob can you count them?" }));
    pass(&ann, &mut bob);
    assert_eq!(inbox(&mut bob).iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), ["mentioned", "answered"]);
}

#[test]
fn a_guest_reads_the_answers_and_not_what_was_taken_back() {
    let Two { mut ann, project, update, team, .. } = two();
    ask(&mut ann, json!({ "do": "editUpdate", "id": update, "health": "onTrack", "text": "Secret no more" }));
    let gone = id(ask(&mut ann, json!({ "do": "postUpdate", "project": project, "health": "onTrack", "text": "Not for long" })));
    ask(&mut ann, json!({ "do": "answerUpdate", "id": update, "text": "Come and see" }));
    let first = ann.teams[0].team.copy_of(&project, &Default::default());
    assert!(!serde_json::to_string(&first).unwrap().contains("Tiles are here"), "what it said before");
    let mut gus = ws(access(), "gus");
    gus.join(&team, "", first, NOW);
    let all = updates(&mut gus, &project);
    assert_eq!(all.len(), 2);
    assert_eq!(all.iter().find(|u| u["id"] == json!(update)).unwrap()["answers"][0]["text"], "Come and see");
    // a guest answers too, and posts none
    ask(&mut gus, json!({ "do": "answerUpdate", "id": update, "text": "On my way" }));
    pass(&gus, &mut ann);
    assert_eq!(updates(&mut ann, &project).iter().find(|u| u["id"] == json!(update)).unwrap()["answers"].as_array().unwrap().len(), 2);
    ask(&mut ann, json!({ "do": "deleteUpdate", "id": gone }));
    let later = ann.teams[0].team.copy_of(&project, &[gone.clone()].into());
    assert!(!serde_json::to_string(&later).unwrap().contains("Not for long"));
    gus.receive(&team, later, NOW).unwrap();
    assert_eq!(updates(&mut gus, &project).len(), 1);
}

// one's reactions, as who asks sees them
fn liked(w: &mut Workspace, project: &str, update: &str) -> Value {
    updates(w, project).into_iter().find(|u| u["id"] == update).unwrap()["reactions"].clone()
}

#[test]
fn an_update_and_its_answers_are_reacted_to() {
    let Two { mut ann, mut bob, project, update, team } = two();
    let answer = id(ask(&mut bob, json!({ "do": "answerUpdate", "id": update, "text": "All of them?" })));
    ask(&mut bob, json!({ "do": "react", "update": update, "id": update, "emoji": "🎉" }));
    pass(&bob, &mut ann);
    ask(&mut ann, json!({ "do": "react", "update": update, "id": update, "emoji": "🎉" }));
    ask(&mut ann, json!({ "do": "react", "update": update, "id": answer, "emoji": "👍" }));
    assert_eq!(liked(&mut ann, &project, &update), json!([{ "emoji": "🎉", "names": ["ann", "bob"], "mine": true }]));
    assert_eq!(updates(&mut ann, &project)[0]["answers"][0]["reactions"], json!([{ "emoji": "👍", "names": ["ann"], "mine": true }]));
    // a guest on the project reads them, and gives their own
    let mut gus = ws(access(), "gus");
    gus.join(&team, "", ann.teams[0].team.copy_of(&project, &Default::default()), NOW);
    assert_eq!(liked(&mut gus, &project, &update)[0]["names"], json!(["ann", "bob"]));
    ask(&mut gus, json!({ "do": "react", "update": update, "id": update, "emoji": "👀" }));
    pass(&gus, &mut ann);
    assert_eq!(liked(&mut ann, &project, &update)[1], json!({ "emoji": "👀", "names": ["gus"], "mine": false }));
    // one written for somebody else counts for nobody
    let all = ann.teams[0].team.changes();
    let mut forged = all.iter().rfind(|c| c.key == Key::new(Entity::Update, &update, "react:ann")).unwrap().clone();
    forged.stamp.lamport = all.iter().map(|c| c.stamp.lamport).max().unwrap() + 1;
    forged.key.field = "react:bob".into();
    forged.value = json!(["👎"]);
    let before = liked(&mut ann, &project, &update);
    ann.receive(&team, vec![forged], NOW).unwrap();
    assert_eq!(liked(&mut ann, &project, &update), before);
    // taken back, and that undone
    ask(&mut ann, json!({ "do": "react", "update": update, "id": update, "emoji": "🎉", "on": false }));
    assert_eq!(liked(&mut ann, &project, &update)[0]["names"], json!(["bob"]));
    ask(&mut ann, json!({ "do": "undo" }));
    assert_eq!(liked(&mut ann, &project, &update), before);
    for bad in [json!({ "id": update, "emoji": "ok" }), json!({ "id": "none", "emoji": "👍" }), json!({ "id": update, "update": "none", "emoji": "👍" })] {
        let mut a = json!({ "do": "react", "update": update });
        a.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert!(ann.handle(&a, NOW).is_err(), "{a}");
    }
}

// reacted.json: an update answered and reacted to by this version; then the one
// before (main at c10d516c8) renamed the project. It showed the update and nothing of
// the reactions
#[test]
fn the_version_before_keeps_reactions_to_an_update() {
    let v: Value = serde_json::from_str(include_str!("reacted.json")).unwrap();
    let t = |k: &str| v[k].as_str().unwrap().to_string();
    let mut ann = ws(access(), "ann");
    ann.join(&t("team"), "", serde_json::from_value(v["changes"].clone()).unwrap(), NOW);
    assert_eq!(v["shown"], json!(["Tiles are here"]), "what the version before showed");
    assert_eq!(ask(&mut ann, json!({ "do": "project", "id": t("project") }))["project"]["name"], "New roof");
    assert_eq!(liked(&mut ann, &t("project"), &t("update")), json!([{ "emoji": "🎉", "names": ["ann"], "mine": true }]));
}

// updates.json: two updates by the version before this (bdef11682); one
// changed and answered, the other deleted by this one; then that version
// renamed the project and posted a third. It showed the first two as they were
#[test]
fn the_version_before_keeps_changed_deleted_and_answered_updates() {
    let v: Value = serde_json::from_str(include_str!("updates.json")).unwrap();
    let t = |k: &str| v[k].as_str().unwrap().to_string();
    let changes: Vec<Change> = serde_json::from_value(v["changes"].clone()).unwrap();
    let mut ann = ws(access(), "ann");
    ann.join(&t("team"), "", changes, NOW);
    assert_eq!(v["shown"], json!(["Tiles are here", "Wrong roof"]), "what the version before showed of them");
    let p = ask(&mut ann, json!({ "do": "project", "id": t("project") }));
    assert_eq!(p["project"]["name"], "New roof");
    let all = p["updates"].as_array().unwrap();
    let seen = all.iter().map(|u| (u["text"].as_str().unwrap(), u["edited"].as_bool().unwrap(), u["answers"].as_array().unwrap().len())).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(seen, [("Half the tiles are here", true, 1), ("Nearly done", false, 0)].into());
}
