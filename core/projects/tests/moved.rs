//! A person's own team moved into a space (docs/design/projects.md, A team
//! moved into a space): all of it is there under their account, nothing they
//! took back is, and what another of their devices still writes follows
use commonty_projects::local::LocalAccess;
use commonty_projects::model::*;
use commonty_projects::store::{Change, Entity, Key, Person};
use commonty_projects::Workspace;
use serde_json::{json, Value};

const NOW: i64 = 1_766_200_000; // 2025-12-20

fn ws(dev: &str) -> Workspace {
    let access = LocalAccess::with(vec![(Person { account: "ann".into(), name: "ann".into(), kind: Kind::Person }, Rung::Owner)]);
    for d in ["a", "b"] {
        access.add_device("ann", d);
    }
    let (mut n, tag) = (0u64, dev.bytes().map(|b| b as u64).sum::<u64>());
    let mut w = commonty_projects::in_memory_with("ann", dev, access, Box::new(move || {
        n += 1;
        format!("{tag:016x}{n:016x}")
    }));
    let d = dev.to_string();
    w.give_block = Box::new(move |team, last| Some(commonty_projects::numbers::Block { team: team.into(), first: last + 1, last: last + 10, device: d.clone(), sig: "local".into() }));
    w.in_space = Box::new(move |s| {
        let p = |a: &str, n: &str, r| (Person { account: a.into(), name: n.into(), kind: Kind::Person }, r);
        let there = LocalAccess::with(vec![p("key-ann", "ann", Rung::Owner), p("key-bob", "bob", Rung::Write)]);
        for d in ["a", "b"] {
            there.add_device("key-ann", d);
        }
        (s == "fam").then(|| ("key-ann".to_string(), there as std::sync::Arc<dyn commonty_projects::store::Access>))
    });
    w
}

