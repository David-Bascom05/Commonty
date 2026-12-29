//! "Continue with ChatGPT" from the press to the answer, at a stand-in of
//! OpenAI's servers on this computer: nothing here reaches OpenAI.
#![cfg(target_os = "linux")]
#[path = "../../../core/ai/engine/tests/common/mod.rs"]
mod common;

use commonty_ai::chatgpt::{Reach, INSTEAD};
use commonty_app_ai::chatgpt::{end_all, end_over};
use commonty_app_ai::handle;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{again, alone, second, typed_elsewhere, with_slow_box, PIN};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// What the stand-in was asked, and how it answers
#[derive(Default)]
struct There {
    asked: Vec<(String, BTreeMap<String, String>)>,
    /// the nonce and the challenge the browser brought
    came: BTreeMap<String, String>,
    given: u32,
    /// the only access and refresh tokens taken now
    good: (String, String),
    refresh_status: u16,
    /// why a refresh is refused
    refresh_error: &'static str,
    /// done once, as a token is on its way to the app
    meanwhile: Option<Box<dyn FnOnce() + Send>>,
    /// what a code's tokens leave out
    without: &'static str,
    answer_status: u16,
    /// what a code is answered with instead of tokens
    code_status: u16,
    revoke_status: u16,
    /// what the next questions are answered with, instead of "Hello"; and all that was asked
    says: std::collections::VecDeque<String>,
    questions: Vec<String>,
}

fn there() -> MutexGuard<'static, There> {
    static ONE: OnceLock<Mutex<There>> = OnceLock::new();
    ONE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn form(s: &str) -> BTreeMap<String, String> {
    let plain = |s: &str| {
        let b = s.as_bytes();
        let (mut out, mut i) = (vec![], 0);
        while i < b.len() {
            if b[i] == b'%' { out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap()); i += 3; } else { out.push(b[i]); i += 1; }
        }
        String::from_utf8(out).unwrap()
    };
    s.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (plain(k), plain(v))).collect()
}

fn b64(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    b.chunks(3).map(|c| {
        let n = c.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        (0..=c.len()).map(|i| A[(n >> (18 - 6 * i) & 63) as usize] as char).collect::<String>()
    }).collect()
}

fn answer(path: &str, auth: &str, body: &str, base: &str) -> (u16, String) {
    let mut t = there();
    let f = form(body);
    t.asked.push((path.into(), f.clone()));
    match path {
        "/token" => {
            let refresh = f["grant_type"] == "refresh_token";
            if refresh && (t.refresh_status != 200 || f["refresh_token"] != t.good.1) {
                return (if t.refresh_status == 200 { 400 } else { t.refresh_status }, json!({ "error": t.refresh_error }).to_string());
            }
            if !refresh && t.code_status != 0 {
                return (t.code_status, json!({ "error": "invalid_request", "error_description": format!("redirect_uri does not match for {} and {}", f["code"], f["code_verifier"]) }).to_string());
            }
            if !refresh {
                use sha2::Digest;
                assert_eq!(b64(&sha2::Sha256::digest(f["code_verifier"].as_bytes())), t.came["code_challenge"]);
            }
            t.given += 1;
            t.good = (format!("access-made-up-{}", t.given), format!("refresh-made-up-{}", t.given));
            let id = format!("x.{}.y", b64(json!({ "nonce": t.came["nonce"], "aud": f["client_id"], "email": "ann@example.org" }).to_string().as_bytes()));
            let mut all = json!({ "access_token": t.good.0, "refresh_token": t.good.1, "expires_in": 3600, "id_token": id, "scope": t.came["scope"] });
            all.as_object_mut().unwrap().remove(t.without);
            if let Some(f) = t.meanwhile.take() {
                f();
            }
            (200, all.to_string())
        }
        "/config" => (200, json!({ "revocation_endpoint": format!("{base}/revoke") }).to_string()),
        "/revoke" => (t.revoke_status, String::new()),
        _ if auth != format!("Bearer {}", t.good.0) => (401, "{}".into()),
        "/models" => (200, json!({ "models": [{ "slug": "gpt-x", "display_name": "GPT X", "visibility": "list" }, { "slug": "inner", "visibility": "hide" }] }).to_string()),
        "/responses" if t.answer_status != 200 => (t.answer_status, json!({ "error": { "code": if t.answer_status == 429 { "subscription_sharing_usage_limit_exceeded" } else { "teapot" } } }).to_string()),
        "/responses" => {
            t.questions.push(body.into());
            let said = t.says.pop_front().map_or(vec!["Hel".into(), "lo".into()], |s| vec![s]);
            (200, said.iter().map(|w| format!("data: {}\n\n", json!({ "type": "response.output_text.delta", "delta": w }))).collect::<String>() + "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"r1\"}}\n\n")
        }
        _ => (404, String::new()),
    }
}

