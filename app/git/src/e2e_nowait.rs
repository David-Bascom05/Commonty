//! Each Git action while a sync is held (app/actions.tsv), on a repository
//! with no commits yet. What needs commits, a run, a release or a pull
//! request is not run here
use crate::gitworld::MemoryOrder;
use crate::prelude::*;
use commonty_app_device::signin::{write_bound, Bound};
use commonty_app_device::testing::*;
use serde_json::{json, Value};

#[test]
fn what_each_git_action_does_while_a_sync_is_held() {
    crate::register();
    commonty_git::local_only();
    let tmp = tempfile::tempdir().unwrap();
    write_bound(tmp.path(), &Bound { username: "maria".into(), account: hex::encode([7; 32]), joining: false, guest: false }).unwrap();
    let (laptop, _box) = with_slow_box(tmp.path());
    let owner = laptop.with_client(|c| Ok(c.owner())).unwrap();
    commonty_git::order::set(&owner, Some(std::sync::Arc::new(MemoryOrder::default())));
    let ask = |v: Value| laptop.git_in(None, crate::git::action(v).unwrap()).unwrap_or_else(|e| panic!("{e}"));
    for repo in ["garden", "shed", "old"] {
        ask(json!({ "do": "create", "repo": repo, "description": "Beans" }));
    }
    let laptop = &laptop;
    during_a_held_sync(laptop, &["git"], |does| {
        for v in [
            json!({ "do": "refresh", "repo": "garden" }),
            json!({ "do": "repos" }),
            json!({ "do": "repo", "repo": "garden" }),
            json!({ "do": "branches", "repo": "garden" }),
            json!({ "do": "tags", "repo": "garden" }),
            json!({ "do": "issues", "repo": "garden" }),
            json!({ "do": "notifications" }),
            json!({ "do": "runs", "repo": "garden" }),
            json!({ "do": "releases", "repo": "garden" }),
            json!({ "do": "packages", "repo": "garden" }),
            json!({ "do": "caches", "repo": "garden" }),
            json!({ "do": "actions", "repo": "garden" }),
            json!({ "do": "actionUpdates", "repo": "garden" }),
            json!({ "do": "secrets", "repo": "garden" }),
            json!({ "do": "library" }),
            json!({ "do": "libraryPicker" }),
            json!({ "do": "search", "q": "garden" }),
            json!({ "do": "searchCode", "q": "garden" }),
            json!({ "do": "create", "repo": "pond" }),
            json!({ "do": "describe", "repo": "garden", "description": "Peas" }),
            json!({ "do": "watch", "repo": "garden", "level": "all" }),
            json!({ "do": "onFailure", "repo": "garden", "choice": "stop" }),
            json!({ "do": "notificationsRead", "upto": 1 }),
            json!({ "do": "secretSet", "repo": "garden", "name": "TOKEN", "value": "x" }),
            json!({ "do": "secretDelete", "repo": "garden", "name": "TOKEN" }),
            json!({ "do": "queueSetting", "repo": "garden", "depth": 1 }),
            json!({ "do": "cacheDelete", "repo": "garden" }),
            json!({ "do": "rename", "repo": "shed", "to": "barn" }),
            json!({ "do": "delete", "repo": "old" }),
        ] {
            let name = v["do"].as_str().unwrap().to_string();
            let action = crate::git::action(v).unwrap_or_else(|e| panic!("{name}: {e}"));
            does.act("git", &name, move || laptop.git_in(None, action).map(drop));
        }
    });
}
