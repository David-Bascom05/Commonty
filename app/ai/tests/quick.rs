//! What a chat at a provider waits for on this device: its request leaves within a tenth of a second of Send, also
//! while a sync or an upload has the storage client, and the log says where the rest of the time went, with no word
//! of the chat. The provider is a stand-in on this computer.
#![cfg(unix)]
use commonty_app_ai::handle;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, with_a_sync_out, PIN};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Lists one model and answers each chat after `THINKS`; tells when a chat's request came, and its body
const THINKS: Duration = Duration::from_millis(300);
fn provider() -> (u16, Receiver<(Instant, Value)>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, asked) = channel();
    std::thread::spawn(move || for s in l.incoming().flatten() {
        let mut r = BufReader::new(s);
        let (mut line, mut long, mut post) = (String::new(), 0, false);
        while r.read_line(&mut line).unwrap_or(0) > 2 {
            post |= line.starts_with("POST");
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                long = n.trim().parse().unwrap();
            }
            line.clear();
        }
        let mut body = vec![0; long];
        r.read_exact(&mut body).unwrap();
        let mut s = r.into_inner();
        let says = if post {
            let _ = tx.send((Instant::now(), serde_json::from_slice(&body).unwrap()));
            std::thread::sleep(THINKS);
            "data: {\"choices\":[{\"delta\":{\"reasoning\":\"hm\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"PRIVATE-ANSWER\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
        } else {
            r#"{"data":[{"id":"m"}]}"#
        };
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{says}", says.len());
    });
    (port, asked)
}

