//! Two devices of one person that number issues with neither hearing of the
//! other (docs/design/projects.md, Numbers): both issues stay, each ends with
//! one number that lasts, and what named the old one still finds the issue
use commonty_projects::links::{Pull, PullState};
use commonty_projects::local::{LocalAccess, LocalGit};
use commonty_projects::model::{Kind, Rung};
use commonty_projects::numbers::{Block, BLOCK};
use commonty_projects::store::{Change, Person};
use commonty_projects::Workspace;
use proptest::prelude::*;
use serde_json::{json, Value};
use std::sync::Arc;

const NOW: i64 = 1_766_200_000;
const REPO: &str = "repo00000000000000000000000000001";

fn device(name: &str, access: &Arc<LocalAccess>) -> Workspace {
    access.add_device("ann", name);
    let (mut n, tag, to) = (0u64, hex(name), name.to_string());
    let mut w = commonty_projects::in_memory_with("ann", name, access.clone(), Box::new(move || {
        n += 1;
        format!("{tag}{n:0>width$x}", width = 32 - tag.len())
    }));
    // as the app does (app/projects)
    w.give_block = Box::new(move |team, last| Some(Block { team: team.into(), first: last + 1, last: last + BLOCK, device: to.clone(), sig: "local".into() }));
    w.block_ahead = false;
    w
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

fn ask(w: &mut Workspace, a: Value) -> Value {
    w.handle(&a, NOW).unwrap_or_else(|e| panic!("{a}: {e}"))
}

/// Devices of ann's that hold one team, HM, with one issue the first made
fn devices(names: &[&str]) -> (Vec<Workspace>, String) {
    let access = LocalAccess::with(vec![(Person { account: "ann".into(), name: "Ann".into(), kind: Kind::Person }, Rung::Owner)]);
    let mut all: Vec<Workspace> = names.iter().map(|n| device(n, &access)).collect();
    let team = ask(&mut all[0], json!({ "do": "newTeam", "name": "House", "prefix": "HM" }))["id"].as_str().unwrap().to_string();
    make(&mut all[0], &team, "Paint the door");
    let have = changes(&all[0]);
    for w in &mut all[1..] {
        w.join(&team, "", have.clone(), NOW);
    }
    (all, team)
}

fn changes(w: &Workspace) -> Vec<Change> {
    w.teams[0].team.changes().to_vec()
}

fn make(w: &mut Workspace, team: &str, title: &str) -> String {
    ask(w, json!({ "do": "create", "team": team, "title": title }))["id"].as_str().unwrap().to_string()
}

fn hears(w: &mut Workspace, team: &str, from: Vec<Change>, now: i64) {
    w.receive(team, from, now).unwrap();
    w.settle(now).unwrap();
}

// each hears of what the other had, then of what that made it write, until
// neither writes more
fn meet(a: &mut Workspace, b: &mut Workspace, team: &str) {
    for _ in 0..10 {
        let (x, y) = (changes(a), changes(b));
        hears(a, team, y, NOW);
        hears(b, team, x, NOW);
        if a.teams[0].team.changes().len() == b.teams[0].team.changes().len() {
            return;
        }
    }
    panic!("they never come to rest");
}

fn said(w: &mut Workspace) {
    let upto = w.numbers_unsaid();
    w.say_sent(&upto, NOW).unwrap();
    assert!(w.numbers_unsaid().is_empty(), "said once");
}

fn row(w: &mut Workspace, id: &str) -> Value {
    ask(w, json!({ "do": "issue", "id": id }))["issue"].clone()
}

fn found(w: &mut Workspace, text: &str) -> Vec<String> {
    w.search(text, NOW)["rows"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect()
}

#[test]
fn both_issues_stay_and_each_ends_with_one_number() {
    let (mut all, team) = devices(&["laptop", "phone"]);
    let [a, b] = &mut all[..] else { unreachable!() };
    // the laptop's block has HM-2 next; the phone gives itself one past it
    let on_a: Vec<String> = (0..10).map(|n| make(a, &team, &format!("Laptop {n}"))).collect();
    let on_b: Vec<String> = (0..3).map(|n| make(b, &team, &format!("Phone {n}"))).collect();
    let (last, first) = (row(a, &on_a[9]), row(b, &on_b[0]));
    assert_eq!((&last["key"], &first["key"]), (&json!("HM-11"), &json!("HM-11")), "one number twice");
    let comment = json!({ "do": "comment", "id": on_b[0], "text": "Bring the ladder" });
    ask(b, comment);
    meet(a, b, &team);
    let mut keys = vec![];
    for id in on_a.iter().chain(&on_b) {
        let (x, y) = (row(a, id), row(b, id));
        assert_eq!((&x["key"], &x["was"], &x["title"]), (&y["key"], &y["was"], &y["title"]));
        assert_eq!(x["clash"], false, "{x}");
        keys.push(x["key"].as_str().unwrap().to_string());
    }
    let mut once = keys.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), 13, "{keys:?}");
    // one of the two kept it; the other says what it was
    let (x, y) = (row(a, &on_a[9]), row(a, &on_b[0]));
    let (kept, moved) = if x["key"] == "HM-11" { (x, y) } else { (y, x) };
    assert_eq!((&kept["key"], &kept["was"], &moved["was"]), (&json!("HM-11"), &json!([]), &json!(["HM-11"])));
    // the old number finds both, the one that is called so first
    for w in [&mut *a, &mut *b] {
        assert_eq!(found(w, "hm-11"), [kept["id"].as_str().unwrap(), moved["id"].as_str().unwrap()]);
        assert_eq!(ask(w, json!({ "do": "list", "team": team, "filter": "HM-11" }))["count"], 2);
    }
    let v = ask(a, json!({ "do": "issue", "id": moved["id"] }));
    let told: Vec<(&Value, &Value)> = v["activity"].as_array().unwrap().iter().filter(|x| x["field"] == "number").map(|x| (&x["from"], &x["to"])).collect();
    assert_eq!(told, [(&json!("HM-11"), &moved["key"])]);
    assert_eq!(ask(a, json!({ "do": "issue", "id": on_b[0] }))["comments"][0]["text"], "Bring the ladder");
    // and it lasts: nothing more is written, and new issues take neither
    let had = a.teams[0].team.changes().len();
    a.settle(NOW + 86_400).unwrap();
    b.settle(NOW + 86_400).unwrap();
    meet(a, b, &team);
    assert_eq!(a.teams[0].team.changes().len(), had);
    for (w, t) in [(&mut *a, "Next here"), (&mut *b, "Next there")] {
        let id = make(w, &team, t);
        assert!(!keys.contains(&row(w, &id)["key"].as_str().unwrap().to_string()));
    }
}