fn openai() -> &'static str {
    static AT: OnceLock<String> = OnceLock::new();
    AT.get_or_init(|| {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let b = base.clone();
        std::thread::spawn(move || for mut s in l.incoming().flatten() {
            let b = b.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let (mut first, mut auth, mut len) = (String::new(), String::new(), 0);
                r.read_line(&mut first).unwrap();
                loop {
                    let mut l = String::new();
                    if r.read_line(&mut l).unwrap_or(0) <= 2 { break; }
                    let (k, v) = l.trim_end().split_once(": ").unwrap_or_default();
                    match k.to_ascii_lowercase().as_str() { "authorization" => auth = v.into(), "content-length" => len = v.parse().unwrap(), _ => {} }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let (status, out) = answer(first.split(' ').nth(1).unwrap(), &auth, &String::from_utf8(body).unwrap(), &b);
                let _ = write!(s, "HTTP/1.1 {status} X\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{out}", out.len());
            });
        });
        let at = |p: &str| format!("{base}{p}");
        INSTEAD.set(Reach { authorize: at("/authorize"), token: at("/token"), configuration: at("/config"), issuer: at("/"), api: base.clone() }).unwrap();
        commonty_app_ai::register();
        base
    })
}

fn ok(d: &Device, a: Value) -> Value {
    handle(d, &a).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn state(d: &Device) -> Value {
    ok(d, json!({ "do": "state" }))["chatgpt"].clone()
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(60), "not in time: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn here() -> (MutexGuard<'static, ()>, tempfile::TempDir, Device) {
    let one = common::alone();
    openai();
    *there() = There { refresh_status: 200, refresh_error: "invalid_grant", answer_status: 200, revoke_status: 200, ..Default::default() };
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    ok(&d, json!({ "do": "set", "on": true }));
    (one, tmp, d)
}

/// The browser: where it is sent, and its visit to the callback
fn pressed(d: &Device) -> BTreeMap<String, String> {
    let url = ok(d, json!({ "do": "chatgptSignIn" }))["open"].as_str().unwrap().to_string();
    let q = form(url.strip_prefix(&format!("{}/authorize?", openai())).unwrap());
    there().came = q.clone();
    q
}

fn port(q: &BTreeMap<String, String>) -> u16 {
    q["redirect_uri"].strip_prefix("http://127.0.0.1:").unwrap().strip_suffix("/auth/callback").unwrap().parse().unwrap()
}

fn visit(port: u16, host: &str, query: &str) -> String {
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else { return "closed".into() };
    write!(s, "GET /auth/callback?{query} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n").unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

fn signed_in(d: &Device) {
    let q = pressed(d);
    let said = visit(port(&q), "127.0.0.1", &format!("state={}&code=c1&client_id=app_1", q["state"]));
    assert!(said.starts_with("HTTP/1.1 200") && said.contains("Go back to Commonty."), "{said}");
    accepted(d);
}

/// Whose account came is shown, and used only after a yes
fn accepted(d: &Device) {
    until("it came", || state(d)["confirm"] == true);
    assert_eq!((&state(d)["signedIn"], &state(d)["email"]), (&json!(false), &json!("ann@example.org")));
    ok(d, json!({ "do": "chatgptAccept" }));
    assert_eq!((&state(d)["signedIn"], &state(d)["confirm"]), (&json!(true), &json!(false)));
}

/// Asked in a new chat, and the whole answer
fn asked(d: &Device) -> Value {
    let sent = ok(d, json!({ "do": "send", "text": "Say hello", "pin": { "provider": "chatgpt", "model": "gpt-x" } }));
    let mut r = Value::Null;
    until("the answer", || {
        let o = ok(d, json!({ "do": "open", "chat": sent["chat"] }));
        r = o["records"].as_array().unwrap().iter().find(|r| r["id"] == sent["answer"]).cloned().unwrap_or_default();
        r.is_object() && r["unfinished"].is_null()
    });
    r
}

fn paths(p: &str) -> usize {
    there().asked.iter().filter(|(at, _)| at == p).count()
}

/// Every file under `dir`, and none has `words` in it
fn nowhere(dir: &Path, words: &str) {
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        if f.file_type().unwrap().is_dir() {
            nowhere(&f.path(), words);
        } else if let Ok(b) = std::fs::read(f.path()) {
            assert!(!b.windows(words.len()).any(|w| w == words.as_bytes()), "{words} is in {}", f.path().display());
        }
    }
}

#[test]
fn nothing_is_asked_before_the_press_and_the_answer_comes_after_it() {
    let (_one, tmp, d) = here();
    assert_eq!(state(&d), json!({ "signedIn": false, "confirm": false, "email": null, "waiting": false, "said": null, "unknown": null, "unconfirmed": false, "removed": false }));
    let refused = handle(&d, &json!({ "do": "send", "text": "x", "pin": { "provider": "chatgpt", "model": "gpt-x" } })).unwrap_err();
    assert_eq!(refused, "Sign in with ChatGPT first");
    assert!(there().asked.is_empty());
    signed_in(&d);
    assert_eq!(ok(&d, json!({ "do": "models", "key": "chatgpt" })), json!({ "models": ["gpt-x"], "named": { "gpt-x": "GPT X" } }));
    let r = asked(&d);
    assert_eq!((&r["parts"][0]["text"], &r["error"]), (&json!("Hello"), &Value::Null));
    assert_eq!((&r["provenance"]["name"], &r["provenance"]["route"]), (&json!("ChatGPT"), &json!("provider")));
    // a program's key is not made for the plan
    assert!(handle(&d, &json!({ "do": "addApp", "name": "Editor", "limit": { "provider": "chatgpt" } })).is_err());
    // the page has no token, and no file has one that can be read, locked or not
    let whole = ok(&d, json!({ "do": "state" })).to_string();
    d.lock(Why::Asked);
    for t in ["access-made-up", "refresh-made-up"] {
        assert!(!whole.contains(t));
        nowhere(tmp.path(), t);
    }
}

#[test]
fn the_callback_takes_this_sign_ins_one_answer_and_is_then_closed() {
    let (_one, _tmp, d) = here();
    let q = pressed(&d);
    let (p, good) = (port(&q), format!("state={}&code=c1&client_id=app_1", q["state"]));
    assert!(visit(p, "127.0.0.1", "state=x&code=c1&client_id=app_1").starts_with("HTTP/1.1 404"));
    assert!(visit(p, "localhost", &good).starts_with("HTTP/1.1 404"));
    // another user of this computer who read the address (only root can try)
    let by = std::process::Command::new("setpriv").args(["--reuid=12345", "--clear-groups", "bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/$0; printf 'GET /auth/callback?%s HTTP/1.1\r\nHost: 127.0.0.1:%s\r\n\r\n' \"$1\" \"$0\" >&3; cat <&3; echo ran", &p.to_string(), &good]).output();
    match by.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()) {
        Ok(said) if said.contains("ran") => assert_eq!(said.trim(), "ran"),
        _ => eprintln!("not root: the other user's visit is not tried"),
    }
    assert_eq!(paths("/token"), 0);
    // a connection that says nothing holds nobody up for long
    let quiet = TcpStream::connect(("127.0.0.1", p)).unwrap();
    assert!(visit(p, "127.0.0.1", &good).starts_with("HTTP/1.1 200"));
    drop(quiet);
    // not this person's account: not used, and ended
    until("it came", || state(&d)["confirm"] == true);
    for a in [json!({ "do": "models", "key": "chatgpt" }), json!({ "do": "send", "text": "x", "pin": { "provider": "chatgpt", "model": "gpt-x" } })] {
        assert!(handle(&d, &a).is_err());
    }
    ok(&d, json!({ "do": "chatgptSignOut" }));
    assert_eq!((&state(&d)["confirm"], &state(&d)["signedIn"]), (&json!(false), &json!(false)));
    until("ended at OpenAI", || paths("/revoke") == 1);
    assert_eq!(visit(p, "127.0.0.1", &good), "closed");
    assert_eq!(paths("/token"), 1);
    d.lock(Why::Asked);
}

