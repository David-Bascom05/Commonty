// Requests of one device that cross on their way to the mail service: the one
// it refuses as older than the last is signed again and answered.
use commonty_mail_box::{Answer, Hold, HttpHold};
use commonty_storage::keys::KeySigner;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;

struct Key;

impl KeySigner for Key {
    fn public(&self) -> [u8; 32] {
        [7; 32]
    }
    fn sign(&self, _: &[u8]) -> [u8; 64] {
        [0; 64]
    }
}

// a service that gives these answers, one a request, and then what it was asked
fn service(answers: Vec<(u16, &'static str)>) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    let on = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", on.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        answers
            .into_iter()
            .map(|(status, says)| {
                let mut s = on.accept().unwrap().0;
                let mut got = Vec::new();
                let body = loop {
                    let mut some = [0; 4096];
                    let n = s.read(&mut some).unwrap();
                    got.extend_from_slice(&some[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let long = head.to_lowercase().split("content-length: ").nth(1).and_then(|l| l.lines().next()?.trim().parse::<usize>().ok()).unwrap();
                    if body.len() >= long {
                        break body.to_string();
                    }
                };
                write!(s, "HTTP/1.1 {status} x\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{says}", says.len()).unwrap();
                let whole: Value = serde_json::from_str(&body).unwrap();
                serde_json::from_str(whole["message"].as_str().unwrap()).unwrap()
            })
            .collect()
    });
    (url, served)
}

#[test]
fn a_request_that_was_overtaken_is_signed_again() {
    const LATE: (u16, &str) = (403, "repeated or older than the last");
    let ask = |answers| {
        let (url, served) = service(answers);
        let got = HttpHold::new(&url, Box::new(Key)).call("lookup", json!({ "address": "bob" }), 1000);
        (got.map(|a| matches!(a, Answer::Json(v) if v["ok"] == true)), served.join().unwrap())
    };
    let ok = (200, r#"{"ok":true}"#);
    for late in [1, 2] {
        let (got, asked) = ask([vec![LATE; late], vec![ok]].concat());
        assert_eq!((got, asked.len()), (Ok(true), late + 1));
        assert!(asked.iter().all(|a| a["address"] == "bob" && a["op"] == "lookup"));
        assert!(asked[0]["nonce"] != asked[1]["nonce"], "the same request would be refused as repeated");
    }
    // not for ever, and no other refusal is asked again
    let (got, asked) = ask(vec![LATE; 3]);
    assert_eq!((got.unwrap_err().as_str(), asked.len()), ("lookup: HTTP 403: repeated or older than the last", 3));
    let (got, asked) = ask(vec![(403, "stale")]);
    assert_eq!((got.unwrap_err().as_str(), asked.len()), ("lookup: HTTP 403: stale", 1));
}