#[test]
fn a_number_others_have_seen_is_not_taken_by_a_device_that_comes_back() {
    let (mut all, team) = devices(&["laptop", "phone"]);
    let [a, b] = &mut all[..] else { unreachable!() };
    // the phone numbers one first and is away; its claim is the earlier one
    let away = make(b, &team, "On the train");
    for n in 0..9 {
        make(a, &team, &format!("Laptop {n}"));
    }
    let seen = make(a, &team, "In a letter");
    assert_eq!((&row(a, &seen)["key"], &row(b, &away)["key"]), (&json!("HM-11"), &json!("HM-11")));
    said(a);
    meet(a, b, &team);
    said(b);
    meet(a, b, &team);
    for w in [a, b] {
        assert_eq!(row(w, &seen)["key"], "HM-11", "it had reached the account's storage");
        assert_eq!(row(w, &away)["was"], json!(["HM-11"]));
    }
}

#[test]
fn a_device_that_never_comes_back_leaves_no_clash() {
    let (mut all, team) = devices(&["laptop", "phone"]);
    let [a, b] = &mut all[..] else { unreachable!() };
    for n in 0..10 {
        make(a, &team, &format!("Laptop {n}"));
    }
    said(a);
    let lost = make(b, &team, "From the lost phone");
    hears(a, &team, changes(b), NOW);
    let r = row(a, &lost);
    assert_eq!((&r["key"], &r["clash"]), (&json!("HM-11"), &json!(true)), "the phone has time to do it itself");
    a.settle(NOW + 601).unwrap();
    let r = row(a, &lost);
    assert_eq!((&r["clash"], &r["was"]), (&json!(false), &json!(["HM-11"])));
    // it does come back: one number still
    let x = changes(a);
    hears(b, &team, x, NOW + 700);
    meet(a, b, &team);
    assert_eq!(row(a, &lost)["key"], row(b, &lost)["key"]);
}

