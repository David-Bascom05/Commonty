//! What the agent promises the app and its commands: only requests on the
//! allow-list parse, every name checked, anything else is "do it in the app";
//! frames round trip and hold their bounds; approvals last until lock or Stop,
//! for the same file and bytes only, and asking is rate limited.
use commonty_agent::frame::{self, Frame};
use commonty_agent::gate::{Decision, Gate, MOST_ASKS_A_MINUTE, QUIET_SECS};
use commonty_agent::peer::Program;
use commonty_agent::proto::{self, Answer, Level, Request, Service, IN_THE_APP, MOST_DATA_FRAME, MOST_JSON};
use serde_json::json;

fn parse(v: serde_json::Value) -> Result<Request, String> {
    proto::parse(v.to_string().as_bytes())
}

fn program(path: &str, digest: &str) -> Program {
    Program { path: path.into(), digest: digest.into(), process: None }
}

#[test]
fn anything_off_the_list_is_answered_do_it_in_the_app() {
    for v in [json!({ "do": "revoke" }), json!({ "do": "setPassword" }), json!({ "do": "git.repos", "more": 1 }), json!([1, 2])] {
        assert_eq!(parse(v.clone()).unwrap_err(), IN_THE_APP, "{v}");
    }
    assert!(proto::parse(b"\xff not json").is_err());
    assert!(proto::parse(&vec![b' '; MOST_JSON + 1]).is_err(), "past 256 KB");
}

#[test]
fn a_listed_request_round_trips_under_its_wire_name() {
    let r = parse(json!({ "do": "files.get", "name": "photos/2026/a.jpg" })).unwrap();
    assert_eq!(r.name(), "files.get");
    assert_eq!(r.service(), Service::Files);
    assert!(!r.writes());
    let again = proto::parse(&serde_json::to_vec(&r).unwrap()).unwrap();
    assert_eq!(again, r);
}

