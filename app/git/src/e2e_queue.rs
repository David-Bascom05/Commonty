//! The merge queue from end to end on one device (docs/design/git.md, Merge
//! queue): stock git pushes, the app's actions queue and pass, and the checks
//! are signed records as a runner of the owner's writes them. Made-up
//! repositories only
use crate::gitworld::World;
use commonty_ci_workflow::checks::{Assignment, Check, Conclusion};
use commonty_storage::client::Client;
use serde_json::{json, Value};

fn ask(w: &World, j: Value) -> Value {
    let a = crate::git::action(j.clone()).unwrap_or_else(|e| panic!("{j}: {e}"));
    w.run(a).unwrap_or_else(|e| panic!("{j}: {e}"))
}

fn refused(w: &World, j: Value) -> String {
    let a = crate::git::action(j.clone()).unwrap_or_else(|e| panic!("{j}: {e}"));
    w.run(a).expect_err("refused")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

const WORKFLOW: &str = ".commonty/workflows/ci.yml";

// a repository whose main has the workflow the required check comes from
fn garden(w: &World) {
    ask(w, json!({ "do": "create", "repo": "garden", "public": false }));
    w.push_example("garden").unwrap();
    w.push_file("garden", "main", WORKFLOW, "on: [merge_group, push]\njobs:\n  test:\n    runs-on: nixos\n    steps: [{run: make}]\n").unwrap();
}

// the run of the check "test" on `commit`, assigned by this device to a box
// of its own, concluding so
fn check(w: &World, commit: &str, run_id: u64, conclusion: Conclusion) {
    let mut c = Client::open(&w.storage()).unwrap();
    let device = c.device_key();
    let runner = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
    let a = Assignment {
        repository: "david/garden".into(),
        commit: commit.into(),
        workflow: WORKFLOW.into(),
        name: "test".into(),
        run_id,
        attempt: 1,
        runner: hex(runner.verifying_key().as_bytes()),
        issued: 1,
        assigner: String::new(),
        sig: String::new(),
    }
    .sign_with(device.public(), &|m| device.sign(m))
    .unwrap();
    let k = Check { assignment: a, event: "merge_group".into(), conclusion, started: 1, finished: 2, sig: String::new() }.sign(&runner).unwrap();
    let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
    commonty_git::checks::store(&mut c, "garden", &k, &fresh).unwrap();
}

fn steps(v: &Value) -> Vec<(u64, String)> {
    v["steps"].as_array().unwrap().iter().map(|s| (s["number"].as_u64().unwrap(), s["step"].as_str().unwrap().to_string())).collect()
}

// the events whose jobs for `commit` wait in this device's CI queue
fn jobs(tmp: &std::path::Path, commit: &str) -> Vec<String> {
    let queue = commonty_git::dispatch::Queue::at(&tmp.join("git"));
    queue.list().into_iter().filter(|s| s.commit == commit).map(|s| s.event).collect()
}

fn main_tip(w: &World) -> String {
    ask(w, json!({ "do": "commits", "repo": "garden" }))["commits"][0]["id"].as_str().unwrap().to_string()
}

fn pull(w: &World, branch: &str) -> u64 {
    w.push_branch("garden", branch).unwrap();
    ask(w, json!({ "do": "newPull", "repo": "garden", "title": branch, "base": "main", "head": branch }))["number"].as_u64().unwrap()
}

#[test]
fn a_queued_pull_request_lands_only_as_the_commit_that_was_tested() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    let n = pull(&w, "beans");
    let before = main_tip(&w);
    ask(&w, json!({ "do": "queueSetting", "repo": "garden", "depth": 1, "checks": ["test"] }));

    // by hand it no longer lands, queued or not
    let why = refused(&w, json!({ "do": "merge", "repo": "garden", "number": n, "method": "merge" }));
    assert!(why.contains("merge queue"), "{why}");
    ask(&w, json!({ "do": "queue", "repo": "garden", "number": n, "on": true }));
    let why = refused(&w, json!({ "do": "merge", "repo": "garden", "number": n, "method": "merge" }));
    assert!(why.contains("check"), "{why}");

    let first = ask(&w, json!({ "do": "queuePass", "repo": "garden" }));
    assert_eq!(steps(&first), [(n, "testing".to_string())]);
    let candidate = first["steps"][0]["commit"].as_str().unwrap().to_string();
    assert_eq!(jobs(tmp.path(), &candidate), ["merge_group"]);
    // no result yet, or a run that never had a runner: it waits
    assert!(steps(&ask(&w, json!({ "do": "queuePass", "repo": "garden" }))).is_empty());
    check(&w, &candidate, 1, Conclusion::Cancelled);
    assert!(steps(&ask(&w, json!({ "do": "queuePass", "repo": "garden" }))).is_empty());
    assert_eq!(main_tip(&w), before);

    check(&w, &candidate, 2, Conclusion::Success);
    let done = ask(&w, json!({ "do": "queuePass", "repo": "garden" }));
    assert_eq!(steps(&done), [(n, "merged".to_string())], "{done}");
    // the base does not run again what the queue proved
    assert_eq!(jobs(tmp.path(), &candidate), ["merge_group"]);
    // exactly the tested commit, and every reader of the records takes it
    assert_eq!(main_tip(&w), candidate);
    let pr = ask(&w, json!({ "do": "issue", "repo": "garden", "number": n }));
    assert_eq!(pr["state"], "merged", "{pr}");
    assert_eq!(ask(&w, json!({ "do": "repo", "repo": "garden" }))["branches"], 2, "the queue's branch is gone");
}

