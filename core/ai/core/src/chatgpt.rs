//! "Continue with ChatGPT" (docs/design/ai.md, ChatGPT): answers from
//! OpenAI's models on the person's own ChatGPT plan. What is sent and what
//! is read back, without the network or a file: app/ai (chatgpt.rs) does those.
//!
//! Written from what OpenAI's pages say (developers.openai.com/siwc), before
//! anybody signed in with it. What they leave open is marked UNCERTAIN here:
//! the first real sign-in shows it.
use crate::oai;
use crate::provider::{Http, Request};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use commonty_ai_runtime::backend::{Done, Event, Finish, Flow, Job, Message, Part, Role, Usage};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{BufRead, Read};

/// What a chat's pin and the page call it
pub const ID: &str = "chatgpt";
pub const NAME: &str = "ChatGPT";
/// The app's real name, as OpenAI shows it
const AGENT: &str = "Commonty";
/// Who asks the first time; the callback gives the app a client id of its own
const UNREGISTERED: &str = "dynamic_agent_client";
const RESOURCE: &str = "https://api.openai.com/v1";
const PLAN: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
/// The port their pages use, asked for first
pub const PORT: u16 = 1455;
pub const CALLBACK: &str = "/auth/callback";
/// Where the plan's use is seen and an app is disconnected.
/// UNCERTAIN: their pages name ChatGPT's settings and no address of them
pub const SETTINGS_AT: &str = "https://chatgpt.com/#settings";
/// The most read of an answer that is not a stream
const MOST: u64 = 4 << 20;

/// Where it all is; the tests have a stand-in on this computer
#[derive(Clone, Debug)]
pub struct Reach {
    pub authorize: String,
    pub token: String,
    pub configuration: String,
    /// where the revocation endpoint has to be
    pub issuer: String,
    pub api: String,
}

/// Tests ask their stand-in instead (feature `testing`, on for tests only)
#[cfg(feature = "testing")]
pub static INSTEAD: std::sync::OnceLock<Reach> = std::sync::OnceLock::new();

pub fn reach() -> Reach {
    #[cfg(feature = "testing")]
    if let Some(r) = INSTEAD.get() {
        return r.clone();
    }
    Reach {
        authorize: "https://auth.openai.com/api/accounts/authorize".into(),
        token: "https://auth.openai.com/api/accounts/oauth/token".into(),
        configuration: "https://auth.openai.com/.well-known/openid-configuration".into(),
        issuer: "https://auth.openai.com/".into(),
        api: RESOURCE.into(),
    }
}

fn escaped(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn form(of: &[(&str, &str)]) -> String {
    of.iter().map(|(k, v)| format!("{k}={}", escaped(v))).collect::<Vec<_>>().join("&")
}

fn unescaped(s: &str) -> Option<String> {
    let (mut out, mut b) = (vec![], s.bytes());
    while let Some(c) = b.next() {
        out.push(match c {
            b'%' => {
                let two = [b.next()?, b.next()?];
                u8::from_str_radix(std::str::from_utf8(&two).ok().filter(|t| t.bytes().all(|c| c.is_ascii_hexdigit()))?, 16).ok()?
            }
            b'+' => b' ',
            c => c,
        });
    }
    String::from_utf8(out).ok()
}

fn random() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(b))
}

