//! Providers with the member's own key (docs/design/ai.md, Providers).
//! David (answer 6): inclusive. A provider is a row of data: its API's
//! shape, its base address and how the key is sent. Two shapes are
//! written: Anthropic's Messages and OpenAI's Chat Completions (every other
//! row). The key goes only to the provider's own host over HTTPS, in a
//! header, never in an address; the HTTP client the app gives (`Http`)
//! follows no redirects; and no error text, provenance or record carries it.
use commonty_ai_runtime::backend::{Done, Event, Finish, Flow, Job, Level, Message, Part, Role, Tool, ToolCall, Usage};
use crate::{oai, search};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::BufRead;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    Anthropic,
    OpenAi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    XApiKey,
    Bearer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub shape: Shape,
    /// without a trailing slash; empty for "any other", whose base the member types
    pub base: &'static str,
    pub auth: Auth,
    /// the provider's own site where a key is made; empty for "any other"
    pub keys_at: &'static str,
}

const fn oa(id: &'static str, name: &'static str, base: &'static str, keys_at: &'static str) -> Provider {
    Provider { id, name, shape: Shape::OpenAi, base, auth: Auth::Bearer, keys_at }
}

pub const PROVIDERS: &[Provider] = &[
    Provider { id: "anthropic", name: "Anthropic", shape: Shape::Anthropic, base: "https://api.anthropic.com/v1", auth: Auth::XApiKey, keys_at: "platform.claude.com" },
    oa("openai", "OpenAI", "https://api.openai.com/v1", "platform.openai.com"),
    oa("gemini", "Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "aistudio.google.com"),
    oa("deepseek", "DeepSeek", "https://api.deepseek.com/v1", "platform.deepseek.com"),
    oa("zai", "Z.ai (GLM)", "https://api.z.ai/api/paas/v4", "z.ai"),
    oa("mistral", "Mistral", "https://api.mistral.ai/v1", "console.mistral.ai"),
    oa("xai", "xAI", "https://api.x.ai/v1", "console.x.ai"),
    oa("openrouter", "OpenRouter", "https://openrouter.ai/api/v1", "openrouter.ai"),
    oa("groq", "Groq", "https://api.groq.com/openai/v1", "console.groq.com"),
    oa("together", "Together", "https://api.together.xyz/v1", "api.together.ai"),
    oa("fireworks", "Fireworks", "https://api.fireworks.ai/inference/v1", "app.fireworks.ai"),
    oa("cerebras", "Cerebras", "https://api.cerebras.ai/v1", "cloud.cerebras.ai"),
    oa("perplexity", "Perplexity", "https://api.perplexity.ai", "perplexity.ai"),
    oa("moonshot", "Moonshot (Kimi)", "https://api.moonshot.ai/v1", "platform.moonshot.ai"),
    oa("qwen", "Qwen (Alibaba Cloud)", "https://dashscope-intl.aliyuncs.com/compatible-mode/v1", "modelstudio.console.alibabacloud.com"),
    oa("custom", "OpenAI-compatible", "", ""),
];

pub fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

/// How `levels` are said to OpenAI's Responses, which a search is asked of
fn levels_searching(provider: &str, model: &str, level: Level) -> Vec<Value> {
    match (provider, level) {
        // the least is not taken with a search by every model
        ("openai", Level::Quick) => vec![json!({ "reasoning": { "effort": "low" } })],
        ("openai", Level::Thorough) => vec![json!({ "reasoning": { "effort": "high" } })],
        _ => levels(provider, model, level),
    }
}

/// Whether a chat at `p` can be Quick or Thorough: the person's own server is asked as it is
pub fn has_levels(p: &Provider) -> bool {
    !levels(p.id, "", Level::Quick).is_empty()
}

/// What asks `model` to think little or much, as each provider's own documentation or client library had it on
/// 2026-12-27: the first is tried first, and what a model refuses gives way to the next, and at last to nothing.
/// Without it a model thinks as much as its maker chose: Gemini Helium's own is high
fn levels(provider: &str, model: &str, level: Level) -> Vec<Value> {
    let effort = |all: &[&str]| all.iter().map(|e| json!({ "reasoning_effort": e })).collect::<Vec<_>>();
    match (provider, level) {
        ("custom", _) => vec![],
        // the newer ones always think, and choose how much by the effort
        ("anthropic", Level::Quick) => vec![json!({ "output_config": { "effort": "low" } })],
        ("anthropic", Level::Thorough) => vec![json!({ "output_config": { "effort": "high" }, "thinking": { "type": "adaptive" } }), json!({ "output_config": { "effort": "high" } })],
        ("zai", l) => vec![json!({ "thinking": { "type": if l == Level::Quick { "disabled" } else { "enabled" } } })],
        // K3 always thinks and takes an effort; K2 is switched
        ("moonshot", l) if !model.starts_with("kimi-k3") => vec![json!({ "thinking": { "type": if l == Level::Quick { "disabled" } else { "enabled" } } })],
        ("qwen", l) => vec![json!({ "enable_thinking": l == Level::Thorough })],
        (_, Level::Thorough) => effort(&["high"]),
        ("moonshot", _) => effort(&["low"]),
        ("gemini" | "perplexity", _) => effort(&["minimal", "low"]),
        ("together", _) => vec![json!({ "reasoning": { "enabled": false } }), json!({ "reasoning_effort": "low" })],
        _ => effort(&["none", "low"]),
    }
}

type Took = HashMap<(String, String, Level), usize>;

/// Which of its `levels` a model took, so that it is asked once only: by provider, model and level
static TOOK: Mutex<Option<Took>> = Mutex::new(None);

/// Anthropic's API version, sent with every request
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
/// How often one answer may pause and go on
const MOST_TURNS: usize = 4;
/// Error text kept from a provider's answer
const MOST_ERROR: usize = 2000;

/// A member's key. What `ai/keys` keeps of it has its secret sealed (app/ai, keys.rs)
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Key {
    pub id: String,
    pub provider: String,
    pub name: String,
    pub secret: String,
    /// "any other": the base the member typed
    #[serde(default)]
    pub base: Option<String>,
    /// when it was removed: a removal is kept as a mark with no secret, so
    /// another device's older copy cannot bring the key back
    #[serde(default)]
    pub removed: Option<u64>,
    pub added: u64,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Key({}, {}, …{})", self.id, self.provider, self.last4())
    }
}