#[test]
fn old_keys_in_git_lead_to_the_issue_they_were_written_for() {
    let (mut all, team) = devices(&["laptop", "phone"]);
    let [a, b] = &mut all[..] else { unreachable!() };
    for n in 0..9 {
        make(a, &team, &format!("Laptop {n}"));
    }
    let kept = make(a, &team, "Mend the gate");
    let moved = make(b, &team, "Order tiles");
    let linked = make(b, &team, "Clean the gutter");
    make(a, &team, "One more"); // HM-12 twice too
    said(a);
    let git = Arc::new(LocalGit::default());
    git.add_repo(REPO, "ann/house");
    b.git = git.clone();
    ask(b, json!({ "do": "link", "team": team, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    let pull = |n, title: &str, branch: &str| Pull { number: n, title: title.into(), text: String::new(), branch: branch.into(), base: "main".into(), state: PullState::Open, messages: vec![], checks: String::new() };
    // a pull request linked while the phone knew HM-12 as its own
    git.put_pull(REPO, pull(1, "Refs HM-12", "gutter"));
    ask(b, json!({ "do": "followGit" }));
    meet(a, b, &team);
    assert_eq!((&row(b, &moved)["was"], &row(b, &linked)["was"]), (&json!(["HM-11"]), &json!(["HM-12"])));
    // branches made with each one's name while both were HM-11, seen now
    git.push_branch(REPO, "hm-11-order-tiles");
    git.push_branch(REPO, "hm-11-mend-the-gate");
    // and a key alone, which is the one called so now
    git.put_pull(REPO, pull(2, "Fixes HM-11", "patch"));
    ask(b, json!({ "do": "followGit" }));
    meet(a, b, &team);
    let of = |id: &str| {
        let mut v: Vec<String> = commonty_projects::links::links(&b.teams[0].team)
            .into_iter()
            .filter(|l| l.from == commonty_projects::links::From::Issue(id.into()))
            .map(|l| match l.to {
                commonty_projects::links::To::Branch { branch, .. } => branch,
                commonty_projects::links::To::Pull { pull, .. } => pull.to_string(),
                _ => "?".into(),
            })
            .collect();
        v.sort();
        v
    };
    assert_eq!(of(&linked), ["1"], "linked before, and to no other after");
    let (m, k) = (of(&moved), of(&kept));
    assert_eq!((m.len(), k.len()), (1, 2), "{m:?} {k:?}");
    assert!(k.contains(&"2".to_string()));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    // three devices, any order of making, hearing and saying sent: they end
    // the same, with no number twice and no issue lost
    #[test]
    fn any_order_ends_with_one_number_each(steps in prop::collection::vec((0usize..3, 0u8..4, 0usize..3), 1..40)) {
        let (mut all, team) = devices(&["laptop", "phone", "tablet"]);
        let mut made = 1;
        for (d, what, other) in steps {
            match what {
                0 | 1 => { make(&mut all[d], &team, "One"); made += 1; }
                2 => { let from = changes(&all[other]); hears(&mut all[d], &team, from, NOW); }
                _ => { let u = all[d].numbers_unsaid(); all[d].say_sent(&u, NOW).unwrap(); }
            }
        }
        let mut rest = false;
        for _ in 0..30 {
            let every: Vec<Change> = all.iter().flat_map(changes).collect();
            let before: Vec<usize> = all.iter().map(|w| w.teams[0].team.changes().len()).collect();
            for w in &mut all { hears(w, &team, every.clone(), NOW); }
            let after: Vec<usize> = all.iter().map(|w| w.teams[0].team.changes().len()).collect();
            if before == after { rest = true; break; }
        }
        prop_assert!(rest, "they never come to rest");
        let keys: Vec<Vec<(String, Option<u64>)>> = all.iter().map(|w| {
            let mut v: Vec<_> = w.teams[0].team.issues().into_iter().map(|i| (i.id, i.number)).collect();
            v.sort();
            v
        }).collect();
        prop_assert_eq!(&keys[0], &keys[1]);
        prop_assert_eq!(&keys[0], &keys[2]);
        let numbers: std::collections::BTreeSet<u64> = keys[0].iter().map(|k| k.1.unwrap()).collect();
        prop_assert_eq!((keys[0].len(), numbers.len()), (made, made));
    }
}

#[test]
fn people_added_to_a_project_on_two_devices_at_once_all_stay() {
    let person = |a: &str| (Person { account: a.into(), name: a.into(), kind: Kind::Person }, if a == "ann" { Rung::Owner } else { Rung::Write });
    let access = LocalAccess::with(["ann", "bo", "cy"].map(person).to_vec());
    let (mut desk, mut phone) = (device("desk", &access), device("phone", &access));
    let team = ask(&mut desk, json!({ "do": "newTeam", "name": "House", "prefix": "HM" }))["id"].as_str().unwrap().to_string();
    let project = ask(&mut desk, json!({ "do": "newProject", "team": team, "name": "Move" }))["id"].as_str().unwrap().to_string();
    phone.join(&team, "", changes(&desk), NOW);
    let member = |w: &mut Workspace, who: &str, on: bool| w.handle(&json!({ "do": "setProject", "id": project, "field": format!("member:{who}"), "value": on }), NOW);
    member(&mut desk, "bo", true).unwrap();
    member(&mut phone, "cy", true).unwrap();
    assert!(member(&mut desk, "dan", true).is_err(), "nobody of the team");
    let (a, b) = (changes(&desk), changes(&phone));
    hears(&mut desk, &team, b, NOW);
    hears(&mut phone, &team, a, NOW);
    let members = |w: &mut Workspace| ask(w, json!({ "do": "project", "id": project }))["project"]["members"].clone();
    assert_eq!((members(&mut desk), members(&mut phone)), (json!(["bo", "cy"]), json!(["bo", "cy"])));
    member(&mut desk, "bo", false).unwrap();
    assert_eq!(members(&mut desk), json!(["cy"]));
}

// one device puts an issue in a milestone the other deletes or has not heard
// of yet: whatever comes first, both end the same
#[test]
fn an_issues_milestone_ends_the_same_whichever_change_comes_first() {
    let (mut all, team) = devices(&["desk", "phone"]);
    let mut phone = all.pop().unwrap();
    let mut desk = all.pop().unwrap();
    let id = |v: Value| v["id"].as_str().unwrap().to_string();
    let project = id(ask(&mut desk, json!({ "do": "newProject", "team": team, "name": "Move" })));
    let mile = id(ask(&mut desk, json!({ "do": "milestone", "project": project, "name": "Packed" })));
    let issue = id(ask(&mut desk, json!({ "do": "create", "team": team, "title": "Boxes", "project": project, "milestone": mile })));
    let of = |w: &mut Workspace| ask(w, json!({ "do": "issue", "id": issue }))["issue"]["milestone"].clone();
    // the last change first: the issue is there before its milestone
    let mut late = changes(&desk);
    late.reverse();
    for c in late {
        hears(&mut phone, &team, vec![c], NOW);
    }
    assert_eq!((of(&mut desk), of(&mut phone)), (json!(mile), json!(mile)));
    ask(&mut desk, json!({ "do": "milestone", "project": project, "id": mile, "deleted": true }));
    let gone = changes(&desk);
    hears(&mut phone, &team, gone, NOW);
    assert_eq!((of(&mut desk), of(&mut phone)), (Value::Null, Value::Null));
}