#[test]
fn given_up_or_locked_nothing_listens_and_nothing_is_kept() {
    let (_one, _tmp, d) = here();
    let p = port(&pressed(&d));
    assert_eq!(state(&d)["waiting"], true);
    ok(&d, json!({ "do": "chatgptCancel" }));
    until("closed", || TcpStream::connect(("127.0.0.1", p)).is_err());
    assert_eq!(state(&d)["waiting"], false);
    let p = port(&pressed(&d));
    d.lock(Why::Asked);
    until("closed", || TcpStream::connect(("127.0.0.1", p)).is_err());
    d.unlock(Some(PIN)).unwrap();
    assert_eq!((&state(&d)["waiting"], &state(&d)["signedIn"]), (&json!(false), &json!(false)));
    // pressed twice: the first is given up, and the second has its port
    let first = pressed(&d);
    let q = pressed(&d);
    assert!(visit(port(&first), "127.0.0.1", &format!("state={}&code=c1&client_id=app_1", first["state"])).starts_with("HTTP/1.1 404"));
    ok(&d, json!({ "do": "chatgptCancel" }));
    until("closed", || TcpStream::connect(("127.0.0.1", port(&q))).is_err());
    // another program has the port: said, and nothing waits
    let taken = TcpListener::bind(("127.0.0.1", 1455)).unwrap();
    let why = handle(&d, &json!({ "do": "chatgptSignIn" })).unwrap_err();
    assert_eq!(why, "Another program uses port 1455, which the ChatGPT sign-in needs. Close it, then sign in");
    assert_eq!((&state(&d)["waiting"], &state(&d)["said"]), (&json!(false), &json!(why)));
    drop(taken);
    // not registered: said on the page, in plain words
    let q = pressed(&d);
    visit(port(&q), "127.0.0.1", &format!("state={}&error=invalid_client", q["state"]));
    until("said", || state(&d)["said"] == "OpenAI did not accept Commonty as an app for ChatGPT (invalid_client)");
    d.lock(Why::Asked);
}

