//! Notifications made on the recipient's device (docs/design/projects.md,
//! Notifications): who hears what, subscriptions, the inbox, each person's
//! settings, due-date alarms and phone previews; threats P12 and P20
use commonty_projects::local::LocalAccess;
use commonty_projects::model::*;
use commonty_projects::notify::{NoteKind, Personal, Preview, Reach};
use commonty_projects::store::Person;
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

/// ann and bob, each with the Eng team, kept in step by `sync`
struct Pair {
    ann: Workspace,
    bob: Workspace,
    team: String,
}

impl Pair {
    fn new() -> Pair {
        let acc = access();
        let mut ann = ws(acc.clone(), "ann");
        let team = ask(&mut ann, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" }))["id"].as_str().unwrap().to_string();
        let mut bob = ws(acc.clone(), "bob");
        bob.join(&team, "", ann.teams[0].team.changes().to_vec(), NOW);
        let mut p = Pair { ann, bob, team };
        p.sync();
        p
    }
    fn sync(&mut self) {
        let (a, b) = (self.ann.teams[0].team.changes().to_vec(), self.bob.teams[0].team.changes().to_vec());
        self.ann.receive(&self.team, b, NOW).unwrap();
        self.bob.receive(&self.team, a, NOW).unwrap();
        self.ann.notice();
        self.bob.notice();
    }
    fn issue(&mut self, title: &str) -> String {
        let t = self.team.clone();
        ask(&mut self.ann, json!({ "do": "create", "team": t, "title": title }))["id"].as_str().unwrap().to_string()
    }
}

fn whats(w: &mut Workspace) -> Vec<String> {
    ask(w, json!({ "do": "inbox" }))["notes"].as_array().unwrap().iter().map(|n| n["what"].as_str().unwrap().to_string()).collect()
}

#[test]
fn who_hears_what() {
    let mut p = Pair::new();
    let a = p.issue("Fix the gate");
    let b = p.issue("Oil the hinge");
    p.sync();
    assert!(whats(&mut p.bob).is_empty(), "the first look tells nothing");
    // assigned by ann: bob hears; ann, who did it, does not
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "assignee", "value": "bob" }));
    p.sync();
    assert_eq!(whats(&mut p.bob), vec!["assigned"]);
    assert!(whats(&mut p.ann).is_empty());
    // bob is now subscribed: a comment, a status change, a sub-issue reach him
    ask(&mut p.ann, json!({ "do": "comment", "id": a, "text": "The hinge is loose" }));
    p.sync();
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "status", "value": "doing" }));
    p.sync();
    let t = p.team.clone();
    ask(&mut p.ann, json!({ "do": "create", "team": t, "title": "Buy a hinge", "parent": a }));
    p.sync();
    let got = whats(&mut p.bob);
    for w in ["comment", "status", "subIssue"] {
        assert!(got.contains(&w.to_string()), "{w} in {got:?}");
    }
    // a mention in a comment on an issue he never touched
    ask(&mut p.ann, json!({ "do": "comment", "id": b, "text": "@bob can you look?" }));
    p.sync();
    assert_eq!(whats(&mut p.bob)[0], "mentioned");
    // ann hears bob's comment on the issue she created, never her own
    ask(&mut p.bob, json!({ "do": "comment", "id": b, "text": "On it" }));
    p.sync();
    assert_eq!(whats(&mut p.ann), vec!["comment"]);
    // taken off
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "assignee", "value": "" }));
    p.sync();
    assert_eq!(whats(&mut p.bob)[0], "unassigned");
    // a blocking issue closed, told to whoever is on the blocked one
    ask(&mut p.ann, json!({ "do": "relate", "from": b, "to": a, "kind": "blocks" }));
    p.sync();
    ask(&mut p.ann, json!({ "do": "set", "ids": [b], "field": "status", "value": "done" }));
    p.sync();
    assert!(whats(&mut p.bob).contains(&"blocker".to_string()));
    // a project update, for its lead
    let pr = ask(&mut p.bob, json!({ "do": "newProject", "team": t, "name": "Gate", "lead": "bob" }))["id"].as_str().unwrap().to_string();
    p.sync();
    ask(&mut p.ann, json!({ "do": "postUpdate", "project": pr, "health": "atRisk", "text": "Late" }));
    p.sync();
    assert_eq!(whats(&mut p.bob)[0], "update");
}

