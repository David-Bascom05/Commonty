//! What a person asked to have remembered (docs/design/ai.md, Memory), seen at a provider that is a stand-in on this
//! computer: off until turned on, no line sent that was not shown first, and one deleted gone.
#![cfg(unix)]
use commonty_app_ai::handle;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};
use serde_json::{json, Value};
use std::time::Duration;

mod stand;
use stand::{provider, within};

#[test]
fn a_line_goes_only_once_it_is_turned_on_and_was_shown() {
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
    // what is sent when the page shows these lines beside the question
    let ask = |shows: Value| {
        let r = ok(json!({ "do": "send", "text": "What shall I cook?", "pin": pin, "memory": shows }));
        let body = sent.recv_timeout(Duration::from_secs(20)).unwrap()["messages"].clone();
        within("the answer never ended", || ok(json!({ "do": "open", "chat": r["chat"] }))["writing"].as_array().unwrap().is_empty());
        body
    };
    let lines = || ok(json!({ "do": "state" }))["memory"].clone();
    // every line, as a page that has them all says it
    let all = || Value::from(lines().as_array().unwrap().iter().map(|l| json!({ "id": l["id"], "text": l["text"] })).collect::<Vec<_>>());

    // turned off, as it is at first: a line can be written, and goes nowhere, whatever the page says
    assert!(ok(json!({ "do": "state" }))["settings"]["services"]["memory"].is_null());
    no(json!({ "do": "memoryAdd", "text": " \n " }));
    no(json!({ "do": "memoryAdd", "text": "x".repeat(301) }));
    ok(json!({ "do": "memoryAdd", "text": "SECRET-ONE: no\n nuts" }));
    let one = lines()[0]["id"].clone();
    assert_eq!(lines(), json!([{ "id": one, "text": "SECRET-ONE: no nuts", "shown": false, "here": true }]));
    assert!(!ask(all()).to_string().contains("SECRET"));
    // for the person's own hardware: not to a provider
    ok(json!({ "do": "memoryTo", "to": "own" }));
    assert!(!ask(all()).to_string().contains("SECRET"));
    no(json!({ "do": "memoryTo", "to": "everyone" }));

    // for a provider too, and not shown yet: it does not go. Shown: it goes, and from then on
    ok(json!({ "do": "memoryTo", "to": "all" }));
    assert!(!ask(json!([])).to_string().contains("SECRET"), "sent without being shown");
    let m = ask(all());
    assert!(m[0]["role"] == "system" && m[0]["content"].as_str().unwrap().ends_with("- SECRET-ONE: no nuts"), "{m}");
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(lines()[0]["shown"], true);
    assert!(ask(all()).to_string().contains("SECRET-ONE"));
    // only in the words the page has, also one seen before: another device may have changed them this moment
    let old = json!([{ "id": one, "text": "SECRET-ONE as it was" }]);
    assert!(!ask(old).to_string().contains("SECRET") && !ask(json!([one])).to_string().contains("SECRET"));
    // left out of a chat
    assert!(!ask(Value::Null).to_string().contains("SECRET"));

    // an answer made with it can say it again: turned off, that answer is not sent either
    let r = ok(json!({ "do": "send", "text": "What shall I cook?", "pin": pin, "memory": all() }));
    let ended = || within("the answer never ended", || ok(json!({ "do": "open", "chat": r["chat"] }))["writing"].as_array().unwrap().is_empty());
    let body = || sent.recv_timeout(Duration::from_secs(20)).unwrap()["messages"].to_string();
    body();
    ended();
    for (to, stays) in [("all", true), ("off", false)] {
        ok(json!({ "do": "memoryTo", "to": to }));
        ok(json!({ "do": "send", "chat": r["chat"], "parent": r["answer"], "text": "And then?", "pin": pin, "memory": all() }));
        assert_eq!(!body().contains("left out"), stays, "{to}");
        ended();
    }
    ok(json!({ "do": "memoryTo", "to": "all" }));

    // a new line, and one with other words, are shown first again
    ok(json!({ "do": "memoryAdd", "text": "SECRET-TWO" }));
    ok(json!({ "do": "memoryEdit", "id": one, "text": "SECRET-THREE" }));
    assert!(!ask(json!([])).to_string().contains("SECRET"));
    let two = lines().as_array().unwrap().iter().find(|l| l["text"] == "SECRET-TWO").unwrap()["id"].clone();
    let m = ask(json!([{ "id": two, "text": "SECRET-TWO" }, { "id": one, "text": "SECRET-ONE: no nuts" }])).to_string();
    assert!(m.contains("SECRET-TWO") && !m.contains("SECRET-THREE"), "{m}");

    // deleted: gone from the next question, and from storage
    ok(json!({ "do": "memoryDelete", "id": two }));
    assert!(!ask(json!([{ "id": two, "text": "SECRET-TWO" }])).to_string().contains("SECRET"));
    no(json!({ "do": "memoryEdit", "id": two, "text": "back" }));
    ok(json!({ "do": "memoryClear" }));
    assert_eq!(lines(), json!([]));
    within("a line stays", || {
        let waits = d.saves("ai").waiting().into_iter().any(|w| w.name.is_some_and(|n| n.starts_with("ai/memory/")));
        !waits && d.with_client(|c| Ok(!c.list().iter().any(|l| l.path.starts_with("ai/memory/")))).unwrap()
    });
}
