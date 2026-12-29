//! Projects (docs/design/ai.md, Projects), seen at a provider that is a stand-in on this computer: what a chat in one
//! sends, and what is left of one deleted.
#![cfg(unix)]
use base64::Engine;
use commonty_app_ai::handle;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};
use serde_json::{json, Value};
use std::time::Duration;

mod stand;
use stand::{provider, within};

#[test]
fn a_chat_in_a_project_has_its_instructions_and_files_and_one_deleted_leaves_the_chat() {
    commonty_app_ai::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let ok = |a: Value| handle(&d, &a).unwrap_or_else(|e| panic!("{a}: {e}"));
    let no = |a: Value| handle(&d, &a).expect_err("allowed");
    let (port, sent) = provider();
    ok(json!({ "do": "set", "on": true }));
    let key = ok(json!({ "do": "addKey", "provider": "custom", "name": "Mine", "secret": "sk-private", "base": format!("http://127.0.0.1:{port}/v1") }))["key"].clone();
    let pin = json!({ "provider": key["id"], "model": "m" });
    let ask = |mut a: Value| {
        a["do"] = json!("send");
        a["pin"] = pin.clone();
        let r = ok(a);
        let body = sent.recv_timeout(Duration::from_secs(20)).unwrap();
        within("the answer never ended", || ok(json!({ "do": "open", "chat": r["chat"] }))["writing"].as_array().unwrap().is_empty());
        (body["messages"].clone(), r)
    };
    let text = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);

    // made, told, given files
    no(json!({ "do": "projectSet", "name": "  " }));
    no(json!({ "do": "projectSet", "name": "Shelf", "told": "x".repeat(8001) }));
    let p = ok(json!({ "do": "projectSet", "name": "Shelf" }))["id"].clone();
    ok(json!({ "do": "projectSet", "id": p, "told": "Answer in centimetres" }));
    ok(json!({ "do": "projectFile", "id": p, "name": "plan.txt", "data": text("SECRET-PLAN 80 wide") }));
    let v = ok(json!({ "do": "projectFile", "id": p, "name": "old.txt", "data": text("SECRET-OLD 60 wide") }));
    assert_eq!((&v["name"], &v["told"], v["files"].as_array().unwrap().len()), (&json!("Shelf"), &json!("Answer in centimetres"), 2));
    assert!(!v.to_string().contains("SECRET"), "the page is given no words it does not show");
    let old = v["files"].as_array().unwrap().iter().find(|f| f["name"] == "old.txt").unwrap()["id"].clone();
    ok(json!({ "do": "projectFileOff", "id": p, "file": old }));
    assert_eq!(ok(json!({ "do": "chats" }))["projects"], json!([{ "id": p, "name": "Shelf" }]));

    // a chat begun in it has both, and not the file taken out; one beside it has neither
    let (m, r) = ask(json!({ "text": "How wide?", "project": p }));
    assert_eq!(m[0], json!({ "role": "system", "content": "Answer in centimetres" }));
    assert!(m[1].to_string().contains("SECRET-PLAN") && !m.to_string().contains("SECRET-OLD"), "{m}");
    let used = |r: &Value| ok(json!({ "do": "open", "chat": r["chat"] }))["records"].as_array().unwrap().iter().find(|x| x["id"] == r["answer"]).unwrap()["projects"].clone();
    assert_eq!(used(&r), json!([{ "id": p, "name": "Shelf", "told": true, "files": true }]));
    let alone = ask(json!({ "text": "How wide?" }));
    assert_eq!(used(&alone.1), Value::Null);
    assert!(!alone.0.to_string().contains("SECRET") && alone.0[0]["role"] == "user");
    // changed: from the next question, also of a chat already begun, and after a lock
    ok(json!({ "do": "projectSet", "id": p, "told": "Answer in inches" }));
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    let (m, _) = ask(json!({ "text": "And high?", "chat": r["chat"], "parent": r["answer"] }));
    assert!(m[0]["content"] == "Answer in inches" && m.to_string().contains("SECRET-PLAN"), "{m}");

    // a chat put into it, and out again
    ok(json!({ "do": "rename", "chat": alone.1["chat"], "project": p }));
    assert!(ask(json!({ "text": "And now?", "chat": alone.1["chat"], "parent": alone.1["answer"] })).0.to_string().contains("SECRET-PLAN"));
    ok(json!({ "do": "rename", "chat": alone.1["chat"], "project": "" }));
    assert!(!ask(json!({ "text": "And now?", "chat": alone.1["chat"], "parent": alone.1["answer"] })).0.to_string().contains("SECRET"));

    // out of it, an answer made in it still says so; the ones after do not
    ok(json!({ "do": "rename", "chat": r["chat"], "project": "" }));
    assert_eq!(used(&r)[0]["name"], "Shelf");
    let (_, after) = ask(json!({ "text": "And wide?", "chat": r["chat"], "parent": r["answer"] }));
    assert_eq!(used(&after), Value::Null);
    ok(json!({ "do": "rename", "chat": r["chat"], "project": p }));

    // deleted: its chat goes on without it, nothing of it is in storage, and none can be begun in it
    ok(json!({ "do": "projectDelete", "id": p }));
    let (m, _) = ask(json!({ "text": "Still there?", "chat": r["chat"], "parent": r["answer"] }));
    assert!(m[0]["role"] == "user" && !m.to_string().contains("SECRET"), "{m}");
    assert_eq!(ok(json!({ "do": "chats" }))["projects"], json!([]));
    no(json!({ "do": "send", "text": "Hello?", "project": p, "pin": pin }));
    no(json!({ "do": "rename", "chat": r["chat"], "project": p }));
    let folder = format!("ai/projects/{}/", p.as_str().unwrap());
    within("its files stay", || {
        let waits = d.saves("ai").waiting().into_iter().any(|w| w.name.is_some_and(|n| n.starts_with(&folder)));
        !waits && d.with_client(|c| Ok(!c.list().iter().any(|l| l.path.starts_with(&folder)))).unwrap()
    });
}
