//! The OpenAI-compatible endpoint on the device (docs/design/ai.md, API):
//! `http://127.0.0.1:<port>/v1`, loopback only, for programs on this
//! computer. Each app has its own key (`ck-` and 32 random bytes in
//! base32), kept hashed, with a route limit, an optional daily cap and an
//! optional provider. The endpoint is a model endpoint and nothing more:
//! no Commonty data, no tools of ours. What a program sends is parsed into
//! the internal shape here, bounded, and nothing else of it passes on.
use crate::route::{Limit, Route};
use commonty_ai_runtime::backend::{Finish, Limits, Message, Part, Role, Tool, ToolCall, Usage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const PREFIX: &str = "ck-";
pub const MOST_BODY: usize = 32 * 1024 * 1024;
pub const MOST_MESSAGES: usize = 2048;
pub const MOST_TOOLS: usize = 128;
pub const MOST_OUTPUT: u32 = 128 * 1024;
/// the router's choice for the task
pub const AUTO: &str = "commonty-auto";

const B32: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in bytes {
        acc = (acc << 8) | u32::from(*b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(B32[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(B32[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// A new key: shown once, kept only as its hash
pub fn new_key() -> String {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).expect("the system's randomness");
    format!("{PREFIX}{}", base32(&b))
}

pub fn key_hash(key: &str) -> String {
    hex::encode(Sha256::digest(format!("commonty-ai-app-key:{key}").as_bytes()))
}

pub fn key_shape_ok(key: &str) -> bool {
    key.strip_prefix(PREFIX).is_some_and(|k| k.len() == 52 && k.bytes().all(|b| B32.contains(&b)))
}

/// An app's key as kept, sealed in the member's space (`ai/apps`)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppKey {
    pub id: String,
    pub name: String,
    pub hash: String,
    #[serde(default)]
    pub limit: Limit,
    /// allowance units a day, at most
    #[serde(default)]
    pub daily_cap: Option<u64>,
    pub made: u64,
    #[serde(default)]
    pub revoked: Option<u64>,
    /// last use on this device, and by which program
    #[serde(default)]
    pub last_used: Option<u64>,
    #[serde(default)]
    pub last_program: Option<String>,
}

/// The kept keys, merged across devices: a revoke anywhere wins
pub fn merge_keys(a: &[AppKey], b: &[AppKey]) -> Vec<AppKey> {
    let mut out: Vec<AppKey> = a.to_vec();
    for k in b {
        match out.iter_mut().find(|x| x.id == k.id) {
            Some(x) => {
                x.revoked = match (x.revoked, k.revoked) {
                    (Some(p), Some(q)) => Some(p.min(q)),
                    (p, q) => p.or(q),
                };
                if k.last_used > x.last_used {
                    x.last_used = k.last_used;
                    x.last_program.clone_from(&k.last_program);
                }
            }
            None => out.push(k.clone()),
        }
    }
    out
}

/// The key a request carries, found among the live ones
pub fn find<'a>(keys: &'a [AppKey], presented: &str) -> Option<&'a AppKey> {
    if !key_shape_ok(presented) {
        return None;
    }
    let h = key_hash(presented);
    keys.iter().find(|k| k.revoked.is_none() && constant_eq(k.hash.as_bytes(), h.as_bytes()))
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The `Host` a loopback request must carry: our own address and port, so
/// a web page that rebinds a name to 127.0.0.1 is refused
pub fn host_ok(host: &str, port: u16) -> bool {
    [format!("127.0.0.1:{port}"), format!("[::1]:{port}"), format!("localhost:{port}")].iter().any(|h| h.eq_ignore_ascii_case(host.trim()))
}

/// A request a browser would send on a page's behalf: refused, and never
/// answered with CORS headers
pub fn from_a_page(origin: Option<&str>, sec_fetch_site: Option<&str>) -> bool {
    origin.is_some() || sec_fetch_site.is_some_and(|s| s != "none")
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<Tool>,
    pub limits: Limits,
    pub stream: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bad(pub String);

fn bad(s: impl Into<String>) -> Bad {
    Bad(s.into())
}

fn text_of(v: &Value) -> Result<Vec<Part>, Bad> {
    match v {
        Value::Null => Ok(vec![]),
        Value::String(s) => Ok(vec![Part::Text { text: s.clone() }]),
        Value::Array(parts) => parts
            .iter()
            .map(|p| match p["type"].as_str() {
                Some("text") => Ok(Part::Text { text: p["text"].as_str().ok_or_else(|| bad("a text part with no text"))?.to_string() }),
                Some("image_url") => {
                    let url = p["image_url"]["url"].as_str().or_else(|| p["image_url"].as_str()).ok_or_else(|| bad("an image with no url"))?;
                    // pictures as data only: the device never fetches an address a program names
                    let rest = url.strip_prefix("data:").ok_or_else(|| bad("pictures are sent as data: URLs"))?;
                    let (mime, data) = rest.split_once(";base64,").ok_or_else(|| bad("a picture's data"))?;
                    if !["image/png", "image/jpeg", "image/webp", "image/gif"].contains(&mime) {
                        return Err(bad("pictures are PNG, JPEG, WebP or GIF"));
                    }
                    Ok(Part::Image { mime: mime.into(), data: data.into() })
                }
                _ => Err(bad("a content part this endpoint does not take")),
            })
            .collect(),
        _ => Err(bad("content is text or parts")),
    }
}

/// `POST /v1/chat/completions`, checked
pub fn parse_chat(body: &[u8]) -> Result<ChatRequest, Bad> {
    if body.len() > MOST_BODY {
        return Err(bad("the request is too large"));
    }
    let v: Value = serde_json::from_slice(body).map_err(|e| bad(format!("not JSON: {e}")))?;
    let model = v["model"].as_str().filter(|m| !m.is_empty() && m.len() <= 128).ok_or_else(|| bad("which model"))?.to_string();
    let msgs = v["messages"].as_array().filter(|m| !m.is_empty() && m.len() <= MOST_MESSAGES).ok_or_else(|| bad("messages"))?;
    let mut messages = vec![];
    for m in msgs {
        let role = match m["role"].as_str() {
            Some("system") | Some("developer") => Role::System,
            Some("user") => Role::User,
            Some("assistant") => Role::Assistant,
            Some("tool") => Role::Tool,
            _ => return Err(bad("a message's role")),
        };
        let mut tool_calls = vec![];
        for c in m["tool_calls"].as_array().into_iter().flatten().take(64) {
            tool_calls.push(ToolCall {
                id: c["id"].as_str().unwrap_or("").chars().take(128).collect(),
                name: c["function"]["name"].as_str().ok_or_else(|| bad("a tool call's name"))?.chars().take(128).collect(),
                arguments: c["function"]["arguments"].as_str().unwrap_or("{}").to_string(),
            });
        }
        messages.push(Message {
            role,
            parts: text_of(&m["content"])?,
            tool_calls,
            tool_call_id: m["tool_call_id"].as_str().map(|s| s.chars().take(128).collect()),
        });
    }
    let mut tools = vec![];
    for t in v["tools"].as_array().into_iter().flatten() {
        if tools.len() >= MOST_TOOLS {
            return Err(bad("too many tools"));
        }
        let f = &t["function"];
        let name = f["name"].as_str().filter(|n| !n.is_empty() && n.len() <= 64).ok_or_else(|| bad("a tool's name"))?;
        tools.push(Tool { name: name.into(), description: f["description"].as_str().unwrap_or("").chars().take(4096).collect(), parameters: f["parameters"].clone() });
    }
    let max = v["max_completion_tokens"].as_u64().or_else(|| v["max_tokens"].as_u64()).unwrap_or(4096).min(u64::from(MOST_OUTPUT)) as u32;
    let f = |k: &str| v[k].as_f64().map(|x| x as f32).filter(|x| x.is_finite());
    let limits = Limits { max_output: max.max(1), temperature: f("temperature"), top_p: f("top_p"), seed: v["seed"].as_u64(), level: None, search: false };
    Ok(ChatRequest { model, messages, tools, limits, stream: v["stream"].as_bool().unwrap_or(false) })
}

/// `POST /v1/embeddings`
pub fn parse_embeddings(body: &[u8]) -> Result<(String, Vec<String>), Bad> {
    if body.len() > MOST_BODY {
        return Err(bad("the request is too large"));
    }
    let v: Value = serde_json::from_slice(body).map_err(|e| bad(format!("not JSON: {e}")))?;
    let model = v["model"].as_str().unwrap_or(AUTO).to_string();
    let texts: Vec<String> = match &v["input"] {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) if a.len() <= 2048 => a.iter().map(|x| x.as_str().map(String::from).ok_or_else(|| bad("inputs are text"))).collect::<Result<_, _>>()?,
        _ => return Err(bad("input")),
    };
    Ok((model, texts))
}

fn finish_word(f: Finish) -> &'static str {
    match f {
        Finish::Length => "length",
        Finish::ToolCalls => "tool_calls",
        Finish::Stop | Finish::Stopped => "stop",
    }
}

/// One streamed chunk
pub fn chunk(id: &str, model: &str, created: u64, text: Option<&str>, call: Option<(usize, &ToolCall)>, finish: Option<Finish>) -> String {
    let mut delta = json!({});
    if let Some(t) = text {
        delta["content"] = json!(t);
    }
    if let Some((i, c)) = call {
        delta["tool_calls"] = json!([{ "index": i, "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments } }]);
    }
    let v = json!({ "id": id, "object": "chat.completion.chunk", "created": created, "model": model,
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish.map(finish_word) }] });
    format!("data: {v}\n\n")
}

/// The end of a stream: usage, Commonty's provenance, `[DONE]`
pub fn stream_end(id: &str, model: &str, created: u64, usage: Usage, provenance: &Value) -> String {
    let v = json!({ "id": id, "object": "chat.completion.chunk", "created": created, "model": model, "choices": [],
        "usage": { "prompt_tokens": usage.prompt, "completion_tokens": usage.output, "total_tokens": usage.prompt + usage.output },
        "commonty": { "provenance": provenance } });
    format!("data: {v}\n\ndata: [DONE]\n\n")
}

/// A whole answer, not streamed
#[allow(clippy::too_many_arguments)]
pub fn completion(id: &str, model: &str, created: u64, text: &str, calls: &[ToolCall], finish: Finish, usage: Usage, provenance: &Value) -> Value {
    let mut message = json!({ "role": "assistant", "content": text });
    if !calls.is_empty() {
        message["tool_calls"] = calls.iter().map(|c| json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments } })).collect();
    }
    json!({ "id": id, "object": "chat.completion", "created": created, "model": model,
        "choices": [{ "index": 0, "message": message, "finish_reason": finish_word(finish) }],
        "usage": { "prompt_tokens": usage.prompt, "completion_tokens": usage.output, "total_tokens": usage.prompt + usage.output },
        "commonty": { "provenance": provenance } })
}

pub fn error(status: u16, message: &str) -> (u16, Value) {
    let kind = match status {
        401 => "invalid_api_key",
        403 => "permission_denied",
        404 => "not_found",
        429 => "rate_limit_exceeded",
        _ => "invalid_request_error",
    };
    (status, json!({ "error": { "message": message, "type": kind } }))
}

/// `GET /v1/models`: the router's choice, the model list's ids the routes
/// offer, and the provider's models when the key names one
pub fn models(ids: &[String]) -> Value {
    let mut all = vec![AUTO.to_string()];
    all.extend(ids.iter().cloned());
    json!({ "object": "list", "data": all.iter().map(|id| json!({ "id": id, "object": "model", "owned_by": "commonty" })).collect::<Vec<_>>() })
}

/// What a key's limit lets through: never wider than the account's routes
pub fn key_routes(k: &AppKey) -> Option<Vec<Route>> {
    k.limit.routes.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_long_random_kept_hashed_and_revocable() {
        let k = new_key();
        assert!(key_shape_ok(&k) && k.len() == 55);
        assert_ne!(k, new_key());
        let kept = vec![AppKey { id: "a".into(), name: "editor".into(), hash: key_hash(&k), limit: Limit::default(), daily_cap: None, made: 1, revoked: None, last_used: None, last_program: None }];
        assert!(!serde_json::to_string(&kept).unwrap().contains(&k[3..]));
        assert_eq!(find(&kept, &k).unwrap().id, "a");
        assert!(find(&kept, &new_key()).is_none());
        assert!(find(&kept, "ck-short").is_none());
        let mut revoked = kept.clone();
        revoked[0].revoked = Some(5);
        // revoking on one device wins at the next sync on every other
        let merged = merge_keys(&kept, &revoked);
        assert!(find(&merged, &k).is_none());
        assert!(find(&merge_keys(&revoked, &kept), &k).is_none());
    }

    #[test]
    fn a_rebinding_page_and_a_browser_are_refused() {
        assert!(host_ok("127.0.0.1:4141", 4141) && host_ok("localhost:4141", 4141) && host_ok("[::1]:4141", 4141));
        assert!(!host_ok("evil.example:4141", 4141) && !host_ok("127.0.0.1:80", 4141) && !host_ok("", 4141));
        assert!(from_a_page(Some("https://evil.example"), None));
        assert!(from_a_page(None, Some("cross-site")));
        assert!(!from_a_page(None, Some("none")) && !from_a_page(None, None));
    }

    #[test]
    fn a_chat_request_is_parsed_and_bounded() {
        let body = br#"{"model":"commonty-auto","stream":true,"max_tokens":999999,
          "messages":[{"role":"developer","content":"be brief"},
                      {"role":"user","content":[{"type":"text","text":"what is this"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}}]},
                      {"role":"assistant","content":null,"tool_calls":[{"id":"c1","type":"function","function":{"name":"f","arguments":"{}"}}]},
                      {"role":"tool","tool_call_id":"c1","content":"42"}],
          "tools":[{"type":"function","function":{"name":"f","parameters":{"type":"object"}}}]}"#;
        let r = parse_chat(body).unwrap();
        assert_eq!(r.messages.len(), 4);
        assert_eq!(r.messages[0].role, Role::System);
        assert!(r.messages[1].has_images());
        assert_eq!(r.limits.max_output, MOST_OUTPUT);
        assert!(r.stream && r.tools.len() == 1);
        for bad in [
            &br#"{"messages":[{"role":"user","content":"x"}]}"#[..],
            br#"{"model":"m","messages":[]}"#,
            br#"{"model":"m","messages":[{"role":"root","content":"x"}]}"#,
            br#"{"model":"m","messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"https://evil.example/x.png"}}]}]}"#,
            b"not json",
        ] {
            assert!(parse_chat(bad).is_err());
        }
    }

    #[test]
    fn answers_carry_provenance_in_an_extra_field() {
        let p = json!({ "route": "own" });
        let c = completion("id", "m", 1, "hi", &[], Finish::Stop, Usage { prompt: 1, output: 2 }, &p);
        assert_eq!(c["commonty"]["provenance"]["route"], "own");
        assert_eq!(c["usage"]["total_tokens"], 3);
        let s = chunk("id", "m", 1, Some("x"), None, None);
        assert!(s.starts_with("data: {") && s.ends_with("\n\n"));
        assert!(stream_end("id", "m", 1, Usage::default(), &p).ends_with("data: [DONE]\n\n"));
        assert_eq!(error(401, "no").0, 401);
    }

    #[test]
    fn base32_round_numbers() {
        assert_eq!(base32(b""), "");
        assert_eq!(base32(b"f"), "my");
        assert_eq!(base32(b"foobar"), "mzxw6ytboi");
    }
}