/// This device's id at OpenAI: made up once, and says nothing of whose it is
pub fn new_host() -> Result<String, String> {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let h = hex::encode(b);
    Ok(format!("urn:uuid:{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
}

/// A sign-in under way: what its one answer is checked against
pub struct SignIn {
    /// the client id OpenAI gave this device before
    client: Option<String>,
    state: String,
    nonce: String,
    verifier: String,
    redirect: String,
}

/// What came of the browser's visit
#[derive(Debug, PartialEq)]
pub enum Came {
    /// not this sign-in's answer: nothing is taken from it
    Other,
    Refused(String),
    Code { code: String, client: String },
}

/// What a sign-in or a refresh gives. Never shown: no `Debug`
pub struct Tokens {
    pub access: String,
    /// seconds from now
    pub lasts: u64,
    pub refresh: Option<String>,
    pub email: Option<String>,
}

/// Why there are none
#[derive(Debug, PartialEq)]
pub enum No {
    /// it is over: signed out here
    Refused,
    /// it may work later
    Now(String),
}

/// A short code of theirs, fit to show; nothing else of an answer is
fn code_of(v: &str) -> String {
    let c: String = v.chars().take(60).filter(|c| c.is_ascii_alphanumeric() || "_-.".contains(*c)).collect();
    if c.is_empty() { "no reason given".into() } else { c }
}

fn client_ok(c: &str) -> bool {
    !c.is_empty() && c.len() <= 256 && c != UNREGISTERED && c.bytes().all(|b| b.is_ascii_graphic())
}

impl SignIn {
    pub fn new(client: Option<String>, port: u16) -> Result<SignIn, String> {
        Ok(SignIn { client, state: random()?, nonce: random()?, verifier: random()?, redirect: format!("http://127.0.0.1:{port}{CALLBACK}") })
    }

    /// The address the person's browser is sent to
    pub fn address(&self, reach: &Reach, host: &str) -> String {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()));
        let mut q = vec![
            ("response_type", "code"),
            ("client_id", self.client.as_deref().unwrap_or(UNREGISTERED)),
            ("redirect_uri", &self.redirect),
            ("scope", SCOPES),
            ("resource", RESOURCE),
            ("state", &self.state),
            ("nonce", &self.nonce),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("ext_agent_host_id", host),
        ];
        if self.client.is_none() {
            q.push(("agent_name_hint", AGENT));
        }
        format!("{}?{}", reach.authorize, form(&q))
    }

    /// What a visit to `target` (a path and its query) says
    pub fn came(&self, target: &str) -> Came {
        let Some((CALLBACK, query)) = target.split_once('?') else { return Came::Other };
        let mut of = std::collections::BTreeMap::new();
        for pair in query.split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let (Some(k), Some(v)) = (unescaped(k), unescaped(v)) else { return Came::Other };
            // said twice, nobody knows which
            if of.insert(k, v).is_some() {
                return Came::Other;
            }
        }
        if of.get("state") != Some(&self.state) {
            return Came::Other;
        }
        if let Some(e) = of.get("error") {
            return Came::Refused(match (e.as_str(), &self.client) {
                ("access_denied", _) => "The sign-in was cancelled".into(),
                (_, None) => format!("OpenAI did not accept Commonty as an app for ChatGPT ({})", code_of(e)),
                _ => format!("OpenAI refused the sign-in ({})", code_of(e)),
            });
        }
        let Some(code) = of.get("code").filter(|c| !c.is_empty()) else { return Came::Refused("OpenAI answered without a code".into()) };
        let client = match (of.get("client_id"), &self.client) {
            (Some(new), None) if client_ok(new) => new.clone(),
            (_, None) => return Came::Refused("OpenAI did not accept Commonty as an app for ChatGPT (no client id)".into()),
            (Some(new), Some(had)) if new != had => return Came::Refused("OpenAI answered for another app".into()),
            (_, Some(had)) => had.clone(),
        };
        Came::Code { code: code.clone(), client }
    }

    /// The code exchanged for tokens, and those checked
    pub fn finish(&self, http: &dyn Http, reach: &Reach, code: &str, client: &str) -> Result<Tokens, No> {
        let v = token(http, reach, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", &self.redirect), ("client_id", client), ("code_verifier", &self.verifier), ("resource", RESOURCE)])?;
        let not = |why: &str| No::Now(why.to_string());
        // straight from OpenAI over HTTPS: what it says is read without its signature (OpenID Connect Core, 3.1.3.7)
        let said = v["id_token"].as_str().and_then(|t| t.split('.').nth(1)).and_then(|p| URL_SAFE_NO_PAD.decode(p.trim_end_matches('=')).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok()).ok_or_else(|| not("OpenAI did not say who signed in"))?;
        let ours = said["aud"] == client || said["aud"].as_array().is_some_and(|a| a.iter().any(|a| a == client));
        if said["nonce"] != self.nonce.as_str() || !ours {
            return Err(not("OpenAI's answer belongs to another sign-in"));
        }
        // left out, it is what was asked for (RFC 6749, 5.1)
        if v["scope"].as_str().is_some_and(|s| !s.split(' ').any(|s| s == PLAN)) {
            return Err(not("ChatGPT did not allow Commonty to use the plan"));
        }
        let email = said["email"].as_str().map(|e| e.chars().filter(|c| !c.is_control()).take(254).collect());
        let t = tokens(&v, email)?;
        if t.refresh.is_none() {
            return Err(not("OpenAI gave no way to stay signed in"));
        }
        Ok(t)
    }
}