#[test]
fn guests_issues_reach_those_who_triage() {
    let mut p = Pair::new();
    // the guest's issue is written straight into the team, as their device would
    let gid = commonty_projects::rules::issue_id("gus", "n1");
    let cs = p.ann.teams[0].team.write("gus-d", "gus", 0, NOW, vec![
        (commonty_projects::Key::new(commonty_projects::Entity::Issue, &gid, "created"), json!({ "nonce": "n1" })),
        (commonty_projects::Key::new(commonty_projects::Entity::Issue, &gid, "title"), json!("The link says expired")),
    ]);
    assert!(!cs.is_empty());
    p.sync();
    assert_eq!(whats(&mut p.ann), vec!["triage"]);
    assert_eq!(whats(&mut p.bob), vec!["triage"]);
}

#[test]
fn subscriptions_private() {
    // P12: no team record holds anyone's subscription, read state, mute or
    // setting
    let mut p = Pair::new();
    let a = p.issue("Fix the gate");
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "assignee", "value": "bob" }));
    p.sync();
    let before = p.bob.teams[0].team.changes().len();
    let t = p.team.clone();
    ask(&mut p.bob, json!({ "do": "subscribe", "issue": a, "on": false }));
    ask(&mut p.bob, json!({ "do": "subscribe", "issue": a, "on": true }));
    ask(&mut p.bob, json!({ "do": "mute", "scope": { "on": "team", "id": t }, "kind": "comments", "on": true }));
    ask(&mut p.bob, json!({ "do": "setReach", "kind": "status", "reach": "popup" }));
    let n = ask(&mut p.bob, json!({ "do": "inbox" }))["notes"][0]["id"].as_str().unwrap().to_string();
    ask(&mut p.bob, json!({ "do": "note", "id": n, "action": "read" }));
    ask(&mut p.bob, json!({ "do": "note", "id": n, "action": "snooze", "until": NOW + 60 }));
    assert_eq!(p.bob.teams[0].team.changes().len(), before, "nothing personal is written to the team");
    p.sync();
    let records = serde_json::to_string(p.ann.teams[0].team.changes()).unwrap();
    for word in ["subscribe", "muted", "snooze", "reach", "popup", "\"read\"", &n] {
        assert!(!records.contains(word), "{word} in the team's records");
    }
    // it is all in bob's own file, which reads back whole
    let file = p.bob.personal_file.load().expect("readable").expect("saved");
    let back = Personal::from_bytes(&file).unwrap();
    assert!(back.subscribed(&a));
    assert!(back.state[&n].read);
    assert_eq!(back.settings.reach_of(NoteKind::Status), Reach::Popup);
}