impl Key {
    pub fn last4(&self) -> String {
        let n = self.secret.chars().count();
        self.secret.chars().skip(n.saturating_sub(4)).collect()
    }

    /// The key as the window may see it
    pub fn view(&self) -> Value {
        let p = provider(&self.provider);
        json!({ "id": self.id, "provider": self.provider, "providerName": p.map_or("", |p| p.name), "name": self.name, "last4": self.last4(), "base": self.base, "added": self.added })
    }
}

/// A base address: HTTPS, or HTTP to a loopback or private address the
/// member typed (their own server); no user info, query or fragment
pub fn base_ok(url: &str) -> Result<(String, bool), String> {
    let url = url.trim().trim_end_matches('/');
    let (scheme, rest) = url.split_once("://").ok_or("an address starts with https://")?;
    if url.len() > 512 || rest.contains('@') || rest.contains('?') || rest.contains('#') || rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("not an address a key can go to".into());
    }
    let host = rest.split('/').next().unwrap_or("");
    let hostname = if let Some(h) = host.strip_prefix('[') {
        h.split(']').next().unwrap_or("").to_string()
    } else {
        host.rsplit_once(':').map_or(host, |(h, _)| h).to_ascii_lowercase()
    };
    if hostname.is_empty() {
        return Err("no host".into());
    }
    match scheme {
        "https" => Ok((url.to_string(), false)),
        "http" if private_host(&hostname) => Ok((url.to_string(), true)),
        "http" => Err("a key goes only over HTTPS, or plain HTTP to this computer or the home network".into()),
        _ => Err("an address starts with https://".into()),
    }
}

fn private_host(h: &str) -> bool {
    if h == "localhost" {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local(),
            std::net::IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80,
        };
    }
    false
}

/// An HTTP request the app's client sends as it is: no redirects followed
#[derive(Clone, PartialEq)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.method, self.url)
    }
}

/// The app's HTTPS client: sends the request, returns the status and the
/// body to read as it streams. Never follows a redirect
pub trait Http: Send + Sync {
    fn send(&self, r: &Request) -> Result<(u16, Box<dyn BufRead + Send>), String>;
}

fn base_of(key: &Key) -> Result<String, String> {
    let p = provider(&key.provider).ok_or("not a provider Commonty knows")?;
    if p.base.is_empty() {
        Ok(base_ok(key.base.as_deref().ok_or("this key has no address")?)?.0)
    } else {
        Ok(p.base.to_string())
    }
}

fn headers(p: &Provider, key: &Key) -> Vec<(String, String)> {
    let mut h = vec![("content-type".to_string(), "application/json".to_string())];
    match p.auth {
        Auth::XApiKey => h.push(("x-api-key".into(), key.secret.clone())),
        Auth::Bearer if !key.secret.is_empty() => h.push(("authorization".into(), format!("Bearer {}", key.secret))),
        Auth::Bearer => {}
    }
    if p.shape == Shape::Anthropic {
        h.push(("anthropic-version".into(), ANTHROPIC_VERSION.into()));
    }
    h
}

/// The provider's model list, to check a key and fill the picker
pub fn models_request(key: &Key) -> Result<Request, String> {
    let p = provider(&key.provider).ok_or("not a provider")?;
    Ok(Request { method: "GET", url: format!("{}/models", base_of(key)?), headers: headers(p, key), body: None })
}