fn tokens(v: &Value, email: Option<String>) -> Result<Tokens, No> {
    let of = |k: &str| v[k].as_str().filter(|t| !t.is_empty() && t.len() <= 64 * 1024 && t.bytes().all(|b| b.is_ascii_graphic())).map(String::from);
    let access = of("access_token").ok_or_else(|| No::Now("OpenAI answered without a token".into()))?;
    Ok(Tokens { access, lasts: v["expires_in"].as_u64().unwrap_or(3600).min(86_400), refresh: of("refresh_token"), email })
}

fn posted(http: &dyn Http, url: &str, of: &[(&str, &str)]) -> Result<(u16, Vec<u8>), String> {
    let r = Request { method: "POST", url: url.into(), headers: vec![("content-type".into(), "application/x-www-form-urlencoded".into()), ("accept".into(), "application/json".into())], body: Some(form(of).into_bytes()) };
    let (status, body) = http.send(&r).map_err(|_| "ChatGPT could not be reached".to_string())?;
    let mut all = vec![];
    body.take(MOST).read_to_end(&mut all).map_err(|_| "ChatGPT could not be reached".to_string())?;
    Ok((status, all))
}

fn token(http: &dyn Http, reach: &Reach, of: &[(&str, &str)]) -> Result<Value, No> {
    let (status, body) = posted(http, &reach.token, of).map_err(No::Now)?;
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    match status {
        200 => Ok(v),
        400 | 401 => Err(No::Refused),
        403 => Err(No::Now(ELSEWHERE.into())),
        _ => Err(No::Now(format!("ChatGPT answered {status}"))),
    }
}

/// New tokens for the refresh token, which is spent with this. One at a time: the caller's part
pub fn refresh(http: &dyn Http, reach: &Reach, client: &str, refresh: &str) -> Result<Tokens, No> {
    tokens(&token(http, reach, &[("grant_type", "refresh_token"), ("refresh_token", refresh), ("client_id", client), ("resource", RESOURCE)])?, None)
}

/// Ended at OpenAI too: true once they say so
pub fn revoke(http: &dyn Http, reach: &Reach, client: &str, refresh: &str) -> bool {
    let get = Request { method: "GET", url: reach.configuration.clone(), headers: vec![], body: None };
    let Ok((200, body)) = http.send(&get) else { return false };
    let mut all = vec![];
    if body.take(MOST).read_to_end(&mut all).is_err() {
        return false;
    }
    let v: Value = serde_json::from_slice(&all).unwrap_or_default();
    // the token goes to OpenAI's own sign-in host, whatever that file names
    let Some(at) = v["revocation_endpoint"].as_str().filter(|u| u.starts_with(&reach.issuer)) else { return false };
    matches!(posted(http, at, &[("token", refresh), ("token_type_hint", "refresh_token"), ("client_id", client)]), Ok((200, _)))
}

const ELSEWHERE: &str = "OpenAI refused this: ChatGPT may not be offered to apps where you are";

/// Why a request got no answer
#[derive(Debug, PartialEq)]
pub enum Fail {
    /// the access token is no longer taken: another may be
    Token,
    Said(String),
}