// a browser's request names one site and one login, nothing looser
#[test]
fn a_browsers_request_is_one_site_and_one_login() {
    let ok = parse(json!({ "do": "passwords.fill", "origin": "https://example.com", "id": "0a-1b" })).unwrap();
    assert_eq!((ok.service(), ok.name(), ok.writes()), (Service::Passwords, "passwords.fill", false));
    assert!(parse(json!({ "do": "passwords.open" })).is_ok());
    for (origin, id) in [("https://", "a"), ("null", "a"), ("https://a/b", "a"), ("https://x@a", "a"), ("chrome-extension://abc", "a"), ("https://a", ""), ("https://a", "../x")] {
        for what in ["passwords.fill", "passwords.code", "passwords.copy", "passwords.more", "passwords.copyField"] {
            assert!(parse(json!({ "do": what, "origin": origin, "id": id })).is_err(), "{what} {origin} {id}");
        }
    }
    assert!(!parse(json!({ "do": "passwords.folders", "origin": "https://example.com" })).unwrap().writes() && parse(json!({ "do": "passwords.folders", "origin": "null" })).is_err());
    assert!(!parse(json!({ "do": "passwords.elsewhere", "origin": "https://example.com", "password": "made-up-one" })).unwrap().writes());
    for (origin, password) in [("null", "made-up-one"), ("https://example.com", ""), ("https://example.com", &*"x".repeat(1001))] {
        assert!(parse(json!({ "do": "passwords.elsewhere", "origin": origin, "password": password })).is_err());
    }
    let picture = |wide: u32, high: u32, dots: usize| json!({ "do": "passwords.picture", "origin": "https://example.com", "id": "a", "wide": wide, "high": high, "dots": "A".repeat(dots) });
    assert!(!parse(picture(21, 21, 84)).unwrap().writes());
    let mut keep = picture(1024, 1024, 174_764);
    keep["keep"] = true.into();
    assert!(parse(keep.clone()).unwrap().writes(), "the largest fits in a request");
    keep["dots"] = format!("{}!", "A".repeat(174_763)).into();
    assert!(parse(keep).is_err());
    for (wide, high, dots) in [(20, 21, 84), (21, 1025, 4100), (21, 21, 83), (21, 21, 88), (0, 0, 0), (u32::MAX, u32::MAX, 4)] {
        assert!(parse(picture(wide, high, dots)).is_err(), "{wide} {high} {dots}");
    }
    assert!(!parse(json!({ "do": "passwords.more", "origin": "https://example.com", "id": "a" })).unwrap().writes());
    assert!(parse(json!({ "do": "passwords.copyField", "origin": "https://example.com", "id": "a", "at": 0 })).unwrap().writes());
    assert!(parse(json!({ "do": "passwords.copyField", "origin": "https://example.com", "id": "a", "at": -1 })).is_err());
    assert!(parse(json!({ "do": "passwords.details", "origin": "https://example.com", "kind": "card" })).is_ok());
    assert!(parse(json!({ "do": "passwords.details", "origin": "https://example.com", "kind": "login" })).is_err());
    let detail = |origin: &str, id: &str, parts: serde_json::Value| parse(json!({ "do": "passwords.detail", "origin": origin, "id": id, "parts": parts }));
    assert!(detail("https://example.com", "a", json!(["cardNumber", "line1"])).is_ok());
    for (inside, ok) in [("https://shop.example", true), ("null", false), ("https://a/b", false), ("", false)] {
        assert_eq!(parse(json!({ "do": "passwords.detail", "origin": "https://pay.example", "inside": inside, "id": "a", "parts": ["cardNumber"] })).is_ok(), ok, "{inside}");
    }
    for (origin, id, parts) in [("null", "a", json!(["city"])), ("https://a", "../x", json!(["city"])), ("https://a", "a", json!([])), ("https://a", "a", json!(["a b"])), ("https://a", "a", json!(vec!["city"; 21]))] {
        assert!(detail(origin, id, parts.clone()).is_err(), "{origin} {id} {parts}");
    }
    let sign = json!({ "do": "passwords.passkey", "origin": "https://example.com", "rp": "example.com", "allow": ["AQID"], "challenge": "bWFkZS11cC1jaGFsbGVuZ2UtMTIz", "id": "a", "passkey": "0f0e0d0c-0b0a-4908-8706-050403020100", "verify": true });
    assert!(parse(sign.clone()).unwrap().writes());
    for (what, bad) in [("origin", json!("null")), ("rp", json!("")), ("rp", json!("a/b")), ("allow", json!(["a b"])), ("allow", json!(vec!["AQ"; 65])), ("challenge", json!("c2hvcnQ")), ("challenge", json!("x".repeat(1401))), ("id", json!("../x")), ("passkey", json!(""))] {
        let mut r = sign.clone();
        r[what] = bad;
        assert!(parse(r).is_err(), "{what}");
    }
    let make = json!({ "do": "passwords.makePasskey", "origin": "https://example.com", "rp": "example.com", "user": "ana@example.com", "display": "Ana", "handle": "dXNlcg", "challenge": "bWFkZS11cC1jaGFsbGVuZ2UtMTIz", "id": "new" });
    assert!(parse(make.clone()).unwrap().writes());
    for (what, bad) in [("origin", json!("null")), ("rp", json!("a/b")), ("user", json!("a\u{202e}b")), ("display", json!("x".repeat(301))), ("handle", json!("")), ("handle", json!("a b")), ("challenge", json!("c2hvcnQ")), ("have", json!(["a b"])), ("id", json!("../x"))] {
        let mut r = make.clone();
        r[what] = bad;
        assert!(parse(r).is_err(), "{what}");
    }
    assert!(!parse(json!({ "do": "passwords.newPasskey", "origin": "https://example.com", "rp": "example.com", "user": "ana" })).unwrap().writes());
    assert!(parse(json!({ "do": "passwords.make", "length": 20, "symbols": true })).is_ok());
    assert!(parse(json!({ "do": "passwords.make", "length": 20, "symbols": true, "digits": false })).is_ok());
    for (n, ok) in [(2, false), (3, true), (8, true), (9, false)] {
        assert_eq!(parse(json!({ "do": "passwords.make", "length": 20, "symbols": true, "words": n })).is_ok(), ok, "{n} words");
    }
    for n in [0, 7, 65, 1_000_000] {
        assert!(parse(json!({ "do": "passwords.make", "length": n, "symbols": true })).is_err(), "{n}");
    }
    assert!(!parse(json!({ "do": "passwords.find", "text": "bank ana", "origin": "https://a.example" })).unwrap().writes());
    assert!(parse(json!({ "do": "passwords.find", "text": "b" })).is_ok());
    for (text, origin) in [("", "https://a"), ("  ", "https://a"), ("a\nb", "https://a"), ("a\u{202e}b", "https://a"), (&*"x".repeat(201), "https://a"), ("a", "null")] {
        assert!(parse(json!({ "do": "passwords.find", "text": text, "origin": origin })).is_err(), "{text:?} {origin}");
    }
    assert!(parse(json!({ "do": "passwords.used", "password": "a-made-up-one" })).unwrap().writes());
    assert!(parse(json!({ "do": "passwords.used", "password": "x".repeat(96) })).is_ok(), "one of words is longer than one of letters");
    for p in ["", "short", "a b c d e f g", "l\u{f6}ngeres-wort", &"x".repeat(97)] {
        assert!(parse(json!({ "do": "passwords.used", "password": p })).is_err(), "{p}");
    }
    let keep = |more: serde_json::Value| {
        let mut v = json!({ "do": "passwords.keep", "origin": "https://a.example", "user": "ana", "password": "p" });
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        parse(v)
    };
    assert!(keep(json!({ "folder": "0a-1b" })).is_ok());
    assert!(keep(json!({})).unwrap().writes(), "a program that may only read keeps nothing");
    for bad in [json!({ "password": "" }), json!({ "id": "../x" }), json!({ "folder": "../x" }), json!({ "id": "a", "folder": "b" }), json!({ "origin": "a.example" }), json!({ "name": "a\u{202e}b" }), json!({ "user": "a\nb" }), json!({ "item": {} })] {
        assert!(keep(bad.clone()).is_err(), "{bad}");
    }
    for v in [json!({ "do": "passwords.list" }), json!({ "do": "passwords.fits" }), json!({ "do": "passwords.fits", "origin": "https://a", "all": true })] {
        assert_eq!(parse(v).unwrap_err(), IN_THE_APP);
    }
}