/// Whether a model by this name answers a chat: a provider lists its models for pictures, sound,
/// search and moderation among them
fn chats(id: &str) -> bool {
    !["embed", "whisper", "tts", "dall-e", "moderation", "babbage", "davinci", "-image", "imagen", "veo-", "sora", "transcribe", "realtime", "-audio", "rerank", "instruct-0914", "-aqa"].iter().any(|w| id.contains(w))
}

/// The models a provider lists for a chat, the newest first
pub fn parse_models(body: &[u8]) -> Vec<String> {
    let v: Value = serde_json::from_slice(body).unwrap_or_default();
    // when it came out: OpenAI's shape says seconds, Anthropic's a date. One without stays where the provider put it
    let came = |m: &Value| (m["created"].as_u64().unwrap_or(0), m["created_at"].as_str().unwrap_or("").to_string());
    let mut all: Vec<&Value> = v["data"].as_array().into_iter().flatten().take(1000).collect();
    all.sort_by_key(|m| std::cmp::Reverse(came(m)));
    let mut out: Vec<String> = vec![];
    for id in all.into_iter().filter_map(|m| m["id"].as_str()).filter(|id| id.len() <= 128 && chats(id)) {
        if !out.iter().any(|had| had == id) {
            out.push(id.into());
        }
    }
    // the first is what a new chat uses: one every chat can use, not one with an API of its own
    out.sort_by_key(|id| ["-pro", "codex", "deep-research", "computer-use", "preview"].iter().any(|w| id.contains(w)));
    out
}

/// Anthropic's Messages body: the system text apart, tool answers as
/// `tool_result` blocks in a user turn, pictures as base64 blocks
pub fn anthropic_body(model: &str, messages: &[Message], tools: &[Tool], max_tokens: u32) -> Value {
    let mut system = vec![];
    let mut out: Vec<Value> = vec![];
    for m in messages {
        let blocks: Vec<Value> = match m.role {
            Role::System => {
                system.push(m.joined());
                continue;
            }
            Role::Tool => vec![json!({ "type": "tool_result", "tool_use_id": m.tool_call_id.clone().unwrap_or_default(), "content": m.joined() })],
            _ => {
                let mut b: Vec<Value> = m
                    .parts
                    .iter()
                    .filter_map(|p| match p {
                        Part::Text { text } if !text.is_empty() => Some(json!({ "type": "text", "text": text })),
                        Part::Text { .. } => None,
                        Part::Image { mime, data } => Some(json!({ "type": "image", "source": { "type": "base64", "media_type": mime, "data": data } })),
                    })
                    .collect();
                for c in &m.tool_calls {
                    let input: Value = serde_json::from_str(&c.arguments).unwrap_or_else(|_| json!({}));
                    b.push(json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": input }));
                }
                b
            }
        };
        let role = if m.role == Role::Assistant { "assistant" } else { "user" };
        // turns of one role together, as the API takes them
        match out.last_mut() {
            Some(last) if last["role"] == role => {
                if let Some(a) = last["content"].as_array_mut() {
                    a.extend(blocks);
                }
            }
            _ => out.push(json!({ "role": role, "content": blocks })),
        }
    }
    let mut o = Map::new();
    o.insert("model".into(), json!(model));
    o.insert("max_tokens".into(), json!(max_tokens));
    o.insert("stream".into(), json!(true));
    o.insert("messages".into(), Value::Array(out));
    if !system.is_empty() {
        o.insert("system".into(), json!(system.join("\n\n")));
    }
    if !tools.is_empty() {
        o.insert(
            "tools".into(),
            tools.iter().map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.parameters })).collect(),
        );
    }
    Value::Object(o)
}

/// Anthropic's streamed events into ours
#[derive(Default)]
pub struct AnthropicStream {
    blocks: Vec<(String, String, String, bool)>,
    pub usage: Usage,
    pub finish: Option<Finish>,
    pub done: bool,
    pub id: Option<String>,
    cited: search::Cited,
    /// kept where it may pause to be sent back (a search)
    whole: Option<search::Whole>,
    paused: bool,
    /// the words of the turns before
    before: u32,
}

