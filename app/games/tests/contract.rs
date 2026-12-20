//! What the app's games command promises the window: the server lists are
//! empty and every other action says why, until the fleet runs remote
//! computers; anything that is not an action is refused
use commonty_app_games::games::answer;
use serde_json::json;

#[test]
fn the_server_lists_are_empty() {
    assert_eq!(answer(&json!({ "do": "servers" })).unwrap(), json!({ "mine": [], "invited": [] }));
}

#[test]
fn any_other_action_says_servers_wait_for_remote_computers() {
    for action in ["start", "stop", "invite", ""] {
        let e = answer(&json!({ "do": action })).unwrap_err();
        assert!(e.contains("remote computers"), "{action}: {e}");
    }
}

#[test]
fn what_is_not_an_action_is_refused() {
    for v in [json!({}), json!(null), json!({ "do": 3 }), json!("servers")] {
        assert_eq!(answer(&v).unwrap_err(), "not a games action", "{v}");
    }
}
