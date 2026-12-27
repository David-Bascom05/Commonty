//! Links to Git, Pages, Files and Photos (docs/design/projects.md,
//! Integrations) and their threats: P8, P9, P10, P11; the words parser
use commonty_projects::links::{self, GitView, Pull, PullState};
use commonty_projects::local::{LocalAccess, LocalGit, LocalLibrary};
use commonty_projects::model::*;
use commonty_projects::reports;
use commonty_projects::store::{Entity, Key, Person};
use commonty_projects::words;
use commonty_projects::Workspace;
use proptest::prelude::*;
use serde_json::{json, Value};
use std::sync::Arc;

const NOW: i64 = 1_766_200_000;
const REPO: &str = "repo00000000000000000000000000001";
const OTHER: &str = "repo00000000000000000000000000002";

fn access() -> Arc<LocalAccess> {
    let p = |a: &str, kind, rung| (Person { account: a.into(), name: a.into(), kind }, rung);
    LocalAccess::with(vec![
        p("ann", Kind::Person, Rung::Owner),
        p("bob", Kind::Person, Rung::Write),
        p("cat", Kind::Person, Rung::Comment),
    ])
}

fn ws(access: Arc<LocalAccess>, me: &str) -> Workspace {
    let mut n = 0u64;
    let tag = me.to_string();
    let dev = format!("{me}-d");
    let mut w = commonty_projects::in_memory_with(me, &dev, access, Box::new(move || {
        n += 1;
        format!("{:0>32}", format!("{tag}{n}"))
    }));
    w.give_block = Box::new(|_, _| None);
    w
}