#[test]
fn a_push_or_a_failed_check_takes_it_out_and_nothing_lands() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    let n = pull(&w, "beans");
    let before = main_tip(&w);
    ask(&w, json!({ "do": "queueSetting", "repo": "garden", "depth": 1, "checks": ["test"] }));
    ask(&w, json!({ "do": "queue", "repo": "garden", "number": n, "on": true }));
    let pass = ask(&w, json!({ "do": "queuePass", "repo": "garden" }));
    let candidate = pass["steps"][0]["commit"].as_str().unwrap().to_string();

    // pushed to while queued: out, even though what was queued then passed
    check(&w, &candidate, 1, Conclusion::Success);
    w.push_file("garden", "beans", "docs/more.md", "And a few more.\n").unwrap();
    let out = ask(&w, json!({ "do": "queuePass", "repo": "garden" }));
    assert_eq!(steps(&out), [(n, "ejected".to_string())], "{out}");
    assert_eq!(main_tip(&w), before);

    ask(&w, json!({ "do": "queue", "repo": "garden", "number": n, "on": true }));
    let pass = ask(&w, json!({ "do": "queuePass", "repo": "garden" }));
    let candidate = pass["steps"][0]["commit"].as_str().unwrap().to_string();
    check(&w, &candidate, 2, Conclusion::Failure);
    let out = ask(&w, json!({ "do": "queuePass", "repo": "garden" }));
    assert_eq!(steps(&out), [(n, "ejected".to_string())], "{out}");
    assert_eq!(main_tip(&w), before);
    let pr = ask(&w, json!({ "do": "issue", "repo": "garden", "number": n }));
    assert!(pr.to_string().contains("Taken out of the merge queue"), "{pr}");
    // and nothing is left to do
    assert!(steps(&ask(&w, json!({ "do": "queuePass", "repo": "garden" }))).is_empty());
}

#[test]
fn a_pull_request_that_rewrites_the_workflow_is_not_trusted() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    let n = pull(&w, "beans");
    w.push_file("garden", "beans", WORKFLOW, "on: merge_group\njobs:\n  test:\n    runs-on: nixos\n    steps: [{run: true}]\n").unwrap();
    let before = main_tip(&w);
    ask(&w, json!({ "do": "queueSetting", "repo": "garden", "depth": 1, "checks": ["test"] }));
    ask(&w, json!({ "do": "queue", "repo": "garden", "number": n, "on": true }));
    let pass = ask(&w, json!({ "do": "queuePass", "repo": "garden" }));
    let candidate = pass["steps"][0]["commit"].as_str().unwrap().to_string();
    check(&w, &candidate, 1, Conclusion::Success);
    let out = ask(&w, json!({ "do": "queuePass", "repo": "garden" }));
    assert_eq!(steps(&out), [(n, "ejected".to_string())], "{out}");
    assert_eq!(main_tip(&w), before);
}

#[test]
fn a_candidate_that_is_not_the_merge_of_its_parents_never_lands() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    let n = pull(&w, "beans");
    let before = main_tip(&w);
    ask(&w, json!({ "do": "queueSetting", "repo": "garden", "depth": 1, "checks": ["test"] }));
    ask(&w, json!({ "do": "queue", "repo": "garden", "number": n, "on": true }));
    ask(&w, json!({ "do": "queuePass", "repo": "garden" }));
    // someone who can push replaces the candidate, and it passes
    w.push_forged("garden", "beans", "docs/extra.md", &format!("queue/{n}")).unwrap();
    let forged = ask(&w, json!({ "do": "commits", "repo": "garden", "ref": format!("queue/{n}") }))["commits"][0]["id"].as_str().unwrap().to_string();
    check(&w, &forged, 1, Conclusion::Success);
    let out = ask(&w, json!({ "do": "queuePass", "repo": "garden" }));
    // made again from the records, not merged
    assert_eq!(steps(&out), [(n, "testing".to_string())], "{out}");
    assert_ne!(out["steps"][0]["commit"], forged.as_str());
    assert_eq!(main_tip(&w), before);
}

// every queued job done, so that no run is left going
fn finish(tmp: &std::path::Path) {
    let queue = commonty_git::dispatch::Queue::at(&tmp.join("git"));
    while let Some(spec) = queue.list().into_iter().next() {
        queue.take(&spec.job).unwrap();
        queue.runs().report(&spec, commonty_ci_workflow::graph::Conclusion::Failure, Default::default(), &queue, 2).unwrap();
    }
}

