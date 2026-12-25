//! What the app's Git promises the window: an action is taken only once
//! the window's own rules and the library's both read it, every write is
//! named as one (phones only read), and Git registers with the device
use commonty_app_git::git::{action, changes};
use serde_json::json;

#[test]
fn reads_are_not_writes_and_writes_are() {
    assert!(!changes(&action(json!({ "do": "repos" })).unwrap()));
    assert!(!changes(&action(json!({ "do": "tree", "repo": "garden" })).unwrap()));
    assert!(changes(&action(json!({ "do": "create", "repo": "garden" })).unwrap()));
    assert!(changes(&action(json!({ "do": "delete", "repo": "garden" })).unwrap()));
    assert!(changes(&action(json!({ "do": "newBranch", "repo": "garden", "name": "winter", "from": "main" })).unwrap()));
}

#[test]
fn what_is_not_an_action_or_names_a_path_out_is_refused() {
    assert!(action(json!({ "do": "nothing" })).is_err());
    assert!(action(json!({})).is_err());
    assert!(action(json!({ "do": "create", "repo": "../escape" })).is_err());
    assert!(action(json!({ "do": "create", "repo": "a/b" })).is_err());
}

#[test]
fn git_registers_once_with_the_device() {
    commonty_app_git::register();
    commonty_app_git::register();
    let n = commonty_app_device::hooks::services().into_iter().filter(|(n, _)| *n == "git").count();
    assert_eq!(n, 1);
}

#[test]
fn the_git_site_is_the_fleets_without_a_trailing_slash() {
    let site = commonty_app_git::local::site();
    assert!(site.starts_with("https://"), "{site}");
    assert!(!site.ends_with('/'));
}
