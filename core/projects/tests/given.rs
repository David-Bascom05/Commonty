//! A guest given one project (docs/design/projects.md, A guest on one
//! project; threats P2 and P2b): what their device is handed of the team, and
//! what they make in it
use commonty_projects::local::LocalAccess;
use commonty_projects::model::*;
use commonty_projects::store::{Change, Entity, Key, Person};
use commonty_projects::Workspace;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;

const NOW: i64 = 1_766_200_000; // 2025-12-20

fn ws(me: &str) -> Workspace {
    let p = |a: &str, kind, rung| (Person { account: a.into(), name: a.into(), kind }, rung);
    let access = LocalAccess::with(vec![p("ann", Kind::Person, Rung::Owner), p("gus", Kind::Guest, Rung::Comment)]);
    let (mut n, tag, dev) = (0u64, me.to_string(), format!("{me}-d"));
    let mut w = commonty_projects::in_memory_with(me, &dev, access, Box::new(move || {
        n += 1;
        format!("{:0>32}", format!("{tag}{n}"))
    }));
    let counter = Arc::new(commonty_projects::local::LocalCounter::default());
    w.give_block = Box::new(move |team, _| Some(counter.give(team, &dev)));
    w
}

fn ask(w: &mut Workspace, a: Value) -> Value {
    w.handle(&a, NOW).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn id(v: Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

struct House {
    ann: Workspace,
    team: String,
    gate: String,
    hinge: String,
    comment: String,
}

fn house() -> House {
    let mut ann = ws("ann");
    let team = id(ask(&mut ann, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    let project = |w: &mut Workspace, name: &str| id(ask(w, json!({ "do": "newProject", "team": team, "name": name })));
    let (gate, cellar) = (project(&mut ann, "Gate"), project(&mut ann, "Secret cellar"));
    let make = |w: &mut Workspace, p: &str, title: &str| id(ask(w, json!({ "do": "create", "team": team, "project": p, "title": title, "description": format!("about {title}") })));
    let hinge = make(&mut ann, &gate, "Oil the hinge");
    let wine = make(&mut ann, &cellar, "Secret wine");
    id(ask(&mut ann, json!({ "do": "create", "team": team, "title": "Secret of no project" })));
    ask(&mut ann, json!({ "do": "comment", "id": wine, "text": "Secret vintage" }));
    let comment = id(ask(&mut ann, json!({ "do": "comment", "id": hinge, "text": "Secret first words" })));
    ask(&mut ann, json!({ "do": "editComment", "id": comment, "issue": hinge, "text": "Twice a year" }));
    let gone = id(ask(&mut ann, json!({ "do": "comment", "id": hinge, "text": "Secret and taken back" })));
    ask(&mut ann, json!({ "do": "deleteComment", "id": gone, "issue": hinge }));
    ask(&mut ann, json!({ "do": "set", "ids": [hinge], "field": "description", "value": "Three drops" }));
    House { ann, team, gate, hinge, comment }
}

fn given(changes: &[Change]) -> HashSet<String> {
    changes.iter().filter(|c| matches!(c.key.entity, Entity::Issue | Entity::Comment)).map(|c| c.key.id.clone()).collect()
}

#[test]
fn a_guest_is_handed_their_project_as_it_stands_and_nothing_else() {
    let mut h = house();
    let copy = h.ann.teams[0].team.copy_of(&h.gate, &HashSet::new());
    let words = serde_json::to_string(&copy).unwrap();
    assert!(!words.contains("Secret"), "{words}");
    assert!(!words.contains("about Oil"), "what the description was before");
    let mut gus = ws("gus");
    gus.join(&h.team, "", copy.clone(), NOW);
    let team = &gus.teams[0].team;
    assert_eq!(team.settings().name, "House");
    assert_eq!(team.projects().iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Gate"]);
    let all = team.issues();
    assert_eq!(all.iter().map(|i| (i.title.as_str(), i.description.as_str(), i.number)).collect::<Vec<_>>(), [("Oil the hinge", "Three drops", Some(1))]);
    let said = team.comments(&h.hinge);
    assert_eq!(said.iter().map(|c| (c.id.as_str(), c.text.as_str(), c.by.as_str())).collect::<Vec<_>>(), [(h.comment.as_str(), "Twice a year", "ann")]);

    // moved to a project that is not theirs: it goes from them, and what it
    // becomes there is not said
    let to = h.ann.teams[0].team.projects().into_iter().find(|p| p.name == "Secret cellar").unwrap().id;
    ask(&mut h.ann, json!({ "do": "set", "ids": [h.hinge], "field": "project", "value": to }));
    ask(&mut h.ann, json!({ "do": "set", "ids": [h.hinge], "field": "title", "value": "Secret now" }));
    let later = h.ann.teams[0].team.copy_of(&h.gate, &given(&copy));
    assert!(!serde_json::to_string(&later).unwrap().contains("Secret now"));
    gus.receive(&h.team, later, NOW).unwrap();
    let left = gus.teams[0].team.issue(&h.hinge).unwrap();
    assert_ne!(left.project.as_deref(), Some(h.gate.as_str()));
}

#[test]
fn what_a_guest_makes_is_in_their_project_and_gets_its_number_when_accepted() {
    let mut h = house();
    let mut gus = ws("gus");
    gus.join(&h.team, "", h.ann.teams[0].team.copy_of(&h.gate, &HashSet::new()), NOW);
    let made = id(ask(&mut gus, json!({ "do": "create", "team": h.team, "title": "It squeaks", "status": "done", "assignee": "ann" })));
    ask(&mut gus, json!({ "do": "comment", "id": h.hinge, "text": "Which oil?" }));
    let theirs: Vec<Change> = gus.teams[0].team.changes().iter().filter(|c| c.author == "gus").cloned().collect();
    h.ann.receive(&h.team, theirs, NOW).unwrap();
    let see = |w: &Workspace| w.teams[0].team.issue(&made).unwrap();
    let i = see(&h.ann);
    assert_eq!((i.title.as_str(), i.project.as_deref(), i.number, i.accepted), ("It squeaks", Some(h.gate.as_str()), None, false));
    assert_eq!(h.ann.teams[0].team.status_kind(&i.status), Some(StatusKind::Triage));
    assert!(h.ann.teams[0].team.comments(&h.hinge).iter().any(|c| c.text == "Which oil?" && c.by == "gus"));
    ask(&mut h.ann, json!({ "do": "triage", "id": made, "action": "accept" }));
    let i = see(&h.ann);
    assert!(i.accepted && i.number.is_some(), "{i:?}");
    // and the guest reads it back
    gus.receive(&h.team, h.ann.teams[0].team.copy_of(&h.gate, &HashSet::new()), NOW).unwrap();
    assert_eq!((see(&gus).number, see(&gus).accepted), (i.number, true));
    // a number the guest claims by themselves is not one
    let claim = Key::new(Entity::Issue, &h.hinge, "number");
    assert_eq!(h.ann.teams[0].team.reg(&claim).unwrap().author, "ann");
}

#[test]
fn a_recurring_issue_is_there_for_a_guest_too() {
    let mut h = house();
    let was = h.ann.teams[0].team.issues().len();
    ask(&mut h.ann, json!({ "do": "template", "team": h.team, "template": { "id": "", "title": "Sweep", "repeat": { "every": "weeks", "weeks": 1, "weekday": 4 }, "from": "2025-12-01", "status": null, "assignee": null, "labels": [], "stopped": false } }));
    h.ann.tick(NOW);
    let all = h.ann.teams[0].team.issues();
    assert!(all.len() > was, "the template made nothing");
    let sweep = all.into_iter().find(|i| i.template.is_some()).unwrap().id;
    ask(&mut h.ann, json!({ "do": "set", "ids": [sweep], "field": "project", "value": h.gate }));
    let mut gus = ws("gus");
    gus.join(&h.team, "", h.ann.teams[0].team.copy_of(&h.gate, &HashSet::new()), NOW);
    assert_eq!(gus.teams[0].team.issue(&sweep).map(|i| i.title), Some("Sweep".into()));
}