#[test]
fn muted_notifies_nothing() {
    // P20: an issue muted, a project turned off and a kind turned off make
    // no inbox entry, pop-up or shown preview
    let mut p = Pair::new();
    let t = p.team.clone();
    let pr = ask(&mut p.ann, json!({ "do": "newProject", "team": t, "name": "Gate" }))["id"].as_str().unwrap().to_string();
    let a = p.issue("Muted issue");
    let b = p.issue("In a turned-off project");
    let c = p.issue("Plain issue");
    ask(&mut p.ann, json!({ "do": "set", "ids": [b], "field": "project", "value": pr }));
    p.sync();
    ask(&mut p.bob, json!({ "do": "mute", "scope": { "on": "issue", "id": a }, "on": true }));
    ask(&mut p.bob, json!({ "do": "mute", "scope": { "on": "project", "id": pr }, "on": true }));
    ask(&mut p.bob, json!({ "do": "setReach", "kind": "mentioned", "reach": "off" }));
    ask(&mut p.ann, json!({ "do": "set", "ids": [a, b], "field": "assignee", "value": "bob" }));
    ask(&mut p.ann, json!({ "do": "comment", "id": c, "text": "@bob look" }));
    let previews: Vec<Preview> = serde_json::from_value(ask(&mut p.ann, json!({ "do": "previews" }))["previews"].clone()).unwrap();
    p.sync();
    assert!(whats(&mut p.bob).is_empty(), "nothing in the inbox");
    assert_eq!(previews.len(), 3, "ann's device seals a preview for each, whatever bob chose");
    for pv in &previews {
        assert_eq!(pv.who, "bob");
        assert_eq!(p.bob.personal.take_preview("bob", pv), None, "{pv:?} shown");
        assert_eq!(p.ann.personal.take_preview("ann", pv), None, "a preview naming another is never shown");
    }
    // the same on c, unmuted, with assignments on: inbox, pop-up and preview
    ask(&mut p.ann, json!({ "do": "set", "ids": [c], "field": "assignee", "value": "bob" }));
    let pv: Vec<Preview> = serde_json::from_value(ask(&mut p.ann, json!({ "do": "previews" }))["previews"].clone()).unwrap();
    p.sync();
    let inbox = ask(&mut p.bob, json!({ "do": "inbox" }));
    assert_eq!(inbox["notes"][0]["what"], "assigned");
    assert_eq!(inbox["notes"][0]["popup"], true);
    assert_eq!(p.bob.personal.take_preview("bob", &pv[0]), Some(Reach::Popup));
    // a kind off within one team
    ask(&mut p.bob, json!({ "do": "mute", "scope": { "on": "team", "id": t }, "kind": "comments", "on": true }));
    ask(&mut p.ann, json!({ "do": "comment", "id": c, "text": "plain words" }));
    p.sync();
    assert_eq!(whats(&mut p.bob).len(), 1, "the comment made nothing");
    // due-date alarms follow the same settings
    ask(&mut p.ann, json!({ "do": "set", "ids": [a, c], "field": "due", "value": "2025-12-22" }));
    p.sync();
    let alarms = ask(&mut p.bob, json!({ "do": "alarms" }));
    let keys: Vec<&str> = alarms["alarms"].as_array().unwrap().iter().map(|x| x["key"].as_str().unwrap()).collect();
    assert_eq!(keys, vec!["ENG-3"]);
    ask(&mut p.bob, json!({ "do": "setReach", "kind": "due", "reach": "off" }));
    assert!(ask(&mut p.bob, json!({ "do": "alarms" }))["alarms"].as_array().unwrap().is_empty());
}

#[test]
fn inbox_states_and_unsubscribe() {
    let mut p = Pair::new();
    let a = p.issue("Fix the gate");
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "assignee", "value": "bob" }));
    p.sync();
    let inbox = ask(&mut p.bob, json!({ "do": "inbox" }));
    assert_eq!(inbox["unread"], 1);
    let n = inbox["notes"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(inbox["notes"][0]["key"], "ENG-1");
    ask(&mut p.bob, json!({ "do": "note", "id": n, "action": "read" }));
    assert_eq!(ask(&mut p.bob, json!({ "do": "inbox" }))["unread"], 0);
    ask(&mut p.bob, json!({ "do": "note", "id": n, "action": "snooze", "until": NOW + 60 }));
    assert!(whats(&mut p.bob).is_empty());
    assert_eq!(p.bob.handle(&json!({ "do": "inbox" }), NOW + 120).unwrap()["notes"].as_array().unwrap().len(), 1, "back after the snooze");
    ask(&mut p.bob, json!({ "do": "note", "id": n, "action": "archive" }));
    assert!(whats(&mut p.bob).is_empty());
    assert_eq!(ask(&mut p.bob, json!({ "do": "inbox", "archived": true }))["notes"].as_array().unwrap().len(), 1);
    // unsubscribed, a comment says nothing; a mention still does
    ask(&mut p.bob, json!({ "do": "subscribe", "issue": a, "on": false }));
    ask(&mut p.ann, json!({ "do": "comment", "id": a, "text": "plain" }));
    p.sync();
    assert!(whats(&mut p.bob).is_empty());
    ask(&mut p.ann, json!({ "do": "comment", "id": a, "text": "@bob still?" }));
    p.sync();
    assert_eq!(whats(&mut p.bob), vec!["mentioned"]);
    assert!(p.bob.handle(&json!({ "do": "note", "id": "nope", "action": "read" }), NOW).is_err());
}