fn refusal(status: u16, body: &[u8]) -> Fail {
    let v: Value = serde_json::from_slice(body).unwrap_or_default();
    let e = &v["error"];
    // UNCERTAIN: whether the word is the error's `code` or its `type`
    let is = |w: &str| [&e["code"], &e["type"], &v["code"]].iter().any(|c| *c == w);
    Fail::Said(match status {
        401 => return Fail::Token,
        // before an answer or in the middle of one
        _ if is("subscription_sharing_usage_limit_exceeded") => "Your ChatGPT plan is used up for now".into(),
        429 => "ChatGPT is asked too much at the moment".into(),
        403 => ELSEWHERE.into(),
        _ => format!("ChatGPT answered {status}{}", e["code"].as_str().map_or(String::new(), |c| format!(" ({})", code_of(c)))),
    })
}

fn bearer(access: &str) -> (String, String) {
    ("authorization".into(), format!("Bearer {access}"))
}

/// The models offered: what is sent, and what a person reads. Which of them the plan has, only asking shows
pub fn models(http: &dyn Http, reach: &Reach, access: &str) -> Result<Vec<(String, String)>, Fail> {
    let r = Request { method: "GET", url: format!("{}/models", reach.api), headers: vec![bearer(access)], body: None };
    let gone = |_| Fail::Said("ChatGPT could not be reached".into());
    let (status, body) = http.send(&r).map_err(gone)?;
    let mut all = vec![];
    body.take(MOST).read_to_end(&mut all).map_err(|_| Fail::Said("ChatGPT could not be reached".into()))?;
    if status != 200 {
        return Err(refusal(status, &all));
    }
    let v: Value = serde_json::from_slice(&all).unwrap_or_default();
    let mut out: Vec<(String, String)> = vec![];
    for m in v["models"].as_array().into_iter().flatten().take(200).filter(|m| m["visibility"] == "list") {
        let Some(slug) = m["slug"].as_str().filter(|s| !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_graphic())) else { continue };
        if out.iter().all(|(had, _)| had != slug) {
            out.push((slug.into(), m["display_name"].as_str().filter(|n| !n.is_empty()).unwrap_or(slug).chars().filter(|c| !c.is_control()).take(80).collect()));
        }
    }
    Ok(out)
}

/// The body of a question. Its limits are not sent: the plan's way takes none
fn question(model: &str, messages: &[Message]) -> Result<Value, String> {
    let (mut told, mut input) = (vec![], vec![]);
    for m in messages {
        if m.parts.iter().any(|p| matches!(p, Part::Image { .. })) {
            return Err("ChatGPT takes no pictures from apps".into());
        }
        let kind = match m.role {
            Role::System => {
                told.push(m.joined());
                continue;
            }
            Role::Tool => return Err("ChatGPT is asked without tools".into()),
            Role::User => "input_text",
            Role::Assistant => "output_text",
        };
        let text = m.joined();
        // an answer that failed before its first word says nothing
        if !text.is_empty() {
            input.push(json!({ "type": "message", "role": oai::role(m.role), "content": [{ "type": kind, "text": text }] }));
        }
    }
    let mut body = json!({ "model": model, "input": input, "store": false, "stream": true });
    if !told.is_empty() {
        body["instructions"] = json!(told.join("\n\n"));
    }
    Ok(body)
}