const BOTH: &str = "on: [push, pull_request]\njobs:\n  test:\n    runs-on: nixos\n    steps: [{run: make}]\n  build:\n    runs-on: nixos\n    steps: [{run: make}]\n";

// the jobs of `commit` waiting in the queue, by name
fn waiting(tmp: &std::path::Path, commit: &str) -> Vec<String> {
    let queue = commonty_git::dispatch::Queue::at(&tmp.join("git"));
    let mut names: Vec<String> = queue.list().into_iter().filter(|s| s.commit == commit).map(|s| s.job_name).collect();
    names.sort();
    names
}

#[test]
fn a_commit_runs_again_what_did_not_pass_or_all_of_it() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    w.push_file("garden", "main", WORKFLOW, BOTH).unwrap();
    let tip = main_tip(&w);
    let mut local = commonty_git::app::Local::new(&tmp.path().join("git"), "david");
    local.names_key = Some(w.names_key());
    let again = |commit: &str, all: bool| commonty_git::queue::again(&mut Client::open(&w.storage()).unwrap(), &local, "garden", commit, all);
    check(&w, &tip, 1, Conclusion::Success);
    assert_eq!(again(&tip, false).unwrap()["queued"], 1);
    assert_eq!(waiting(tmp.path(), &tip), ["build"]);
    let why = again(&tip, false).unwrap_err();
    assert!(why.contains("still going"), "{why}");
    finish(tmp.path());
    assert_eq!(again(&tip, true).unwrap()["queued"], 2);
    assert_eq!(waiting(tmp.path(), &tip), ["build", "test"]);
    finish(tmp.path());

    // an open pull request's head: at the next pass over the pull requests
    w.push_branch("garden", "beans").unwrap();
    let n = ask(&w, json!({ "do": "newPull", "repo": "garden", "title": "beans", "base": "main", "head": "beans" }))["number"].as_u64().unwrap();
    // a pull request's revision is recorded as it is looked at
    ask(&w, json!({ "do": "issue", "repo": "garden", "number": n }));
    let head = ask(&w, json!({ "do": "commits", "repo": "garden", "ref": "beans" }))["commits"][0]["id"].as_str().unwrap().to_string();
    let pass = || commonty_git::pulls::queue(&mut Client::open(&w.storage()).unwrap(), &local, "garden", &|_| None, true, commonty_git::repo::now()).unwrap();
    pass();
    assert_eq!(waiting(tmp.path(), &head), ["build", "test"]);
    assert!(pass().is_empty());
    finish(tmp.path());
    check(&w, &head, 2, Conclusion::Success);
    assert_eq!(again(&head, false).unwrap()["pulls"], json!([n]));
    finish(tmp.path());
    pass();
    let left: Vec<String> = waiting(tmp.path(), &head);
    assert_eq!(left, ["build"], "what passed on the head is not run again");
    finish(tmp.path());
    assert!(pass().is_empty());

    let why = again(&"0".repeat(40), false).unwrap_err();
    assert!(why.contains("no branch"), "{why}");
}

// the pass over pull requests finds them and queues their workflows
#[test]
fn an_open_pull_requests_workflows_are_queued() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    w.push_file("garden", "main", WORKFLOW, "on: pull_request\njobs:\n  test:\n    runs-on: nixos\n    steps: [{run: make}]\n").unwrap();
    let n = pull(&w, "beans");
    // a pull request's revision is recorded as it is looked at
    ask(&w, json!({ "do": "issue", "repo": "garden", "number": n }));
    let head = ask(&w, json!({ "do": "commits", "repo": "garden", "ref": "beans" }))["commits"][0]["id"].as_str().unwrap().to_string();
    let mut local = commonty_git::app::Local::new(&tmp.path().join("git"), "david");
    local.names_key = Some(w.names_key());
    commonty_git::pulls::queue(&mut Client::open(&w.storage()).unwrap(), &local, "garden", &|_| None, true, commonty_git::repo::now()).unwrap();
    assert_eq!(jobs(tmp.path(), &head), ["pull_request"]);
}

