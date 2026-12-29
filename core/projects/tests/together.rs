//! Teams shared in a family's or an organisation's space (docs/design/
//! projects.md, Teams with other people): each names the person as its own
//! people do, and holds each to what they may do in it
use commonty_projects::local::{LocalAccess, LocalGit};
use commonty_projects::links::{Pull, PullState};
use commonty_projects::model::*;
use commonty_projects::store::{Entity, Key, MemoryLog, Person};
use commonty_projects::Workspace;
use serde_json::{json, Value};
use std::sync::Arc;

const NOW: i64 = 1_766_200_000;
const SPACE: &str = "a family";
const REPO: &str = "repo00000000000000000000000000001";

// in the space ann and ravi are named by their accounts' keys
fn space(ann: (Kind, Rung)) -> Arc<LocalAccess> {
    let all = LocalAccess::with(vec![
        (Person { account: "a11".into(), name: "ann".into(), kind: ann.0 }, ann.1),
        (Person { account: "b22".into(), name: "ravi".into(), kind: Kind::Person }, Rung::Write),
    ]);
    all.add_device("a11", "ann-d");
    all.add_device("b22", "ravi-d");
    all
}

fn anns() -> Workspace {
    let own = LocalAccess::with(vec![(Person { account: "ann".into(), name: "ann".into(), kind: Kind::Person }, Rung::Owner)]);
    let mut n = 0u64;
    let mut w = commonty_projects::in_memory_with("ann", "ann-d", own, Box::new(move || {
        n += 1;
        format!("{n:0>32}")
    }));
    let counter = Arc::new(commonty_projects::local::LocalCounter::default());
    w.give_block = Box::new(move |team, _| Some(counter.give(team, "ann-d")));
    w.in_space = Box::new(|s| (s == SPACE).then(|| ("a11".into(), space((Kind::Person, Rung::Write)) as Arc<_>)));
    w
}

fn ask(w: &mut Workspace, a: Value) -> Value {
    w.handle(&a, NOW).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().into()
}

#[test]
fn each_team_names_the_person_as_its_people_do() {
    let mut w = anns();
    let own = id(&ask(&mut w, json!({ "do": "newTeam", "name": "Own", "prefix": "OWN" })));
    let shared = id(&ask(&mut w, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": SPACE })));
    assert_eq!(ask(&mut w, json!({ "do": "team", "team": own }))["me"], "ann");
    assert_eq!(ask(&mut w, json!({ "do": "team", "team": shared }))["me"], "a11");
    for (team, me) in [(own, "ann"), (shared, "a11")] {
        let i = id(&ask(&mut w, json!({ "do": "create", "team": team, "title": "Paint", "assignee": me })));
        assert_eq!(ask(&mut w, json!({ "do": "issue", "id": i }))["creator"], me);
        let mine = ask(&mut w, json!({ "do": "list", "kind": "mine", "scope": "created" }));
        assert!(mine.to_string().contains(&i), "{me}'s issue is not among my issues: {mine}");
    }
}

#[test]
fn whoever_made_a_team_manages_it_and_nobody_else_can_say_they_did() {
    let mut w = anns();
    let t = id(&ask(&mut w, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": SPACE })));
    let team = &mut w.teams[0].team;
    assert_eq!(team.rung_of("a11", commonty_projects::store::NOW).0, Rung::Manage);
    assert_eq!(team.rung_of("b22", commonty_projects::store::NOW).0, Rung::Write);
    // ravi says he made it, and renames it
    team.write("ravi-d", "b22", 0, NOW, vec![(Key::new(Entity::Team, "", "founder"), json!("another nonce"))]);
    team.write("ravi-d", "b22", 0, NOW + 1, vec![(Key::new(Entity::Team, "", "name"), json!("Mine"))]);
    assert_eq!(team.rung_of("b22", commonty_projects::store::NOW).0, Rung::Write);
    assert_eq!(ask(&mut w, json!({ "do": "team", "team": t }))["name"], "House");
}

#[test]
fn anyone_who_may_write_adds_a_label_and_a_stranger_does_not() {
    let mut w = anns();
    ask(&mut w, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": SPACE }));
    let label = |w: &mut Workspace, by: &str, device: &str, id: &str| {
        w.teams[0].team.write(device, by, 0, NOW, vec![(Key::new(Entity::Label, id, "name"), json!("garden"))]);
        w.teams[0].team.labels().iter().any(|l| l.id == id)
    };
    assert!(label(&mut w, "b22", "ravi-d", "ravis"));
    assert!(!label(&mut w, "c33", "c33-d", "a strangers"));
}

// Git's links are written for each team the person may write in, also when
// they are a guest in one that was opened first
#[test]
fn a_guest_in_one_team_still_has_git_followed_in_their_own() {
    let mut w = anns();
    w.open_team_as("0123456789abcdef0123456789abcdef", SPACE, "a11", space((Kind::Guest, Rung::Write)), Box::new(MemoryLog::default()), NOW);
    let git = Arc::new(LocalGit::default());
    git.add_repo(REPO, "ann/gate");
    w.git = git.clone();
    let t = id(&ask(&mut w, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" })));
    let i = id(&ask(&mut w, json!({ "do": "create", "team": t, "title": "Mend the gate" })));
    ask(&mut w, json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    git.put_pull(REPO, Pull { number: 4, title: "Resolves ENG-1".into(), text: String::new(), branch: "fix".into(), base: "main".into(), state: PullState::Merged, messages: vec![], checks: String::new() });
    w.sync_git(NOW);
    assert_eq!(ask(&mut w, json!({ "do": "issue", "id": i }))["issue"]["status"], "done");
}