impl AnthropicStream {
    pub fn line(&mut self, line: &str) -> Result<Vec<Event>, String> {
        if line.len() > oai::MOST_LINE {
            return Err("a streamed line too long".into());
        }
        let Some(data) = line.strip_prefix("data:") else { return Ok(vec![]) };
        let v: Value = serde_json::from_str(data.trim()).map_err(|e| format!("a streamed answer that is not JSON: {e}"))?;
        if let Some(w) = &mut self.whole {
            w.see(&v, line.len())?;
        }
        let mut out = vec![];
        match v["type"].as_str().unwrap_or("") {
            "message_start" => {
                self.id = v["message"]["id"].as_str().map(|s| s.chars().take(128).collect());
                // one that paused and goes on is one answer
                self.usage.prompt += v["message"]["usage"]["input_tokens"].as_u64().unwrap_or(0) as u32;
                self.before = self.usage.output;
            }
            "content_block_start" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                if i >= oai::MOST_TOOL_CALLS * 4 {
                    return Err("too many blocks".into());
                }
                while self.blocks.len() <= i {
                    self.blocks.push(Default::default());
                }
                let b = &v["content_block"];
                if b["type"] == "tool_use" {
                    self.blocks[i] = (b["id"].as_str().unwrap_or("").chars().take(128).collect(), b["name"].as_str().unwrap_or("").chars().take(256).collect(), String::new(), true);
                } else if b["type"] == "thinking" || b["type"] == "redacted_thinking" {
                    out.push(Event::Thinking);
                } else if b["type"] == "server_tool_use" {
                    out.push(Event::Searching);
                } else if let Some(t) = b["text"].as_str().filter(|t| !t.is_empty()) {
                    out.push(Event::Text { text: t.into() });
                }
            }
            "content_block_delta" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                let d = &v["delta"];
                match d["type"].as_str().unwrap_or("") {
                    "text_delta" => {
                        if let Some(t) = d["text"].as_str() {
                            out.push(Event::Text { text: t.into() });
                        }
                    }
                    "citations_delta" => out.extend(self.cited.add(&d["citation"])),
                    "input_json_delta" => {
                        let b = self.blocks.get_mut(i).ok_or("a delta for no block")?;
                        b.2.push_str(d["partial_json"].as_str().unwrap_or(""));
                        if b.2.len() > oai::MOST_LINE {
                            return Err("a tool call too long".into());
                        }
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                out.extend(self.cited.end());
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                if let Some(b) = self.blocks.get_mut(i).filter(|b| b.3) {
                    b.3 = false;
                    let args = if b.2.is_empty() { "{}".to_string() } else { std::mem::take(&mut b.2) };
                    out.push(Event::ToolCall { call: ToolCall { id: b.0.clone(), name: b.1.clone(), arguments: args } });
                }
            }
            "message_delta" => {
                if let Some(n) = v["usage"]["output_tokens"].as_u64() {
                    self.usage.output = self.before + n as u32;
                }
                self.paused = v["delta"]["stop_reason"] == "pause_turn";
                self.finish = v["delta"]["stop_reason"].as_str().map(|r| match r {
                    "max_tokens" => Finish::Length,
                    "tool_use" => Finish::ToolCalls,
                    _ => Finish::Stop,
                });
            }
            "message_stop" => self.done = true,
            "error" => return Err(v["error"]["message"].as_str().unwrap_or("the provider failed").into()),
            _ => {}
        }
        Ok(out)
    }
}

/// The request for a chat job, with `also` in it (`levels`); `went`: the turns that paused
fn chat_request(key: &Key, model: &str, job: &Job, also: Option<&Value>, went: &[Value]) -> Result<Request, String> {
    let p = provider(&key.provider).ok_or("not a provider")?;
    let Job::Generate { messages, tools, limits, .. } = job else { return Err("providers run chats here".into()) };
    let base = base_of(key)?;
    let (url, mut body) = match p.shape {
        Shape::Anthropic => {
            let mut body = anthropic_body(model, messages, tools, limits.max_output);
            if limits.search {
                search::anthropic(&mut body);
            }
            body["messages"].as_array_mut().into_iter().for_each(|m| m.extend_from_slice(went));
            (format!("{base}/messages"), body)
        }
        Shape::OpenAi if limits.search && search::has(p.id) => (format!("{base}/responses"), search::responses_body(model, messages, limits)?),
        Shape::OpenAi => {
            // the Anthropic API takes no sampling settings; others do, and nothing here sets them
            let mut l = *limits;
            l.temperature = None;
            l.top_p = None;
            let mut body = oai::request(model, messages, tools, &l);
            // OpenAI's models that think refuse the older name
            if let Some(most) = body.as_object_mut().filter(|_| p.id == "openai").and_then(|b| b.remove("max_tokens")) {
                body["max_completion_tokens"] = most;
            }
            (format!("{base}/chat/completions"), body)
        }
    };
    for (k, v) in also.and_then(Value::as_object).into_iter().flatten() {
        body[k] = v.clone();
    }
    Ok(Request { method: "POST", url, headers: headers(p, key), body: Some(serde_json::to_vec(&body).map_err(|e| e.to_string())?) })
}

/// Text from the provider, with the key taken out wherever it shows, and only
/// then cut: a key across the cut would leave its beginning
pub fn scrub(text: &str, key: &Key) -> String {
    let cut = |t: &str| t.chars().take(MOST_ERROR).collect();
    if key.secret.len() >= 4 { cut(&text.replace(&key.secret, "[key]")) } else { cut(text) }
}