#[test]
fn paths_and_hidden_characters_never_pass_the_edge() {
    for name in ["../keys", "/etc/passwd", "a//b", "a\\b", "a\u{202e}b"] {
        assert!(parse(json!({ "do": "files.get", "name": name })).is_err(), "{name:?}");
    }
    // these say the person's own folders, never an app's files: the app looks
    // each up among the person's alone (names.rs, `find`)
    for name in ["mail/inbox", "git/x", ".commonty/apps"] {
        assert!(parse(json!({ "do": "files.get", "name": name })).is_ok(), "{name:?}");
    }
    assert!(proto::hidden('\u{200b}') && !proto::hidden('a'));
}

#[test]
fn changes_are_told_from_reads_and_deletes_carry_a_risk() {
    let del = parse(json!({ "do": "files.delete", "name": "notes.txt" })).unwrap();
    assert!(del.writes());
    assert_eq!(del.risk().unwrap().words(), "delete notes.txt");
    let list = parse(json!({ "do": "git.repos" })).unwrap();
    assert!(!list.writes() && list.risk().is_none());
    assert_eq!(Level::parse("read"), Some(Level::Read));
    assert_eq!(Level::parse("root"), None);
}

#[test]
fn frames_round_trip_and_oversize_or_unknown_frames_are_refused() {
    let mut buf = Vec::new();
    frame::answer(&mut buf, &Answer::Ok(json!({ "n": 1 }))).unwrap();
    frame::send_data(&mut buf, &mut &b"bytes"[..]).unwrap();
    let mut r = &buf[..];
    assert_eq!(frame::read_answer(&mut r).unwrap(), Answer::Ok(json!({ "n": 1 })));
    let mut out = Vec::new();
    assert_eq!(frame::take_data(&mut r, &mut out, 5).unwrap(), 5);
    assert_eq!(out, b"bytes");

    let too_big = (MOST_DATA_FRAME as u32 + 1).to_be_bytes();
    assert!(frame::read(&mut &[b'D', too_big[0], too_big[1], too_big[2], too_big[3]][..], 0).is_err());
    assert!(frame::read(&mut &b"Z\0\0\0\0"[..], 10).is_err());
    assert!(frame::read(&mut &b"J\0\0"[..], 10).is_err(), "cut short");
    assert_eq!(frame::read(&mut &b"E\0\0\0\0"[..], 0).unwrap(), Frame::End);
}

#[test]
fn an_allow_holds_for_the_same_bytes_until_the_lock() {
    let mut g = Gate::default();
    let tool = program("/usr/bin/tool", "aa");
    let rebuilt = program("/usr/bin/tool", "bb");
    assert_eq!(g.decide(&tool, Service::Git), Decision::Ask);
    g.answer(&tool, Service::Git, true);
    assert!(g.allowed(&tool, Service::Git));
    assert!(!g.allowed(&tool, Service::Mail), "per service");
    assert!(!g.allowed(&rebuilt, Service::Git), "other bytes are another program");
    assert_ne!(tool.key(), rebuilt.key());
    g.lock();
    assert_eq!(g.decide(&tool, Service::Git), Decision::Ask);
}

#[test]
fn stop_ends_a_programs_approvals_and_its_connections() {
    let mut g = Gate::default();
    let tool = program("/usr/bin/tool", "aa");
    g.session(Some(7));
    g.answer(&tool, Service::Files, true);
    let rev = g.revision(&tool).unwrap();
    assert!(g.current(&tool, 7, rev));
    assert_eq!(g.stop(&tool.key()), Some(tool.clone()));
    assert!(!g.allowed(&tool, Service::Files));
    assert!(!g.current(&tool, 7, rev));
}

#[test]
fn a_program_asks_one_question_at_a_time_and_a_few_a_minute() {
    let mut g = Gate::default();
    let tool = program("/usr/bin/tool", "aa");
    g.begin_ask(&tool, 100).unwrap();
    assert!(g.begin_ask(&tool, 100).is_err(), "one waiting");
    g.end_ask(&tool, false);
    for _ in 1..MOST_ASKS_A_MINUTE {
        g.begin_ask(&tool, 101).unwrap();
        g.end_ask(&tool, false);
    }
    assert!(g.begin_ask(&tool, 102).is_err(), "quiet now");
    assert!(g.begin_ask(&tool, 102 + QUIET_SECS).is_ok());
}