#[test]
fn a_token_is_replaced_once_and_stays_replaced_over_a_restart() {
    let (_one, tmp, d) = here();
    signed_in(&d);
    // no longer taken: two that ask at once spend one refresh token
    there().good.0 = "another".into();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| ok(&d, json!({ "do": "models", "key": "chatgpt" })));
        }
    });
    assert_eq!(paths("/token"), 2);
    d.lock(Why::Asked);
    drop(d);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(asked(&d)["parts"][0]["text"], "Hello");
    let t = there();
    let last = &t.asked.iter().rfind(|(p, _)| p == "/token").unwrap().1;
    assert_eq!((last["refresh_token"].as_str(), last["client_id"].as_str()), ("refresh-made-up-2", "app_1"));
    assert!(!last.contains_key("scope"));
    drop(t);
    d.lock(Why::Asked);
}

#[test]
fn a_used_up_plan_and_a_refused_refresh_are_said_in_a_line() {
    let (_one, _tmp, d) = here();
    signed_in(&d);
    there().answer_status = 429;
    let r = asked(&d);
    assert_eq!(r["error"], "Your ChatGPT plan is used up for now");
    assert_eq!((paths("/responses"), &state(&d)["signedIn"]), (1, &json!(true)));
    // not reached is not refused
    there().good.0 = "another".into();
    there().refresh_status = 503;
    assert!(handle(&d, &json!({ "do": "models", "key": "chatgpt" })).is_err());
    assert_eq!(state(&d)["signedIn"], true);
    // nor is a refusal that does not say the sign-in is over: said, and the next try works
    there().refresh_error = "invalid_request";
    for status in [400, 401] {
        there().refresh_status = status;
        assert_eq!(handle(&d, &json!({ "do": "models", "key": "chatgpt" })).unwrap_err(), "OpenAI refused the sign-in");
        assert_eq!((&state(&d)["signedIn"], &state(&d)["unknown"]["line"]), (&json!(true), &json!("OpenAI refused the sign-in")));
    }
    there().refresh_status = 200;
    ok(&d, json!({ "do": "models", "key": "chatgpt" }));
    (there().good.0, there().refresh_error) = ("another".into(), "invalid_grant");
    there().refresh_status = 401;
    assert_eq!(handle(&d, &json!({ "do": "models", "key": "chatgpt" })).unwrap_err(), "Sign in with ChatGPT again");
    assert_eq!(state(&d)["signedIn"], false);
    d.lock(Why::Asked);
}

/// The first real sign-in may show answers nobody wrote down: a line for the person, and what they can hand on
#[test]
fn an_unknown_answer_gives_a_line_and_details_without_a_token() {
    let (_one, _tmp, d) = here();
    there().code_status = 400;
    let q = pressed(&d);
    visit(port(&q), "127.0.0.1", &format!("state={}&code=code-made-up&client_id=app_1", q["state"]));
    until("it is said", || state(&d)["said"] == "OpenAI refused the sign-in");
    let s = state(&d);
    assert_eq!((&s["signedIn"], &s["confirm"], &s["unknown"]["line"]), (&json!(false), &json!(false), &s["said"]));
    let details = s["unknown"]["details"].as_str().unwrap();
    for has in ["Step: code for tokens", "Status: 400", "Error: invalid_request", "redirect_uri does not match for [left out] and [left out]"] {
        assert!(details.contains(has), "{has}: {details}");
    }
    // the next press begins clean
    there().code_status = 0;
    signed_in(&d);
    assert_eq!(state(&d)["unknown"], Value::Null);
    // an answer refused in a way not known: the chat has the line, and the state its details
    there().answer_status = 418;
    let r = asked(&d);
    assert_eq!(state(&d)["unknown"]["line"], r["error"]);
    let whole = state(&d).to_string();
    assert!(whole.contains("Status: 418") && !whole.contains("made-up"), "{whole}");
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(state(&d)["unknown"], Value::Null);
}

