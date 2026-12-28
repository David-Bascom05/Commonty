//! Git from end to end on one device: the app makes a repository, stock git
//! pushes to it through `git-remote-commonty` (storage, two boxes that are
//! folders), and what the window's `git` command answers for the tree, a
//! file, the history, a commit's diff and search is what was pushed. The
//! walk (walk.rs) draws the screens from the same world
#[allow(unused_imports)]
use crate::prelude::*;
use crate::gitworld::World;
use serde_json::{json, Value};

fn ask(w: &World, j: Value) -> Value {
    let a = crate::git::action(j.clone()).unwrap_or_else(|e| panic!("{j}: {e}"));
    w.run(a).unwrap_or_else(|e| panic!("{j}: {e}"))
}

#[test]
fn a_repository_made_in_the_app_takes_a_stock_git_push_and_shows_it() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();

    let made = ask(&w, json!({ "do": "create", "repo": "garden", "description": "Where and when to plant.", "public": false }));
    assert_eq!(made["name"], "garden");
    assert_eq!(made["public"], false);
    assert_eq!(made["branches"], 0);
    // the window's edge refuses what the pages never send
    assert!(crate::git::action(json!({ "do": "create", "repo": "../x" })).is_err());
    assert!(crate::git::action(json!({ "do": "shell", "cmd": "x" })).is_err());

    w.push_example("garden").unwrap();

    let repo = ask(&w, json!({ "do": "repo", "repo": "garden" }));
    assert_eq!(repo["defaultBranch"], "main");
    assert_eq!(repo["branches"], 1);

    let tree = ask(&w, json!({ "do": "tree", "repo": "garden" }));
    let names: Vec<&str> = tree["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["docs", "src", "README.md"]);
    let file = ask(&w, json!({ "do": "blob", "repo": "garden", "path": "src/main.rs" }));
    assert_eq!(file["text"], "// the planner\nfn main() {\n    println!(\"plant beans\");\n    println!(\"water\");\n}\n");

    let log = ask(&w, json!({ "do": "commits", "repo": "garden" }));
    let summaries: Vec<&str> = log["commits"].as_array().unwrap().iter().map(|c| c["summary"].as_str().unwrap()).collect();
    assert_eq!(summaries, ["Beans, and watering", "First planting"]);

    let id = log["commits"][0]["id"].clone();
    let diff = ask(&w, json!({ "do": "commit", "repo": "garden", "id": id }));
    let f = &diff["files"][0];
    assert_eq!(f["path"], "src/main.rs");
    assert_eq!((f["additions"].as_u64(), f["deletions"].as_u64()), (Some(2), Some(1)));
    let lines: Vec<(String, String)> = f["hunks"].as_array().unwrap().iter()
        .flat_map(|h| h["lines"].as_array().unwrap().iter())
        .map(|l| (l["kind"].as_str().unwrap().to_string(), l["text"].as_str().unwrap().to_string()))
        .collect();
    assert!(lines.contains(&("del".into(), "    println!(\"plant\");".into())), "{lines:?}");
    assert!(lines.contains(&("add".into(), "    println!(\"water\");".into())), "{lines:?}");

    let found = ask(&w, json!({ "do": "search", "q": "garden" }));
    assert_eq!(found["hits"][0]["name"], "garden", "{found}");
    let code = ask(&w, json!({ "do": "searchCode", "q": "water" }));
    assert_eq!(code["hits"][0]["path"], "src/main.rs", "{code}");
}

// A star is kept as soon as it is given: the next look, made beside the
// client, finds it and the member's list has it; taken back, neither does
#[test]
fn a_star_given_in_the_window_is_there_at_the_next_look() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    ask(&w, json!({ "do": "create", "repo": "garden", "public": false }));
    let look = |w: &World| (ask(w, json!({ "do": "star", "repo": "garden" }))["starred"].clone(), ask(w, json!({ "do": "stars" }))["repos"].clone());
    assert_eq!(look(&w), (json!(false), json!([])));
    ask(&w, json!({ "do": "star", "repo": "garden", "on": true }));
    assert_eq!(look(&w), (json!(true), json!([{ "owner": "david", "name": "garden" }])));
    ask(&w, json!({ "do": "stars", "show": false }));
    assert_eq!(ask(&w, json!({ "do": "stars" }))["shown"], false);
    ask(&w, json!({ "do": "star", "repo": "garden", "on": false }));
    assert_eq!(look(&w), (json!(false), json!([])));
    // one made public from the start takes them at once
    ask(&w, json!({ "do": "create", "repo": "tool", "public": true }));
    ask(&w, json!({ "do": "star", "repo": "tool", "on": true }));
    assert_eq!(ask(&w, json!({ "do": "star", "repo": "tool" }))["starred"], true);
}