/// An answer, its words as they come. It is whole at `response.completed` and only there
pub fn run(http: &dyn Http, reach: &Reach, access: &str, model: &str, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Option<String>), Fail> {
    let Job::Generate { messages, .. } = job else { return Err(Fail::Said("ChatGPT runs chats here".into())) };
    let body = question(model, messages).map_err(Fail::Said)?;
    let headers = vec![bearer(access), ("content-type".into(), "application/json".into()), ("accept".into(), "text/event-stream".into())];
    let r = Request { method: "POST", url: format!("{}/responses", reach.api), headers, body: Some(body.to_string().into_bytes()) };
    let lost = || Fail::Said("ChatGPT could not be reached".into());
    let (status, mut from) = http.send(&r).map_err(|_| lost())?;
    if status != 200 {
        let mut all = vec![];
        let _ = from.take(64 * 1024).read_to_end(&mut all);
        return Err(refusal(status, &all));
    }
    let mut id = None;
    let mut line = vec![];
    loop {
        line.clear();
        let n = (&mut from).take(oai::MOST_LINE as u64 + 1).read_until(b'\n', &mut line).map_err(|_| Fail::Said("ChatGPT's answer was cut short".into()))?;
        if n == 0 {
            return Err(Fail::Said("ChatGPT's answer was cut short".into()));
        }
        if n > oai::MOST_LINE {
            return Err(Fail::Said("a streamed line too long".into()));
        }
        let Some(v) = line.strip_prefix(b"data:").and_then(|d| serde_json::from_slice::<Value>(d).ok()) else { continue };
        let of = &v["response"];
        if id.is_none() {
            id = of["id"].as_str().map(|s| s.chars().take(128).collect());
        }
        let count = |k: &str| of["usage"][k].as_u64().unwrap_or(0).min(u32::MAX.into()) as u32;
        let usage = Usage { prompt: count("input_tokens"), output: count("output_tokens") };
        match v["type"].as_str().unwrap_or("") {
            // a refusal is words to the person too
            "response.output_text.delta" | "response.refusal.delta" => {
                let Some(t) = v["delta"].as_str().filter(|t| !t.is_empty()) else { continue };
                if out(Event::Text { text: t.into() }) == Flow::Stop {
                    return Ok((Done { usage, finish: Finish::Stopped }, id));
                }
            }
            "response.completed" => return Ok((Done { usage, finish: Finish::Stop }, id)),
            "response.incomplete" => return Ok((Done { usage, finish: Finish::Length }, id)),
            "response.failed" => return Err(failed(&of["error"])),
            "error" => return Err(failed(&v)),
            _ => {}
        }
    }
}