#[test]
fn two_devices_make_one_note() {
    let mut p = Pair::new();
    let a = p.issue("Fix the gate");
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "assignee", "value": "bob" }));
    p.sync();
    // bob's second device makes the same note; merged files keep one
    let mut laptop = ws(p.ann.teams[0].team.access().clone(), "bob");
    laptop.join(&p.team, "", vec![], NOW);
    laptop.notice();
    laptop.receive(&p.team, p.ann.teams[0].team.changes().to_vec(), NOW).unwrap();
    laptop.notice();
    let mut phone = p.bob.personal.clone();
    phone.merge(&laptop.personal);
    assert_eq!(phone.inbox.len(), 1);
    assert_eq!(phone.inbox[0].id, laptop.personal.inbox[0].id);
}

#[test]
fn mentioning_someone_outside_asks_first() {
    let mut p = Pair::new();
    let a = p.issue("Fix the gate");
    let r = ask(&mut p.ann, json!({ "do": "comment", "id": a, "text": "@bob and @stranger, see this" }));
    assert_eq!(r["cannotRead"], json!(["stranger"]));
    let pv = ask(&mut p.ann, json!({ "do": "previews" }));
    assert_eq!(pv["previews"].as_array().unwrap().len(), 1, "no preview for someone outside the team");
}

#[test]
fn what_is_told_outside_the_app_is_told_once() {
    let mut p = Pair::new();
    let a = p.issue("Fix the gate");
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "assignee", "value": "bob" }));
    p.sync();
    ask(&mut p.bob, json!({ "do": "inbox" }));
    // what waited in the inbox at the first look is not told
    assert_eq!(p.bob.to_say(NOW), vec![]);
    ask(&mut p.ann, json!({ "do": "comment", "id": a, "text": "@bob have a look" }));
    p.sync();
    let said = p.bob.to_say(NOW);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!((said[0].kind, said[0].title.as_str(), said[0].text.as_str()), (NoteKind::Mentioned, "ann mentioned you in ENG-1", "@bob have a look"));
    assert_eq!(said[0].place, json!({ "kind": "issue", "id": a, "from": { "kind": "inbox" } }));
    assert_eq!(p.bob.to_say(NOW), vec![], "told twice");
    assert_eq!(p.ann.to_say(NOW), vec![], "what ann did is told to ann");
    // a kind that stays in the inbox, and one that is off
    let b = p.issue("Oil the hinge");
    ask(&mut p.bob, json!({ "do": "setReach", "kind": "assigned", "reach": "inbox" }));
    ask(&mut p.ann, json!({ "do": "set", "ids": [b], "field": "assignee", "value": "bob" }));
    p.sync();
    assert_eq!(p.bob.to_say(NOW), vec![]);
    assert!(whats(&mut p.bob).contains(&"assigned".to_string()));

    // due today, on the day given, and only what is due that day
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "due", "value": "2025-12-21" }));
    ask(&mut p.ann, json!({ "do": "set", "ids": [b], "field": "due", "value": "2025-12-22" }));
    p.sync();
    let day = |d: &str| commonty_projects::date::Date::parse(d).unwrap();
    assert!(p.bob.due_on(day("2025-12-20"), NOW).is_empty());
    let due = p.bob.due_on(day("2025-12-21"), NOW);
    assert_eq!(due.iter().map(|d| (d.0.clone(), d.1.title.as_str())).collect::<Vec<_>>(), vec![(a, "ENG-1 is due today")]);
    ask(&mut p.bob, json!({ "do": "setReach", "kind": "due", "reach": "inbox" }));
    assert!(p.bob.due_on(day("2025-12-21"), NOW).is_empty());
}