fn at(w: &mut Workspace, a: Value, now: i64) -> Value {
    w.handle(&a, now).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn ask(w: &mut Workspace, a: Value) -> Value {
    at(w, a, NOW)
}

fn id(v: Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

fn all(w: &Workspace, team: &str) -> Vec<Change> {
    w.teams.iter().find(|e| e.team.id == team).unwrap().team.changes().to_vec()
}

#[test]
fn a_team_goes_to_a_space_whole_and_what_was_taken_back_stays_behind() {
    let mut a = ws("a");
    let team = id(ask(&mut a, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    let other = id(ask(&mut a, json!({ "do": "newTeam", "name": "Other", "prefix": "OT" })));
    let make = |a: &mut Workspace, team: &str, title: &str| id(ask(a, json!({ "do": "create", "team": team, "title": title })));
    let project = id(ask(&mut a, json!({ "do": "newProject", "team": team, "name": "Roof" })));
    let tiles = make(&mut a, &team, "Secret first title");
    ask(&mut a, json!({ "do": "set", "ids": [tiles], "field": "title", "value": "Tiles" }));
    let gone = make(&mut a, &team, "Secret gone");
    let nails = make(&mut a, &team, "Nails");
    ask(&mut a, json!({ "do": "delete", "ids": [gone] }));
    for (f, v) in [("assignee", json!("ann")), ("project", json!(project)), ("status", json!("doing"))] {
        ask(&mut a, json!({ "do": "set", "ids": [tiles], "field": f, "value": v }));
    }
    ask(&mut a, json!({ "do": "set", "ids": [nails], "field": "parent", "value": tiles }));
    let c = id(ask(&mut a, json!({ "do": "comment", "id": tiles, "text": "Secret words" })));
    ask(&mut a, json!({ "do": "editComment", "id": c, "issue": tiles, "text": "Red ones" }));
    at(&mut a, json!({ "do": "comment", "id": tiles, "to": c, "text": "Or brown" }), NOW + 10);
    let took = id(ask(&mut a, json!({ "do": "comment", "id": tiles, "text": "Secret taken back" })));
    ask(&mut a, json!({ "do": "deleteComment", "id": took, "issue": tiles }));
    ask(&mut a, json!({ "do": "favourite", "id": tiles, "on": true }));
    ask(&mut a, json!({ "do": "projectTemplate", "team": team, "project": project, "name": "A roof" }));
    ask(&mut a, json!({ "do": "issueTemplate", "team": team, "name": "Fault", "issue": { "assignee": "ann" } }));
    let post = |a: &mut Workspace, text: &str| id(ask(a, json!({ "do": "postUpdate", "project": project, "health": "onTrack", "text": text })));
    let (said, unsaid) = (post(&mut a, "Secret news"), post(&mut a, "Secret unsaid"));
    ask(&mut a, json!({ "do": "editUpdate", "id": said, "health": "atRisk", "text": "Rain" }));
    ask(&mut a, json!({ "do": "answerUpdate", "id": said, "text": "Until Friday" }));
    ask(&mut a, json!({ "do": "answerUpdate", "id": unsaid, "text": "Secret answer" }));
    ask(&mut a, json!({ "do": "deleteUpdate", "id": unsaid }));
    let before = a.teams[0].team.issue(&tiles).unwrap().clone();

    let new = id(at(&mut a, json!({ "do": "moveTeam", "team": team, "space": "fam" }), NOW + 60));
    assert_ne!(new, team);
    assert!(a.teams.iter().all(|e| e.team.id != team) && a.holds(&team), "the old one is put away");
    let changes = all(&a, &new);
    let words = serde_json::to_string(&changes).unwrap();
    assert!(!words.contains("Secret"), "{words}");
    assert!(changes.iter().all(|c| c.author == "key-ann"));
    let e = a.teams.iter().find(|e| e.team.id == new).unwrap();
    assert_eq!((e.space.as_str(), e.team.settings().name.as_str()), ("fam", "House"));
    let find = |t: &str| e.team.issues().into_iter().find(|i| i.title == t).unwrap();
    let (tiles2, nails2) = (find("Tiles"), find("Nails"));
    assert_eq!((tiles2.number, nails2.number), (Some(1), Some(3)), "numbers stay");
    assert_eq!(tiles2.assignee.as_deref(), Some("key-ann"));
    assert_eq!((tiles2.project.clone(), tiles2.status.clone()), (before.project, before.status));
    assert_eq!(nails2.parent.as_deref(), Some(tiles2.id.as_str()));
    let favourites = |w: &mut Workspace| ask(w, json!({ "do": "home" }))["favourites"].clone();
    let said = e.team.comments(&tiles2.id);
    assert_eq!(said.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["Red ones", "Or brown"]);
    assert_eq!(said[1].to.as_deref(), Some(said[0].id.as_str()));
    assert_eq!(said[0].at, NOW, "each with its own time");
    assert_eq!(e.team.project_templates()[0].issues.iter().map(|i| (i.title.as_str(), i.assignee.as_deref())).collect::<Vec<_>>(), [("Tiles", Some("key-ann"))]);
    assert_eq!(e.team.issue_templates()[0].assignee.as_deref(), Some("key-ann"));
    let news = e.team.updates(&tiles2.project.clone().unwrap());
    assert_eq!(news.iter().map(|u| (u.text.as_str(), u.by.as_str())).collect::<Vec<_>>(), [("Rain", "key-ann")]);
    assert_eq!(e.team.answers(&news[0].id).iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["Until Friday"]);
    let starred = favourites(&mut a);
    assert_eq!((starred.as_array().unwrap().len(), starred[0]["id"].as_str()), (1, Some(tiles2.id.as_str())), "{starred}");
    let next = make(&mut a, &new, "Gutter");
    assert_eq!(a.teams.iter().find(|e| e.team.id == new).unwrap().team.issue(&next).unwrap().number, Some(4));
    assert!(a.teams.iter().any(|e| e.team.id == other));
    // and it is said once: nothing more is written the next time
    let n = all(&a, &new).len();
    a.settle(NOW + 90).unwrap();
    assert_eq!(all(&a, &new).len(), n);
    assert!(a.handle(&json!({ "do": "moveTeam", "team": new, "space": "fam" }), NOW).is_err(), "it is in a space already");
}

#[test]
fn what_another_device_wrote_in_the_old_team_follows() {
    let (mut a, mut b) = (ws("a"), ws("b"));
    let team = id(ask(&mut a, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    let one = id(ask(&mut a, json!({ "do": "create", "team": team, "title": "Paint" })));
    let two = id(ask(&mut a, json!({ "do": "create", "team": team, "title": "Sweep" })));
    b.join(&team, "", all(&a, &team), NOW);
    let new = id(at(&mut a, json!({ "do": "moveTeam", "team": team, "space": "fam" }), NOW + 60));
    let there = |w: &Workspace, t: &str| w.teams.iter().find(|e| e.team.id == new).unwrap().team.issues().into_iter().find(|i| i.title == t);
    let sweep = there(&a, "Sweep").unwrap().id;
    // written in the new one after, which stands
    at(&mut a, json!({ "do": "set", "ids": [sweep], "field": "priority", "value": 1 }), NOW + 500);

    // out of reach, the other device goes on in the old one
    at(&mut b, json!({ "do": "set", "ids": [one], "field": "title", "value": "Paint it green" }), NOW + 100);
    at(&mut b, json!({ "do": "set", "ids": [two], "field": "priority", "value": 3 }), NOW + 100);
    at(&mut b, json!({ "do": "create", "team": team, "title": "Late" }), NOW + 100);
    a.receive(&team, all(&b, &team), NOW + 600).unwrap();
    a.settle(NOW + 600).unwrap();
    assert!(there(&a, "Paint it green").is_some() && there(&a, "Paint").is_none());
    let set = a.teams.iter().find(|e| e.team.id == new).unwrap().team.reg(&Key::new(Entity::Issue, &sweep, "priority")).unwrap().value.clone();
    assert_eq!(set, json!(1), "what was changed later in the new one stands");
    let late = there(&a, "Late").unwrap();
    assert!(late.number.is_some_and(|n| n > 2));
}

#[test]
fn two_devices_that_both_move_it_make_one_team() {
    let (mut a, mut b) = (ws("a"), ws("b"));
    let team = id(ask(&mut a, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    ask(&mut a, json!({ "do": "create", "team": team, "title": "Paint" }));
    let old = all(&a, &team);
    b.join(&team, "", old, NOW);
    let mv = json!({ "do": "moveTeam", "team": team, "space": "fam" });
    let (x, y) = (id(at(&mut a, mv.clone(), NOW + 1)), id(at(&mut b, mv, NOW + 2)));
    assert_eq!(x, y);
    a.receive(&x, all(&b, &x), NOW + 3).unwrap();
    a.settle(NOW + 3).unwrap();
    let t = &a.teams.iter().find(|e| e.team.id == x).unwrap().team;
    assert_eq!(t.issues().len(), 1);
}