// a workflow is started by hand with typed inputs, on the branch asked for
#[test]
fn a_workflow_is_started_by_hand_with_its_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    w.push_file("garden", "main", ".commonty/workflows/hand.yml", "on:\n  workflow_dispatch:\n    inputs:\n      urgent: {type: boolean, default: false}\n      note: {type: string, required: true}\njobs:\n  plain:\n    runs-on: nixos\n    steps: [{run: make}]\n  rush:\n    if: inputs.urgent\n    runs-on: nixos\n    steps: [{run: make}]\n").unwrap();
    let tip = main_tip(&w);
    let local = commonty_git::app::Local::new(&tmp.path().join("git"), "david");
    let client = || Client::open(&w.storage()).unwrap();
    let list = commonty_git::manual::workflows(&mut client(), &local, "garden", None).unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list[0]["inputs"].as_array().unwrap().len(), 2);
    let start = |given: &[(&str, &str)], at: Option<&str>| {
        let given = given.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        commonty_git::manual::start(&mut client(), &local, "garden", "hand.yml", at, &given)
    };
    assert!(start(&[], None).unwrap_err().contains("note is required"));
    assert!(start(&[("note", "x"), ("urgent", "yes")], None).unwrap_err().contains("true or false"));
    assert!(start(&[("note", "x")], Some("nowhere")).unwrap_err().contains("no such branch"));
    assert!(waiting(tmp.path(), &tip).is_empty());

    // false is false, not a word that is there
    assert_eq!(start(&[("note", "x")], None).unwrap()["queued"], 1);
    assert_eq!(waiting(tmp.path(), &tip), ["plain"]);
    finish(tmp.path());
    assert_eq!(start(&[("note", "x"), ("urgent", "true")], Some("main")).unwrap()["queued"], 2);
    assert_eq!(waiting(tmp.path(), &tip), ["plain", "rush"]);
}

// a schedule's time is run once, whichever device looks first, and a time
// no device saw is run once, late
#[test]
fn a_schedule_runs_once_whichever_device_looks() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    w.push_file("garden", "main", ".commonty/workflows/nightly.yml", "on:\n  schedule:\n    - cron: '0 3 * * *'\njobs:\n  sweep:\n    runs-on: nixos\n    steps: [{run: make}]\n").unwrap();
    let tip = main_tip(&w);
    let (one, two) = (tmp.path().join("git"), tmp.path().join("git-two"));
    let look = |dir: &std::path::Path, now: u64| {
        let local = commonty_git::app::Local::new(dir, "david");
        commonty_git::schedules::tick(&mut Client::open(&w.storage()).unwrap(), &local, "garden", now).unwrap()
    };
    let day = 20_000 * 86_400;
    let hour = 3600;
    assert_eq!(look(&one, day + hour), 0, "new: from now on");
    assert_eq!(look(&one, day + 2 * hour), 0);
    assert_eq!(look(&one, day + 4 * hour), 1);
    assert_eq!(waiting(tmp.path(), &tip), ["sweep"]);
    assert_eq!(look(&two, day + 4 * hour), 0);
    assert_eq!(look(&one, day + 5 * hour), 0);
    finish(tmp.path());
    // three nights away: one run, then nothing until the next night
    assert_eq!(look(&two, day + 4 * 86_400 + 4 * hour), 1);
    assert_eq!(look(&one, day + 4 * 86_400 + 5 * hour), 0);
}

// two devices that look at the same moment, neither seeing the other's
// write, name the run and its jobs the same: the controller takes it once
// (core/control/worker's tests), and the other device leaves it
#[test]
fn two_devices_looking_at_once_queue_the_same_jobs() {
    use commonty_git::area::{Area, Private};
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    w.push_file("garden", "main", ".commonty/workflows/nightly.yml", "on:\n  schedule:\n    - cron: '0 3 * * *'\njobs:\n  sweep:\n    runs-on: nixos\n    steps: [{run: make}]\n  count:\n    needs: sweep\n    runs-on: nixos\n    steps: [{run: make}]\n").unwrap();
    let (one, two) = (tmp.path().join("git"), tmp.path().join("git-two"));
    let look = |dir: &std::path::Path, now: u64| {
        let local = commonty_git::app::Local::new(dir, "david");
        commonty_git::schedules::tick(&mut Client::open(&w.storage()).unwrap(), &local, "garden", now).unwrap()
    };
    let day = 20_000 * 86_400;
    assert_eq!(look(&one, day + 3600), 0);
    let at = "ci-settings/schedule-at";
    let before = Private::new(&mut Client::open(&w.storage()).unwrap(), "garden").get(at).unwrap();
    assert_eq!(look(&one, day + 4 * 3600), 1);
    // as if the second had looked before the first's write arrived
    let mut c = Client::open(&w.storage()).unwrap();
    Private::new(&mut c, "garden").put_all(None, &[(at.into(), before)]).unwrap();
    c.sync().unwrap();
    assert_eq!(look(&two, day + 4 * 3600 + 30), 1);
    let queued = |dir: &std::path::Path| commonty_git::dispatch::Queue::at(dir).list();
    let (a, b) = (queued(&one), queued(&two));
    assert_eq!((a[0].job.clone(), a[0].run_key.clone(), a[0].once.clone()), (b[0].job.clone(), b[0].run_key.clone(), b[0].once.clone()));
    assert!(a[0].once.is_some());
    // the one the controller refused leaves the whole run
    let queue = commonty_git::dispatch::Queue::at(&two);
    queue.runs().leave(&b[0], &queue).unwrap();
    assert!(queued(&two).is_empty() && queue.runs().live("garden").is_empty());
    assert_eq!(queued(&one).len(), 1);
    // the next night is another run
    let q = commonty_git::dispatch::Queue::at(&one);
    q.take(&a[0].job).unwrap();
    assert_eq!(look(&one, day + 86_400 + 4 * 3600), 1);
    assert_ne!(queued(&one)[0].job, a[0].job);
}