// A repository opened cold (the app started again, nothing in memory)
// answers its page from the copy the fresh look of the list mirrored, with
// no storage: its card kept beside the copy, the tree, README and history
// read from the copy's own packs. A push it was told of, or a repository
// deleted, leaves the reads to the usual way
#[test]
fn a_repository_opens_cold_from_its_copy_without_storage() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    ask(&w, json!({ "do": "create", "repo": "quick-orchard", "description": "Rows of trees.", "public": false }));
    w.push_example("quick-orchard").unwrap();
    commonty_git::app::tell_moved("quick-orchard");
    let listed = ask(&w, json!({ "do": "refresh" }));
    assert!(listed.as_array().unwrap().iter().any(|c| c["name"] == "quick-orchard"), "{listed}");

    commonty_git::app::forget_all(u64::MAX);
    let local = w.local();
    // storage cannot be reached: only the device's copy can answer
    std::fs::rename(w.storage(), tmp.path().join("away")).unwrap();
    let quick = |j: Value| local.quick(&crate::git::action(j.clone()).unwrap()).unwrap_or_else(|| panic!("{j}: not answered from the copy")).unwrap();
    let card = quick(json!({ "do": "repo", "repo": "quick-orchard" }));
    assert_eq!((card["defaultBranch"].as_str(), card["branches"].as_u64(), card["description"].as_str()), (Some("main"), Some(1), Some("Rows of trees.")));
    let tree = quick(json!({ "do": "tree", "repo": "quick-orchard", "ref": "main" }));
    let names: Vec<&str> = tree["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["docs", "src", "README.md"]);
    let readme = quick(json!({ "do": "readme", "repo": "quick-orchard", "ref": "main" }));
    assert!(readme["text"].as_str().unwrap().starts_with("# Garden planner"));
    let log = quick(json!({ "do": "commits", "repo": "quick-orchard", "ref": "main", "limit": 30 }));
    assert_eq!(log["commits"].as_array().unwrap().len(), 2);
    let branches = quick(json!({ "do": "branches", "repo": "quick-orchard" }));
    assert_eq!(branches[0]["name"], "main");
    // a branch the copy does not have: the usual way, not an answer
    assert!(local.quick(&crate::git::action(json!({ "do": "tree", "repo": "quick-orchard", "ref": "winter" })).unwrap()).is_none());
    // the list kept before cards were kept beside the copies still answers
    let kept = local.kept("quick-orchard").join("card.json");
    std::fs::remove_file(&kept).unwrap();
    assert_eq!(quick(json!({ "do": "repo", "repo": "quick-orchard" }))["name"], "quick-orchard");

    std::fs::rename(tmp.path().join("away"), w.storage()).unwrap();
    // told of a push: read the usual way until mirrored again
    commonty_git::app::tell_moved("quick-orchard");
    assert!(local.quick(&crate::git::action(json!({ "do": "repo", "repo": "quick-orchard" })).unwrap()).is_none());
    ask(&w, json!({ "do": "refresh", "repo": "quick-orchard" }));
    assert!(kept.exists());
    assert!(local.quick(&crate::git::action(json!({ "do": "repo", "repo": "quick-orchard" })).unwrap()).is_some());
    // deleted: nothing kept answers for it
    ask(&w, json!({ "do": "delete", "repo": "quick-orchard" }));
    local.forget_cards();
    assert!(local.quick(&crate::git::action(json!({ "do": "repo", "repo": "quick-orchard" })).unwrap()).is_none());
}