fn ask(w: &mut Workspace, a: Value) -> Value {
    w.handle(&a, NOW).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn pull(n: u64, title: &str, branch: &str, state: PullState) -> Pull {
    Pull { number: n, title: title.into(), text: String::new(), branch: branch.into(), base: "main".into(), state, messages: vec![], checks: String::new() }
}

/// ann's Eng team with issues ENG-1..3, numbered by her device, and a Git
/// view that reads REPO
fn world() -> (Workspace, Arc<LocalGit>, String, Vec<String>, Arc<LocalAccess>) {
    let acc = access();
    let mut w = ws(acc.clone(), "ann");
    let counter = Arc::new(commonty_projects::local::LocalCounter::default());
    w.give_block = Box::new(move |team, _| Some(counter.give(team, "ann-d")));
    let git = Arc::new(LocalGit::default());
    git.add_repo(REPO, "ann/gate");
    w.git = git.clone();
    let t = ask(&mut w, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" }))["id"].as_str().unwrap().to_string();
    let ids = (1..=3).map(|i| ask(&mut w, json!({ "do": "create", "team": t, "title": format!("Issue {i}") }))["id"].as_str().unwrap().to_string()).collect();
    (w, git, t, ids, acc)
}

fn status(w: &Workspace, id: &str) -> String {
    w.teams.iter().find_map(|e| e.team.issue(id)).unwrap().status
}

#[test]
fn unlinked_repo_does_nothing() {
    // P8: "fixes ENG-1" merged in a repository not linked to the team
    let (mut w, git, t, ids, _acc) = world();
    git.add_repo(OTHER, "stranger/fork");
    git.put_pull(OTHER, pull(1, "fixes ENG-1", "eng-2-anything", PullState::Merged));
    git.push_branch(OTHER, "eng-3-work");
    ask(&mut w, json!({ "do": "followGit" }));
    assert_eq!(status(&w, &ids[0]), "todo");
    assert_eq!(status(&w, &ids[1]), "todo");
    assert!(links::links(&w.teams[0].team).is_empty());
    // linked to the team, the same records act
    ask(&mut w, json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": OTHER } }));
    ask(&mut w, json!({ "do": "followGit" }));
    assert_eq!(status(&w, &ids[0]), "done");
    assert_eq!(status(&w, &ids[1]), "done", "a branch naming the issue closes when merged");
    assert_eq!(status(&w, &ids[2]), "doing", "a branch pushed starts it");
    // a repository linked to one issue acts on that issue alone
    let (mut w, git, _, ids, _acc) = world();
    git.put_pull(REPO, pull(2, "Fixes ENG-1 and ENG-2", "x", PullState::Merged));
    ask(&mut w, json!({ "do": "link", "from": { "on": "issue", "id": ids[1] }, "to": { "kind": "repo", "repo": REPO } }));
    ask(&mut w, json!({ "do": "followGit" }));
    assert_eq!(status(&w, &ids[0]), "todo");
    assert_eq!(status(&w, &ids[1]), "done");
}

#[test]
fn status_follows_each_step_switchable() {
    let (mut w, git, t, ids, _acc) = world();
    ask(&mut w, json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    git.put_pull(REPO, pull(7, "Gate: part of ENG-1", "speedup", PullState::Draft));
    ask(&mut w, json!({ "do": "followGit" }));
    assert_eq!(status(&w, &ids[0]), "doing", "a draft opened starts it");
    git.set_state(REPO, 7, PullState::Review);
    ask(&mut w, json!({ "do": "followGit" }));
    assert_eq!(status(&w, &ids[0]), "review");
    git.set_state(REPO, 7, PullState::Merged);
    ask(&mut w, json!({ "do": "followGit" }));
    assert_eq!(status(&w, &ids[0]), "review", "`part of` only links: merging closes nothing");
    // made a closing link by hand, the merge closes it
    let l = ask(&mut w, json!({ "do": "issueLinks", "id": ids[0] }))["links"][0]["id"].as_str().unwrap().to_string();
    ask(&mut w, json!({ "do": "setCloses", "id": l, "closes": true }));
    ask(&mut w, json!({ "do": "followGit" }));
    assert_eq!(status(&w, &ids[0]), "done");
    // never backwards: a new draft naming a done issue leaves it done
    git.put_pull(REPO, pull(8, "Refs ENG-1", "again", PullState::Draft));
    ask(&mut w, json!({ "do": "followGit" }));
    assert_eq!(status(&w, &ids[0]), "done");
    // each step turned off
    for step in ["pushed", "review", "merged"] {
        ask(&mut w, json!({ "do": "setGitFollow", "team": t, "step": step, "on": false }));
    }
    git.put_pull(REPO, pull(9, "closes ENG-2", "b", PullState::Merged));
    git.push_branch(REPO, "eng-3-x");
    ask(&mut w, json!({ "do": "followGit" }));
    assert_eq!((status(&w, &ids[1]), status(&w, &ids[2])), ("todo".to_string(), "todo".to_string()));
    // the merge was linked all the same
    assert_eq!(ask(&mut w, json!({ "do": "issueLinks", "id": ids[1] }))["links"][0]["kind"], "pull");
}

#[test]
fn two_devices_write_one_link() {
    let (mut ann, git, t, ids, acc) = world();
    ask(&mut ann, json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    let mut bob = ws(acc.clone(), "bob");
    bob.git = git.clone();
    bob.join(&t, "", ann.teams[0].team.changes().to_vec(), NOW);
    git.put_pull(REPO, pull(3, "Fixes ENG-3", "x", PullState::Open));
    ask(&mut ann, json!({ "do": "followGit" }));
    ask(&mut bob, json!({ "do": "followGit" }));
    let (a, b) = (ann.teams[0].team.changes().to_vec(), bob.teams[0].team.changes().to_vec());
    ann.receive(&t, b, NOW).unwrap();
    bob.receive(&t, a, NOW).unwrap();
    for w in [&ann, &bob] {
        let ls: Vec<_> = links::links(&w.teams[0].team).into_iter().filter(|l| matches!(l.to, links::To::Pull { .. })).collect();
        assert_eq!(ls.len(), 1, "one link record, keyed by its ends");
        assert!(ls[0].closes);
        assert_eq!(status(w, &ids[2]), "doing");
    }
}

#[test]
fn merging_here_closes_at_once() {
    let (mut w, git, t, ids, _acc) = world();
    ask(&mut w, json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    git.put_pull(REPO, pull(4, "Resolves ENG-2", "fix", PullState::Open));
    git.put_pull(REPO, pull(5, "Resolves ENG-3", "fix2", PullState::Merged));
    git.set_state(REPO, 4, PullState::Merged);
    let r = w.handle(&json!({ "do": "mergedHere", "repo": "ann/gate", "pull": 4 }), NOW).unwrap();
    assert_eq!(r["closed"], 1);
    assert_eq!(status(&w, &ids[1]), "done");
    assert_eq!(status(&w, &ids[2]), "todo", "another pull request's merge waits for its own turn");
}

// one issue moved by hand and one by its pull request, on the same days:
// every report counts both the same
#[test]
fn a_status_git_set_counts_in_the_reports() {
    const DAY: i64 = 86_400;
    let (mut w, git, t, ids, _acc) = world();
    let at = |w: &mut Workspace, a: Value, t: i64| w.handle(&a, t).unwrap_or_else(|e| panic!("{a}: {e}"));
    ask(&mut w, json!({ "do": "setTeam", "team": t, "field": "cycleStart", "value": "2025-12-15" }));
    ask(&mut w, json!({ "do": "setTeam", "team": t, "field": "cycleWeeks", "value": 2 }));
    let cycle = ask(&mut w, json!({ "do": "cycles", "team": t }))["cycles"][0]["id"].as_str().unwrap().to_string();
    let p = ask(&mut w, json!({ "do": "newProject", "team": t, "name": "Gate" }))["id"].as_str().unwrap().to_string();
    for f in [("cycle", &cycle), ("project", &p)] {
        ask(&mut w, json!({ "do": "set", "ids": ids[..2], "field": f.0, "value": f.1 }));
    }
    ask(&mut w, json!({ "do": "delete", "ids": [ids[2]] }));
    ask(&mut w, json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    git.put_pull(REPO, pull(4, "Resolves ENG-2", "fix", PullState::Open));
    w.sync_git(NOW + DAY);
    assert_eq!(status(&w, &ids[1]), "doing");
    at(&mut w, json!({ "do": "set", "ids": [ids[0]], "field": "status", "value": "doing" }), NOW + DAY);
    git.set_state(REPO, 4, PullState::Merged);
    w.teams[0].team.git_changed();
    w.sync_git(NOW + 3 * DAY);
    assert_eq!(status(&w, &ids[1]), "done");
    at(&mut w, json!({ "do": "set", "ids": [ids[0]], "field": "status", "value": "done" }), NOW + 3 * DAY);
    let team = &w.teams[0].team;
    // the day each status came, by hand and by Git
    let lines = |id: &str| -> Vec<(i64, String)> { team.activity(id).into_iter().filter(|a| a.field == "status").map(|a| (a.at, links::status_of(&a.to).unwrap().to_string())).collect() };
    assert_eq!(lines(&ids[0]), lines(&ids[1]));
    let first = |id: &str, k| reports::History::of(team, id).first_kind(team, &[k]);
    for k in [StatusKind::Started, StatusKind::Completed] {
        assert!(first(&ids[0], k).is_some());
        assert_eq!(first(&ids[0], k), first(&ids[1], k), "{k:?}");
    }
    let shown = |w: &mut Workspace, kind: &str| at(w, json!({ "do": "report", "team": t, "kind": kind, "id": if kind == "cycle" { &cycle } else { &p } }), NOW + 4 * DAY);
    let r = shown(&mut w, "cycle");
    let per_day = |name: &str| -> Vec<f64> { r["chart"]["series"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["values"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() };
    // Monday the 15th to Wednesday the 24th; made on the 20th
    for (name, two_from) in [("Started", 21), ("Completed", 23)] {
        let v = per_day(name);
        for (i, n) in v.iter().enumerate() {
            assert_eq!(*n, if 15 + i >= two_from { 2.0 } else { 0.0 }, "{name} on the {}: {v:?}", 15 + i);
        }
    }
    let r = shown(&mut w, "team");
    assert!(!r.to_string().contains("null,null"), "{r}");
}

// the activity says the status by its id and, where Git moved it, by which
// pull request, named only to those who read the repository
#[test]
fn the_activity_names_the_pull_request_that_moved_an_issue() {
    let (mut w, git, t, ids, _acc) = world();
    ask(&mut w, json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    git.put_pull(REPO, pull(4, "Resolves ENG-2", "fix", PullState::Merged));
    w.sync_git(NOW);
    ask(&mut w, json!({ "do": "set", "ids": [ids[1]], "field": "status", "value": "todo" }));
    let lines = |w: &mut Workspace| -> Vec<Value> { ask(w, json!({ "do": "issue", "id": ids[1] }))["activity"].as_array().unwrap().iter().filter(|a| a["field"] == "status").cloned().collect() };
    let all = lines(&mut w);
    let [.., by_git, by_hand] = &all[..] else { panic!("{all:?}") };
    assert_eq!((&by_git["to"], &by_git["git"]), (&json!("done"), &json!({ "on": "pull", "repo": REPO, "repoName": "ann/gate", "pull": 4, "title": "Resolves ENG-2", "event": "merged" })));
    assert_eq!((&by_hand["from"], &by_hand["to"], &by_hand["git"]), (&json!("done"), &json!("todo"), &Value::Null));
    git.forget_repo(REPO);
    w.teams[0].team.git_changed();
    let all = lines(&mut w);
    assert_eq!(all[all.len() - 2]["git"], json!({ "on": "pull", "event": "merged" }), "no name of what they cannot read");
}

#[test]
fn forged_merge_refused() {
    // P9: a status change citing an unmerged pull request, or written by
    // someone without Write, is not shown
    let (mut ann, git, t, ids, _acc) = world();
    ask(&mut ann, json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    git.put_pull(REPO, pull(6, "unrelated", "x", PullState::Open));
    ann.sync_git(NOW);
    let cite = |event: &str| json!({ "status": "done", "cite": { "repo": REPO, "pull": 6, "event": event } });
    let team = &mut ann.teams[0].team;
    team.write("bob-d", "bob", 0, NOW, vec![(Key::new(Entity::Issue, &ids[0], "status"), cite("merged"))]);
    assert_eq!(team.issue(&ids[0]).unwrap().status, "todo", "not merged in Git's records");
    team.write("bob-d", "bob", 0, NOW, vec![(Key::new(Entity::Issue, &ids[1], "status"), json!({ "status": "done", "cite": { "repo": REPO, "pull": 99, "event": "merged" } }))]);
    assert_eq!(team.issue(&ids[1]).unwrap().status, "todo", "no such pull request");
    // merged into a branch other than the default one
    git.put_pull(REPO, Pull { base: "side".into(), ..pull(10, "x", "y", PullState::Merged) });
    ann.teams[0].team.git_changed();
    let team = &mut ann.teams[0].team;
    team.write("bob-d", "bob", 0, NOW, vec![(Key::new(Entity::Issue, &ids[1], "status"), json!({ "status": "done", "cite": { "repo": REPO, "pull": 10, "event": "merged" } }))]);
    assert_eq!(team.issue(&ids[1]).unwrap().status, "todo");
    // once Git's records say merged, the same change counts
    git.set_state(REPO, 6, PullState::Merged);
    ann.teams[0].team.git_changed();
    assert_eq!(ann.teams[0].team.issue(&ids[0]).unwrap().status, "done");
    // someone with Comment cites a merged pull request: nothing
    let team = &mut ann.teams[0].team;
    team.write("cat-d", "cat", 0, NOW, vec![(Key::new(Entity::Issue, &ids[2], "status"), json!({ "status": "done", "cite": { "repo": REPO, "pull": 6, "event": "merged" } }))]);
    assert_eq!(team.issue(&ids[2]).unwrap().status, "todo");
    // a role that may not complete: nothing either
    team.write("ann-d", "ann", 0, NOW, vec![
        (Key::new(Entity::Role, "contrib", "role"), json!({ "id": "", "name": "Contributor", "rung": "write", "limits": ["complete"] })),
        (Key::new(Entity::Person, "bob", "role"), json!("contrib")),
    ]);
    team.write("bob-d", "bob", 0, NOW, vec![(Key::new(Entity::Issue, &ids[2], "status"), json!({ "status": "done", "cite": { "repo": REPO, "pull": 6, "event": "merged" } }))]);
    assert_eq!(team.issue(&ids[2]).unwrap().status, "todo");
    // a device that cannot read the repository judges by rung alone
    git.forget_repo(REPO);
    assert!(!git.readable(REPO));
    ann.teams[0].team.git_changed();
    let team = &mut ann.teams[0].team;
    team.write("ann-d", "ann", 0, NOW, vec![(Key::new(Entity::Issue, &ids[1], "status"), json!({ "status": "done", "cite": { "repo": REPO, "pull": 10, "event": "merged" } }))]);
    assert_eq!(team.issue(&ids[1]).unwrap().status, "done");
}

#[test]
fn links_show_no_title_without_access() {
    // P10: a team member without the repository sees "Linked pull request"
    // and nothing of its title or branch
    let (mut ann, git, t, ids, acc) = world();
    git.put_pull(REPO, pull(11, "Secret rewrite of the gate", "secret-branch", PullState::Open));
    git.push_branch(REPO, "secret-branch");
    git.put_issue(REPO, links::GitIssue { number: 2, title: "Secret Git issue".into(), open: true });
    let lib = Arc::new(LocalLibrary::default());
    lib.add("page1", "Secret spec", "page");
    lib.add("file1", "secret-plan.pdf", "file");
    ann.library = lib;
    ask(&mut ann, json!({ "do": "link", "from": { "on": "issue", "id": ids[0] }, "to": { "kind": "repo", "repo": REPO } }));
    for to in [
        json!({ "kind": "pull", "repo": REPO, "pull": 11 }),
        json!({ "kind": "branch", "repo": REPO, "name": "secret-branch" }),
        json!({ "kind": "gitIssue", "repo": REPO, "number": 2 }),
        json!({ "kind": "page", "page": "page1" }),
        json!({ "kind": "file", "file": "file1", "photo": false }),
    ] {
        ask(&mut ann, json!({ "do": "link", "from": { "on": "issue", "id": ids[0] }, "to": to }));
    }
    let mine = ask(&mut ann, json!({ "do": "issueLinks", "id": ids[0] })).to_string();
    for s in ["Secret rewrite of the gate", "secret-branch", "Secret Git issue", "Secret spec", "secret-plan.pdf"] {
        assert!(mine.contains(s), "the linker sees {s}");
    }
    // bob holds the same team but neither the repository nor the page
    let mut bob = ws(acc.clone(), "bob");
    bob.join(&t, "", ann.teams[0].team.changes().to_vec(), NOW);
    let his = ask(&mut bob, json!({ "do": "issueLinks", "id": ids[0] }));
    let text = his.to_string();
    for s in ["Secret", "secret", "ann/gate"] {
        assert!(!text.contains(s), "{s} leaked: {text}");
    }
    let titles: Vec<&str> = his["links"].as_array().unwrap().iter().map(|l| l["title"].as_str().unwrap()).collect();
    for want in ["Linked pull request", "Linked branch", "Linked Git issue", "A page", "A file", "A repository"] {
        assert!(titles.contains(&want), "{want} in {titles:?}");
    }
    assert!(his["links"].as_array().unwrap().iter().all(|l| l.get("branch").is_none() && l.get("number").is_none()));
    // nor do the team's records hold the branch's name or any title
    let records = serde_json::to_string(ann.teams[0].team.changes()).unwrap();
    for s in ["secret-branch", "Secret rewrite", "Secret spec", "Secret Git issue"] {
        assert!(!records.contains(s), "{s} in the team's records");
    }
    // nobody links what they cannot open
    assert!(bob.handle(&json!({ "do": "link", "from": { "on": "issue", "id": ids[1] }, "to": { "kind": "pull", "repo": REPO, "pull": 11 } }), NOW).is_err());
    assert!(bob.handle(&json!({ "do": "link", "from": { "on": "issue", "id": ids[1] }, "to": { "kind": "page", "page": "page1" } }), NOW).is_err());
}

#[test]
fn link_rungs_hold_on_every_device() {
    let (mut ann, _git, t, ids, _acc) = world();
    let team = &mut ann.teams[0].team;
    let repo_link = links::add(&links::From::Team, &links::To::Repo { repo: REPO.into() }, false);
    // bob (Write) cannot link the team to a repository; cat (Comment) cannot
    // link an issue to anything
    team.write("bob-d", "bob", 0, NOW, repo_link.clone());
    team.write("cat-d", "cat", 0, NOW, links::add(&links::From::Issue(ids[0].clone()), &links::To::Page { page: "p".into() }, false));
    assert!(links::links(team).is_empty());
    // a record whose id is not its ends counts for nothing
    team.write("ann-d", "ann", 0, NOW, vec![(Key::new(Entity::Link, "made-up", "link"), json!({ "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }))]);
    assert!(links::links(team).is_empty());
    team.write("ann-d", "ann", 0, NOW, repo_link);
    team.write("bob-d", "bob", 0, NOW, links::add(&links::From::Issue(ids[0].clone()), &links::To::Page { page: "p".into() }, false));
    assert_eq!(links::links(team).len(), 2);
    // bob cannot remove the team's repository; ann can, and add it back
    let id = links::link_id(&links::From::Team, &links::To::Repo { repo: REPO.into() });
    team.write("bob-d", "bob", 0, NOW, vec![(Key::new(Entity::Link, &id, "removed"), json!(true))]);
    assert_eq!(links::links(team).len(), 2);
    assert!(ann.handle(&json!({ "do": "unlink", "id": id }), NOW).is_ok());
    assert_eq!(links::links(&ann.teams[0].team).len(), 1);
    ask(&mut ann, json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    assert_eq!(links::links(&ann.teams[0].team).len(), 2);
}

#[test]
fn link_issue_from_git_and_pickers() {
    let (mut w, git, t, ids, _acc) = world();
    git.put_pull(REPO, pull(12, "Speed up", "speed", PullState::Open));
    ask(&mut w, json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": REPO } }));
    let pulls = ask(&mut w, json!({ "do": "gitPulls", "issue": ids[0] }));
    assert_eq!(pulls["pulls"][0]["title"], "Speed up");
    git.put_issue(REPO, links::GitIssue { number: 3, title: "Gate squeaks".into(), open: true });
    assert_eq!(ask(&mut w, json!({ "do": "gitIssues", "issue": ids[0] }))["issues"][0]["title"], "Gate squeaks");
    let picked = ask(&mut w, json!({ "do": "pickIssues", "text": "" }));
    assert_eq!(picked["issues"].as_array().unwrap().len(), 3);
    let r = ask(&mut w, json!({ "do": "linkFromGit", "repo": "ann/gate", "pull": 12, "issue": ids[0], "closes": true }));
    assert_eq!((r["key"].as_str(), r["acting"].as_bool()), (Some("ENG-1"), Some(true)));
    assert_eq!(status(&w, &ids[0]), "doing");
    // the pull request's page in Git lists it, and a Git issue's its own
    let on = json!({ "do": "linkedFromGit", "repo": "ann/gate", "pull": 12 });
    let seen = ask(&mut w, on.clone())["issues"][0].clone();
    assert_eq!((&seen["key"], &seen["closes"], &seen["write"], &seen["done"]), (&json!("ENG-1"), &json!(true), &json!(true), &json!(false)));
    ask(&mut w, json!({ "do": "linkFromGit", "repo": "ann/gate", "gitIssue": 3, "issue": ids[1] }));
    assert_eq!(ask(&mut w, json!({ "do": "linkedFromGit", "repo": "ann/gate", "gitIssue": 3 }))["issues"][0]["key"], "ENG-2");
    ask(&mut w, json!({ "do": "unlink", "id": seen["link"] }));
    assert_eq!(ask(&mut w, on)["issues"], json!([]));
    assert_eq!(ask(&mut w, json!({ "do": "linkedFromGit", "repo": "sam/other", "pull": 12 }))["issues"], json!([]));
    ask(&mut w, json!({ "do": "linkFromGit", "repo": "ann/gate", "pull": 12, "issue": ids[0], "closes": true }));
    // a project linked to the repository lists its pull requests
    let p = ask(&mut w, json!({ "do": "newProject", "team": t, "name": "Gate" }))["id"].as_str().unwrap().to_string();
    ask(&mut w, json!({ "do": "link", "from": { "on": "project", "id": p }, "to": { "kind": "repo", "repo": REPO } }));
    let pl = ask(&mut w, json!({ "do": "projectLinks", "id": p }));
    assert_eq!(pl["pulls"][0]["number"], 12);
    assert_eq!(pl["links"][0]["title"], "ann/gate");
}

#[test]
fn pages_view_respects_projects() {
    // P11, as far as it holds without Pages' engine: rows only from teams
    // this device opens, read only without Write
    let (ann, _git, t, _, acc) = world();
    let rows = ann.database_rows(&t);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r["readOnly"] == false));
    let acc = acc.clone();
    let mut cat = ws(acc.clone(), "cat");
    assert!(cat.database_rows(&t).is_empty(), "a team this device does not hold shows no rows");
    cat.join(&t, "", ann.teams[0].team.changes().to_vec(), NOW);
    let rows = cat.database_rows(&t);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r["readOnly"] == true));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, ..ProptestConfig::default() })]

    #[test]
    fn words_bounded_and_total(s in ".{0,400}") {
        let n = words::named(&s);
        prop_assert!(n.len() <= words::MAX_KEYS);
        let m = words::mentions(&s);
        prop_assert!(m.len() <= words::MAX_MENTIONS);
    }

    #[test]
    fn words_ignore_case(s in "[a-zA-Z0-9 ,.:;-]{0,200}") {
        prop_assert_eq!(words::named(&s), words::named(&s.to_ascii_uppercase()));
        prop_assert_eq!(words::named(&s), words::named(&s.to_ascii_lowercase()));
    }

    #[test]
    fn closing_word_closes_any_key(word in prop::sample::select(vec!["fixes", "Fix", "CLOSES", "close", "resolves", "Resolve", "completes"]),
                                  prefix in "[A-Z][A-Z0-9]{0,5}", n in 1u64..1_000_000_000, pre in "[a-z ]{0,30}") {
        let text = format!("{pre} {word} {}-{n}", prefix.to_lowercase());
        let got = words::named(&text);
        prop_assert!(got.iter().any(|k| k.prefix == prefix && k.number == n && k.closes), "{text}: {got:?}");
    }

    #[test]
    fn linking_words_never_close(word in prop::sample::select(vec!["part of", "Refs", "related to", "Part Of"]), n in 1u64..100_000) {
        let got = words::named(&format!("{word} ENG-{n}"));
        prop_assert_eq!(got.len(), 1);
        prop_assert!(!got[0].closes);
    }
}

#[test]
fn words_input_is_cut() {
    let long = format!("{} fixes ENG-1", "a ".repeat(words::MAX_INPUT));
    assert!(words::named(&long).is_empty(), "past the bound nothing is read");
    let many: String = (1..200).map(|i| format!("ENG-{i} ")).collect();
    assert_eq!(words::named(&many).len(), words::MAX_KEYS);
}

#[test]
fn only_what_the_app_gives_is_offered_to_link() {
    let (mut w, _, _, _, acc) = world();
    assert_eq!(ask(&mut w, json!({ "do": "home" }))["links"], json!({ "git": true, "library": false }));
    w.library = Arc::new(LocalLibrary::default());
    assert_eq!(ask(&mut w, json!({ "do": "home" }))["links"], json!({ "git": true, "library": true }));
    let mut bare = ws(acc, "bob");
    assert_eq!(ask(&mut bare, json!({ "do": "home" }))["links"], json!({ "git": false, "library": false }));
}