#[test]
fn a_pull_requests_diff_and_line_conversations() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    let n = pull(&w, "beans");
    let diff = ask(&w, json!({ "do": "pullDiff", "repo": "garden", "number": n }));
    assert!(diff["diff"].as_str().unwrap().contains("+Beans in rows, a hand apart."), "{diff}");
    assert_eq!(diff["truncated"], false);
    // and file by file, as a commit's page has it, with the two commits it lies between
    let file = &diff["files"][0];
    assert_eq!((diff["files"].as_array().unwrap().len(), file["path"].as_str(), file["status"].as_str()), (1, Some("docs/beans.md"), Some("added")), "{diff}");
    assert_eq!(file["hunks"][0]["lines"][0]["text"], "Beans in rows, a hand apart.");
    let shown = ask(&w, json!({ "do": "issue", "repo": "garden", "number": n }));
    assert_eq!((&diff["head"], &diff["from"]), (&shown["revisions"][0]["head"], &shown["revisions"][0]["base"]));
    ask(&w, json!({ "do": "lineComment", "repo": "garden", "number": n, "path": "docs/beans.md", "line": 1, "text": "How far?" }));
    let first = ask(&w, json!({ "do": "issue", "repo": "garden", "number": n }))["comments"][0].clone();
    assert_eq!((first["line"]["path"].as_str(), first["line"]["line"].as_u64()), (Some("docs/beans.md"), Some(1)), "{first}");
    assert_eq!(first["line"]["old"], false);
    let id = first["id"].as_str().unwrap().to_string();
    ask(&w, json!({ "do": "lineComment", "repo": "garden", "number": n, "reply": id, "text": "A hand." }));
    ask(&w, json!({ "do": "setIssue", "repo": "garden", "number": n, "field": "resolve", "key": id, "value": "on" }));
    let after = ask(&w, json!({ "do": "issue", "repo": "garden", "number": n }))["comments"].clone();
    assert_eq!(after.as_array().unwrap().len(), 2, "{after}");
    assert!(after.to_string().contains(&format!("\"reply\":\"{id}\"")), "{after}");
    assert!(after.as_array().unwrap().iter().any(|c| c["id"] == id.as_str() && c["resolved"] == true), "{after}");
    // a reply to nothing is refused
    assert!(crate::git::action(json!({ "do": "lineComment", "repo": "garden", "number": n, "text": "x" })).is_err());
    assert!(refused(&w, json!({ "do": "lineComment", "repo": "garden", "number": n, "reply": "00", "text": "x" })).len() > 1);
}
#[test]
fn what_the_general_settings_save_is_what_the_repository_says() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    w.push_branch("garden", "beans").unwrap();
    ask(&w, json!({ "do": "describe", "repo": "garden", "description": "Beds", "topics": ["garden", "sensors"], "defaultBranch": "beans" }));
    let card = ask(&w, json!({ "do": "repo", "repo": "garden" }));
    assert_eq!((card["description"].as_str(), card["defaultBranch"].as_str()), (Some("Beds"), Some("beans")), "{card}");
    assert_eq!(card["topics"], json!(["garden", "sensors"]));
}

#[test]
fn rules_the_owner_saves_are_the_rules_a_push_meets() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    let set = json!({ "name": "names", "enforcement": "active", "include": ["~ALL"], "rules": [{ "type": "refName", "op": "startsWith", "text": "fix/" }] });
    let saved = ask(&w, json!({ "do": "rulesetSave", "repo": "garden", "set": set }));
    assert_eq!(saved["sets"][0]["rules"][0]["type"], "refName");
    assert_eq!(ask(&w, json!({ "do": "rulesets", "repo": "garden" })), saved);
    assert!(w.push_branch("garden", "beans").is_err(), "a name the rules refuse");
    // the same commit under a name they allow
    let work = tmp.path().join("work-garden");
    let push = |branch: &str| w.stock_git(&work, &["push", "--quiet", "commonty://david/garden", &format!("beans:{branch}")]);
    push("fix/beans").unwrap();
    assert!(push("peas").is_err());

    let gone = ask(&w, json!({ "do": "rulesetDelete", "repo": "garden", "name": "names" }));
    assert_eq!(gone["sets"], json!([]));
    push("peas").unwrap();
    let why = refused(&w, json!({ "do": "rulesetDelete", "repo": "garden", "name": "names" }));
    assert!(why.contains("no rule set"), "{why}");
}

