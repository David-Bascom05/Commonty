//! AI as the window uses it, on a real device folder with the real engine and
//! the small pinned test model: what a lock keeps, what it ends, and what
//! goes on after it.
#![cfg(target_os = "linux")]
#[path = "../../../core/ai/engine/tests/common/mod.rs"]
mod common;

use common::{as_engine, chat_model, engine_out, CHAT_SHA, CHAT_URL};
use commonty_ai_device::models::{Model, INSTEAD};
use commonty_ai_device::worker;
use commonty_ai_runtime::list::ModelFile;
use commonty_app_ai::handle;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{alone, again, PIN};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

const COUNT: &str = "Count from one to one hundred in words.";

/// Not a test by itself: the engine's process of the others
#[test]
fn the_engine() {
    if let Some(mut out) = engine_out() {
        std::process::exit(worker::serve_to(&mut out));
    }
}

/// One at a time: the app has one engine, and a folder of its own each
fn turn() -> (std::sync::MutexGuard<'static, ()>, tempfile::TempDir) {
    let one = common::alone();
    INSTEAD.get_or_init(|| {
        let _ = worker::INSTEAD.set(std::sync::Arc::new(as_engine));
        commonty_app_ai::register();
        // no chance in what it says: this question's answer is always a long one
        vec![Model {
            id: "small", name: "Small", licence: "Apache-2.0", rank: 1, temperature: 0.0, top_p: 1.0, gpu_memory: 0, ram: 0,
            file: ModelFile { quant: "Q8_0".into(), url: CHAT_URL.into(), sha256: CHAT_SHA.into(), size: std::fs::metadata(chat_model()).unwrap().len(), projector: None },
        }]
    });
    (one, tempfile::tempdir().unwrap())
}

fn ok(d: &Device, a: Value) -> Value {
    handle(d, &a).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(began.elapsed() < Duration::from_secs(90), "not in time: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The model put where its download would be
fn with_model(dir: &Path) {
    let store = commonty_ai_runtime::store::Store::new(&dir.join("models")).unwrap();
    let bytes = std::fs::read(chat_model()).unwrap();
    store.receive(&INSTEAD.get().unwrap()[0].file, &mut &bytes[..], &mut |_| ()).unwrap();
}

fn unlocked(dir: &Path) -> Device {
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    ok(&d, json!({ "do": "set", "on": true }));
    d
}

fn relock(d: &Device) {
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
}

fn text(r: &Value) -> String {
    r["parts"].as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect()
}

/// The answer `id` as the page finds it: what is being written over what is saved
fn answer(d: &Device, sent: &Value) -> Option<Value> {
    let o = handle(d, &json!({ "do": "open", "chat": sent["chat"] })).ok()?;
    let of = |k: &str| o[k].as_array().unwrap().iter().find(|r| r["id"] == sent["answer"]).cloned();
    of("writing").or_else(|| of("records"))
}

fn whole(d: &Device, sent: &Value) -> Value {
    until("the whole answer", || answer(d, sent).filter(|r| r["unfinished"].is_null()))
}

/// Stopped by the person, and saved: a small model may never end by itself
fn stopped(d: &Device, sent: &Value) -> Value {
    ok(d, json!({ "do": "stop", "id": sent["answer"] }));
    whole(d, sent)
}

fn some(d: &Device, sent: &Value, least: usize) -> String {
    until("its first words", || {
        let r = answer(d, sent)?;
        assert!(r["unfinished"] == true || text(&r).len() >= least, "it ended before {least} letters: {r}");
        Some(text(&r)).filter(|t| t.len() >= least)
    })
}

/// Engine processes this one has started
fn engines() -> usize {
    let me = std::process::id().to_string();
    std::fs::read_dir("/proc").unwrap().flatten().filter(|p| {
        let Ok(stat) = std::fs::read_to_string(p.path().join("stat")) else { return false };
        let after = stat.rsplit_once(") ").map(|x| x.1).unwrap_or("");
        after.split(' ').nth(1) == Some(me.as_str())
    }).count()
}

#[test]
fn off_until_it_is_turned_on() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    with_model(dir);
    assert_eq!(ok(&d, json!({ "do": "state" }))["settings"]["on"], false);
    assert!(handle(&d, &json!({ "do": "send", "text": "hello" })).is_err());
    assert!(handle(&d, &json!({ "do": "endpoint", "on": true })).is_err());
    ok(&d, json!({ "do": "set", "on": true }));
    relock(&d);
    assert_eq!(ok(&d, json!({ "do": "state" }))["settings"]["on"], true);
    d.lock(Why::Asked);
}

#[test]
fn typed_words_survive_a_lock_and_a_restart() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = unlocked(dir);
    with_model(dir);
    let typed = |d: &Device| ok(d, json!({ "do": "drafted" }));
    let first = ok(&d, json!({ "do": "draft", "text": "Dear" }));
    d.lock(Why::Asked);
    // the last keys, as it locked: taken, and shown to nobody
    let last = ok(&d, json!({ "do": "draft", "text": "Dear Ann", "on": first["on"] }));
    assert!(handle(&d, &json!({ "do": "drafted" })).is_err());
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(typed(&d)["text"], "Dear Ann");
    // older words never over newer ones
    assert!(handle(&d, &json!({ "do": "draft", "text": "D", "on": first["on"] })).is_err());
    d.lock(Why::Asked);
    drop(d);
    let d = again(dir);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(typed(&d), json!({ "text": "Dear Ann", "on": last["on"] }));
    // sent: in the chat, and no longer in the composer
    let sent = ok(&d, json!({ "do": "send", "text": "Dear Ann" }));
    assert_eq!(typed(&d)["text"], "");
    stopped(&d, &sent);
    d.lock(Why::Asked);
}

