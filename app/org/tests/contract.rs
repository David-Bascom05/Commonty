//! What the app's organisations promise the window: the person's own space
//! comes first with every service, families before other organisations,
//! and a remembered space counts only while the person is still in it
use commonty_app_org::org::spaces;
use serde_json::json;

fn org(id: &str, kind: &str) -> serde_json::Value {
    json!({ "id": id, "name": id, "kind": kind, "title": id, "sections": ["Files"], "hidden": false, "canHide": true })
}

#[test]
fn the_persons_own_space_comes_first_with_every_service() {
    let v = spaces("ann", &[org("acme", "company")], None);
    let own = &v["spaces"][0];
    assert_eq!(own["name"], "ann");
    assert_eq!(own["kind"], "person");
    assert!(own["id"].is_null());
    assert_eq!(own["sections"], serde_json::json!(["files", "git", "photos", "movies", "music"]));
}

#[test]
fn families_come_before_other_organisations() {
    let v = spaces("ann", &[org("acme", "company"), org("home", "family"), org("club", "group")], None);
    let names: Vec<&str> = v["spaces"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["ann", "home", "acme", "club"]);
}

#[test]
fn a_remembered_space_counts_only_while_it_is_still_there() {
    let orgs = [org("acme", "company")];
    assert_eq!(spaces("ann", &orgs, Some("acme"))["current"], "acme");
    assert!(spaces("ann", &orgs, Some("gone"))["current"].is_null());
    assert!(spaces("ann", &orgs, None)["current"].is_null());
}