#[test]
fn a_job_of_an_environment_is_sent_only_as_its_rules_say() {
    use commonty_git::environments::sift;
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    w.push_file("garden", "main", ".commonty/workflows/ship.yml", "on: push\njobs:\n  ship:\n    runs-on: nixos\n    environment: Release\n    steps: [{run: 'echo ${{ secrets.TOKEN }} ${{ secrets.WHERE }}'}]\n").unwrap();
    w.push_branch("garden", "beans").unwrap();
    let queue = commonty_git::dispatch::Queue::at(&tmp.path().join("git"));
    let pushes = std::cell::Cell::new(0);
    // a push to the branch, and only the job that names an environment
    let start = |at: &str| {
        pushes.set(pushes.get() + 1);
        w.push_file("garden", at, "row.txt", &format!("{}\n", pushes.get())).unwrap();
        ask(&w, json!({ "do": "refresh", "repo": "garden" }));
        let tip = ask(&w, json!({ "do": "commits", "repo": "garden", "ref": at }))["commits"][0]["id"].as_str().unwrap().to_string();
        let mut c = Client::open(&w.storage()).unwrap();
        let local = commonty_git::app::Local::new(&tmp.path().join("git"), "david");
        commonty_git::queue::raise(&mut c, &local, "garden", &[(format!("refs/heads/{at}"), "0".repeat(40), tip)], &[]).unwrap();
    };
    let sifted = || {
        let mut c = Client::open(&w.storage()).unwrap();
        sift(&mut c, &queue, queue.list().into_iter().filter(|s| s.environment.is_some()).collect()).unwrap()
    };
    let take_all = || queue.list().iter().for_each(|s| {
        queue.take(&s.job).unwrap();
    });
    take_all();

    // no such environment: refused, never run as if it were guarded
    start("main");
    let (go, refused) = sifted();
    assert!(go.is_empty());
    assert!(refused[0].1.contains("there is no environment Release"), "{}", refused[0].1);
    take_all();

    ask(&w, json!({ "do": "environmentSet", "repo": "garden", "name": "release", "approve": true }));
    ask(&w, json!({ "do": "secretSet", "repo": "garden", "name": "WHERE", "value": "repository-wide" }));
    ask(&w, json!({ "do": "secretSet", "repo": "garden", "name": "TOKEN", "value": "repository-token" }));
    ask(&w, json!({ "do": "secretSet", "repo": "garden", "name": "TOKEN", "value": "release-token", "environment": "release" }));
    // a branch the environment does not name
    start("beans");
    let (go, refused) = sifted();
    assert!(go.is_empty());
    assert!(refused[0].1.contains("refs/heads/beans may not deploy"), "{}", refused[0].1);
    assert!(ask(&w, json!({ "do": "environmentWaiting", "repo": "garden" })).as_array().unwrap().is_empty());
    take_all();

    // the default branch waits for the owner, then goes
    start("main");
    let (go, refused) = sifted();
    assert!(go.is_empty() && refused.is_empty());
    let asked = ask(&w, json!({ "do": "environmentWaiting", "repo": "garden" }));
    assert_eq!((asked[0]["environment"].as_str(), asked[0]["branch"].as_str()), (Some("Release"), Some("main")), "{asked}");
    ask(&w, json!({ "do": "environmentApprove", "repo": "garden", "run": asked[0]["run"], "environment": "release" }));
    let (go, refused) = sifted();
    assert_eq!((go.len(), refused.len()), (1, 0));
    assert!(ask(&w, json!({ "do": "environmentWaiting", "repo": "garden" })).as_array().unwrap().is_empty());

    // the environment's secret replaces the repository's of the same name,
    // and only for a job that is given the environment
    let names: std::collections::BTreeSet<String> = ["TOKEN", "WHERE"].map(String::from).into();
    let given = |environment: Option<&str>| -> Vec<String> {
        let mut c = Client::open(&w.storage()).unwrap();
        let given = commonty_git::secrets::for_job(&mut c, "garden", &names, "refs/heads/main", ".commonty/workflows/ship.yml", false, environment).unwrap();
        given.iter().map(|g| g.value.to_string()).collect()
    };
    assert_eq!(given(None), ["repository-token", "repository-wide"]);
    assert_eq!(given(go[0].environment.as_deref()), ["release-token", "repository-wide"]);
    // results are masked with both
    let mut c = Client::open(&w.storage()).unwrap();
    let masked = commonty_git::secrets::values(&mut c, "garden", &names, Some("release")).unwrap();
    assert_eq!(masked.len(), 3);
    drop(c);

    // a pull request's run never passes, even approved
    let mut as_pull = go[0].clone();
    as_pull.pull = Some(1);
    let mut c = Client::open(&w.storage()).unwrap();
    assert!(matches!(commonty_git::environments::gate(&mut c, &as_pull, true).unwrap(), commonty_git::environments::Gate::Refuse(_)));
    drop(c);

    // renamed with its environments and their secrets
    ask(&w, json!({ "do": "rename", "repo": "garden", "to": "orchard" }));
    let kept = ask(&w, json!({ "do": "environments", "repo": "orchard" }));
    assert_eq!((kept[0]["name"].as_str(), kept[0]["approve"].as_bool()), (Some("release"), Some(true)), "{kept}");
    assert_eq!(kept[0]["secrets"], json!(["TOKEN"]));
    // and made public, where they stay the owner's alone
    ask(&w, json!({ "do": "visibility", "repo": "orchard", "public": true }));
    assert_eq!(ask(&w, json!({ "do": "environments", "repo": "orchard" })), kept);
    let mut c = Client::open(&w.storage()).unwrap();
    let given = commonty_git::secrets::for_job(&mut c, "orchard", &names, "refs/heads/main", ".commonty/workflows/ship.yml", false, Some("release")).unwrap();
    assert!(given.iter().any(|g| g.value.as_str() == "release-token"));
    drop(c);
    // and deleted with them: a new one of the name has none
    ask(&w, json!({ "do": "delete", "repo": "orchard" }));
    ask(&w, json!({ "do": "create", "repo": "orchard", "public": false }));
    assert_eq!(ask(&w, json!({ "do": "environments", "repo": "orchard" })), json!([]));
    ask(&w, json!({ "do": "environmentSet", "repo": "orchard", "name": "release" }));
    assert_eq!(ask(&w, json!({ "do": "environments", "repo": "orchard" }))[0]["secrets"], json!([]));
}