#[test]
fn a_running_answer_survives_a_lock() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = unlocked(dir);
    with_model(dir);
    let sent = ok(&d, json!({ "do": "send", "text": COUNT }));
    let before = some(&d, &sent, 40);
    d.lock(Why::Asked);
    assert_eq!(engines(), 0, "the words were in that process");
    assert!(handle(&d, &json!({ "do": "open", "chat": sent["chat"] })).is_err());
    d.unlock(Some(PIN)).unwrap();
    let there = text(&answer(&d, &sent).unwrap());
    assert!(there.starts_with(&before), "{before:?} was on the screen, {there:?} is there");
    some(&d, &sent, there.len() + 20);
    let done = stopped(&d, &sent);
    assert!(text(&done).starts_with(&there), "it went on: {done}");
    assert_eq!((&done["error"], &done["provenance"]["route"]), (&Value::Null, &json!("device")));
    // one answer, not one before the lock and one after
    assert_eq!(ok(&d, json!({ "do": "open", "chat": sent["chat"] }))["records"].as_array().unwrap().len(), 2);
    d.lock(Why::Asked);
}

#[test]
fn locked_again_and_again_nothing_of_it_is_lost_or_said_twice() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = unlocked(dir);
    with_model(dir);
    let sent = ok(&d, json!({ "do": "send", "text": COUNT }));
    let mut had = some(&d, &sent, 10);
    for _ in 0..4 {
        relock(&d);
        let now = some(&d, &sent, had.len() + 1);
        assert!(now.starts_with(&had), "{had:?} then {now:?}");
        had = now;
    }
    // stopped by the person: it stays stopped
    let stopped = stopped(&d, &sent);
    relock(&d);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(answer(&d, &sent).unwrap()["parts"], stopped["parts"]);
    d.lock(Why::Asked);
    assert_eq!(engines(), 0);
}

