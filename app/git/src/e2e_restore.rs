//! A repository with its pull requests, issues and comments read back from
//! what the boxes hold (docs/design/git.md): the device that made it is gone,
//! its storage folder and its copies with it. Made-up repositories only
use crate::gitworld::World;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

fn ask(w: &World, j: Value) -> Value {
    let a = crate::git::action(j.clone()).unwrap_or_else(|e| panic!("{j}: {e}"));
    w.run(a).unwrap_or_else(|e| panic!("{j}: {e}"))
}

// a second device of the owner's, joined through box1, its own world at `root`
fn join(from: &World, root: &Path) {
    let owner_boxes = [from.storage().with_file_name("box1"), from.storage().with_file_name("box2")];
    let store: Arc<dyn PieceStore> = Arc::new(DirStore::open(&owner_boxes[0]).unwrap());
    let path = std::fs::canonicalize(&owner_boxes[0]).unwrap().to_string_lossy().into_owned();
    let place = Client::open(&from.storage()).unwrap().cat.boxes.iter().find(|b| b.name == "box1").unwrap().place;
    let rec = BoxRec { place, path, region: "r0".into(), home: "h0".into(), name: "box1".into() };
    let new = root.join("storage");
    let code = request_join(&new, "new laptop", store.clone(), &rec).unwrap();
    Client::open(&from.storage()).unwrap().approve(&code).unwrap();
    let (mut c, _) = finish_join(&new, store).unwrap();
    for (i, b) in owner_boxes.iter().enumerate() {
        c.add_box(b, &format!("r{i}"), &format!("h{i}"), &format!("box{}", i + 1)).unwrap();
    }
    c.sync().unwrap();
}

// a repository with a pull request, an issue, a tag, a release and a check,
// and what the owner reads of them
fn planted(w: &World) -> Vec<(Value, Value)> {
    ask(w, json!({ "do": "create", "repo": "garden", "public": false }));
    w.push_example("garden").unwrap();
    w.push_branch("garden", "beans").unwrap();
    let pr = ask(w, json!({ "do": "newPull", "repo": "garden", "title": "Beans", "base": "main", "head": "beans" }))["number"].as_u64().unwrap();
    ask(w, json!({ "do": "comment", "repo": "garden", "number": pr, "text": "In rows." }));
    let issue = ask(w, json!({ "do": "newIssue", "repo": "garden", "title": "Slugs" }))["number"].as_u64().unwrap();
    w.push_tag("garden", "v1").unwrap();
    ask(w, json!({ "do": "releaseNew", "repo": "garden", "tag": "v1", "name": "First beans", "notes": "Sow in May." }));
    let head = ask(w, json!({ "do": "issue", "repo": "garden", "number": pr }))["revisions"][0]["head"].as_str().unwrap().to_string();
    crate::e2e_queue::check(w, &head, 1, commonty_ci_workflow::checks::Conclusion::Success);
    let shown = ask(w, json!({ "do": "issue", "repo": "garden", "number": pr }));
    assert_eq!(shown["checks"][0]["name"], "test", "{shown}");
    let asked = [
        json!({ "do": "commits", "repo": "garden" }),
        json!({ "do": "issue", "repo": "garden", "number": pr }),
        json!({ "do": "issue", "repo": "garden", "number": issue }),
        json!({ "do": "releases", "repo": "garden" }),
    ];
    asked.into_iter().map(|q| (q.clone(), ask(w, q))).collect()
}

#[test]
fn the_recovery_key_alone_brings_a_repository_back() {
    let tmp = tempfile::tempdir().unwrap();
    let first = tmp.path().join("first");
    let w = World::at(&first, "david").unwrap();
    let had = planted(&w);
    let key = std::fs::read_to_string(first.join("recovery-key")).unwrap();
    // every device gone: only the boxes' folders and the key on paper stay
    std::fs::remove_dir_all(w.storage()).unwrap();
    std::fs::remove_dir_all(first.join("git")).unwrap();

    let second = tmp.path().join("second");
    let storage = World { root: second.clone(), username: "david".into() }.storage();
    let mut c = Client::recover(&storage, "new phone", &key).unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&first.join(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
    let mut s = commonty_git::device::Settings::read(&storage).unwrap();
    s.username = Some("david".into());
    s.write(&storage).unwrap();

    let r = World::at(&second, "david").unwrap();
    ask(&r, json!({ "do": "refresh", "repo": "garden" }));
    for (q, was) in had {
        assert_eq!(ask(&r, q.clone()), was, "{q}");
    }
}

#[test]
fn a_new_device_reads_the_repository_and_its_talk_from_the_boxes() {
    let tmp = tempfile::tempdir().unwrap();
    let first = tmp.path().join("first");
    let w = World::at(&first, "david").unwrap();
    ask(&w, json!({ "do": "create", "repo": "garden", "public": false }));
    w.push_example("garden").unwrap();
    w.push_branch("garden", "beans").unwrap();
    let pr = ask(&w, json!({ "do": "newPull", "repo": "garden", "title": "Beans", "base": "main", "head": "beans" }))["number"].as_u64().unwrap();
    ask(&w, json!({ "do": "comment", "repo": "garden", "number": pr, "text": "In rows." }));
    let issue = ask(&w, json!({ "do": "newIssue", "repo": "garden", "title": "Slugs" }))["number"].as_u64().unwrap();
    ask(&w, json!({ "do": "setIssue", "repo": "garden", "number": issue, "field": "label", "key": "pest", "value": "on" }));
    let tip = ask(&w, json!({ "do": "commits", "repo": "garden" }))["commits"][0]["id"].clone();
    w.push_tag("garden", "v1").unwrap();
    ask(&w, json!({ "do": "releaseNew", "repo": "garden", "tag": "v1", "name": "First beans", "notes": "Sow in May." }));
    let releases = ask(&w, json!({ "do": "releases", "repo": "garden" }));
    let tags = ask(&w, json!({ "do": "repo", "repo": "garden" }))["tags"].clone();
    let talk = ask(&w, json!({ "do": "issue", "repo": "garden", "number": pr }));

    let second = tmp.path().join("second");
    join(&w, &second);
    std::fs::remove_dir_all(w.storage()).unwrap();
    std::fs::remove_dir_all(first.join("git")).unwrap();

    let r = World::at(&second, "david").unwrap();
    ask(&r, json!({ "do": "refresh", "repo": "garden" }));
    assert_eq!(ask(&r, json!({ "do": "commits", "repo": "garden" }))["commits"][0]["id"], tip);
    assert_eq!(ask(&r, json!({ "do": "repo", "repo": "garden" }))["branches"], 2);
    let back = ask(&r, json!({ "do": "issue", "repo": "garden", "number": pr }));
    for k in ["title", "state", "comments", "revisions", "base"] {
        assert_eq!(back[k], talk[k], "{k}: {back}");
    }
    assert_eq!(back["comments"][0]["text"], "In rows.", "{back}");
    let slugs = ask(&r, json!({ "do": "issue", "repo": "garden", "number": issue }));
    assert_eq!(slugs["labels"][0], "pest", "{slugs}");
    assert_eq!(ask(&r, json!({ "do": "releases", "repo": "garden" })), releases);
    assert_eq!(ask(&r, json!({ "do": "repo", "repo": "garden" }))["tags"], tags);
}