/// What this device keeps of it cannot be read any more: nothing can be saved to it
fn unreadable(d: &Device) -> impl FnOnce() + Send + 'static {
    let d = d.clone();
    move || {
        let me = d.with_client(|c| Ok(c.devices().into_iter().find(|x| x.3).unwrap().0)).unwrap();
        let name = format!("ai/chatgpt/{me:016x}");
        let on = d.saves("ai").read(&name).unwrap().map(|t| t.stamp);
        d.saves("ai").save(&name, b"no json", on).unwrap();
    }
}

fn revoked() -> Vec<String> {
    there().asked.iter().filter(|(p, _)| p == "/revoke").map(|(_, f)| f["token"].clone()).collect()
}

#[test]
fn a_token_that_cannot_be_kept_is_ended_at_openai_and_said() {
    let (_one, _tmp, d) = here();
    let came = |d: &Device| {
        let q = pressed(d);
        visit(port(&q), "127.0.0.1", &format!("state={}&code=c1&client_id=app_1", q["state"]));
        until("it is said", || state(d)["said"].is_string());
        state(d)["said"].as_str().unwrap().to_string()
    };
    // it came, and is not one that can be used
    there().without = "id_token";
    assert_eq!(came(&d), "OpenAI did not say who signed in. The sign-in was ended at OpenAI too");
    assert_eq!(revoked(), ["refresh-made-up-1"]);
    there().without = "";
    signed_in(&d);
    // a new one for one that is spent
    there().good.0 = "another".into();
    there().meanwhile = Some(Box::new(unreadable(&d)));
    let why = handle(&d, &json!({ "do": "models", "key": "chatgpt" })).unwrap_err();
    assert!(why.starts_with("This device could not keep the ChatGPT sign-in") && why.ends_with(". The sign-in was ended at OpenAI too"), "{why}");
    assert_eq!(revoked(), ["refresh-made-up-1", "refresh-made-up-3"]);
    d.lock(Why::Asked);
}

#[test]
fn a_sign_in_that_cannot_be_kept_is_ended_at_openai_and_said() {
    let (_one, _tmp, d) = here();
    // OpenAI does not confirm it: what is left for the person to do is said
    there().revoke_status = 500;
    let q = pressed(&d);
    there().meanwhile = Some(Box::new(unreadable(&d)));
    visit(port(&q), "127.0.0.1", &format!("state={}&code=c1&client_id=app_1", q["state"]));
    until("it is said", || state(&d)["said"].is_string());
    let said = state(&d)["said"].as_str().unwrap().to_string();
    assert!(said.starts_with("This device could not keep the ChatGPT sign-in") && said.ends_with(". OpenAI has not confirmed that it ended. Disconnect Commonty in ChatGPT's settings"), "{said}");
    assert_eq!((revoked(), &state(&d)["signedIn"], &state(&d)["confirm"]), (vec!["refresh-made-up-1".to_string()], &json!(false), &json!(false)));
    d.lock(Why::Asked);
}

#[test]
fn signed_out_its_token_ends_there_and_opens_nothing_here() {
    let (_one, tmp, d) = here();
    let first = pressed(&d);
    visit(port(&first), "127.0.0.1", &format!("state={}&code=c1&client_id=app_1", first["state"]));
    accepted(&d);
    let salts = |d: &Device| d.with_client(|c| Ok(c.list().into_iter().filter(|l| l.path.starts_with("ai/salts/")).count())).unwrap() + d.saves("ai").waiting().iter().filter(|w| w.name.as_deref().is_some_and(|n| n.starts_with("ai/salts/"))).count();
    assert_eq!(salts(&d), 1);
    ok(&d, json!({ "do": "chatgptSignOut" }));
    assert_eq!((&state(&d)["signedIn"], &state(&d)["email"]), (&json!(false), &Value::Null));
    until("ended at OpenAI", || paths("/revoke") == 1);
    assert!(there().asked.iter().any(|(p, f)| p == "/revoke" && f["token"] == "refresh-made-up-1"));
    until("its salt gone", || salts(&d) == 0);
    // again: the same device, the app it was registered as, and no name
    let q = pressed(&d);
    assert_eq!((first["client_id"].as_str(), q["client_id"].as_str()), ("dynamic_agent_client", "app_1"));
    assert_eq!(first["ext_agent_host_id"], q["ext_agent_host_id"]);
    assert!(first.contains_key("agent_name_hint") && !q.contains_key("agent_name_hint"));
    visit(port(&q), "127.0.0.1", &format!("state={}&code=c1&client_id=app_1", q["state"]));
    accepted(&d);
    // not confirmed: signed out here all the same, and the person knows what is left to do
    there().revoke_status = 500;
    ok(&d, json!({ "do": "chatgptSignOut" }));
    assert_eq!((&state(&d)["signedIn"], &state(&d)["email"]), (&json!(false), &Value::Null));
    assert!(handle(&d, &json!({ "do": "models", "key": "chatgpt" })).is_err());
    until("said", || state(&d)["unconfirmed"] == true);
    // still so after a lock and a restart, and asked again each time
    let asked = paths("/revoke");
    d.lock(Why::Asked);
    drop(d);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    until("asked again", || paths("/revoke") > asked);
    assert_eq!((&state(&d)["unconfirmed"], salts(&d)), (&json!(true), 1));
    there().revoke_status = 200;
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    until("confirmed", || state(&d)["unconfirmed"] == false && salts(&d) == 0);
    assert_eq!(there().asked.iter().rfind(|(p, _)| p == "/revoke").unwrap().1["token"], "refresh-made-up-2");
    // closed right after the press: nothing was asked yet, and the next start does it
    signed_in(&d);
    there().revoke_status = 500;
    ok(&d, json!({ "do": "chatgptSignOut" }));
    d.lock(Why::Asked);
    drop(d);
    there().revoke_status = 200;
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    until("ended", || there().asked.iter().any(|(p, f)| p == "/revoke" && f["token"] == "refresh-made-up-3") && salts(&d) == 0);
    assert_eq!(state(&d)["unconfirmed"], false);
    d.lock(Why::Asked);
}