/// A lock at any moment of the engine's start: it does not run on behind the lock
#[test]
fn a_lock_as_the_engine_starts_leaves_none_running() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = unlocked(dir);
    with_model(dir);
    for ms in [0, 1, 2, 5, 10, 20, 40, 80, 160] {
        // hashed again each time, which is when a lock finds no engine yet
        for f in std::fs::read_dir(dir.join("models")).unwrap().flatten().filter(|f| f.metadata().unwrap().len() < 4096 && f.path().is_file()) {
            std::fs::remove_file(f.path()).unwrap();
        }
        let sent = ok(&d, json!({ "do": "send", "text": COUNT }));
        std::thread::sleep(Duration::from_millis(ms));
        d.lock(Why::Asked);
        // one that began in the very moment ends as soon as it is up
        until("no engine behind the lock", || {
            let quiet = Instant::now();
            while quiet.elapsed() < Duration::from_millis(400) {
                if engines() > 0 {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Some(())
        });
        d.unlock(Some(PIN)).unwrap();
        ok(&d, json!({ "do": "stop", "id": sent["answer"] }));
    }
    d.lock(Why::Asked);
}

#[test]
fn a_deleted_chat_is_gone_from_storage() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = unlocked(dir);
    with_model(dir);
    let sent = ok(&d, json!({ "do": "send", "text": COUNT }));
    let folder = format!("ai/chats/{}/", sent["chat"].as_str().unwrap());
    some(&d, &sent, 10);
    // part of it in storage already
    let folder_of = commonty_app_device::saves::folder(&d.storage_dir());
    d.with_client_mut(|c| Ok(folder_of.give(c, true))).unwrap();
    // deleted while it is being written
    ok(&d, json!({ "do": "delete", "chat": sent["chat"] }));
    assert_eq!(ok(&d, json!({ "do": "chats" }))["chats"], json!([]));
    assert!(handle(&d, &json!({ "do": "open", "chat": sent["chat"] })).is_err());
    // not even as a version before: the boxes keep none
    let record = format!("{folder}{}", sent["question"].as_str().unwrap());
    let left = |d: &Device| d.with_client(|c| Ok(c.list().iter().any(|l| l.path.starts_with(&folder)) || c.history(&record).is_ok_and(|h| !h.is_empty()))).unwrap()
        || d.saves("ai").waiting().iter().any(|w| w.name.as_deref().is_some_and(|n| n.starts_with(&folder)));
    assert!(left(&d));
    until("its files gone", || (!left(&d)).then_some(()));
    relock(&d);
    assert_eq!(ok(&d, json!({ "do": "chats" }))["chats"], json!([]));
    d.lock(Why::Asked);
}

fn ask(port: u64, key: &str, model: &str) -> String {
    let body = json!({ "model": model, "max_tokens": 12, "messages": [{ "role": "user", "content": "Say hello." }] }).to_string();
    let mut s = TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
    write!(s, "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

#[test]
fn programs_are_answered_by_this_devices_model_and_not_while_locked() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = unlocked(dir);
    with_model(dir);
    let key = ok(&d, json!({ "do": "addApp", "name": "Editor", "limit": {} }))["key"].as_str().unwrap().to_string();
    let port = ok(&d, json!({ "do": "endpoint", "on": true }))["port"].as_u64().unwrap();
    let said = ask(port, &key, "commonty-auto");
    assert!(said.starts_with("HTTP/1.1 200") && said.contains("commonty-ran-on: device"), "{said}");
    assert!(ask(port, "ck-wrong", "auto").starts_with("HTTP/1.1 401"));
    assert!(!ask(port, &key, "gpt-of-somebody").starts_with("HTTP/1.1 200"));
    d.lock(Why::Asked);
    until("closed", || TcpStream::connect(("127.0.0.1", port as u16)).is_err().then_some(()));
    d.unlock(Some(PIN)).unwrap();
    let port = until("open again", || ok(&d, json!({ "do": "state" }))["endpoint"]["port"].as_u64());
    assert!(ask(port, &key, "commonty-auto").starts_with("HTTP/1.1 200"));
    ok(&d, json!({ "do": "endpoint", "on": false }));
    d.lock(Why::Asked);
}

/// A provider that says a word every 50 ms, without end
fn provider() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || for s in l.incoming().flatten() {
        std::thread::spawn(move || {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut line, mut first) = (String::new(), String::new());
            while r.read_line(&mut line).unwrap_or(0) > 2 {
                if first.is_empty() { first = line.clone(); }
                line.clear();
            }
            let mut s = s;
            if first.contains("/models") {
                let b = r#"{"data":[{"id":"slow"}]}"#;
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
                return;
            }
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
            while write!(s, "data: {}\n\n", json!({ "choices": [{ "delta": { "content": "word " } }] })).is_ok() {
                std::thread::sleep(Duration::from_millis(50));
            }
        });
    });
    port
}

#[test]
fn a_providers_answer_keeps_what_was_paid_for() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = unlocked(dir);
    let k = ok(&d, json!({ "do": "addKey", "provider": "custom", "base": format!("http://127.0.0.1:{}/v1", provider()), "secret": "s" }));
    assert!(!k.to_string().contains("\"secret\""));
    let sent = ok(&d, json!({ "do": "send", "text": "go", "pin": { "provider": k["key"]["id"], "model": "slow" } }));
    let before = some(&d, &sent, 20);
    relock(&d);
    let after = whole(&d, &sent);
    assert!(text(&after).starts_with(&before) && after["error"].as_str().unwrap().contains("locked"), "{after}");
    d.lock(Why::Asked);
}