// A copy is only ever what storage holds (commonty_git::mirrors): taken
// away for room, the least recently used first, it is mirrored again from
// storage when next read, with everything that was pushed, and what the
// device kept beside it (its records, the tips it saw) stays
#[test]
fn a_copy_taken_away_for_room_comes_back_whole_from_storage() {
    // whether a copy is read is told for the whole process, and the other
    // tests here read theirs: this one runs in a process of its own
    const ALONE: &str = "COMMONTY_TEST_ALONE";
    if std::env::var_os(ALONE).is_none() {
        let me = concat!(module_path!(), "::a_copy_taken_away_for_room_comes_back_whole_from_storage");
        let name = me.split_once("::").unwrap().1;
        let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", name]).env(ALONE, "1").output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    for r in ["old-orchard", "new-orchard"] {
        ask(&w, json!({ "do": "create", "repo": r, "description": "Trees.", "public": false }));
        w.push_example(r).unwrap();
        ask(&w, json!({ "do": "tree", "repo": r }));
    }
    let local = w.local();
    let dirs = vec![local.dir.clone()];
    let seen = std::fs::read(local.kept("old-orchard").join("seen")).ok();
    // the newer one read last: the one kept (by the use stamps' order alone)
    ask(&w, json!({ "do": "tree", "repo": "new-orchard" }));
    assert!(commonty_git::mirrors::held(&dirs) > 0);
    // one trim: every answer above let its copy go before it came back
    assert!(commonty_git::mirrors::trim(&dirs, 0) > 0, "a copy was still in use after the answers");
    assert!(!local.bare("old-orchard").exists(), "the least recently used copy went");
    assert!(local.bare("new-orchard").join("HEAD").exists(), "the copy just used stays");
    assert_eq!(std::fs::read(local.kept("old-orchard").join("seen")).ok(), seen, "the tips seen stay");
    // nothing of Git's in memory, as after a lock, the kept list gone: the
    // copy opened first is not the list
    commonty_git::app::forget_all(u64::MAX);
    local.forget_cards();
    // read again: mirrored from storage, as pushed
    let tree = ask(&w, json!({ "do": "tree", "repo": "old-orchard" }));
    let names: Vec<&str> = tree["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["docs", "src", "README.md"]);
    let log = ask(&w, json!({ "do": "commits", "repo": "old-orchard" }));
    assert_eq!(log["commits"].as_array().unwrap().len(), 2);
    assert!(local.bare("old-orchard").join("HEAD").exists());
    let list = ask(&w, json!({ "do": "repos" }));
    assert_eq!(list.as_array().unwrap().len(), 2, "both still listed: {list}");
}

// A file's bytes for a viewer, as they were pushed: of a branch, and of a
// commit since replaced; nothing where there is no such file
#[test]
fn a_file_s_bytes_are_given_to_a_viewer() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    ask(&w, json!({ "do": "create", "repo": "parts", "description": "", "public": false }));
    w.push_example("parts").unwrap();
    let log = ask(&w, json!({ "do": "commits", "repo": "parts" }));
    let mut sizes = Vec::new();
    for at in [Value::Null, log["commits"][0]["id"].clone(), log["commits"][1]["id"].clone()] {
        let what = |d: &str| ask(&w, json!({ "do": d, "repo": "parts", "ref": at, "path": "src/main.rs" }));
        let (bytes, blob) = (what("bytes"), what("blob"));
        assert_eq!(bytes["size"], blob["text"].as_str().unwrap().len());
        // "// the planner", in base64
        assert!(bytes["data"].as_str().unwrap().starts_with("Ly8gdGhlIHBsYW5uZXIK"), "{bytes}");
        sizes.push(bytes["size"].as_u64().unwrap());
    }
    assert!(sizes[0] == sizes[1] && sizes[1] > sizes[2], "{sizes:?}");
    // a large one comes in pieces that make it whole, the same after another
    // file was asked for in between
    let large: String = (0..1_300_000u64).map(|i| char::from(b'a' + (i * i % 23) as u8)).chain("end".chars()).collect::<String>().repeat(4);
    w.push_file("parts", "main", "large.txt", &large).unwrap();
    commonty_git::app::tell_moved("parts");
    let (mut got, mut from) = (String::new(), 0);
    while from < large.len() {
        let p = ask(&w, json!({ "do": "bytes", "repo": "parts", "path": "large.txt", "from": from }));
        ask(&w, json!({ "do": "bytes", "repo": "parts", "path": "src/main.rs" }));
        assert_eq!(p["size"], large.len());
        let d = p["data"].as_str().unwrap();
        assert!(!d.is_empty() && d.len() <= 4 << 20);
        from += d.len() / 4 * 3 - d.bytes().rev().take_while(|b| *b == b'=').count();
        got.push_str(d);
    }
    assert_eq!(got.len(), large.len().div_ceil(3) * 4);
    assert_eq!(ask(&w, json!({ "do": "bytes", "repo": "parts", "path": "large.txt", "from": 9_999_999_999u64 }))["data"], "");
    let none = crate::git::action(json!({ "do": "bytes", "repo": "parts", "path": "src/none.stl" })).unwrap();
    assert!(w.run(none).is_err());
}

/// A change here drops the kept list of repositories: the account's year is
/// counted all the same, without Git's home opened first
#[test]
fn the_accounts_year_is_there_after_a_change() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    w.push_example("year-orchard").unwrap();
    commonty_git::app::tell_moved("year-orchard");
    ask(&w, json!({ "do": "refresh" }));
    ask(&w, json!({ "do": "repo", "repo": "year-orchard" }));
    w.local().count_about("year-orchard", None).unwrap();
    let year = |w: &World| ask(w, json!({ "do": "activity" }))["repos"].clone();
    let before = year(&w);
    assert_eq!(before[0]["name"], "year-orchard");
    // as every change does first (git.rs, before_client)
    w.local().forget_cards();
    assert_eq!(year(&w), before);
}