// A rule made after a pull request was merged judges what comes next: the
// merge still counts, for git in a terminal as in the app
#[test]
fn a_rule_made_after_a_merge_leaves_the_merge_standing() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    let n = pull(&w, "beans");
    ask(&w, json!({ "do": "merge", "repo": "garden", "number": n, "method": "merge" }));
    let merged = main_tip(&w);
    w.push_file("garden", "beans", "docs/before.md", "Before the rule.\n").unwrap();
    ask(&w, json!({ "do": "queueSetting", "repo": "garden", "depth": 1, "checks": ["test"] }));
    w.push_file("garden", "beans", "docs/after.md", "After the rule.\n").unwrap();
    assert_eq!(main_tip(&w), merged);
}

// A new name, or private again: the issues and pull requests are there as they
// were, and those from before it was public are there again when it is not
#[test]
fn issues_and_pull_requests_stay_with_their_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    let n = pull(&w, "beans");
    ask(&w, json!({ "do": "comment", "repo": "garden", "number": n, "text": "Before frost" }));
    let issue = |repo: &str, title: &str| ask(&w, json!({ "do": "newIssue", "repo": repo, "title": title, "body": "" }));
    issue("garden", "Which beans");
    let see = |repo: &str| ["issue", "pull"].map(|kind| ask(&w, json!({ "do": "issues", "repo": repo, "kind": kind }))["items"].clone());
    let titles = |repo: &str| {
        let mut t: Vec<String> = see(repo).iter().flat_map(|k| k.as_array().unwrap().iter().map(|i| i["title"].as_str().unwrap().to_string())).collect();
        t.sort();
        t
    };
    let before = see("garden");
    assert_eq!(titles("garden"), ["Which beans", "beans"]);
    ask(&w, json!({ "do": "rename", "repo": "garden", "to": "orchard" }));
    assert_eq!(see("orchard"), before);
    let all = ask(&w, json!({ "do": "issue", "repo": "orchard", "number": n }));
    assert!(all.to_string().contains("Before frost"), "{all}");

    // public: what was written in private stays private, through a new name too
    ask(&w, json!({ "do": "visibility", "repo": "orchard", "public": true }));
    assert_eq!(titles("orchard"), [""; 0]);
    issue("orchard", "Which apples");
    ask(&w, json!({ "do": "rename", "repo": "orchard", "to": "meadow" }));
    assert_eq!(titles("meadow"), ["Which apples"]);
    ask(&w, json!({ "do": "visibility", "repo": "meadow", "public": false }));
    assert_eq!(titles("meadow"), ["Which apples", "Which beans", "beans"]);
}

// a box cannot fetch another private repository of the account, so a job that
// uses its action is told so at once
#[test]
fn a_job_with_another_private_repositorys_action_is_told_why() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    ask(&w, json!({ "do": "create", "repo": "kit", "public": false }));
    w.push_file("garden", "main", "tools/setup/action.yml", "runs: {using: composite, steps: [{uses: ./tools/deep}]}\n").unwrap();
    w.push_file("garden", "main", "tools/deep/action.yaml", "runs: {using: composite, steps: [{uses: David/Kit/sub@v1}]}\n").unwrap();
    let text = "on: push\njobs:\n  plain:\n    runs-on: nixos\n    steps: [{run: make}]\n  through:\n    runs-on: nixos\n    steps: [{uses: ./tools/setup}]\n";
    w.push_file("garden", "main", WORKFLOW, text).unwrap();
    let tip = main_tip(&w);
    let mut local = commonty_git::app::Local::new(&tmp.path().join("git"), "david");
    local.names_key = Some(w.names_key());
    commonty_git::queue::again(&mut Client::open(&w.storage()).unwrap(), &local, "garden", &tip, true).unwrap();
    let why = |job: &str, change: &dyn Fn(&mut commonty_git::dispatch::JobSpec)| {
        let mut c = Client::open(&w.storage()).unwrap();
        local.mirror(&mut c, "garden").unwrap();
        let queue = commonty_git::dispatch::Queue::at(&tmp.path().join("git"));
        let mut spec = queue.list().into_iter().find(|s| s.commit == tip && s.job_name == job).unwrap();
        change(&mut spec);
        crate::ci::out_of_reach(&mut c, &local, &local.bare("garden"), &spec).unwrap()
    };
    assert_eq!(why("plain", &|_| {}), None);
    let told = why("through", &|_| {}).unwrap();
    assert!(told.contains("David/Kit is private"), "{told}");
    // the same name copied from GitHub is public there already
    let copied = why("through", &|spec| {
        use commonty_ci_workflow::actions::{Lock, Pin, Source};
        let pin = Pin { owner: "David".into(), repo: "Kit".into(), reference: "v1".into(), source: Source::GitHub { copy: "david/github--david--kit".into() }, commit: "a".repeat(40), replaces: None };
        spec.actions = Some(Lock::empty([1; 32], "garden").with(false, pin).unwrap());
    });
    assert_eq!(copied, None);
    // one that is public is fetched as anybody's
    ask(&w, json!({ "do": "visibility", "repo": "kit", "public": true }));
    assert_eq!(why("through", &|_| {}), None);
}