// a team just shared says what the person was given in it; a new device of
// theirs, which finds the same team, says nothing
#[test]
fn a_team_just_shared_says_what_they_were_given() {
    let acc = access();
    let mut ann = ws(acc.clone(), "ann");
    let team = ask(&mut ann, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" }))["id"].as_str().unwrap().to_string();
    let mut make = |title: &str, more: Value| {
        let id = ask(&mut ann, json!({ "do": "create", "team": team, "title": title }))["id"].clone();
        for (field, value) in more.as_object().unwrap() {
            ask(&mut ann, json!({ "do": "set", "ids": [id], "field": field, "value": value }));
        }
        id
    };
    make("Fix the gate", json!({ "assignee": "bob" }));
    make("Long done", json!({ "assignee": "bob", "status": "done" }));
    make("Nobody's", json!({}));
    let c = make("Oil the hinge", json!({}));
    ask(&mut ann, json!({ "do": "comment", "id": c, "text": "@bob which oil?" }));
    ask(&mut ann, json!({ "do": "comment", "id": c, "text": "Any" }));
    let found = |given: bool| {
        let mut bob = ws(acc.clone(), "bob");
        bob.join(&team, "", ann.teams[0].team.changes().to_vec(), NOW);
        bob.given(given.then(|| team.clone()));
        let mut said = whats(&mut bob);
        said.sort();
        said
    };
    assert_eq!(found(true), ["assigned", "mentioned"]);
    assert_eq!(found(false), [""; 0]);
}

// an issue is one unread, whatever is said of it, and shows how it stands
#[test]
fn an_issue_is_one_row_of_the_inbox() {
    let mut p = Pair::new();
    let a = p.issue("Fix the gate");
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "assignee", "value": "bob" }));
    p.sync();
    ask(&mut p.ann, json!({ "do": "comment", "id": a, "text": "The left one" }));
    p.sync();
    let inbox = ask(&mut p.bob, json!({ "do": "inbox" }));
    assert_eq!((inbox["notes"].as_array().unwrap().len(), &inbox["unread"]), (2, &json!(1)));
    assert_eq!(inbox["notes"][0]["status"], json!({ "name": "Todo", "kind": "unstarted", "later": false }));
    // snoozed, it waits apart; put back, it is there again
    let ids = json!([inbox["notes"][0]["id"], inbox["notes"][1]["id"]]);
    let at = |w: &mut Workspace, a: Value| { let v = ask(w, a); (v["notes"].as_array().unwrap().len(), v["later"].as_array().unwrap().len(), v["unread"].clone()) };
    assert_eq!(at(&mut p.bob, json!({ "do": "inbox" })), (2, 0, json!(1)));
    assert_eq!(at(&mut p.bob, json!({ "do": "note", "ids": ids, "action": "snooze", "until": NOW + 60 })), (0, 2, json!(0)));
    assert_eq!(at(&mut p.bob, json!({ "do": "note", "ids": ids, "action": "unsnooze" })), (2, 0, json!(1)));
}

// whoever gave an issue away hears of an answer, of its end, and that it came back
#[test]
fn who_gave_an_issue_hears_what_becomes_of_it() {
    let mut p = Pair::new();
    let a = p.issue("Fix the gate");
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "assignee", "value": "bob" }));
    p.sync();
    assert_eq!(p.ann.to_say(NOW), vec![]);
    let team = ask(&mut p.ann, json!({ "do": "team", "team": p.team }));
    let done = team["statuses"].as_array().unwrap().iter().find(|s| s["kind"] == "completed").unwrap()["id"].clone();
    // (each a while after the one before)
    let mut at = NOW;
    let mut said = |p: &mut Pair, what: Value| {
        at += 600;
        ask(&mut p.bob, what);
        p.sync();
        p.ann.to_say(at).into_iter().map(|s| s.title).collect::<Vec<_>>()
    };
    assert_eq!(said(&mut p, json!({ "do": "comment", "id": a, "text": "On it" })), ["bob commented on ENG-1"]);
    assert_eq!(said(&mut p, json!({ "do": "set", "ids": [a], "field": "status", "value": done })), ["bob set ENG-1 to Done"]);
    assert_eq!(said(&mut p, json!({ "do": "set", "ids": [a], "field": "assignee", "value": null })), ["bob handed ENG-1 back"]);
    let inbox = ask(&mut p.ann, json!({ "do": "inbox" }));
    assert_eq!(inbox["notes"].as_array().unwrap().iter().filter(|n| n["what"] == "passed" && n["kind"] == "status").count(), 1);
    // given back to the one who made it, that is all that is said
    ask(&mut p.ann, json!({ "do": "set", "ids": [a], "field": "assignee", "value": "bob" }));
    p.sync();
    assert_eq!(said(&mut p, json!({ "do": "set", "ids": [a], "field": "assignee", "value": "ann" })), ["bob assigned you ENG-1"]);
    // what they chose stands
    ask(&mut p.ann, json!({ "do": "setReach", "kind": "comments", "reach": "inbox" }));
    assert_eq!(said(&mut p, json!({ "do": "comment", "id": a, "text": "Good" })), Vec::<String>::new());
}