/// This device's sign-in, and one of a laptop's that came with a sync
fn two(tmp: &Path) -> (Device, String) {
    let dir = tmp.join("phone");
    std::fs::create_dir_all(&dir).unwrap();
    let (d, slow) = with_slow_box(&dir);
    ok(&d, json!({ "do": "set", "on": true }));
    let laptop = second(&d, &tmp.join("laptop"), &slow);
    let id = laptop.devices().into_iter().find(|x| x.3).unwrap().0;
    signed_in(&d);
    let me = d.with_client(|c| Ok(c.devices().into_iter().find(|x| x.3).unwrap().0)).unwrap();
    let mine = format!("ai/chatgpt/{me:016x}");
    let kept = d.saves("ai").read(&mine).unwrap().unwrap();
    let its = format!("ai/chatgpt/{id:016x}");
    typed_elsewhere(&d, &its, &kept.bytes);
    // and this one has another
    d.saves("ai").save(&mine, b"{}", Some(kept.stamp)).unwrap();
    signed_in(&d);
    assert_eq!(paths("/revoke"), 0);
    (d, its)
}

#[test]
fn a_device_removed_from_the_account_has_its_sign_in_ended_by_another() {
    let (_one, tmp, old) = here();
    old.lock(Why::Asked);
    let (d, its) = two(tmp.path());
    let there_is = || d.with_client(|c| Ok(c.list().iter().any(|l| l.path == its))).unwrap();
    end_over(&d);
    assert!(there_is() && paths("/revoke") == 0, "it is still the account's");
    d.with_client_mut(|c| c.retire("laptop").map(drop).map_err(|e| e.to_string())).unwrap();
    // OpenAI does not confirm it: the token stays, for the next sync to try again, and the person knows
    there().revoke_status = 500;
    end_over(&d);
    end_over(&d);
    assert!(there_is());
    assert_eq!((paths("/revoke"), &state(&d)["removed"]), (2, &json!(true)));
    ok(&d, json!({ "do": "chatgptSeen" }));
    there().revoke_status = 200;
    end_over(&d);
    assert!(!there_is());
    assert!(there().asked.iter().filter(|(p, _)| p == "/revoke").all(|(_, f)| f["token"] == "refresh-made-up-1"));
    // told once; this device's own is not touched
    assert_eq!((&state(&d)["removed"], &state(&d)["signedIn"]), (&json!(false), &json!(true)));
    end_over(&d);
    assert_eq!(paths("/revoke"), 3);
    d.lock(Why::Asked);
}

#[test]
fn a_closed_account_ends_the_sign_ins_of_all_its_devices() {
    let (_one, tmp, old) = here();
    old.lock(Why::Asked);
    let (d, _) = two(tmp.path());
    there().revoke_status = 500;
    let left = end_all(&d).unwrap();
    assert!(left.contains("Disconnect Commonty in ChatGPT's settings"), "{left}");
    assert_eq!((&state(&d)["signedIn"], &state(&d)["unconfirmed"]), (&json!(false), &json!(true)));
    // tried again after the next unlock
    there().revoke_status = 200;
    there().asked.clear();
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    until("both confirmed", || state(&d)["unconfirmed"] == false);
    let ended: std::collections::BTreeSet<String> = there().asked.iter().filter(|(p, _)| p == "/revoke").map(|(_, f)| f["token"].clone()).collect();
    assert_eq!(ended, ["refresh-made-up-1", "refresh-made-up-2"].map(String::from).into());
    assert_eq!(end_all(&d), None);
    d.lock(Why::Asked);
}

