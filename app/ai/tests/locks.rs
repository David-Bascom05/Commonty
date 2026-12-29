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
use commonty_app_device::testing::{self, PIN};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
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
    // a lock ends the engine of its own account only: one left by another test would run on through this one
    until("the engine of the test before is gone", || (engines() == 0).then_some(()));
    (one, tempfile::tempdir().unwrap())
}

/// A device that is locked when its test ends, however it ends
struct Mine(Device);

impl std::ops::Deref for Mine {
    type Target = Device;
    fn deref(&self) -> &Device {
        &self.0
    }
}

impl Drop for Mine {
    fn drop(&mut self) {
        self.0.lock(Why::Asked);
    }
}

fn alone(dir: &Path) -> Mine {
    Mine(testing::alone(dir))
}

fn again(dir: &Path) -> Mine {
    Mine(testing::again(dir))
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

fn unlocked(dir: &Path) -> Mine {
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
    let id = typed(&d)["chat"].clone();
    let first = ok(&d, json!({ "do": "draft", "chat": id, "text": "Dear" }));
    d.lock(Why::Asked);
    // the last keys, as it locked: taken, and shown to nobody
    let last = ok(&d, json!({ "do": "draft", "chat": id, "text": "Dear Ann", "on": first["on"] }));
    assert!(handle(&d, &json!({ "do": "drafted" })).is_err());
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(typed(&d)["text"], "Dear Ann");
    // older words never over newer ones
    assert!(handle(&d, &json!({ "do": "draft", "chat": id, "text": "D", "on": first["on"] })).is_err());
    d.lock(Why::Asked);
    drop(d);
    let d = again(dir);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(typed(&d), json!({ "chat": id, "text": "Dear Ann", "on": last["on"] }));
    // sent: in the chat, and no longer in the composer
    let sent = ok(&d, json!({ "do": "send", "chat": id, "text": "Dear Ann" }));
    assert!(typed(&d)["text"] == "" && typed(&d)["chat"] != id, "the next new chat is another");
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
    // part of it in storage already
    to_storage(&d);
    // not even as a version before: the boxes keep none
    let record = format!("{folder}{}", sent["question"].as_str().unwrap());
    let left = |d: &Device| d.with_client(|c| Ok(c.list().iter().any(|l| l.path.starts_with(&folder)) || c.history(&record).is_ok_and(|h| !h.is_empty()))).unwrap()
        || d.saves("ai").waiting().iter().any(|w| w.name.as_deref().is_some_and(|n| n.starts_with(&folder)));
    // storage is another's from before the deletion until it was looked at: nothing can be taken out of it meanwhile
    let (has, had) = channel();
    let (done, over) = channel::<()>();
    std::thread::scope(|s| {
        let device: &Device = &d;
        let held = s.spawn(move || device.with_client_mut(|_| {
            has.send(()).unwrap();
            // (let go as well where an assertion below fails)
            let _ = over.recv();
            Ok(())
        }));
        let done = done;
        had.recv().unwrap();
        // deleted while it is being written, and at once: nothing of it waits for storage
        some(&d, &sent, 10);
        assert_eq!(answer(&d, &sent).unwrap()["unfinished"], true);
        ok(&d, json!({ "do": "delete", "chat": sent["chat"] }));
        assert_eq!(ok(&d, json!({ "do": "chats" }))["chats"], json!([]));
        assert!(handle(&d, &json!({ "do": "open", "chat": sent["chat"] })).is_err());
        assert!(left(&d), "it was never in storage: this shows nothing");
        drop(done);
        held.join().unwrap().unwrap();
    });
    until("its files gone", || (!left(&d)).then_some(()));
    // its answer has ended by then, and wrote nothing after it
    to_storage(&d);
    assert!(!left(&d), "it is back");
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

#[test]
fn the_address_for_programs_is_each_accounts_own_and_off_until_turned_on() {
    let (_one, tmp) = turn();
    let port = |d: &Device| ok(d, json!({ "do": "state" }))["endpoint"]["port"].as_u64();
    // whatever an unlock begins has had its time: an address that would open has opened
    let stays_closed = |d: &Device| {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(2) {
            assert_eq!(port(d), None);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let (ann, ben) = (tmp.path().join("ann"), tmp.path().join("ben"));
    for dir in [&ann, &ben] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let a = unlocked(&ann);
    assert_eq!(port(&a), None);
    ok(&a, json!({ "do": "endpoint", "on": true }));
    let open = port(&a).unwrap();
    a.lock(Why::Asked);
    until("closed", || TcpStream::connect(("127.0.0.1", open as u16)).is_err().then_some(()));

    // another account, unlocked in the same run with AI on
    let b = unlocked(&ben);
    relock(&b);
    stays_closed(&b);
    // it turning its own off leaves the first one's
    ok(&b, json!({ "do": "endpoint", "on": false }));
    b.lock(Why::Asked);

    // the first one's is on after a restart too, until it is turned off
    drop(a);
    let a = again(&ann);
    a.unlock(Some(PIN)).unwrap();
    until("open again", || port(&a));
    ok(&a, json!({ "do": "endpoint", "on": false }));
    assert_eq!(port(&a), None);
    relock(&a);
    stays_closed(&a);

    // AI turned off turns it off
    ok(&a, json!({ "do": "endpoint", "on": true }));
    ok(&a, json!({ "do": "set", "on": false }));
    ok(&a, json!({ "do": "set", "on": true }));
    relock(&a);
    stays_closed(&a);
    a.lock(Why::Asked);
}

/// Whether storage has any version of `name`, or it waits here for the boxes
fn kept(d: &Device, name: &str) -> bool {
    d.with_client(|c| Ok(c.history(name).is_ok_and(|h| !h.is_empty()))).unwrap() || d.saves("ai").waiting().iter().any(|w| w.name.as_deref() == Some(name))
}

fn to_storage(d: &Device) {
    let folder = commonty_app_device::saves::folder(&d.storage_dir());
    d.with_client_mut(|c| Ok(folder.give(c, true))).unwrap();
}

#[test]
fn a_new_chats_first_draft_goes_with_the_chat() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = unlocked(dir);
    with_model(dir);
    let id = ok(&d, json!({ "do": "drafted" }))["chat"].as_str().unwrap().to_string();
    let name = format!("ai/drafts/{id}");
    ok(&d, json!({ "do": "draft", "chat": id, "text": "My salary is" }));
    to_storage(&d);
    let sent = ok(&d, json!({ "do": "send", "chat": id, "text": "My salary is secret" }));
    assert_eq!(sent["chat"], id.as_str());
    // sent, its older versions are still there: they are the chat's
    assert!(kept(&d, &name));
    ok(&d, json!({ "do": "delete", "chat": id }));
    until("its draft gone with every version", || (!kept(&d, &name)).then_some(()));
    d.lock(Why::Asked);
}

#[test]
fn a_provider_key_is_sealed_where_it_is_kept_and_once_removed_no_older_file_opens_it() {
    let (_one, tmp) = turn();
    let d = unlocked(tmp.path());
    let secret = "sk-not-in-any-file-x7Qa";
    let add = |s: &str| ok(&d, json!({ "do": "addKey", "provider": "custom", "base": format!("http://127.0.0.1:{}/v1", provider()), "secret": s }))["key"]["id"].as_str().unwrap().to_string();
    let (id, other) = (add(secret), add("sk-another-0000"));
    let salt = format!("ai/salts/{id}");
    let raw = |n: &str| d.saves("ai").read(n).unwrap().unwrap();
    let put = |bytes: &[u8]| d.saves("ai").save_now("ai/keys", bytes, Some(raw("ai/keys").stamp)).map(drop).unwrap();
    let shown = || ok(&d, json!({ "do": "state" }))["keys"].as_array().unwrap().iter().map(|k| k["last4"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    // Files, a program and an older app read these bytes
    let old = raw("ai/keys").bytes;
    for n in ["ai/keys", &salt] {
        let b = raw(n).bytes;
        assert!(!String::from_utf8_lossy(&b).contains("sk-") && !String::from_utf8_lossy(&b).contains(&hex::encode(secret)), "{n}");
        assert!(commonty_app_core::apps::hidden_from_files(n), "{n}");
    }
    assert_eq!(shown(), ["x7Qa", "0000"]);
    // sent to another address, it opens nothing
    put(String::from_utf8(old.clone()).unwrap().replace("127.0.0.1", "127.0.0.2").as_bytes());
    assert_eq!(shown(), Vec::<String>::new());
    put(&old);
    to_storage(&d);
    relock(&d);
    assert_eq!(shown(), ["x7Qa", "0000"]);
    ok(&d, json!({ "do": "removeKey", "id": id }));
    until("its salt gone with every version", || (!kept(&d, &salt)).then_some(()));
    // the file as it was before: the other key opens, the removed one does not
    put(&old);
    assert_eq!(shown(), ["0000"]);
    assert!(kept(&d, &format!("ai/salts/{other}")));
    d.lock(Why::Asked);
}

#[test]
fn a_chat_renamed_on_two_devices_is_deleted_with_the_older_name_still_waiting() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = unlocked(dir);
    with_model(dir);
    let sent = ok(&d, json!({ "do": "send", "text": "hello" }));
    some(&d, &sent, 1);
    stopped(&d, &sent);
    let id = sent["chat"].as_str().unwrap();
    let name = format!("ai/chats/{id}/meta");
    to_storage(&d);
    ok(&d, json!({ "do": "rename", "chat": id, "title": "Mine" }));
    // the order of two texts is known by the second
    std::thread::sleep(Duration::from_millis(1100));
    commonty_app_device::testing::typed_elsewhere(&d, &name, json!({ "title": "Theirs", "at": 1 }).to_string().as_bytes());
    let t = d.saves("ai").read(&name).unwrap().unwrap();
    assert!(!t.stamp.waits() && t.others.iter().any(|o| o.stamp.waits()), "the older one waits");
    ok(&d, json!({ "do": "delete", "chat": id }));
    until("it is cleared", || (!kept(&d, &name)).then_some(()));
    to_storage(&d);
    assert!(!kept(&d, &name), "back with the next upload");
    assert!(kept(&d, &format!("ai/gone/{id}")), "the mark stays, for what another device still sends");
    d.lock(Why::Asked);
}

#[test]
fn what_another_device_adds_to_a_chat_deleted_here_goes_with_the_next_sync() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    let d = unlocked(dir);
    with_model(dir);
    let sent = ok(&d, json!({ "do": "send", "text": "hello" }));
    some(&d, &sent, 1);
    stopped(&d, &sent);
    let id = sent["chat"].as_str().unwrap();
    let question = format!("ai/chats/{id}/{}", sent["question"].as_str().unwrap());
    to_storage(&d);
    ok(&d, json!({ "do": "delete", "chat": id }));
    until("it is cleared", || (!kept(&d, &question)).then_some(()));
    // the other device had not heard of it yet
    let (answer, draft) = (format!("ai/chats/{id}/{:032x}", 7), format!("ai/drafts/{id}"));
    for n in [&answer, &draft] {
        commonty_app_device::testing::typed_elsewhere(&d, n, b"{}");
        assert!(kept(&d, n));
    }
    commonty_app_device::hooks::after_sync(&d);
    until("both gone", || (!kept(&d, &answer) && !kept(&d, &draft)).then_some(()));
    // and nothing here writes into it either
    for a in [json!({ "do": "rename", "chat": id, "title": "Back" }), json!({ "do": "pin", "chat": id, "pin": {} }), json!({ "do": "send", "chat": id, "text": "hi" })] {
        assert_eq!(handle(&d, &a).unwrap_err(), "this chat was deleted", "{a}");
    }
    assert!(!kept(&d, &format!("ai/chats/{id}/meta")));
    d.lock(Why::Asked);
}

#[test]
fn an_upload_as_a_chat_is_cleared_brings_none_of_it_back() {
    let (_one, tmp) = turn();
    let d = unlocked(tmp.path());
    let id = ok(&d, json!({ "do": "drafted" }))["chat"].as_str().unwrap().to_string();
    let name = |i: usize| format!("ai/chats/{id}/{i:026}");
    let put = |i: usize| d.saves("ai").save_now(&name(i), b"{}", None).map(drop).unwrap();
    put(0);
    to_storage(&d);
    (1..240).for_each(put);
    std::thread::scope(|s| {
        // the upload begins the moment storage has let the chat go
        let upload = s.spawn(|| {
            let began = Instant::now();
            while d.with_client(|c| Ok(c.history(&name(0)).is_ok_and(|h| !h.is_empty()))) != Ok(false) {
                assert!(began.elapsed() < Duration::from_secs(60), "storage never cleared");
            }
            let folder = format!("ai/chats/{id}/");
            let left = d.saves("ai").waiting().iter().filter(|w| w.name.as_deref().is_some_and(|n| n.starts_with(&folder))).count();
            to_storage(&d);
            left
        });
        ok(&d, json!({ "do": "delete", "chat": id }));
        assert_eq!(upload.join().unwrap(), 0, "still waiting for an upload");
    });
    until("it is cleared", || (0..240).all(|i| !kept(&d, &name(i))).then_some(()));
    to_storage(&d);
    assert_eq!((0..240).filter(|i| kept(&d, &name(*i))).count(), 0);
    d.lock(Why::Asked);
}

/// Lists its models only once `list` is told to, and says when it was asked
fn slow_to_list() -> (u16, std::sync::mpsc::Receiver<()>, std::sync::Arc<AtomicBool>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, asked) = std::sync::mpsc::channel();
    let list = std::sync::Arc::new(AtomicBool::new(false));
    let may = list.clone();
    std::thread::spawn(move || for mut s in l.incoming().flatten() {
        let (tx, may) = (tx.clone(), may.clone());
        std::thread::spawn(move || {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            while r.read_line(&mut line).unwrap_or(0) > 2 { line.clear(); }
            let _ = tx.send(());
            while !may.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{{\"data\":[]}}");
        });
    });
    (port, asked, list)
}

fn add_slow(d: &Device, port: u16) -> std::sync::mpsc::Receiver<Result<Value, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let d = d.clone();
    std::thread::spawn(move || tx.send(handle(&d, &json!({ "do": "addKey", "provider": "custom", "base": format!("http://127.0.0.1:{port}/v1"), "secret": "sk-late-1234" }))));
    rx
}

#[test]
fn a_key_checked_as_the_app_locks_is_not_saved_in_the_next_sitting() {
    let (_one, tmp) = turn();
    let d = unlocked(tmp.path());
    let (port, asked, list) = slow_to_list();
    let added = add_slow(&d, port);
    asked.recv_timeout(Duration::from_secs(60)).unwrap();
    relock(&d);
    list.store(true, Ordering::SeqCst);
    assert!(added.recv_timeout(Duration::from_secs(60)).unwrap().is_err());
    assert_eq!(ok(&d, json!({ "do": "state" }))["keys"], json!([]));
    assert!(!kept(&d, "ai/keys") && !d.saves("ai").waiting().iter().any(|w| w.name.as_deref().is_some_and(|n| n.starts_with("ai/salts/"))));
    d.lock(Why::Asked);
}

#[test]
fn a_provider_that_never_lists_its_models_is_given_up() {
    let (_one, tmp) = turn();
    let d = unlocked(tmp.path());
    assert!(add_slow(&d, slow_to_list().0).recv_timeout(Duration::from_secs(60)).expect("still waiting").is_err());
    d.lock(Why::Asked);
}

#[test]
fn a_providers_answer_to_a_program_ends_with_the_lock() {
    let (_one, tmp) = turn();
    let d = unlocked(tmp.path());
    let k = ok(&d, json!({ "do": "addKey", "provider": "custom", "base": format!("http://127.0.0.1:{}/v1", provider()), "secret": "s" }));
    let key = ok(&d, json!({ "do": "addApp", "name": "Editor", "limit": { "provider": k["key"]["id"] } }))["key"].as_str().unwrap().to_string();
    let port = ok(&d, json!({ "do": "endpoint", "on": true }))["port"].as_u64().unwrap();
    let body = json!({ "model": "slow", "stream": true, "messages": [{ "role": "user", "content": "go" }] }).to_string();
    let mut s = TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
    write!(s, "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut some = [0; 4096];
    let mut said = String::new();
    while !said.contains("word") {
        let n = s.read(&mut some).unwrap();
        assert!(n > 0, "{said}");
        said += &String::from_utf8_lossy(&some[..n]);
    }
    d.lock(Why::Asked);
    // what was on its way, and then the end: the provider never ends by
    // itself, and is counted by what it says, not by how long that takes
    let mut behind = String::new();
    loop {
        match s.read(&mut some) {
            Ok(0) => break,
            Ok(n) => behind += &String::from_utf8_lossy(&some[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => panic!("silent, but not ended: {e}"),
            Err(_) => break,
        }
        assert!(behind.matches("word").count() < 200, "it goes on behind the lock");
    }
    ok_off(&d);
}

fn ok_off(d: &Device) {
    d.unlock(Some(PIN)).unwrap();
    ok(d, json!({ "do": "endpoint", "on": false }));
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

/// What the page is told of a reading; it listens once for all tests, and one runs at a time
static FAR: std::sync::Mutex<Vec<Value>> = std::sync::Mutex::new(vec![]);
/// The reading waits where it is told of: what a test does then comes in the middle of it, on any machine
static HOLD: AtomicBool = AtomicBool::new(false);
fn listen() {
    HOLD.store(false, Ordering::SeqCst);
    commonty_app_ai::tell_through(Box::new(|v| {
        if v["reading"].is_object() {
            FAR.lock().unwrap().push(v["reading"].clone());
            let began = Instant::now();
            while HOLD.load(Ordering::SeqCst) && began.elapsed() < Duration::from_secs(80) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }));
    FAR.lock().unwrap().clear();
}

/// How far each word of it said it was
fn fars() -> Vec<f64> {
    FAR.lock().unwrap().iter().filter_map(|f| f["far"].as_f64()).collect()
}

/// Its end, told last
fn over() {
    until("over", || FAR.lock().unwrap().last().is_some_and(|f| f["far"].is_null()).then_some(()));
}

/// `f` once `read` has begun, and before it goes on
fn amid(read: impl FnOnce(), f: impl FnOnce()) {
    HOLD.store(true, Ordering::SeqCst);
    read();
    until("begun", || (!fars().is_empty()).then_some(()));
    let asked = Instant::now();
    f();
    // it is held far longer: what waits for it is not back by now
    assert!(asked.elapsed() < Duration::from_secs(40), "it waited {:?}", asked.elapsed());
    HOLD.store(false, Ordering::SeqCst);
}

/// Read as it is typed, told how far, ended by Cancel and by a lock; the answer then goes on from it
#[test]
fn a_long_draft_is_read_before_it_is_sent() {
    let (_one, tmp) = turn();
    let dir = tmp.path();
    listen();
    let far = || std::mem::take(&mut *FAR.lock().unwrap());
    let d = unlocked(dir);
    with_model(dir);
    let id = ok(&d, json!({ "do": "drafted" }))["chat"].clone();
    let page = "The boat left the harbour early, and nobody saw it go. ".repeat(60);
    let read = |t: &str| ok(&d, json!({ "do": "read", "chat": id, "text": t }));
    let over = |what: &str| until(what, || FAR.lock().unwrap().iter().any(|f| f["far"].is_null()).then_some(()));
    read(&page);
    over("read");
    let told = far();
    assert!(told.len() > 3 && told[0]["far"] == 0.0 && told.iter().all(|f| f["chat"] == id), "{told:?}");
    // nothing of it is a message, and nothing is kept of it
    assert_eq!(ok(&d, json!({ "do": "chats" }))["chats"], json!([]));
    // Cancel ends it within a stretch
    amid(|| drop(read(&format!("Another. {page}{page}"))), || drop(ok(&d, json!({ "do": "readStop" }))));
    over("cancelled");
    assert_eq!(far().len(), 2, "where it was, and its end");
    // sent: the answer comes
    let sent = ok(&d, json!({ "do": "send", "chat": id, "text": format!("Another. {page}{page}") }));
    some(&d, &sent, 10);
    stopped(&d, &sent);
    d.lock(Why::Asked);
}

/// While a draft is read the person goes on: nothing they do waits for it, and a change of the text ends it
#[test]
fn a_reading_holds_nothing_up_and_ends_as_its_text_changes() {
    let (_one, tmp) = turn();
    listen();
    let d = unlocked(tmp.path());
    with_model(tmp.path());
    let id = ok(&d, json!({ "do": "drafted" }))["chat"].clone();
    let page = "The boat left the harbour early, and nobody saw it go. ".repeat(120);
    let read = |t: &str| ok(&d, json!({ "do": "read", "chat": id, "text": t }));
    // the model is loaded
    read(&format!("First. {page}"));
    over();
    FAR.lock().unwrap().clear();

    amid(|| drop(read(&format!("Second. {page}"))), || {
        ok(&d, json!({ "do": "chats" }));
        ok(&d, json!({ "do": "state" }));
        // the text is changed: the page ends the reading of the old one, and the new one is read after a pause
        ok(&d, json!({ "do": "readStop" }));
    });
    over();
    assert_eq!(fars().len(), 1, "it was read on: {:?}", fars());
    FAR.lock().unwrap().clear();
    std::thread::sleep(Duration::from_millis(500));
    assert!(FAR.lock().unwrap().is_empty(), "it went on");
    // another text in the place of one being read: only the new one is told of, once to its end
    amid(|| drop(read(&format!("Third. {page}"))), || drop(read("A short one.")));
    over();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(FAR.lock().unwrap().iter().filter(|f| f["far"].is_null()).count(), 1);
    d.lock(Why::Asked);
}

/// The words read are in the engine's process alone, and a lock ends it: after the unlock they are read from the start
#[test]
fn a_lock_ends_a_reading_and_what_was_read_is_gone() {
    let (_one, tmp) = turn();
    listen();
    let d = unlocked(tmp.path());
    with_model(tmp.path());
    let id = ok(&d, json!({ "do": "drafted" }))["chat"].clone();
    let page = "The boat left the harbour early, and nobody saw it go. ".repeat(120);
    let ask = |t: &str| json!({ "do": "read", "chat": id, "text": t });
    // in how many stretches it was read: the whole takes many, what the model has already one or none
    let stretches = |t: &str| {
        FAR.lock().unwrap().clear();
        ok(&d, ask(t));
        over();
        fars().len()
    };
    let whole = stretches(&page);
    assert!(whole > 5, "{whole}");
    assert!(stretches(&page) < 2, "it is with the model until the lock");
    // read whole, and locked
    d.lock(Why::Asked);
    assert_eq!(engines(), 0);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(stretches(&page), whole);
    // locked in the middle of it: at once, and nothing of it is told or begun after
    FAR.lock().unwrap().clear();
    amid(|| drop(ok(&d, ask(&format!("Another. {page}")))), || {
        d.lock(Why::Asked);
        assert_eq!(engines(), 0);
    });
    assert!(handle(&d, &ask(&page)).is_err());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(engines(), 0);
    assert_eq!(fars().len(), 1, "{:?}", fars());
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(stretches(&page), whole);
    d.lock(Why::Asked);
}

#[test]
fn the_model_here_answers_another_part_of_the_app_only_where_ai_is_on() {
    use commonty_ai_runtime::backend::{Event, Flow, Job, Limits, Message, Role, Shape};
    use commonty_app_ai::{on_this_device, run_on_this_device};
    let (_one, dir) = turn();
    let d = unlocked(dir.path());
    // none is here, and none is fetched for it
    assert_eq!((on_this_device(&d), ok(&d, json!({ "do": "state" }))["local"]["getting"].is_null()), (None, true));
    with_model(dir.path());
    let model = on_this_device(&d).unwrap();
    let job = Job::Generate {
        messages: vec![Message::text(Role::System, "Answer with a page."), Message::text(Role::User, "my files")],
        tools: vec![], limits: Limits { max_output: 40, temperature: Some(0.0), top_p: Some(1.0), seed: None, level: None, search: false }, slot: None, start: true,
        shape: Some(Shape { grammar: "root ::= \"[\" ( \"files.home\" | \"files.trash\" ) \"]\"".into(), choice: "[".into() }),
    };
    let (mut text, mut chose) = (String::new(), vec![]);
    run_on_this_device(&d, &model, &job, &mut |e| {
        match e {
            Event::Text { text: t } => text += &t,
            Event::Choice { options } => chose = options,
            _ => {}
        }
        Flow::Go
    }).unwrap();
    assert!(["[files.home]", "[files.trash]"].contains(&text.as_str()), "{text}");
    assert_eq!(format!("[{}]", chose[0].0), text);
    ok(&d, json!({ "do": "set", "on": false }));
    assert_eq!(on_this_device(&d), None);
    d.lock(Why::Asked);
    assert!(run_on_this_device(&d, &model, &job, &mut |_| Flow::Go).is_err());
}
