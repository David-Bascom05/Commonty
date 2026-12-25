//! Stacked pull requests from end to end on one device (docs/design/git.md,
//! Pull requests): those above move onto what is below, after it changes or
//! is squashed into the base; and finding them again (Programs). Made-up
//! repositories only
use crate::gitworld::World;
use serde_json::{json, Value};

fn ask(w: &World, j: Value) -> Value {
    let a = crate::git::action(j.clone()).unwrap_or_else(|e| panic!("{j}: {e}"));
    w.run(a).unwrap_or_else(|e| panic!("{j}: {e}"))
}

fn view(w: &World, n: u64) -> Value {
    ask(w, json!({ "do": "issue", "repo": "garden", "number": n }))
}

fn diff(w: &World, n: u64) -> String {
    ask(w, json!({ "do": "pullDiff", "repo": "garden", "number": n }))["diff"].as_str().unwrap().to_string()
}

// "beans" (#1) into main, "rows" (#2) on beans
fn stack(w: &World) {
    ask(w, json!({ "do": "create", "repo": "garden", "public": false }));
    w.push_example("garden").unwrap();
    w.push_branch("garden", "beans").unwrap();
    ask(w, json!({ "do": "newPull", "repo": "garden", "title": "Beans", "base": "main", "head": "beans" }));
    w.push_stacked("garden", "rows", "beans", "docs/rows.md", "Rows run north.\n").unwrap();
    ask(w, json!({ "do": "newPull", "repo": "garden", "title": "Rows", "body": "where the beans go", "base": "beans", "head": "rows" }));
}

#[test]
fn a_stack_follows_what_is_below_it() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    stack(&w);
    let numbers = |v: &Value| v["rebased"].as_array().unwrap().iter().map(|r| r["number"].as_u64().unwrap()).collect::<Vec<_>>();
    // nothing moved: nothing rewritten
    assert_eq!(numbers(&ask(&w, json!({ "do": "restack", "repo": "garden", "number": 1 }))), Vec::<u64>::new());

    w.push_file("garden", "beans", "docs/poles.md", "Poles first.\n").unwrap();
    let out = ask(&w, json!({ "do": "restack", "repo": "garden", "number": 1 }));
    assert_eq!(numbers(&out), [2], "{out}");
    let d = diff(&w, 2);
    assert!(d.contains("+Rows run north.") && !d.contains("Poles first."), "{d}");
    assert_eq!(view(&w, 2)["revisions"].as_array().unwrap().len(), 2);

    // squashed below: what is above moves to main without the old commits
    ask(&w, json!({ "do": "revise", "repo": "garden", "number": 1 }));
    let merged = ask(&w, json!({ "do": "merge", "repo": "garden", "number": 1, "method": "squash" }));
    assert_eq!(numbers(&merged["restacked"]["2"]), [2], "{merged}");
    let two = view(&w, 2);
    assert_eq!(two["base"], "main", "{two}");
    let d = diff(&w, 2);
    assert!(d.contains("+Rows run north.") && !d.contains("Poles first."), "{d}");
    ask(&w, json!({ "do": "merge", "repo": "garden", "number": 2, "method": "merge" }));
}

#[test]
fn a_stack_that_conflicts_is_left_as_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    stack(&w);
    w.push_file("garden", "beans", "docs/rows.md", "Rows run south.\n").unwrap();
    let before = view(&w, 2)["revisions"].clone();
    let out = ask(&w, json!({ "do": "restack", "repo": "garden", "number": 1 }));
    assert_eq!(out["rebased"], json!([]), "{out}");
    assert_eq!(out["left"][0]["number"], 2, "{out}");
    assert!(out["left"][0]["why"].as_str().unwrap().contains("conflicts"), "{out}");
    assert_eq!(view(&w, 2)["revisions"], before);
}

#[test]
fn a_program_searches_and_follows_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let w = World::at(tmp.path(), "david").unwrap();
    stack(&w);
    ask(&w, json!({ "do": "comment", "repo": "garden", "number": 1, "text": "Trellis by June" }));
    ask(&w, json!({ "do": "setIssue", "repo": "garden", "number": 2, "field": "label", "key": "good first", "value": "on" }));
    let found = |q: &str| -> Vec<u64> {
        ask(&w, json!({ "do": "issues", "repo": "garden", "kind": "pull", "q": q }))["items"].as_array().unwrap().iter().map(|i| i["number"].as_u64().unwrap()).collect()
    };
    assert_eq!(found(""), [2, 1]);
    assert_eq!(found("trellis"), [1]);
    assert_eq!(found("beans go"), [2]);
    assert_eq!(found("label:\"good first\" author:david"), [2]);
    assert_eq!(found("author:someone"), Vec::<u64>::new());

    let all = ask(&w, json!({ "do": "changes", "repo": "garden" }));
    assert_eq!(all["items"].as_array().unwrap().len(), 2, "{all}");
    let later = ask(&w, json!({ "do": "changes", "repo": "garden", "since": all["now"].as_u64().unwrap() }));
    assert_eq!(later["items"], json!([]), "{later}");
}