/// Who answers as Monty: the last chat's until he is given one, and never another by itself
#[test]
fn monty_asks_whom_the_person_chose_and_nobody_in_its_place() {
    use commonty_ai::runtime::backend::{Event, Flow, Job, Limits, Message, Role};
    use commonty_app_ai::by::{ask_away, by, By};
    let (_one, _tmp, d) = here();
    assert_eq!(by(&d), By::Own { sure: false });
    signed_in(&d);
    // signed in is not chosen: nothing of his goes there
    assert!(!by(&d).away());
    asked(&d);
    assert_eq!((by(&d).away(), by(&d).name()), (true, "ChatGPT".into()));
    ok(&d, json!({ "do": "set", "monty": { "routes": ["device"] } }));
    assert_eq!(by(&d), By::Device(None));
    for not in [json!({ "provider": "chatgpt" }), json!({}), json!({ "routes": ["community"] }), json!("x")] {
        assert!(handle(&d, &json!({ "do": "set", "monty": not })).is_err(), "{not}");
    }
    ok(&d, json!({ "do": "set", "monty": { "provider": "chatgpt", "model": "gpt-x" } }));
    let By::Provider(pin, _) = by(&d) else { panic!("not chosen") };
    let job = Job::Generate { messages: vec![Message::text(Role::User, "hi")], tools: vec![], limits: Limits::default(), slot: None, shape: None, start: false };
    let ask = || {
        let mut text = String::new();
        ask_away(&d, &pin, &job, &mut |e| { if let Event::Text { text: t } = e { text += &t; } Flow::Go }).map(|_| text)
    };
    assert_eq!(ask().unwrap(), "Hello");
    // used up: said, and still his choice
    there().answer_status = 429;
    assert_eq!(ask().unwrap_err(), "Your ChatGPT plan is used up for now");
    ok(&d, json!({ "do": "chatgptSignOut" }));
    assert_eq!(ask().unwrap_err(), "Sign in with ChatGPT first");
    assert!(by(&d).away());
    // AI off: nobody away is asked, whatever is chosen
    ok(&d, json!({ "do": "set", "on": false }));
    assert!(!by(&d).away());
    d.lock(Why::Asked);
}