fn refusal(status: u16, body: &str, key: &Key) -> String {
    let name = provider(&key.provider).filter(|p| !p.base.is_empty()).map_or("The provider", |p| p.name);
    let said = serde_json::from_str::<Value>(body)
        .ok()
        // Gemini's comes in a list
        .map(|v| if v.is_array() { v[0].clone() } else { v })
        .and_then(|v| v["error"]["message"].as_str().map(String::from).or_else(|| v["message"].as_str().map(String::from)))
        .unwrap_or_default();
    let said = scrub(&said, key);
    match status {
        401 | 403 => format!("The provider refused the key{}", if said.is_empty() { String::new() } else { format!(": {said}") }),
        429 => format!("{name} takes no more from this key right now: too many requests, or its quota is used up"),
        503 | 529 => format!("{name} is overloaded right now"),
        300..=399 => "The provider answered with a redirect, which a key is never sent to".into(),
        _ => format!("The provider answered {status}{}", if said.is_empty() { String::new() } else { format!(": {said}") }),
    }
}

/// Runs a chat job at a provider; the answer's request id comes back with it
pub fn run(http: &dyn Http, key: &Key, model: &str, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Option<String>), String> {
    let p = provider(&key.provider).ok_or("not a provider")?;
    let (level, searches) = match job {
        Job::Generate { limits, .. } => (limits.level, limits.search && search::has(p.id)),
        _ => (None, false),
    };
    let of = level.map(|l| (format!("{}{}", p.id, if searches { " searching" } else { "" }), model.to_string(), l));
    let ways = level.map(|l| if searches { levels_searching(p.id, model, l) } else { levels(p.id, model, l) }).unwrap_or_default();
    let took = || TOOK.lock().unwrap_or_else(|e| e.into_inner());
    let first = of.as_ref().and_then(|of| took().as_ref()?.get(of).copied()).unwrap_or(0);
    let mut way = first;
    let mut went: Vec<Value> = vec![];
    let mut a = AnthropicStream::default();
    let mut o = oai::Stream::default();
    let mut r = search::Responses::default();
    loop {
        a.whole = (searches && p.shape == Shape::Anthropic).then(Default::default);
        let (status, mut body) = loop {
            let (status, body) = http.send(&chat_request(key, model, job, ways.get(way), &went)?).map_err(|e| scrub(&e, key))?;
            // it may be the level it does not take: asked with the next, and without one at last
            if matches!(status, 400 | 422) && way < ways.len() {
                way += 1;
                continue;
            }
            break (status, body);
        };
        if let Some(of) = of.as_ref().filter(|_| status == 200 && way != first) {
            took().get_or_insert_default().insert(of.clone(), way);
        }
        if status != 200 {
            let mut text = String::new();
            let _ = body.take(64 * 1024).read_to_string(&mut text);
            return Err(refusal(status, &text, key));
        }
        let mut line = String::new();
        loop {
            line.clear();
            match body.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) => return Err(scrub(&e.to_string(), key)),
            }
            let l = line.trim_end();
            let events = match p.shape {
                Shape::Anthropic => a.line(l),
                Shape::OpenAi if searches => r.line(l),
                Shape::OpenAi => o.line(l),
            }
            .map_err(|e| scrub(&e, key))?;
            for e in events {
                if out(e) == Flow::Stop {
                    let (usage, id) = match p.shape {
                        Shape::Anthropic => (a.usage, a.id),
                        Shape::OpenAi if searches => (r.usage, r.id),
                        Shape::OpenAi => (o.usage, o.id),
                    };
                    return Ok((Done { usage, finish: Finish::Stopped }, id));
                }
            }
            if a.done || o.done || r.done {
                break;
            }
        }
        // a long search pauses: sent back as it is, it goes on
        match a.whole.take().filter(|_| a.paused && went.len() < MOST_TURNS) {
            Some(w) => went.push(w.message()),
            None => break,
        }
        (a.done, a.paused) = (false, false);
        a.blocks.clear();
    }
    let (usage, finish, id) = match p.shape {
        Shape::Anthropic => (a.usage, a.finish, a.id),
        Shape::OpenAi if searches => (r.usage, r.finish, r.id),
        Shape::OpenAi => (o.usage, o.finish, o.id),
    };
    Ok((Done { usage, finish: finish.unwrap_or(Finish::Stop) }, id))
}

