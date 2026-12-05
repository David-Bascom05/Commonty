//! Git from end to end on one device: the app makes a repository, stock git
//! pushes to it, and what the window's `git` command answers for the tree,
//! a file, the history, a commit's diff and search is what was pushed. The
//! same answers draw the screens (the walk, walk.rs, draws them from a
//! repository pushed the same way)
use crate::git::Repos;
use crate::walk::push_example;
use commonty_app_core::git::Git;
use serde_json::{json, Value};

fn ask(r: &Repos, json: Value) -> Value {
    let op: Git = serde_json::from_value(json.clone()).unwrap_or_else(|e| panic!("{json}: {e}"));
    r.handle(&op).unwrap_or_else(|e| panic!("{json}: {e}"))
}

#[test]
fn a_repository_made_in_the_app_takes_a_stock_git_push_and_shows_it() {
    let tmp = tempfile::tempdir().unwrap();
    let repos = Repos { root: tmp.path().join("git"), owner: "david".into(), site: "https://git.commonty.org".into() };

    let made = ask(&repos, json!({ "do": "create", "repo": "garden", "description": "Where and when to plant.", "public": false }));
    assert_eq!(made["name"], "garden");
    assert_eq!(made["public"], false);
    assert_eq!(made["branches"], 0);
    assert_eq!(made["commits"], 0);
    // taken names and bad ones are refused
    assert!(repos.handle(&serde_json::from_value(json!({ "do": "create", "repo": "garden" })).unwrap()).is_err());
    assert!(repos.handle(&serde_json::from_value(json!({ "do": "create", "repo": "../x" })).unwrap()).is_err());

    let work = tmp.path().join("work");
    push_example(&work, &tmp.path().join("git/david/garden.git")).unwrap();

    let repo = ask(&repos, json!({ "do": "repo", "repo": "garden" }));
    assert_eq!(repo["defaultBranch"], "main");
    assert_eq!(repo["commits"], 2);
    assert_eq!(repo["branches"], 1);
    assert_eq!(repo["language"], "Rust");
    assert_eq!(repo["cloneUrl"], "https://git.commonty.org/david/garden.git");

    // the tree: folders first, then files
    let tree = ask(&repos, json!({ "do": "tree", "repo": "garden" }));
    let names: Vec<&str> = tree["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["docs", "src", "README.md"]);
    assert_eq!(tree["entries"][0]["kind"], "dir");
    let src = ask(&repos, json!({ "do": "tree", "repo": "garden", "ref": "main", "path": "src" }));
    assert_eq!(src["entries"][0]["path"], "src/main.rs");

    // a file, as text
    let file = ask(&repos, json!({ "do": "blob", "repo": "garden", "path": "src/main.rs" }));
    assert_eq!(file["text"], "// the planner\nfn main() {\n    println!(\"plant beans\");\n    println!(\"water\");\n}\n");
    assert_eq!(file["binary"], false);
    assert_eq!(file["language"], "Rust");
    let readme = ask(&repos, json!({ "do": "readme", "repo": "garden" }));
    assert!(readme["text"].as_str().unwrap().starts_with("# Garden planner"));

    // the history, newest first, paged
    let log = ask(&repos, json!({ "do": "commits", "repo": "garden", "limit": 1 }));
    assert_eq!(log["commits"][0]["summary"], "Beans, and watering");
    assert_eq!(log["commits"][0]["author"]["name"], "david");
    assert_eq!(log["next"], log["commits"][0]["id"], "{log}");
    let after = log["next"].clone();
    let older = ask(&repos, json!({ "do": "commits", "repo": "garden", "limit": 1, "after": after }));
    assert_eq!(older["commits"][0]["summary"], "First planting", "{older}");
    assert!(older["next"].is_null());
    let of_notes = ask(&repos, json!({ "do": "commits", "repo": "garden", "path": "docs/notes.md" }));
    assert_eq!(of_notes["commits"].as_array().unwrap().len(), 1);

    // the second commit's diff
    let id = log["commits"][0]["id"].as_str().unwrap();
    let diff = ask(&repos, json!({ "do": "commit", "repo": "garden", "id": id }));
    assert_eq!(diff["commit"]["message"], "Beans, and watering\n\nThe second season.");
    let f = &diff["files"][0];
    assert_eq!(f["path"], "src/main.rs");
    assert_eq!(f["status"], "modified");
    assert_eq!((f["additions"].as_u64(), f["deletions"].as_u64()), (Some(2), Some(1)));
    let lines = f["hunks"][0]["lines"].as_array().unwrap();
    assert!(lines.contains(&json!({ "kind": "del", "old": 3, "new": null, "text": "    println!(\"plant\");" })));
    assert!(lines.contains(&json!({ "kind": "add", "old": null, "new": 4, "text": "    println!(\"water\");" })));
    // the first commit, against nothing
    let first = ask(&repos, json!({ "do": "commit", "repo": "garden", "id": older["commits"][0]["id"] }));
    assert_eq!(first["files"].as_array().unwrap().len(), 3);
    assert!(first["files"].as_array().unwrap().iter().all(|f| f["status"] == "added"));

    // each entry's last commit, and every path
    let last = ask(&repos, json!({ "do": "last", "repo": "garden" }));
    assert_eq!(last["src"]["summary"], "Beans, and watering");
    assert_eq!(last["docs"]["summary"], "First planting");
    assert_eq!(ask(&repos, json!({ "do": "paths", "repo": "garden" })), json!(["README.md", "docs/notes.md", "src/main.rs"]));

    // search finds the pushed repository, and its code
    let found = ask(&repos, json!({ "do": "search", "q": "plant" }));
    assert_eq!(found["total"], 1);
    assert_eq!(found["hits"][0]["name"], "garden");
    assert_eq!(found["facets"]["owners"]["david"], 1);
    assert_eq!(ask(&repos, json!({ "do": "search", "q": "plant owner:ann" }))["total"], 0);
    let code = ask(&repos, json!({ "do": "searchCode", "q": "water" }));
    assert_eq!(code["total"], 1);
    assert_eq!(code["hits"][0]["path"], "src/main.rs");
    assert_eq!(code["hits"][0]["lines"][0]["number"], 4);
    assert_eq!(code["hits"][0]["lines"][0]["ranges"], json!([[14, 19]]));
    assert_eq!(ask(&repos, json!({ "do": "searchCode", "q": "water lang:python" }))["total"], 0);

    // branches: made, refused twice, deleted; the default stays
    let b = ask(&repos, json!({ "do": "newBranch", "repo": "garden", "name": "winter", "from": "main" }));
    assert_eq!(b["name"], "winter");
    assert_eq!(b["commit"]["id"], id);
    assert!(repos.handle(&serde_json::from_value(json!({ "do": "newBranch", "repo": "garden", "name": "winter", "from": "main" })).unwrap()).is_err());
    assert!(repos.handle(&serde_json::from_value(json!({ "do": "newBranch", "repo": "garden", "name": "--force", "from": "main" })).unwrap()).is_err());
    assert_eq!(ask(&repos, json!({ "do": "branches", "repo": "garden" })).as_array().unwrap().len(), 2);
    ask(&repos, json!({ "do": "deleteBranch", "repo": "garden", "name": "winter" }));
    assert!(repos.handle(&serde_json::from_value(json!({ "do": "deleteBranch", "repo": "garden", "name": "main" })).unwrap()).is_err());

    // settings: public, renamed, deleted
    assert_eq!(ask(&repos, json!({ "do": "visibility", "repo": "garden", "public": true }))["public"], true);
    let renamed = ask(&repos, json!({ "do": "rename", "repo": "garden", "to": "garden-planner" }));
    assert_eq!(renamed["name"], "garden-planner");
    assert_eq!(renamed["commits"], 2);
    assert_eq!(ask(&repos, json!({ "do": "repos" })).as_array().unwrap().len(), 1);
    ask(&repos, json!({ "do": "delete", "repo": "garden-planner" }));
    assert_eq!(ask(&repos, json!({ "do": "repos" })), json!([]));
}