/// An older app writes AI's settings without what it does not know: the choice
/// of who answers as Monty is not among them. One that cannot be read is asked for
#[test]
fn who_answers_as_monty_outlives_an_older_apps_settings_and_is_asked_for_when_unread() {
    use commonty_app_ai::by::{by, By, CHOICE};
    let (_one, _tmp, d) = here();
    signed_in(&d);
    // the last chat asked a company, and he was given this device
    asked(&d);
    assert!(by(&d).away());
    let r = ok(&d, json!({ "do": "set", "monty": { "routes": ["device"] } }));
    assert_eq!((&r["monty"]["pin"]["routes"], &r["monty"]["known"]), (&json!(["device"]), &json!(true)));
    let on = d.saves("ai").read("ai/settings").unwrap().map(|t| t.stamp);
    d.saves("ai").save("ai/settings", br#"{"on":true,"where":"anywhere","services":{},"at":4000000000}"#, on).unwrap();
    assert_eq!(by(&d), By::Device(None));
    // turned off and on again it is still his
    ok(&d, json!({ "do": "set", "on": false }));
    ok(&d, json!({ "do": "set", "on": true }));
    assert_eq!(by(&d), By::Device(None));
    for bad in [&b"{"[..], b"{}", br#"{"pin":{"provider":"chatgpt"}}"#, br#"{"pin":{"routes":["later"]}}"#] {
        let on = d.saves("ai").read(CHOICE).unwrap().map(|t| t.stamp);
        d.saves("ai").save(CHOICE, bad, on).unwrap();
        assert_eq!(by(&d), By::Unread, "{}", String::from_utf8_lossy(bad));
        assert_eq!(ok(&d, json!({ "do": "state" }))["monty"], json!({ "pin": null, "known": false }));
    }
    // picked again it is his, and so is "as the last chat"
    ok(&d, json!({ "do": "set", "monty": { "routes": ["own"] } }));
    assert_eq!(by(&d), By::Own { sure: true });
    ok(&d, json!({ "do": "set", "monty": null }));
    assert!(by(&d).away());
    d.lock(Why::Asked);
}

/// Mania mode: nobody is asked before it is on; then only our own words and his
/// own earlier things go there, three times a day, and what is kept is what was answered
#[test]
fn monty_writes_when_it_is_on_from_our_words_and_his_own_alone() {
    let (_one, tmp, d) = here();
    let ask = |a: Value| handle(&d, &a);
    let first = ok(&d, json!({ "do": "wardrobe" }));
    assert_eq!((&first["on"], &first["things"], &first["writes"], &first["left"]), (&json!(false), &json!([]), &json!(false), &json!(3)));
    signed_in(&d);
    ok(&d, json!({ "do": "send", "text": "SECRET-CHAT", "pin": { "provider": "chatgpt", "model": "gpt-x" } }));
    ok(&d, json!({ "do": "memoryAdd", "text": "SECRET-LINE" }));
    ok(&d, json!({ "do": "set", "monty": { "provider": "chatgpt", "model": "gpt-x" } }));
    until("the chat's own question", || there().questions.len() == 1);
    assert!(ask(json!({ "do": "wardrobeMake" })).is_err(), "off");
    assert!(ask(json!({ "do": "wardrobeKeep", "name": "x" })).is_err(), "nothing was written");
    assert_eq!(there().questions.len(), 1);

    assert_eq!(ok(&d, json!({ "do": "wardrobeOn", "on": true }))["writes"], true);
    let code = |n: u32| format!("const n = {n};\nfunction draw(t) {{}}");
    there().says.extend([format!("```js\n{}\n```", code(1)), format!("Sure!\n```js\n{}\n```", code(2))]);
    let r = ok(&d, json!({ "do": "wardrobeMake" }));
    assert_eq!(r, json!({ "code": code(1), "mends": true }));
    // not taken by the box: once more, with what it said
    let r = ok(&d, json!({ "do": "wardrobeMake", "why": "line 2: \u{202e}nothing is drawn" }));
    assert_eq!(r["code"], code(2));
    // the page says what the box read in it, and never the program
    let w = ok(&d, json!({ "do": "wardrobeKeep", "name": "A \u{202e}star", "reason": "It is\nnight", "worn": false, "code": "SECRET-OTHER" }));
    assert_eq!((&w["things"][0]["code"], &w["things"][0]["name"], &w["things"][0]["reason"], &w["left"]), (&json!(code(2)), &json!("A star"), &json!("It is night"), &json!(2)));
    assert!(ask(json!({ "do": "wardrobeKeep", "name": "again" })).is_err(), "kept once");

    // the next is told of the first, and of nothing else that is here
    there().says.push_back("I would rather not".into());
    assert_eq!(ask(json!({ "do": "wardrobeMake" })).unwrap_err(), "Nothing came of it this time");
    let asked = there().questions.split_off(1);
    assert_eq!(asked.len(), 3);
    assert!(asked[2].contains("A star. It is night") && asked[1].contains("line 2: nothing is drawn"));
    assert!(asked.iter().all(|q| !q.contains("SECRET") && !q.contains("ann")), "{asked:?}");
    // he is refused: said, nobody else is asked, and it counts
    there().answer_status = 429;
    assert_eq!(ask(json!({ "do": "wardrobeMake" })).unwrap_err(), "Your ChatGPT plan is used up for now");
    there().answer_status = 200;
    assert_eq!(ask(json!({ "do": "wardrobeMake" })).unwrap_err(), "That was enough for today");
    assert!(there().questions.len() == 1);

    let id = w["things"][0]["id"].clone();
    assert_eq!(ok(&d, json!({ "do": "wardrobeWear", "id": "none" }))["wears"], "none");
    let w = ok(&d, json!({ "do": "wardrobeDrop", "id": id }));
    assert_eq!((&w["things"], &w["gone"]), (&json!([]), &json!([id])));
    assert_eq!(ok(&d, json!({ "do": "wardrobeDrop", "id": "made-hat" }))["gone"].as_array().unwrap().len(), 2);
    for no in ["", "../x", "A", &"a".repeat(41)] {
        assert!(ask(json!({ "do": "wardrobeDrop", "id": no })).is_err(), "{no}");
    }
    // given this device's own model it is not asked: too small for it
    ok(&d, json!({ "do": "set", "monty": { "routes": ["device"] } }));
    assert_eq!(ok(&d, json!({ "do": "wardrobe" }))["writes"], false);
    d.lock(Why::Asked);
    assert!(ask(json!({ "do": "wardrobe" })).is_err());
    nowhere(tmp.path(), "It is night");
}

/// A lock while it is written: nothing of it is kept, and nothing can be after it
#[test]
fn what_is_written_as_the_app_locks_is_gone() {
    let (_one, _tmp, d) = here();
    signed_in(&d);
    ok(&d, json!({ "do": "set", "monty": { "provider": "chatgpt", "model": "gpt-x" } }));
    ok(&d, json!({ "do": "wardrobeOn", "on": true }));
    there().says.push_back("function draw() {}".into());
    ok(&d, json!({ "do": "wardrobeMake" }));
    d.lock(Why::Asked);
    assert!(handle(&d, &json!({ "do": "wardrobeMake" })).is_err());
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(handle(&d, &json!({ "do": "wardrobeKeep", "name": "x" })).unwrap_err(), "there is nothing to keep");
    assert_eq!(ok(&d, json!({ "do": "wardrobe" }))["things"], json!([]));
    d.lock(Why::Asked);
}