// an issue only followed stays in the inbox; one's own pops up
#[test]
fn only_what_is_the_persons_own_pops_up_by_itself() {
    let mut p = Pair::new();
    let (a, b) = (p.issue("Fix the gate"), p.issue("Oil the hinge"));
    p.sync();
    ask(&mut p.bob, json!({ "do": "subscribe", "issue": a }));
    ask(&mut p.bob, json!({ "do": "comment", "id": b, "text": "Which oil?" }));
    p.sync();
    assert_eq!(p.bob.to_say(NOW), vec![]);
    for i in [&a, &b] {
        ask(&mut p.ann, json!({ "do": "comment", "id": i, "text": "See the shed" }));
    }
    p.sync();
    assert_eq!(p.bob.to_say(NOW).iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["ann commented on ENG-2"]);
    assert_eq!(whats(&mut p.bob), ["comment", "comment"], "both are in the inbox");
    // chosen by themselves, it is for all they follow
    ask(&mut p.bob, json!({ "do": "setReach", "kind": "comments", "reach": "popup" }));
    ask(&mut p.ann, json!({ "do": "comment", "id": a, "text": "Or the attic" }));
    p.sync();
    assert_eq!(p.bob.to_say(NOW + 400).len(), 1);
}

#[test]
fn several_changes_to_one_issue_are_told_as_one() {
    let mut p = Pair::new();
    let (a, b) = (p.issue("Fix the gate"), p.issue("Oil the hinge"));
    p.sync();
    assert_eq!(p.ann.to_say(NOW), vec![]);
    let says = |p: &mut Pair, issue: &str, text: &str| {
        ask(&mut p.bob, json!({ "do": "comment", "id": issue, "text": text }));
        p.sync();
    };
    let told = |p: &mut Pair, at: i64| p.ann.to_say(at).into_iter().map(|s| format!("{}: {}", s.title, s.text)).collect::<Vec<_>>();
    // three at once
    for t in ["One", "Two", "Three"] {
        says(&mut p, &a, t);
    }
    assert_eq!(told(&mut p, NOW), ["bob commented on ENG-1: Three · 2 more"]);
    // soon after: they wait, and another issue does not
    says(&mut p, &a, "Four");
    says(&mut p, &b, "Oiled");
    assert_eq!(told(&mut p, NOW + 60), ["bob commented on ENG-2: Oiled"]);
    says(&mut p, &a, "Five");
    assert_eq!(told(&mut p, NOW + 299), [""; 0]);
    assert_eq!(p.ann.next_to_say(NOW + 299), Some(NOW + 300));
    assert_eq!(told(&mut p, NOW + 300), ["bob commented on ENG-1: Five · 1 more"]);
    assert_eq!((told(&mut p, NOW + 700), p.ann.next_to_say(NOW + 700)), (vec![], None));
    // a mention does not wait, and what was read meanwhile is not told
    says(&mut p, &a, "Six");
    assert_eq!(told(&mut p, NOW + 1000).len(), 1);
    says(&mut p, &a, "@ann look");
    assert_eq!(told(&mut p, NOW + 1010), ["bob mentioned you in ENG-1: @ann look"]);
    says(&mut p, &a, "Seven");
    assert_eq!(told(&mut p, NOW + 1020), [""; 0]);
    ask(&mut p.ann, json!({ "do": "readAll" }));
    assert_eq!(told(&mut p, NOW + 1400), [""; 0]);
}