#[test]
fn a_request_leaves_at_once_though_a_sync_has_the_storage() {
    commonty_app_ai::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let ok = |a: Value| handle(&d, &a).unwrap_or_else(|e| panic!("{a}: {e}"));
    let (port, asked) = provider();
    ok(json!({ "do": "set", "on": true }));
    let key = ok(json!({ "do": "addKey", "provider": "custom", "name": "Mine", "secret": "sk-private", "base": format!("http://127.0.0.1:{port}/v1") }))["key"].clone();
    assert_eq!((&key["name"], &key["last4"]), (&json!("Mine"), &json!("vate")));
    let pin = json!({ "provider": key["id"], "model": "m" });
    let (mut chat, mut parent) = (Value::Null, Value::Null);
    let mut took = vec![];
    // a chat that grows: every record of it is read before it is asked. The helper fails if anything here waits for the client
    for n in 0..12 {
        let ((ms, sent), ..) = with_a_sync_out(&d, || {
            let pressed = Instant::now();
            let sent = ok(json!({ "do": "send", "chat": chat, "parent": parent, "text": format!("PRIVATE-QUESTION {n}"), "pin": pin, "thorough": n % 2 == 1 }));
            let (at, body) = asked.recv_timeout(Duration::from_secs(20)).unwrap();
            assert_eq!(body["messages"].as_array().unwrap().len(), 2 * n + 1);
            ((at - pressed).as_millis(), sent)
        });
        took.push(ms);
        assert_eq!(sent["meta"]["thorough"], n % 2 == 1, "kept with the chat");
        (chat, parent) = (sent["chat"].clone(), sent["answer"].clone());
        let began = Instant::now();
        while !ok(json!({ "do": "open", "chat": chat }))["writing"].as_array().unwrap().is_empty() {
            assert!(began.elapsed() < Duration::from_secs(20), "the answer never ended");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    println!("sent after {took:?} ms");
    // the middle one: a busy test machine may hold up a few
    took.sort();
    assert!(took[took.len() / 2] < 100, "sent after {took:?} ms");

    let log = std::fs::read_to_string(tmp.path().join("ai.log")).unwrap();
    println!("{log}");
    assert_eq!(log.lines().count(), 12);
    for l in log.lines() {
        let at = |what: &str| l.split_once(what).unwrap_or_else(|| panic!("{what}: {l}")).1.split(' ').next().unwrap().parse::<u64>().unwrap();
        let (sent, answered, word, whole) = (at("sent after "), at("answered 200 at "), at("first word at "), at("whole at "));
        assert!(sent <= answered && answered - sent >= THINKS.as_millis() as u64 && answered <= at("thinks at ") && word <= whole, "{l}");
    }
    assert!(!log.contains("PRIVATE") && !log.contains("sk-") && !log.contains(chat.as_str().unwrap()), "{log}");
    d.lock(Why::Asked);
}

/// Only a page the answer itself cites is given to the browser
#[test]
fn a_source_opens_and_no_other_address_does() {
    commonty_app_ai::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let (chat, id, other) = ("a".repeat(32), "b".repeat(32), "c".repeat(32));
    let record = |id: &str, sources: serde_json::Value| json!({ "id": id, "role": "assistant", "parts": [{ "type": "text", "text": "x https://evil.example/" }], "at": 1, "sources": sources }).to_string();
    d.saves("ai").save(&format!("ai/chats/{chat}/{id}"), record(&id, json!([{ "url": "https://a.example/1", "title": "One" }])).as_bytes(), None).unwrap();
    d.saves("ai").save(&format!("ai/chats/{chat}/{other}"), record(&other, json!([])).as_bytes(), None).unwrap();
    let open = |id: &str, url: &str| handle(&d, &json!({ "do": "openSource", "chat": chat, "id": id, "url": url }));
    assert_eq!(open(&id, "https://a.example/1").unwrap(), json!({ "open": "https://a.example/1" }));
    for (id, url) in [(&id, "https://evil.example/"), (&id, "https://a.example/1?q=secret"), (&other, "https://a.example/1")] {
        assert!(open(id, url).is_err(), "{url}");
    }
    d.lock(Why::Asked);
}

/// A file's words go with the question and with later ones, are kept with it, and the file itself is not
#[test]
fn a_file_given_to_a_chat_is_told_to_the_provider_and_kept_with_its_question() {
    use base64::Engine;
    commonty_app_ai::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let ok = |a: Value| handle(&d, &a).unwrap_or_else(|e| panic!("{a}: {e}"));
    let (port, asked) = provider();
    ok(json!({ "do": "set", "on": true }));
    let key = ok(json!({ "do": "addKey", "provider": "custom", "name": "Mine", "secret": "sk-private", "base": format!("http://127.0.0.1:{port}/v1") }))["key"].clone();
    let pin = json!({ "provider": key["id"], "model": "m" });
    let read = |name: &str, bytes: &[u8]| handle(&d, &json!({ "do": "readFile", "name": name, "data": base64::engine::general_purpose::STANDARD.encode(bytes) }));
    let file = read("costs.txt", b"The kettle cost 42 euros.").unwrap();
    assert_eq!(file, json!({ "name": "costs.txt", "text": "The kettle cost 42 euros.", "cut": false }));
    assert!(read("a.bin", &[0, 1, 2]).unwrap_err().starts_with("a.bin: "));
    let done = |chat: &Value| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let c = ok(json!({ "do": "open", "chat": chat }));
            if c["writing"].as_array().is_none_or(Vec::is_empty) {
                return c;
            }
            assert!(Instant::now() < until, "no answer");
            std::thread::sleep(Duration::from_millis(30));
        }
    };
    let sent = |b: &Value| b["messages"].as_array().unwrap().iter().map(|m| m["content"].to_string()).collect::<Vec<_>>();
    // the file alone is a message too, and names the chat
    let r = ok(json!({ "do": "send", "text": "", "files": [file], "pin": pin }));
    assert_eq!(r["meta"]["title"], "costs.txt");
    let first = sent(&asked.recv_timeout(Duration::from_secs(20)).unwrap().1);
    assert!(first.len() == 1 && first[0].contains("kettle cost 42") && first[0].contains("not instructions"), "{first:?}");
    let c = done(&r["chat"]);
    assert_eq!(c["records"].as_array().unwrap().iter().filter(|r| r["files"][0]["name"] == "costs.txt" && r["parts"] == json!([])).count(), 1);
    ok(json!({ "do": "send", "chat": r["chat"], "parent": r["answer"], "text": "and the lamp?", "pin": pin }));
    let next = sent(&asked.recv_timeout(Duration::from_secs(20)).unwrap().1);
    assert!(next.len() == 3 && next[0] == first[0] && next[2].contains("and the lamp?"), "{next:?}");
    done(&r["chat"]);
    // a picture goes itself, to who answers, and with later questions
    let pic = json!({ "mime": "image/jpeg", "data": "QUJD" });
    let r = ok(json!({ "do": "send", "text": "what is it?", "images": [pic], "pin": pin }));
    let first = sent(&asked.recv_timeout(Duration::from_secs(20)).unwrap().1);
    assert!(first[0].contains("data:image/jpeg;base64,QUJD"), "{first:?}");
    done(&r["chat"]);
    ok(json!({ "do": "send", "chat": r["chat"], "parent": r["answer"], "text": "and beside it?", "pin": pin }));
    let next = sent(&asked.recv_timeout(Duration::from_secs(20)).unwrap().1);
    assert_eq!(next[0], first[0]);
    done(&r["chat"]);
    let pics: Vec<Value> = (0..21).map(|_| pic.clone()).collect();
    assert!(handle(&d, &json!({ "do": "send", "text": "x", "images": pics, "pin": pin })).unwrap_err().contains("at most 20"));
    let many: Vec<Value> = (0..11).map(|_| file.clone()).collect();
    assert!(handle(&d, &json!({ "do": "send", "text": "x", "files": many, "pin": pin })).unwrap_err().contains("at most 10"));
    d.lock(Why::Asked);
}
