//! Projects kept on this device (docs/design/projects.md, Offline), on a
//! device whose box goes away and whose small files were thrown out for room
use crate::{now, pictures, projects_here::kept_files, register, with};
use base64::Engine as _;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{again, until_whole, with_slow_box, Slow, PIN};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
// `crate::handle` for a device that is in no account
fn handle(d: &Device, a: &Value) -> Result<Value, String> {
    match a["do"].as_str() {
        Some("picture") => pictures::add(d, "ann", a),
        Some("pictureShow") => pictures::show(d, a),
        _ => with(d, "ann", |w| w.handle(a, now()))?,
    }
}
fn ask(d: &Device, a: Value) -> Value { handle(d, &a).unwrap_or_else(|e| panic!("{a}: {e}")) }
fn id(v: Value) -> String { v["id"].as_str().unwrap().to_string() }
fn title(d: &Device, issue: &str) -> Result<String, String> { handle(d, &json!({ "do": "issue", "id": issue })).map(|v| v["issue"]["title"].as_str().unwrap().to_string()) }
fn picture(n: u8) -> String {
    let rest = (0..200_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8 ^ n);
    base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\n".iter().copied().chain(rest).collect::<Vec<u8>>())
}
fn here(d: &Device, what: &str) -> Value {
    d.here(&json!({ "do": what, "things": [{ "app": "projects", "id": "all", "title": "Projects" }] })).unwrap()
}
// every file Projects has now is here; asked again only once it has looked
fn whole(d: &Device) -> bool {
    let now = here(d, "list");
    if now["busy"] == true { return false; }
    d.here_soon();
    let (t, files) = (&now["things"][0], kept_files(d, "all").unwrap().unwrap().len());
    t["files"] == files && t["have"] == t["bytes"]
}
fn sent(d: &Device) {
    until("sent", || { let _ = d.send_now(Duration::from_secs(1)); d.saves_waiting().is_empty() });
    until_whole(d);
}
// what a full 32 MB and a full cache let go of
fn thrown_out(d: &Device) {
    for folder in ["cache", "keep"] {
        let folder = d.read_copy().unwrap().dir().join(folder);
        for f in std::fs::read_dir(folder).into_iter().flatten().flatten() { std::fs::remove_file(f.path()).unwrap(); }
    }
}
fn restarted(d: Device, dir: &std::path::Path) -> Device {
    d.lock(Why::Asked);
    drop(d);
    let d = again(dir);
    d.unlock(Some(PIN)).unwrap();
    d
}

struct Home { tmp: tempfile::TempDir, d: Device, slow: Arc<Slow>, team: String, issue: String, url: String }
fn home() -> Home {
    register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("d"));
    // nothing stays only because it was opened
    d.set_setting("cacheMb", &json!(0)).unwrap();
    let sender = d.clone();
    std::thread::spawn(move || sender.upload_loop());
    let team = id(ask(&d, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    let issue = id(ask(&d, json!({ "do": "create", "team": team, "title": "Paint the door" })));
    let url = ask(&d, json!({ "do": "picture", "team": team, "base64": picture(1) }))["url"].as_str().unwrap().to_string();
    until("the picture is stored", || kept_files(&d, "all").unwrap().unwrap().contains(&url));
    sent(&d);
    Home { tmp, d, slow, team, issue, url }
}

#[test]
fn kept_projects_open_with_no_box_and_nothing_else_left_here() {
    let Home { tmp, d, slow, team, issue, url } = home();
    here(&d, "keep");
    until("all of it", || whole(&d));
    // what is made later follows by itself
    let later = id(ask(&d, json!({ "do": "create", "team": team, "title": "Mend the gate" })));
    let second = ask(&d, json!({ "do": "picture", "team": team, "base64": picture(2) }))["url"].as_str().unwrap().to_string();
    until("the second picture is stored", || kept_files(&d, "all").unwrap().unwrap().contains(&second));
    sent(&d);
    until("what came later", || whole(&d));
    slow.off(true);
    thrown_out(&d);
    let d = restarted(d, &tmp.path().join("d"));
    assert_eq!(title(&d, &issue).unwrap(), "Paint the door");
    assert_eq!(title(&d, &later).unwrap(), "Mend the gate");
    for (u, n) in [(&url, 1), (&second, 2)] { assert_eq!(ask(&d, json!({ "do": "pictureShow", "name": u }))["base64"], picture(n)); }
    // and is worked on
    ask(&d, json!({ "do": "set", "ids": [issue], "field": "title", "value": "Paint it green" }));
    assert_eq!(title(&d, &issue).unwrap(), "Paint it green");
}

// what the test above is worth: the same without keeping
#[test]
fn projects_not_kept_are_shut_by_the_same() {
    let Home { tmp, d, slow, issue, url, .. } = home();
    slow.off(true);
    thrown_out(&d);
    let d = restarted(d, &tmp.path().join("d"));
    assert!(title(&d, &issue).is_err() && handle(&d, &json!({ "do": "pictureShow", "name": url })).is_err());
}

#[test]
fn only_what_projects_keeps_is_kept() {
    let Home { tmp: _tmp, d, team, .. } = home();
    let own = ["projects/plan.pdf", ".commonty/pages/x", "Trip/a.png"];
    d.with_client_mut(|c| own.iter().try_for_each(|n| c.put_on(n, b"x", None).map(drop).map_err(|e| e.to_string()))).unwrap();
    let files = kept_files(&d, "all").unwrap().unwrap();
    assert!(own.iter().all(|n| !files.iter().any(|f| f == n)), "{files:?}");
    assert!(files.iter().any(|f| f.starts_with(&format!("projects/teams/{team}/"))));
    for bad in ["", "../x", &team] { assert_eq!(kept_files(&d, bad).unwrap(), None, "{bad}"); }
}