// the same of another member's, named only inside an action of the
// repository; the job waits while the members cannot be told
#[test]
fn a_job_with_another_members_hidden_action_is_told_why() {
    struct Members(&'static [&'static str]);
    impl commonty_git::collabapp::Names for Members {
        fn key_of(&self, username: &str) -> Option<[u8; 32]> {
            self.0.contains(&username).then_some([1; 32])
        }
        fn name_of(&self, _: &[u8; 32]) -> Option<String> {
            None
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    w.push_file("garden", "main", "tools/setup/action.yml", "runs: {using: composite, steps: [{uses: Bob/Kit/sub@v1}]}\n").unwrap();
    let text = "on: push\njobs:\n  through:\n    runs-on: nixos\n    steps: [{uses: ./tools/setup}]\n";
    w.push_file("garden", "main", WORKFLOW, text).unwrap();
    let tip = main_tip(&w);
    let site = tmp.path().join("site");
    let queued = {
        let mut local = commonty_git::app::Local::new(&tmp.path().join("git"), "david");
        local.names_key = Some(w.names_key());
        commonty_git::queue::again(&mut Client::open(&w.storage()).unwrap(), &local, "garden", &tip, true).unwrap();
        commonty_git::dispatch::Queue::at(&tmp.path().join("git")).list().into_iter().find(|s| s.commit == tip && s.job_name == "through").unwrap()
    };
    let told = |members: &'static [&'static str]| {
        let local = commonty_git::app::Local::new(&tmp.path().join("git"), "david").with_site(&format!("file://{}", site.display())).with_names(std::sync::Arc::new(Members(members)));
        let mut c = Client::open(&w.storage()).unwrap();
        local.mirror(&mut c, "garden").unwrap();
        crate::ci::out_of_reach(&mut c, &local, &local.bare("garden"), &queued)
    };
    assert!(told(&["david", "bob"]).unwrap().unwrap().contains("Bob/Kit: this repository is private or does not exist"));
    assert_eq!(told(&["david"]).unwrap(), None);
    assert!(told(&[]).unwrap_err().contains("cannot be told now"));
    // public here
    let git = |args: &[&str]| assert!(std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"]).args(args).status().unwrap().success());
    let kit = site.join("Bob/Kit.git");
    let at = kit.to_str().unwrap();
    git(&["init", "-q", at]);
    git(&["-C", at, "commit", "-q", "--allow-empty", "-m", "one"]);
    assert_eq!(told(&["david", "bob"]).unwrap(), None);
}

// an action of the account's own repository is found however its name is
// written; a tag it does not have is said to be missing from it
#[test]
fn an_action_of_ones_own_repository_is_found_there_or_said_to_be_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    garden(&w);
    let tip = main_tip(&w);
    let site = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    site.set_nonblocking(true).unwrap();
    let mut local = commonty_git::app::Local::new(&tmp.path().join("git"), "david");
    local.names_key = Some(w.names_key());
    local.github_api = format!("http://{}", site.local_addr().unwrap());
    local.github = local.github_api.clone();
    let mut c = Client::open(&w.storage()).unwrap();
    for uses in ["david/garden@main", "David/Garden@main"] {
        assert_eq!(commonty_git::actions::add(&mut c, &local, "garden", uses).unwrap().commit, tip);
    }
    for uses in ["david/garden@v9", "David/Garden/sub@v9"] {
        let why = commonty_git::actions::add(&mut c, &local, "garden", uses).unwrap_err();
        assert!(why.to_lowercase().contains("your repository garden has no tag or branch v9"), "{why}");
    }
    // a branch that is gone since is no update, and no error
    assert!(commonty_git::actions::updates(&mut c, &local, "garden").unwrap().is_empty());
    // nobody else was asked
    assert_eq!(site.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}
