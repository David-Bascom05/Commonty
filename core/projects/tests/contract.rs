//! What the app (app/tauri's projects.rs) builds on: a person's workspace in
//! memory, answering the window's actions, and refusing what is not one
use commonty_projects::Workspace;
use serde_json::json;

const NOW: i64 = 1_766_200_000;

fn ws(me: &str) -> Workspace {
    let mut n = 0u64;
    commonty_projects::in_memory(me, me, "this-device", Box::new(move || {
        n += 1;
        format!("{n:032x}")
    }))
}

#[test]
fn a_workspace_in_memory_is_the_persons_own() {
    let w = ws("dana");
    assert_eq!(w.me, "dana");
}

#[test]
fn an_issue_made_is_numbered_in_its_team_and_found_again() {
    let mut w = ws("dana");
    let t = w.handle(&json!({ "do": "newTeam", "name": "Home", "prefix": "home" }), NOW).unwrap();
    let t = t["id"].as_str().unwrap();
    let a = w.handle(&json!({ "do": "create", "team": t, "title": "Book the van" }), NOW).unwrap();
    assert_eq!(a["key"], "HOME-1");
    let v = w.handle(&json!({ "do": "issue", "id": a["id"] }), NOW).unwrap();
    assert_eq!(v["branch"], "home-1-book-the-van");
}

#[test]
fn what_is_not_an_action_is_refused() {
    let mut w = ws("dana");
    assert!(w.handle(&json!({}), NOW).is_err());
    assert!(w.handle(&json!({ "do": "no such action" }), NOW).is_err());
}