// begun and then failed: there is no status to tell of
fn failed(e: &Value) -> Fail {
    match refusal(200, json!({ "error": e }).to_string().as_bytes()) {
        Fail::Said(s) => Fail::Said(s.replacen("ChatGPT answered 200", "ChatGPT failed to answer", 1)),
        f => f,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::tests::Fake;
    use commonty_ai_runtime::backend::Limits;
    use std::sync::Mutex;

    fn fake(status: u16, body: impl Into<String>) -> Fake {
        Fake { status, body: body.into(), sent: Mutex::new(vec![]) }
    }

    fn sent(f: &Fake) -> String {
        let s = f.sent.lock().unwrap();
        String::from_utf8(s.last().unwrap().body.clone().unwrap()).unwrap()
    }

    fn back(s: &SignIn, more: &str) -> Came {
        s.came(&format!("{CALLBACK}?state={}{more}", s.state))
    }

    fn id_token(s: &SignIn, aud: Value) -> String {
        format!("x.{}.y", URL_SAFE_NO_PAD.encode(json!({ "nonce": s.nonce, "aud": aud, "email": "a@b.example" }).to_string()))
    }

    #[test]
    fn the_browser_is_sent_with_what_openai_asks_for_and_no_secret() {
        let s = SignIn::new(None, 1455).unwrap();
        let url = s.address(&reach(), "urn:uuid:x");
        assert!(url.starts_with("https://auth.openai.com/api/accounts/authorize?response_type=code&client_id=dynamic_agent_client&redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback&"), "{url}");
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(s.verifier.as_bytes()));
        for has in ["code_challenge_method=S256", &format!("code_challenge={challenge}"), "resource=https%3A%2F%2Fapi.openai.com%2Fv1", "ext_agent_host_id=urn%3Auuid%3Ax", "agent_name_hint=Commonty", "chatgpt.tokens.use.direct"] {
            assert!(url.contains(has), "{has}");
        }
        assert!(!url.contains(&s.verifier));
        // registered: by its own id, and the name is not said again
        let again = SignIn::new(Some("app_1".into()), 1455).unwrap().address(&reach(), "h");
        assert!(again.contains("client_id=app_1&") && !again.contains("agent_name_hint"));
        let (a, b) = (new_host().unwrap(), new_host().unwrap());
        assert!(a != b && a.len() == "urn:uuid:".len() + 36, "{a}");
    }

    #[test]
    fn only_this_sign_ins_answer_is_taken() {
        let s = SignIn::new(None, 1455).unwrap();
        for not in ["/", "/auth/callback", "/auth/callback?code=c&client_id=a", "/auth/callback?state=x&code=c&client_id=a", &format!("/other?state={}&code=c", s.state), &format!("/auth/callback?state={0}&state={0}&code=c", s.state), &format!("/auth/callback?state={}&code=%zz", s.state)] {
            assert_eq!(s.came(not), Came::Other, "{not}");
        }
        assert_eq!(back(&s, "&code=c%2F1&client_id=app_1"), Came::Code { code: "c/1".into(), client: "app_1".into() });
        // not registered is said as that
        for no in ["&code=c", "&code=c&client_id=dynamic_agent_client", "&error=invalid_client%3Cb%3E"] {
            let Came::Refused(why) = back(&s, no) else { panic!("{no}") };
            assert!(why.starts_with("OpenAI did not accept Commonty") && !why.contains('<'), "{why}");
        }
        assert_eq!(back(&s, "&error=access_denied"), Came::Refused("The sign-in was cancelled".into()));
        let had = SignIn::new(Some("app_1".into()), 1455).unwrap();
        assert!(matches!(back(&had, "&code=c&client_id=app_2"), Came::Refused(_)));
        assert!(matches!(back(&had, "&code=c"), Came::Code { client, .. } if client == "app_1"));
    }

    #[test]
    fn tokens_are_taken_for_this_sign_in_and_the_plan_only() {
        let s = SignIn::new(None, 1455).unwrap();
        let all = |id: String, scope: &str| json!({ "access_token": "at", "refresh_token": "rt", "expires_in": 3600, "id_token": id, "scope": scope }).to_string();
        let f = fake(200, all(id_token(&s, json!("app_1")), SCOPES));
        let t = s.finish(&f, &reach(), "c", "app_1").ok().unwrap();
        assert_eq!((t.access.as_str(), t.refresh.as_deref(), t.lasts, t.email.as_deref()), ("at", Some("rt"), 3600, Some("a@b.example")));
        assert_eq!(sent(&f), format!("grant_type=authorization_code&code=c&redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback&client_id=app_1&code_verifier={}&resource=https%3A%2F%2Fapi.openai.com%2Fv1", s.verifier));
        let other = SignIn::new(None, 1455).unwrap();
        for bad in [all(id_token(&other, json!("app_1")), SCOPES), all(id_token(&s, json!("app_2")), SCOPES), all(id_token(&s, json!(["app_1"])), "openid"), all("x".into(), SCOPES)] {
            assert!(matches!(s.finish(&fake(200, bad), &reach(), "c", "app_1"), Err(No::Now(_))));
        }
    }

    #[test]
    fn a_refresh_says_whether_it_is_over_and_a_token_goes_to_openai_only() {
        let f = fake(200, json!({ "access_token": "a2", "refresh_token": "r2" }).to_string());
        assert_eq!(refresh(&f, &reach(), "app_1", "r1").ok().unwrap().refresh.as_deref(), Some("r2"));
        assert_eq!(sent(&f), "grant_type=refresh_token&refresh_token=r1&client_id=app_1&resource=https%3A%2F%2Fapi.openai.com%2Fv1");
        assert!(matches!(refresh(&fake(400, r#"{"error":"invalid_grant"}"#), &reach(), "a", "r"), Err(No::Refused)));
        assert!(matches!(refresh(&fake(503, "r-secret"), &reach(), "a", "r-secret"), Err(No::Now(why)) if !why.contains("secret")));
        // the address named in the file is another host's
        let f = fake(200, r#"{"revocation_endpoint":"https://auth.openai.com.evil.example/revoke"}"#);
        assert!(!revoke(&f, &reach(), "a", "r") && f.sent.lock().unwrap().len() == 1);
        let f = fake(200, r#"{"revocation_endpoint":"https://auth.openai.com/revoke"}"#);
        assert!(revoke(&f, &reach(), "a", "r") && sent(&f) == "token=r&token_type_hint=refresh_token&client_id=a");
    }

    fn asked(f: &Fake, messages: Vec<Message>) -> (String, Result<Finish, Fail>) {
        let job = Job::Generate { messages, tools: vec![], limits: Limits { max_output: 10, temperature: Some(0.5), ..Default::default() }, slot: None };
        let mut text = String::new();
        let r = run(f, &reach(), "at", "gpt-x", &job, &mut |e| { if let Event::Text { text: t } = e { text.push_str(&t); } Flow::Go });
        (text, r.map(|(d, _)| d.finish))
    }

    #[test]
    fn an_answer_is_whole_only_when_it_is_said_to_be() {
        let hi = || vec![Message::text(Role::System, "be brief"), Message::text(Role::User, "hi")];
        let words = "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"Hel\"}\n\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"lo\"}\n\n";
        let f = fake(200, format!("{words}data: {{\"type\":\"response.completed\",\"response\":{{\"id\":\"r1\",\"usage\":{{\"input_tokens\":3,\"output_tokens\":2}}}}}}\n\n"));
        assert_eq!(asked(&f, hi()), ("Hello".into(), Ok(Finish::Stop)));
        let body: Value = serde_json::from_str(&sent(&f)).unwrap();
        assert_eq!(body, json!({ "model": "gpt-x", "store": false, "stream": true, "instructions": "be brief", "input": [{ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "hi" }] }] }));
        assert_eq!(asked(&fake(200, words), hi()), ("Hello".into(), Err(Fail::Said("ChatGPT's answer was cut short".into()))));
        let failed = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"server_error\"}}}\n";
        assert_eq!(asked(&fake(200, failed), hi()).1, Err(Fail::Said("ChatGPT failed to answer (server_error)".into())));
        let pic = Message { parts: vec![Part::Image { mime: "image/png".into(), data: "".into() }], ..Message::text(Role::User, "") };
        let f = fake(200, "");
        assert!(asked(&f, vec![pic]).1.is_err() && f.sent.lock().unwrap().is_empty());
    }

    #[test]
    fn a_used_up_plan_is_said_in_one_line() {
        let hi = || vec![Message::text(Role::User, "hi")];
        let said = |status, body: &str| asked(&fake(status, body), hi()).1.unwrap_err();
        assert_eq!(said(429, r#"{"error":{"code":"subscription_sharing_usage_limit_exceeded","message":"m"}}"#), Fail::Said("Your ChatGPT plan is used up for now".into()));
        assert_ne!(said(429, "{}"), said(429, r#"{"error":{"type":"subscription_sharing_usage_limit_exceeded"}}"#));
        for middle in [r#"{"type":"response.failed","response":{"error":{"code":"subscription_sharing_usage_limit_exceeded"}}}"#, r#"{"type":"error","code":"subscription_sharing_usage_limit_exceeded"}"#] {
            assert_eq!(said(200, &format!("data: {middle}\n")), Fail::Said("Your ChatGPT plan is used up for now".into()));
        }
        assert_eq!(said(403, ""), Fail::Said(ELSEWHERE.into()));
        assert_eq!(said(401, ""), Fail::Token);
    }

    #[test]
    fn the_models_shown_are_those_meant_for_a_list() {
        let f = fake(200, r#"{"models":[{"slug":"gpt-x","display_name":"GPT X","visibility":"list"},{"slug":"inner","visibility":"hide"},{"slug":"gpt-y","visibility":"list"}]}"#);
        assert_eq!(models(&f, &reach(), "at").unwrap(), [("gpt-x".into(), "GPT X".into()), ("gpt-y".into(), "gpt-y".into())]);
        assert_eq!(f.sent.lock().unwrap()[0].url, "https://api.openai.com/v1/models");
    }
}