// A STEP file's shapes in its place: what the program that draws them gave, of
// the file as it was pushed, apart from the file itself; and why there are none
#[test]
fn a_step_file_s_shapes_are_given_to_a_viewer() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    ask(&w, json!({ "do": "create", "repo": "stand", "description": "", "public": false }));
    w.push_example("stand").unwrap();
    let step = |shapes: bool| crate::git::action(json!({ "do": "bytes", "repo": "stand", "path": "src/main.rs", "shapes": shapes })).unwrap();
    let drawn = |_: &str, file: Vec<u8>, _: commonty_git::app::Beside| Ok([b"drawn ", &file[..14]].concat());
    // the first time from storage, then from this device's copy
    for _ in 0..2 {
        let d = w.run_with(w.local().with_shapes(drawn), step(true)).unwrap();
        // "drawn // the planner", in base64
        assert_eq!((d["size"].as_u64(), d["data"].as_str()), (Some(20), Some("ZHJhd24gLy8gdGhlIHBsYW5uZXI=")));
        let plain = w.run_with(w.local().with_shapes(drawn), step(false)).unwrap();
        assert!(plain["size"].as_u64() > Some(20) && plain["data"].as_str().unwrap().starts_with("Ly8gdGhlIHBsYW5uZXIK"));
    }
    // refused once, in the program's words, and not tried again another way
    let tried = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n = tried.clone();
    let none = w.local().with_shapes(move |_, _, _| {
        n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err("This file is too large.".into())
    });
    assert_eq!(w.run_with(none, step(true)).unwrap_err(), "This file is too large.");
    assert_eq!(tried.load(std::sync::atomic::Ordering::SeqCst), 1);
    // what a document names is of the same commit, from storage and from this
    // device's copy; and what is not there is none, not a failure
    let both = |path: &str, _: Vec<u8>, beside: commonty_git::app::Beside| {
        let notes = beside("docs/notes.md")?.ok_or("no notes")?;
        assert!(beside("docs/none.md")?.is_none() && beside("docs")?.is_none());
        Ok([path.as_bytes(), b": ", &notes[..8]].concat())
    };
    for _ in 0..2 {
        let d = w.run_with(w.local().with_shapes(both), step(true)).unwrap();
        // "src/main.rs: Tomatoes", in base64
        assert_eq!(d["data"].as_str(), Some("c3JjL21haW4ucnM6IFRvbWF0b2Vz"));
    }
    // no STEP file at all, with the program or without it: words, not a picture
    assert!(!w.run(step(true)).unwrap_err().is_empty());
}

// What an app that links to repositories reads (projects.md, Integrations):
// the ids and names of all, and what those it asks for hold
#[test]
fn another_app_reads_a_repositorys_pull_requests_by_its_id() {
    use commonty_git::app::Action;
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    ask(&w, json!({ "do": "create", "repo": "garden", "public": false }));
    ask(&w, json!({ "do": "create", "repo": "shed", "public": false }));
    let read = |ids: &[&str]| w.run(Action::Records { ids: ids.iter().map(|i| i.to_string()).collect() }).unwrap();
    let all = read(&[]);
    assert_eq!(all.as_array().unwrap().len(), 2);
    assert_eq!((&all[0]["name"], &all[0]["id"], &all[0]["defaultBranch"], &all[0]["held"]), (&json!("david/garden"), &Value::Null, &json!("main"), &Value::Null));
    let id = w.run(Action::Identify { repo: "garden".into() }).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(w.run(Action::Identify { repo: "garden".into() }).unwrap()["id"], json!(id), "it keeps its id");

    w.push_example("garden").unwrap();
    w.push_branch("garden", "eng-7-beans").unwrap();
    let pr = ask(&w, json!({ "do": "newPull", "repo": "garden", "title": "Beans", "body": "Fixes ENG-7", "base": "main", "head": "eng-7-beans" }))["number"].as_u64().unwrap();
    ask(&w, json!({ "do": "newIssue", "repo": "garden", "title": "Slugs" }));
    let all = read(&[&id]);
    let held = &all[0]["held"];
    assert_eq!(all[0]["id"], json!(id));
    assert_eq!(all[1]["held"], Value::Null, "read though not asked for");
    assert_eq!(held["branches"], json!(["eng-7-beans", "main"]));
    assert_eq!(held["pulls"], json!([{ "number": pr, "title": "Beans", "text": "Fixes ENG-7", "state": "open", "base": "main", "branch": "eng-7-beans", "checks": "", "messages": ["Where the beans go"] }]));
    assert_eq!(held["issues"][0]["title"], "Slugs");
    ask(&w, json!({ "do": "merge", "repo": "garden", "number": pr, "method": "merge" }));
    assert_eq!(read(&[&id])[0]["held"]["pulls"][0]["state"], "merged");
}