use std::io::Read;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use commonty_ai_runtime::backend::Limits;
    use std::sync::Mutex;

    pub struct Fake {
        pub status: u16,
        pub body: String,
        pub sent: Mutex<Vec<Request>>,
    }

    impl Http for Fake {
        fn send(&self, r: &Request) -> Result<(u16, Box<dyn BufRead + Send>), String> {
            self.sent.lock().unwrap().push(r.clone());
            Ok((self.status, Box::new(std::io::Cursor::new(self.body.clone().into_bytes()))))
        }
    }

    pub fn key(provider: &str) -> Key {
        Key { id: "k1".into(), provider: provider.into(), name: "mine".into(), secret: "not-a-real-key-0123456789".into(), base: None, removed: None, added: 1 }
    }

    fn job() -> Job {
        Job::Generate {
            messages: vec![Message::text(Role::System, "be brief"), Message::text(Role::User, "hi")],
            tools: vec![],
            limits: Limits { max_output: 100, temperature: Some(0.5), ..Default::default() },
            slot: None,
            shape: None,
            start: false,
        }
    }

    #[test]
    fn every_provider_row_is_https_and_unique() {
        let mut ids = std::collections::BTreeSet::new();
        for p in PROVIDERS {
            assert!(ids.insert(p.id));
            assert!(p.base.is_empty() || (p.base.starts_with("https://") && !p.base.ends_with('/')), "{}", p.id);
        }
        assert!(provider("anthropic").is_some() && provider("zai").is_some() && provider("gemini").is_some());
    }

    #[test]
    fn anthropic_gets_its_shape_its_header_and_the_key_only_in_a_header() {
        let k = key("anthropic");
        let r = chat_request(&k, "claude-opus-5-5", &job(), None, &[]).unwrap();
        assert_eq!(r.url, "https://api.anthropic.com/v1/messages");
        assert!(!r.url.contains(&k.secret));
        assert!(r.headers.contains(&("x-api-key".into(), k.secret.clone())));
        assert!(r.headers.contains(&("anthropic-version".into(), ANTHROPIC_VERSION.into())));
        let b: Value = serde_json::from_slice(r.body.as_ref().unwrap()).unwrap();
        assert_eq!(b["system"], "be brief");
        assert_eq!(b["messages"][0]["role"], "user");
        assert!(b.get("temperature").is_none());
    }

    #[test]
    fn openai_compatible_rows_get_bearer_and_their_base() {
        let r = chat_request(&key("zai"), "glm-5", &job(), None, &[]).unwrap();
        assert_eq!(r.url, "https://api.z.ai/api/paas/v4/chat/completions");
        assert!(r.headers.iter().any(|(k, v)| k == "authorization" && v.starts_with("Bearer ")));
        let mut c = key("custom");
        assert!(chat_request(&c, "m", &job(), None, &[]).is_err());
        c.base = Some("http://192.168.1.20:8080/v1/".into());
        assert_eq!(chat_request(&c, "m", &job(), None, &[]).unwrap().url, "http://192.168.1.20:8080/v1/chat/completions");
    }

    #[test]
    fn a_base_address_must_be_https_or_this_computer_or_the_home_network() {
        assert!(base_ok("https://api.example.com/v1").is_ok());
        assert!(base_ok("http://127.0.0.1:11434/v1").unwrap().1);
        assert!(base_ok("http://[::1]:8080").is_ok());
        assert!(base_ok("http://10.0.0.5/v1").is_ok());
        for bad in ["http://api.example.com/v1", "ftp://x", "https://u:p@x.com", "https://x.com/?k=1", "https://", "api.example.com", "http://8.8.8.8/"] {
            assert!(base_ok(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_anthropic_stream_gives_text_tool_calls_usage_and_its_id() {
        let body = [
            r#"event: message_start"#,
            r#"data: {"type":"message_start","message":{"id":"msg_1","usage":{"input_tokens":12}}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello"}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"web_search"}}"#,
            r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"query\":"}}"#,
            r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"rust\"}"}}"#,
            r#"data: {"type":"content_block_stop","index":1}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":9}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]
        .join("\n");
        let f = Fake { status: 200, body, sent: Mutex::new(vec![]) };
        let mut ev = vec![];
        let (done, id) = run(&f, &key("anthropic"), "claude-opus-5-5", &job(), &mut |e| {
            ev.push(e);
            Flow::Go
        })
        .unwrap();
        assert_eq!(ev[0], Event::Text { text: "Hello".into() });
        assert_eq!(ev[1], Event::ToolCall { call: ToolCall { id: "t1".into(), name: "web_search".into(), arguments: "{\"query\":\"rust\"}".into() } });
        assert_eq!(done.usage, Usage { prompt: 12, output: 9 });
        assert_eq!((done.finish, id.as_deref()), (Finish::ToolCalls, Some("msg_1")));
    }

    #[test]
    fn a_refused_key_or_a_redirect_never_shows_the_key() {
        let k = key("openai");
        let f = Fake { status: 401, body: format!(r#"{{"error":{{"message":"bad key {}"}}}}"#, k.secret), sent: Mutex::new(vec![]) };
        let e = run(&f, &k, "gpt", &job(), &mut |_| Flow::Go).unwrap_err();
        assert!(e.contains("refused the key") && !e.contains(&k.secret), "{e}");
        let f = Fake { status: 302, body: String::new(), sent: Mutex::new(vec![]) };
        let e = run(&f, &k, "gpt", &job(), &mut |_| Flow::Go).unwrap_err();
        assert!(e.contains("redirect"));
        assert!(!format!("{k:?}").contains(&k.secret));
        assert!(!k.view().to_string().contains(&k.secret));
    }

    #[test]
    fn a_key_across_the_cut_of_an_error_leaves_nothing_of_it() {
        for shape in ["anthropic", "openai"] {
            let k = key(shape);
            for before in (0..2100).step_by(5) {
                let said = json!({ "error": { "message": format!("{}{}", "x".repeat(before), k.secret) } });
                for (status, body) in [(200, format!("data: {}\n\n", json!({ "type": "error", "error": said["error"] }))), (400, said.to_string())] {
                    let f = Fake { status, body, sent: Mutex::new(vec![]) };
                    let e = run(&f, &k, "m", &job(), &mut |_| Flow::Go).unwrap_err();
                    assert!(!e.contains(&k.secret[..4]) && e.chars().count() <= MOST_ERROR + 40, "{shape} {status} {before}: {}", &e[e.len().saturating_sub(40)..]);
                }
            }
        }
    }

    /// Answers one body after another
    struct Turns(Mutex<Vec<String>>, Mutex<Vec<(String, Value)>>);

    impl Http for Turns {
        fn send(&self, r: &Request) -> Result<(u16, Box<dyn BufRead + Send>), String> {
            self.1.lock().unwrap().push((r.url.clone(), serde_json::from_slice(r.body.as_ref().unwrap()).unwrap()));
            Ok((200, Box::new(std::io::Cursor::new(self.0.lock().unwrap().remove(0).into_bytes()))))
        }
    }

    #[test]
    fn a_search_that_pauses_goes_on_from_what_it_found_and_cites_each_page_once() {
        let turn = |all: Vec<Value>| all.iter().map(|v| format!("data: {v}\n")).collect::<String>();
        let found = json!([{ "type": "web_search_result", "url": "https://a.example/1", "title": "One", "encrypted_content": "SEALED" }]);
        let cite = json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "citations_delta", "citation": { "type": "web_search_result_location", "url": "https://a.example/1", "title": "One", "cited_text": "x", "encrypted_index": "E" } } });
        let first = turn(vec![
            json!({ "type": "message_start", "message": { "id": "m1", "usage": { "input_tokens": 10 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "server_tool_use", "id": "s1", "name": "web_search", "input": {} } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": "{\"query\":" } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": "\"news\"}" } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "web_search_tool_result", "tool_use_id": "s1", "content": found } }),
            json!({ "type": "content_block_stop", "index": 1 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "pause_turn" }, "usage": { "output_tokens": 5 } }),
            json!({ "type": "message_stop" }),
        ]);
        let words = |text: &str| json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": text } });
        let second = turn(vec![
            json!({ "type": "message_start", "message": { "id": "m2", "usage": { "input_tokens": 20 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
            words("It rains."), cite.clone(), cite,
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 7 } }),
            json!({ "type": "message_stop" }),
        ]);
        let http = Turns(Mutex::new(vec![first, second]), Mutex::default());
        let job = |search| Job::Generate { messages: vec![Message::text(Role::User, "news?")], tools: vec![], limits: Limits { search, ..Default::default() }, slot: None, shape: None, start: false };
        let mut ev = vec![];
        let (done, _) = run(&http, &key("anthropic"), "m", &job(true), &mut |e| { ev.push(e); Flow::Go }).unwrap();
        assert_eq!(ev, [Event::Searching, Event::Text { text: "It rains.".into() }, Event::Source { url: "https://a.example/1".into(), title: "One".into() }, Event::Text { text: " [1](https://a.example/1)".into() }]);
        assert_eq!((done.usage, done.finish), (Usage { prompt: 30, output: 12 }, Finish::Stop));
        let sent = http.1.lock().unwrap();
        assert_eq!(sent[0].1["tools"], json!([{ "type": "web_search_20250305", "name": "web_search", "max_uses": 5 }]));
        assert_eq!(sent[1].1["messages"][1], json!({ "role": "assistant", "content": [{ "type": "server_tool_use", "id": "s1", "name": "web_search", "input": { "query": "news" } }, { "type": "web_search_tool_result", "tool_use_id": "s1", "content": found }] }));
        // not asked for, or not one that can: as before
        for (who, search, at) in [("anthropic", false, "/messages"), ("openai", false, "/chat/completions"), ("openai", true, "/responses"), ("gemini", true, "/chat/completions")] {
            let r = chat_request(&key(who), "m", &job(search), None, &[]).unwrap();
            let b: Value = serde_json::from_slice(r.body.as_ref().unwrap()).unwrap();
            assert!(r.url.ends_with(at) && b.get("tools").is_some() == (search && who == "openai"), "{who} {search}: {}", r.url);
        }
    }

    /// Takes no thinking level that is not `takes`
    struct Picky {
        takes: Option<&'static str>,
        sent: Mutex<Vec<Value>>,
    }

    impl Http for Picky {
        fn send(&self, r: &Request) -> Result<(u16, Box<dyn BufRead + Send>), String> {
            let b: Value = serde_json::from_slice(r.body.as_ref().unwrap()).unwrap();
            let level = b["reasoning_effort"].as_str().map(String::from);
            self.sent.lock().unwrap().push(b);
            let (status, says) = if level.is_none() || level.as_deref() == self.takes { (200, "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\ndata: [DONE]\n") } else { (400, "[{\"error\":{\"message\":\"no such level\"}}]") };
            Ok((status, Box::new(says.as_bytes())))
        }
    }

    fn at(level: Option<Level>) -> Job {
        Job::Generate { messages: vec![Message::text(Role::User, "hi")], tools: vec![], limits: Limits { level, ..Default::default() }, slot: None, shape: None, start: false }
    }

    #[test]
    fn a_chat_asks_for_little_thinking_and_a_model_that_refuses_it_still_answers() {
        let asked = |takes, model: &str, level| {
            let f = Picky { takes, sent: Mutex::new(vec![]) };
            run(&f, &key("gemini"), model, &at(level), &mut |_| Flow::Go).unwrap();
            let sent = f.sent.lock().unwrap();
            sent.iter().map(|b| b["reasoning_effort"].as_str().unwrap_or("-").to_string()).collect::<Vec<_>>().join(",")
        };
        let (quick, thorough) = (Some(Level::Quick), Some(Level::Thorough));
        assert_eq!(asked(Some("minimal"), "takes-it", quick), "minimal");
        assert_eq!(asked(Some("high"), "takes-it", thorough), "high");
        assert_eq!(asked(Some("low"), "takes-low", quick), "minimal,low");
        assert_eq!(asked(Some("low"), "takes-low", quick), "low", "known from then on");
        assert_eq!(asked(None, "takes-none", quick), "minimal,low,-");
        assert_eq!(asked(None, "takes-none", quick), "-");
        assert_eq!(asked(None, "takes-none", thorough), "high,-");
        assert_eq!(asked(None, "takes-it", None), "-", "a program's question is sent as it is");
        // every provider has a way to ask for each, but the person's own server
        for p in PROVIDERS {
            assert_eq!((levels(p.id, "m", Level::Quick).is_empty(), levels(p.id, "m", Level::Thorough).is_empty()), (p.id == "custom", p.id == "custom"), "{}", p.id);
        }
    }

    #[test]
    fn what_was_wrong_with_the_question_itself_is_said() {
        let f = Fake { status: 400, body: r#"[{"error":{"message":"too long"}}]"#.into(), sent: Mutex::new(vec![]) };
        let e = run(&f, &key("gemini"), "long", &at(Some(Level::Quick)), &mut |_| Flow::Go).unwrap_err();
        assert_eq!((e.as_str(), f.sent.lock().unwrap().len()), ("The provider answered 400: too long", 3));
        // and nothing is remembered of it
        assert!(TOOK.lock().unwrap().iter().flatten().all(|(k, _)| k.1 != "long"));
    }

    #[test]
    fn a_provider_that_is_full_says_so_at_once_and_is_asked_once() {
        for (status, says) in [(429, "OpenAI takes no more from this key right now: too many requests, or its quota is used up"), (503, "OpenAI is overloaded right now")] {
            let f = Fake { status, body: "{}".into(), sent: Mutex::new(vec![]) };
            assert_eq!(run(&f, &key("openai"), "m", &at(Some(Level::Quick)), &mut |_| Flow::Go).unwrap_err(), says);
            assert_eq!(f.sent.lock().unwrap().len(), 1);
        }
    }

    #[test]
    fn thinking_is_told_and_its_words_are_not() {
        let mut o = oai::Stream::default();
        let mut line = |v: Value| o.line(&format!("data: {}", json!({ "choices": [{ "delta": v }] }))).unwrap();
        for v in [json!({ "reasoning_content": "secret" }), json!({ "reasoning": "secret" }), json!({ "content": [{ "type": "thinking", "thinking": [] }] })] {
            assert_eq!(line(v), [Event::Thinking]);
        }
        let text = |t: &str| Event::Text { text: t.into() };
        assert_eq!(line(json!({ "content": [{ "type": "text", "text": "hi" }] })), [text("hi")]);
        assert_eq!(line(json!({ "content": "hi", "reasoning": "" })), [text("hi")]);
        let mut a = AnthropicStream::default();
        assert_eq!(a.line(r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#).unwrap(), [Event::Thinking]);
    }

    #[test]
    fn models_are_read_bounded_and_sorted() {
        assert_eq!(parse_models(br#"{"data":[{"id":"b"},{"id":"a"},{"id":"a"}]}"#), ["b", "a"], "in the provider's order");
        // what a new chat uses is the first: a chat model, and a new one
        let openai = br#"{"data":[{"id":"babbage-002","created":1},{"id":"chat-1","created":5},{"id":"text-embedding-3","created":9},{"id":"chat-2-pro","created":8},{"id":"chat-2","created":7},{"id":"tts-1","created":9}]}"#;
        assert_eq!(parse_models(openai), ["chat-2", "chat-1", "chat-2-pro"]);
        let anthropic = br#"{"data":[{"id":"old","created_at":"2026-01-01T00:00:00Z"},{"id":"new","created_at":"2026-10-01T00:00:00Z"}]}"#;
        assert_eq!(parse_models(anthropic), ["new", "old"]);
        assert!(parse_models(b"not json").is_empty());
        assert_eq!(models_request(&key("anthropic")).unwrap().url, "https://api.anthropic.com/v1/models");
    }
}
