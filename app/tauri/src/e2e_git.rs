//! Git from end to end on one device: the app makes a repository, stock git
//! pushes to it through `git-remote-commonty` (storage, two boxes that are
//! folders), and what the window's `git` command answers for the tree, a
//! file, the history, a commit's diff and search is what was pushed. The
//! walk (walk.rs) draws the screens from the same world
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
